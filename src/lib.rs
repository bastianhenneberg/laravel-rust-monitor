//! Watches a Laravel for Rust application in production, from inside the application: errors of real users grouped
//! by where they happen, slow pages with their percentiles, slow queries and failed jobs.
//!
//! Early release: the API may still change before 1.0. Versions follow semver, so a change that breaks your code
//! comes with a new minor version (0.x) and a note in CHANGELOG.md. It is already in use in a real application.
//! Report vulnerabilities privately as described in [SECURITY.md].
//!
//! [SECURITY.md]: https://github.com/bastianhenneberg/laravel-rust-monitor/blob/main/SECURITY.md
//!
//! Every request, query and job is counted in the process's memory; a tick writes the counts to the application's
//! own database every few seconds, outside any request. What is kept is the shape of what happened, never its
//! values: route patterns instead of paths, queries with placeholders, error messages with every value masked.
//!
//! ```ignore
//! use laravel::prelude::*;
//! use laravel_rust_monitor::MonitorServiceProvider;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(
//!         MonitorServiceProvider::<User>::new()
//!             .slow_requests_after(1.seconds())
//!             .slow_route_after("/exports/*", 30.seconds())
//!             .slow_queries_after(100.milliseconds()),
//!     );
//! });
//! ```
#![warn(
    missing_docs,
    missing_debug_implementations,
    clippy::clone_on_ref_ptr,
    clippy::missing_errors_doc,
    clippy::must_use_candidate
)]

mod alert;
mod commands;
mod compaction;
pub mod events;
mod health;
mod histogram;
mod hooks;
pub mod http;
pub mod issue;
mod masking;
#[cfg(feature = "mcp")]
pub mod mcp;
mod menu;
mod recorder;
pub mod report;
mod settings;
mod switch;
#[cfg(test)]
mod tests;
mod text;
#[cfg(feature = "ui")]
mod ui;
mod viewer;
mod writer;

use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use laravel::auth::Authenticate;
use laravel::container::{Container, Registrar};
use laravel::db;
use laravel::event::Event;
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::queue::events::{JobFailed, JobProcessed};
use laravel::schedule::events::{ScheduledTaskFailed, ScheduledTaskFinished, ScheduledTaskStarting};
use laravel::str::{self, Uuid};
use laravel::time::ExactDuration;

pub use health::{DiskSpace, HealthSnapshot, snapshot};
pub use menu::{MenuItem, menu};
pub use switch::{activate, deactivate, is_active};
pub use text::MonitorText;
#[cfg(feature = "ui")]
pub use ui::assert_ui_current;
pub use viewer::MonitorViewer;

use crate::recorder::Recorder;
use crate::settings::Settings;

/// How often each server process and queue worker writes what it counted.
const WRITE_EVERY_SECONDS: i64 = 10;

/// Adds the monitor to an application: its hooks, its tick and its switch. Add it in the app's `with_providers`, for
/// the application's user type `U`.
pub struct MonitorServiceProvider<U> {
    settings: Settings,
    viewer: PhantomData<fn() -> U>,
}

/// The service the hooks and the tick share: this process's recorder, the id its time buckets are stored under, one
/// write at a time, and the last hour it looked for a mail after the hour.
#[derive(Clone, Debug)]
pub(crate) struct Monitor {
    pub(crate) recorder: Arc<Recorder>,
    pub(crate) instance: Uuid,
    pub(crate) started: Instant,
    pub(crate) writing: Arc<tokio::sync::Mutex<()>>,
    digest_checked: Arc<Mutex<Option<i64>>>,
}

impl Monitor {
    /// Whether this process still has to look for mails after `hour`, once per hour; marks it looked for.
    pub(crate) fn first_look_in(&self, hour: i64) -> bool {
        let mut checked = self.digest_checked.lock().unwrap_or_else(PoisonError::into_inner);
        let first = *checked != Some(hour);
        *checked = Some(hour);
        first
    }
}

laravel::db::migrations!(fn migrations = "database/migrations");

/// The monitor's pages, answered as JSON.
///
/// `/monitor` (the overview), `/monitor/issues` and `/monitor/issues/{issue}`, `POST` and
/// `DELETE /monitor/issues/{issue}/resolution` (resolve and open again), `/monitor/routes`, `/monitor/queries` and
/// `/monitor/jobs`.
///
/// Mount them among the application's web routes under the prefix it chooses. Who may see them, the application
/// answers through [`MonitorViewer::may_monitor`]; to anyone else, and while the monitor is
/// [switched off](deactivate), they answer `404`.
///
/// ```ignore
/// routing.web(|route| {
///     route.prefix("/super-admin").group(laravel_rust_monitor::routes::<User>);
/// });
/// ```
pub fn routes<U: MonitorViewer>(route: &mut Router) {
    route
        .prefix("/monitor")
        .middleware(switch::while_switched_on())
        .middleware(Authenticate)
        .middleware(http::MayMonitor::<U>::new())
        .group(|route| {
            route.get("", http::overview::<U>);
            route.get("/issues", http::issues::<U>);
            route.get("/issues/{issue}", http::issue::<U>);
            route.post("/issues/{issue}/resolution", http::resolve::<U>);
            route.delete("/issues/{issue}/resolution", http::reopen::<U>);
            route.get("/routes", http::routes::<U>);
            route.get("/queries", http::queries::<U>);
            route.get("/jobs", http::jobs::<U>);
        });
}

impl<U> Default for MonitorServiceProvider<U> {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            viewer: PhantomData,
        }
    }
}

impl<U> std::fmt::Debug for MonitorServiceProvider<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MonitorServiceProvider")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl<U> MonitorServiceProvider<U> {
    /// The monitor with its defaults: a page is slow from 1 s, a query from 100 ms, a job from 5 s; `/up` and the
    /// framework's own tables (`jobs`, `sessions`, `cache`, `cache_locks`) are left out; measurements are kept for 14
    /// days, the history of errors for 30.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Count a page as slow from `threshold` on.
    #[must_use]
    pub fn slow_requests_after(mut self, threshold: impl Into<ExactDuration>) -> Self {
        self.settings.slow_request = *threshold.into();
        self
    }

    /// Count the pages of `route` as slow only from `threshold` on, such as an export that is meant to take its
    /// time. `route` is a pattern as the router writes it (`/exports/{export}`), or a prefix ending in `*`
    /// (`/exports/*`); the first that matches wins.
    #[must_use]
    pub fn slow_route_after(mut self, route: impl Into<String>, threshold: impl Into<ExactDuration>) -> Self {
        self.settings.slow_routes.push((route.into(), *threshold.into()));
        self
    }

    /// Record a query as slow from `threshold` on; faster queries are not recorded at all.
    #[must_use]
    pub fn slow_queries_after(mut self, threshold: impl Into<ExactDuration>) -> Self {
        self.settings.slow_query = *threshold.into();
        self
    }

    /// Count a job as slow from `threshold` on.
    #[must_use]
    pub fn slow_jobs_after(mut self, threshold: impl Into<ExactDuration>) -> Self {
        self.settings.slow_job = *threshold.into();
        self
    }

    /// Leave the pages of `route` out, a pattern or a prefix ending in `*` as in
    /// [`slow_route_after`](Self::slow_route_after). Errors on them are still counted.
    #[must_use]
    pub fn ignore_route(mut self, route: impl Into<String>) -> Self {
        self.settings.ignored_routes.push(route.into());
        self
    }

    /// Keep the time buckets of pages and jobs and the slow queries for `age`; 14 days unless set.
    #[must_use]
    pub fn keep_measurements_for(mut self, age: impl Into<ExactDuration>) -> Self {
        self.settings.keep_measurements = *age.into();
        self
    }

    /// Keep the hourly counts of errors, and resolved error groups that didn't come back, for `age`; 30 days unless
    /// set. Open groups stay until someone resolves them.
    #[must_use]
    pub fn keep_issue_history_for(mut self, age: impl Into<ExactDuration>) -> Self {
        self.settings.keep_history = *age.into();
        self
    }

    /// Prune every day at `time`, `HH:MM` in UTC; 03:17 unless set. The monitor schedules `monitor:prune` itself, on
    /// one runner. An invalid time keeps the application from starting.
    #[must_use]
    pub fn prune_daily_at(mut self, time: impl Into<String>) -> Self {
        self.settings.prune_at = time.into();
        self
    }

    /// Send no mail on new errors; they are still recorded and shown.
    #[must_use]
    pub fn without_mail(mut self) -> Self {
        self.settings.mail = false;
        self
    }

    /// Leave slow queries on `table` out.
    #[must_use]
    pub fn ignore_table(mut self, table: impl Into<String>) -> Self {
        self.settings.ignored_tables.push(table.into());
        self
    }
}

impl<U: MonitorViewer> ServiceProvider for MonitorServiceProvider<U> {
    fn register(&self, app: &mut Registrar) {
        let monitor = Monitor {
            recorder: Arc::new(Recorder::new(self.settings.clone())),
            instance: str::uuid7(),
            started: Instant::now(),
            writing: Arc::default(),
            digest_checked: Arc::default(),
        };
        app.instance(monitor.clone());
        app.migrations().add(migrations());
        app.discover(env!("CARGO_CRATE_NAME"));
        app.schedule()
            .command("monitor:prune")
            .daily_at(&self.settings.prune_at)
            .on_one_runner();
        app.schedule().command("monitor:compact").hourly_at(7).on_one_runner();

        app.middleware().web(|web| {
            web.prepend(hooks::record_requests);
        });
        app.middleware().api(|api| {
            api.prepend(hooks::record_requests);
        });

        let reporting = monitor.clone();
        app.errors().report_all(move |error| hooks::report(&reporting, error));

        let processed = monitor.clone();
        app.events().listen(move |event: Event<JobProcessed>| {
            hooks::job_processed(&processed, &event);
            async {}
        });
        let failed = monitor.clone();
        app.events().listen(move |event: Event<JobFailed>| {
            hooks::job_failed(&failed, &event);
            async {}
        });
        // Ticks don't run in the scheduler: it reads the switch before each task and writes after it.
        app.events().listen(|_: Event<ScheduledTaskStarting>| async {
            writer::logged(switch::follow_switch().await);
        });
        app.events().listen(|event: Event<ScheduledTaskFinished>| async move {
            if event.result.error.is_none() {
                writer::logged(writer::flush::<U>().await);
            }
        });
        let task_failed = monitor;
        app.events().listen(move |event: Event<ScheduledTaskFailed>| {
            hooks::task_failed(&task_failed, &event);
            async { writer::logged(writer::flush::<U>().await) }
        });

        app.ticks()
            .every(WRITE_EVERY_SECONDS.seconds(), writer::tick::<U>)
            .name("monitor")
            .immediately()
            .jitter(2.seconds())
            .run_on_shutdown();
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let monitor = app.resolve::<Monitor>().await?;
        db::listen(move |query| hooks::query(&monitor, query));
        Ok(())
    }
}
