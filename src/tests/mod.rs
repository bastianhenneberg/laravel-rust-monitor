//! The hooks inside a running application, by topic, and what the topics share: the test application and its people.

mod alerts;
mod capture;
mod health;
mod heartbeats;
mod housekeeping;
mod lost_reply;
mod recording;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use laravel::auth::Authenticatable;
use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::hash::PasswordHash;
use laravel::http::Method;
use laravel::http::client;
use laravel::mail::{self, Address};
use laravel::queue::{Queueable, job};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

use crate::alert::IssueMail;
use crate::histogram::Histogram;
use crate::recorder::{Place, Window};
use crate::{Monitor, MonitorServiceProvider, MonitorText, MonitorViewer};

laravel::db::migrations!(fn test_migrations = "tests/migrations");

fn configure() -> ApplicationBuilder {
    configure_with(|monitor| monitor)
}

/// The test application, with its monitor changed by `adjust`.
fn configure_with(adjust: fn(MonitorServiceProvider<Admin>) -> MonitorServiceProvider<Admin>) -> ApplicationBuilder {
    committing(adjust).refresh_database()
}

/// The application as it runs outside a test: each statement on the database at `DATABASE_URL` commits.
fn committing(adjust: fn(MonitorServiceProvider<Admin>) -> MonitorServiceProvider<Admin>) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_migrations(test_migrations())
        .with_providers(move |providers| {
            // The scheduler doesn't run in most tests: its sign of life is expected only where a test says so.
            providers.add(adjust(
                MonitorServiceProvider::<Admin>::new()
                    .slow_queries_after(Duration::ZERO)
                    .ignore_route("/health/*")
                    .late_after(1.day()),
            ));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/users/{user}", async || "a user");
                route.get("/health/ping", async || "pong");
                route.get("/up", async || "up");
                route.get("/_devtools-routes/api/traces/{id}/summary", async || "a summary");
                route.get("/_devtools-routes/api/traces/{id}", fail);
                route.get("/fail", fail);
                route.get("/broken-1", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-2", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-3", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-4", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-5", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-6", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/broken-7", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("broken").into())
                });
                route.get("/sign-in", async || -> laravel::Result<&'static str> {
                    Err(std::io::Error::other("login failed for password hunter").into())
                });
                route.get("/panic", async || -> &'static str {
                    panic!("the disk is full for anna@example.com")
                });
                route.get("/query", async || -> laravel::Result<&'static str> {
                    db::query!("SELECT 1 WHERE 'secret' = 'secret'").select().await?;
                    Ok("queried")
                });
                route.get("/dispatch", async || -> laravel::Result<&'static str> {
                    Import { fails: true }.dispatch().await?;
                    Import { fails: false }.dispatch().await?;
                    Ok("dispatched")
                });
            });
            routing.api(|route| {
                route.get("/ping", async || "pong");
                route.get("/health", crate::http::health);
            });
            routing.web(|route| {
                route.prefix("/super-admin").group(crate::routes::<Admin>);
            });
        })
        .with_schedule(|schedule, _| {
            schedule.call(nightly_import).every_minute().name("nightly-import");
            schedule.call(async || {}).hourly().name("hourly-report");
            schedule.call(async || {}).daily().at("01:30").name("nightly-backup");
            schedule
                .call(async || {})
                .every_minute()
                .when(async || false)
                .name("never-today");
        })
}

async fn nightly_import() -> laravel::Result<()> {
    Err(std::io::Error::other("file 2026-12-05.csv is missing").into())
}

/// Pages that fail, each its own error group: a group is one place in the code, whichever route reaches it.
const BROKEN_PAGES: [&str; 7] = [
    "/broken-1",
    "/broken-2",
    "/broken-3",
    "/broken-4",
    "/broken-5",
    "/broken-6",
    "/broken-7",
];

/// The people the test application mails: one reads German, one English. They never sign in here; the pages are
/// tested with real accounts in `tests/`.
#[derive(Clone)]
struct Admin {
    email: &'static str,
    german: bool,
}

impl Authenticatable for Admin {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        i64::from(self.german)
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

impl MonitorViewer for Admin {
    fn may_monitor(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
        std::future::ready(Ok(true))
    }

    fn mail_address(&self) -> Address {
        Address::new(self.email)
    }

    fn monitor_recipients() -> impl Future<Output = laravel::Result<Vec<Self>>> + Send {
        std::future::ready(Ok(vec![
            Admin {
                email: "anna@example.com",
                german: true,
            },
            Admin {
                email: "ben@example.com",
                german: false,
            },
        ]))
    }

    fn translate(&self, text: MonitorText) -> String {
        if !self.german {
            return text.english();
        }
        match text {
            MonitorText::NewIssue { origin } => format!("Neuer Fehler in {origin}"),
            MonitorText::IssueBack { origin } => format!("Fehler wieder da in {origin}"),
            MonitorText::MoreIssues { count } => format!("{count} weitere neue Fehler"),
            MonitorText::Open => "Im Monitor öffnen".to_owned(),
            MonitorText::SchedulerStopped => "Der Scheduler läuft nicht".to_owned(),
            MonitorText::TaskMissed { origin } => format!("Die geplante Aufgabe {origin} ist nicht gelaufen"),
            other => other.english(),
        }
    }
}

fn create() -> Application {
    configure().create()
}

fn create_keeping_messages() -> Application {
    configure_with(MonitorServiceProvider::keep_error_messages).create()
}

async fn fail() -> laravel::Result<&'static str> {
    Err(std::io::Error::other("customer 42 has no invoice").into())
}

#[derive(Queueable)]
struct Import {
    fails: bool,
}

#[job]
impl Import {
    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "the job macro wants an async handle; this test job has nothing to await"
    )]
    async fn handle(self) -> laravel::Result<()> {
        if self.fails {
            return Err(std::io::Error::other("row 17 of import 3 is broken").into());
        }
        Ok(())
    }
}

async fn recorded(app: &Application) -> Window {
    app.resolve::<Monitor>().await.recorder.snapshot()
}

fn requests(window: &Window, method: &Method, route: &str) -> u64 {
    window
        .buckets
        .values()
        .filter_map(|bucket| bucket.requests.get(method)?.get(route))
        .map(|timing| timing.count)
        .sum()
}

/// Another process of the same application, with a recorder of its own.
fn second_process() -> Monitor {
    let recorder = crate::recorder::Recorder::new(crate::settings::Settings::default());
    recorder.switch(true);
    Monitor {
        recorder: Arc::new(recorder),
        instance: laravel::str::uuid7(),
        started: Instant::now(),
        writing: Arc::default(),
        digest_checked: Arc::default(),
        pace: Arc::default(),
    }
}

fn create_watching() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes())).create()
}

fn at(iso: &str) -> Timestamp {
    iso.parse().unwrap()
}

/// As if the scheduler had run every minute until `seen`, and started every task but `missing`.
async fn all_but_seen_at(missing: &str, seen: Timestamp) {
    db::table("monitor_heartbeats")
        .filter(col("name").ne(missing))
        .update(db::values! { last_seen_at: seen, due_at: seen.checked_add(6.minutes()).unwrap() })
        .await
        .unwrap();
}
