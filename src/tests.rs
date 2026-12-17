//! The hooks inside a running application: what a request, a failure, a query and a job leave in the recorder.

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
        .refresh_database()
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

#[laravel::test(app = create)]
async fn pages_are_counted_by_their_route_pattern(app: Application) {
    crate::activate().await.unwrap();

    app.get("/users/1").await.assert_ok();
    app.get("/users/2").await.assert_ok();
    app.get("/api/ping").await.assert_ok();

    let window = recorded(&app).await;
    assert_eq!(requests(&window, &Method::GET, "/users/{user}"), 2);
    assert_eq!(requests(&window, &Method::GET, "/api/ping"), 1);
}

#[laravel::test(app = create)]
async fn unmatched_and_ignored_routes_are_not_counted(app: Application) {
    crate::activate().await.unwrap();

    app.get("/nothing-here").await.assert_not_found();
    app.get("/up").await.assert_ok();
    app.get("/health/ping").await.assert_ok();
    app.get("/_devtools-routes/api/traces/7/summary").await.assert_ok();

    assert!(
        recorded(&app)
            .await
            .buckets
            .values()
            .all(|bucket| bucket.requests.is_empty())
    );
}

#[laravel::test(app = create)]
async fn the_errors_of_an_ignored_route_are_still_counted(app: Application) {
    crate::activate().await.unwrap();

    app.get("/_devtools-routes/api/traces/7").await.assert_server_error();

    let window = recorded(&app).await;
    assert!(window.buckets.values().all(|bucket| bucket.requests.is_empty()));
    assert_eq!(window.issues.len(), 1);
}

#[laravel::test(app = create)]
async fn nothing_is_counted_until_switched_on_and_after_switched_off(app: Application) {
    app.get("/users/1").await.assert_ok();
    app.get("/fail").await.assert_server_error();
    crate::activate().await.unwrap();
    crate::deactivate().await.unwrap();
    app.get("/users/1").await.assert_ok();

    let window = recorded(&app).await;
    assert!(window.buckets.is_empty());
    assert!(window.issues.is_empty());
    assert!(!crate::is_active().await.unwrap());
}

#[laravel::test(app = create_keeping_messages)]
async fn a_failing_page_is_grouped_under_its_route_without_its_values(app: Application) {
    crate::activate().await.unwrap();

    app.get("/fail").await.assert_server_error();
    app.get("/fail").await.assert_server_error();

    let window = recorded(&app).await;
    assert_eq!(window.issues.len(), 1);
    let issue = window.issues.values().next().unwrap();
    assert_eq!(issue.count, 2);
    assert_eq!(
        issue.place,
        Place::Request {
            method: "GET".into(),
            route: "/fail".into()
        }
    );
    assert_eq!(issue.message, "customer ? has no invoice");
    assert!(
        issue.location.as_deref().unwrap().starts_with("src/tests.rs:"),
        "{:?}",
        issue.location
    );
    assert_eq!(requests(&window, &Method::GET, "/fail"), 2);
    let failures: u64 = window
        .buckets
        .values()
        .map(|bucket| bucket.requests[&Method::GET]["/fail"].failures)
        .sum();
    assert_eq!(failures, 2);
}

#[laravel::test(app = create)]
async fn a_panic_is_grouped_where_it_happened(app: Application) {
    crate::activate().await.unwrap();

    app.get("/panic").await.assert_server_error();

    let window = recorded(&app).await;
    let issue = window.issues.values().next().unwrap();
    assert!(issue.exception_type.contains("Panic"), "{}", issue.exception_type);
    assert!(
        issue.location.as_deref().unwrap().starts_with("src/tests.rs:"),
        "{:?}",
        issue.location
    );
    assert!(!issue.message.contains("anna@example.com"), "{}", issue.message);
}

#[laravel::test(app = create)]
async fn an_error_is_kept_by_its_type_and_place_without_its_message(app: Application) {
    crate::activate().await.unwrap();

    app.get("/sign-in").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let (exception_type, code_location, message): (String, Option<String>, String) = db::table("monitor_issues")
        .select(["exception_type", "code_location", "message"])
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(exception_type, "std::io::error::Error");
    assert!(code_location.unwrap().starts_with("src/tests.rs:"));
    assert_eq!(message, "");
}

/// Masking keeps whatever doesn't look like a value, so an application that keeps messages keeps such words.
#[laravel::test(app = create_keeping_messages)]
async fn kept_messages_are_masked_by_the_shape_of_their_values_only(app: Application) {
    crate::activate().await.unwrap();

    app.get("/sign-in").await.assert_server_error();

    let window = recorded(&app).await;
    let issue = window.issues.values().next().unwrap();
    assert_eq!(issue.message, "login failed for password hunter");
}

#[laravel::test(app = create)]
async fn a_slow_query_keeps_its_shape_and_where_it_was_built(app: Application) {
    crate::activate().await.unwrap();

    app.get("/query").await.assert_ok();

    let window = recorded(&app).await;
    let queries: Vec<_> = window
        .buckets
        .values()
        .flat_map(|bucket| bucket.queries.values())
        .collect();
    let query = queries
        .iter()
        .find(|query| query.sql.starts_with("SELECT ? WHERE"))
        .unwrap();
    assert_eq!(query.sql, "SELECT ? WHERE ? = ?");
    assert!(query.location.starts_with("src/tests.rs:"), "{}", query.location);
    assert!(queries.iter().all(|query| !query.sql.contains("secret")));
}

#[laravel::test]
async fn jobs_are_timed_and_a_failed_one_is_grouped_by_its_name() {
    let app = configure_with(MonitorServiceProvider::keep_error_messages)
        .with_envs([("QUEUE_CONNECTION", "database")])
        .create();
    app.scope(async || crate::activate().await.unwrap()).await;

    app.get("/dispatch").await.assert_ok();
    app.command("queue:work --stop-when-empty").await;

    let window = app.scope(async || recorded(&app).await).await;
    let timing: Vec<_> = window
        .buckets
        .values()
        .filter_map(|bucket| bucket.jobs.values().next())
        .collect();
    assert_eq!(timing.iter().map(|timing| timing.count).sum::<u64>(), 2);
    assert_eq!(timing.iter().map(|timing| timing.failures).sum::<u64>(), 1);
    assert_eq!(window.issues.len(), 1, "{:?}", window.issues);
    let issue = window.issues.values().next().unwrap();
    assert!(
        matches!(&issue.place, Place::Job { name } if name.ends_with("Import")),
        "{:?}",
        issue.place
    );
    assert_eq!(issue.message, "row ? of import ? is broken");
}

#[laravel::test(app = create_keeping_messages)]
async fn a_failed_scheduled_task_is_grouped_by_its_name(app: Application) {
    crate::activate().await.unwrap();
    // As in a scheduler process, which starts with the recorder off and runs no ticks.
    app.resolve::<Monitor>().await.recorder.switch(false);

    app.command("schedule:run").await;

    let (kind, origin, message): (String, String, String) = db::table("monitor_issues")
        .select(["kind", "origin", "message"])
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!((kind.as_str(), origin.as_str()), ("task", "nightly-import"));
    assert_eq!(message, "file ?-?-?.csv is missing");
    assert!(recorded(&app).await.issues.is_empty(), "written right after the task");
}

fn counting_queries() -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    count
}

#[laravel::test(app = create_keeping_messages)]
async fn the_tick_writes_error_groups_that_add_up_across_ticks(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let (kind, method, origin, message, occurrences): (String, Option<String>, String, String, i64) =
        db::table("monitor_issues")
            .select(["kind", "method", "origin", "message", "occurrences"])
            .first()
            .await
            .unwrap()
            .unwrap();
    assert_eq!(
        (
            kind.as_str(),
            method.as_deref(),
            origin.as_str(),
            message.as_str(),
            occurrences
        ),
        ("request", Some("GET"), "/fail", "customer ? has no invoice", 3)
    );
    let hours: Vec<i64> = db::table("monitor_issue_counts").pluck("count").await.unwrap();
    assert_eq!(hours, [3]);
    assert!(recorded(&app).await.issues.is_empty());
}

#[laravel::test(app = create)]
async fn a_process_overwrites_its_own_time_bucket_with_the_total(app: Application) {
    crate::activate().await.unwrap();
    app.get("/users/1").await.assert_ok();
    app.tick("monitor").await.unwrap();
    app.get("/users/2").await.assert_ok();
    app.tick("monitor").await.unwrap();

    let rows: Vec<(String, i64, String)> = db::table("monitor_timings")
        .select(["name", "count", "histogram"])
        .filter(col("kind").eq("request"))
        .get()
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (name, count, histogram) = &rows[0];
    assert_eq!((name.as_str(), *count), ("GET /users/{user}", 2));
    assert!(
        histogram.ends_with(":2") || histogram.split(',').count() == 2,
        "{histogram}"
    );
}

#[laravel::test(app = create)]
async fn slow_queries_are_written_with_their_shape(app: Application) {
    crate::activate().await.unwrap();
    app.get("/query").await.assert_ok();
    app.tick("monitor").await.unwrap();

    let sqls: Vec<String> = db::table("monitor_queries").pluck("sql").await.unwrap();
    assert!(sqls.contains(&"SELECT ? WHERE ? = ?".to_owned()), "{sqls:?}");
    assert!(sqls.iter().all(|sql| !sql.contains("secret")));
}

#[laravel::test(app = create)]
async fn a_tick_costs_a_handful_of_queries_whatever_it_writes(app: Application) {
    // The signs of life are checked once a minute: the first tick does it, and the counted one stays in its minute.
    app.freeze_time();
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.get("/panic").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    for user in 0..20 {
        app.get(format!("/users/{user}")).await.assert_ok();
        app.get("/api/ping").await.assert_ok();
        app.get("/fail").await.assert_server_error();
        app.get("/query").await.assert_ok();
    }
    app.get("/panic").await.assert_server_error();
    let queries = counting_queries();

    app.tick("monitor").await.unwrap();

    // One transaction around the groups, their ids, their hourly counts, the time buckets and the slow queries, then
    // which groups are still to be announced. The switch comes from the feature store, here in memory; with the
    // database store it costs one more. Announcing a new group costs a few more, once.
    assert_eq!(queries.load(Ordering::SeqCst), 8);
}

#[laravel::test(app = create)]
async fn a_tick_while_off_writes_nothing(app: Application) {
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let issues: u64 = db::table("monitor_issues").count().await.unwrap();
    let timings: u64 = db::table("monitor_timings").count().await.unwrap();
    assert_eq!((issues, timings), (0, 0));
}

#[laravel::test(app = create)]
async fn a_resolved_group_that_comes_back_is_open_and_announced_again(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    let resolved = laravel::now().timestamp();
    db::table("monitor_issues")
        .update(db::values! { resolved_at: resolved, resolved_by: 7, notified_at: resolved })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let (occurrences, resolved_at, resolved_by, notified_at): (i64, Option<Timestamp>, Option<i64>, Option<Timestamp>) =
        db::table("monitor_issues")
            .select(["occurrences", "resolved_at", "resolved_by", "notified_at"])
            .first()
            .await
            .unwrap()
            .unwrap();
    assert_eq!((occurrences, resolved_at, resolved_by), (2, None, None));
    assert!(
        notified_at.is_some_and(|announced| announced > resolved),
        "{notified_at:?}"
    );
}

#[laravel::test(app = create)]
async fn an_open_group_that_was_announced_stays_announced(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    let announced = laravel::now().timestamp();
    db::table("monitor_issues")
        .update(db::values! { notified_at: announced })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let notified_at: Option<Timestamp> = db::table("monitor_issues")
        .value("notified_at")
        .await
        .unwrap()
        .flatten();
    assert!(notified_at.is_some());
}

#[laravel::test(app = create)]
async fn each_process_keeps_its_own_time_buckets(app: Application) {
    crate::activate().await.unwrap();
    app.get("/users/1").await.assert_ok();
    app.tick("monitor").await.unwrap();
    // Another process wrote five requests to the same bucket.
    let (kind, name, bucket, histogram): (String, String, Timestamp, String) = db::table("monitor_timings")
        .select(["kind", "name", "bucket", "histogram"])
        .first()
        .await
        .unwrap()
        .unwrap();
    db::table("monitor_timings")
        .insert(db::values! {
            kind: kind, name: name, bucket: bucket, instance: laravel::str::uuid7(), count: 5, failures: 0, slow: 0,
            total_us: 5000, max_us: 1000, histogram: histogram,
        })
        .await
        .unwrap();

    app.get("/users/2").await.assert_ok();
    app.tick("monitor").await.unwrap();

    let mut counts: Vec<i64> = db::table("monitor_timings").pluck("count").await.unwrap();
    counts.sort_unstable();
    assert_eq!(counts, [2, 5]);
}

#[laravel::test(app = create)]
async fn pruning_deletes_what_is_past_its_time_and_keeps_open_groups(app: Application) {
    let now = Timestamp::from_second(laravel::now().timestamp().as_second()).unwrap();
    let days_ago = |days: i64| {
        now.checked_sub(laravel::time::SignedDuration::from_hours(days * 24))
            .unwrap()
    };
    let timing = |bucket| {
        db::values! {
            kind: "request", name: "GET /", bucket: bucket, instance: laravel::str::uuid7(), count: 1, failures: 0, slow: 0,
            total_us: 1, max_us: 1, histogram: "0:1",
        }
    };
    db::table("monitor_timings")
        .insert([timing(days_ago(15)), timing(days_ago(13))])
        .await
        .unwrap();
    let issue = |fingerprint: &str, last_seen: Timestamp, resolved: Option<Timestamp>| {
        db::values! {
            kind: "request", fingerprint: fingerprint, exception_type: "E", message: "m", origin: "/", occurrences: 1,
            first_seen_at: last_seen, last_seen_at: last_seen, resolved_at: resolved,
        }
    };
    db::table("monitor_issues")
        .insert([
            issue(&"a".repeat(64), days_ago(31), Some(days_ago(31))),
            issue(&"b".repeat(64), days_ago(31), None),
            issue(&"c".repeat(64), days_ago(2), Some(days_ago(1))),
        ])
        .await
        .unwrap();
    let open: i64 = db::table("monitor_issues")
        .filter(col("fingerprint").eq("b".repeat(64)))
        .value("id")
        .await
        .unwrap()
        .unwrap();
    db::table("monitor_issue_counts")
        .insert([
            db::values! { issue_id: open, hour: days_ago(31), count: 1 },
            db::values! { issue_id: open, hour: days_ago(29), count: 1 },
        ])
        .await
        .unwrap();

    app.command("monitor:prune").await.assert_successful();

    let buckets: Vec<Timestamp> = db::table("monitor_timings").pluck("bucket").await.unwrap();
    assert_eq!(buckets, [days_ago(13)]);
    let mut groups: Vec<String> = db::table("monitor_issues").pluck("fingerprint").await.unwrap();
    groups.sort();
    assert_eq!(groups, ["b".repeat(64), "c".repeat(64)]);
    let hours: Vec<Timestamp> = db::table("monitor_issue_counts").pluck("hour").await.unwrap();
    assert_eq!(hours, [days_ago(29)]);
}

#[laravel::test(app = create)]
async fn a_new_error_is_mailed_once_to_each_recipient_in_their_language(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Neuer Fehler in GET /fail"
    });
    mails.assert_queued_where::<IssueMail>(|mail| {
        let text = mail.text().unwrap_or_default();
        mail.has_to("ben@example.com")
            && mail.subject() == "New error in GET /fail"
            && text.contains("io::error::Error")
            && text.contains("Where: GET /fail")
            && text.contains("In the code: src/tests.rs:")
            && text.contains("Open in the monitor: http://localhost/super-admin/monitor/issues/")
            && !text.contains("invoice")
    });
}

#[laravel::test(app = create)]
async fn a_resolved_error_that_comes_back_is_mailed_again(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    db::table("monitor_issues")
        .update(db::values! { resolved_at: laravel::now().timestamp() })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(4);
    mails.assert_queued_where::<IssueMail>(|mail| mail.subject() == "Error back in GET /fail");
}

#[laravel::test(app = create)]
async fn only_one_process_announces_a_group(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    db::table("monitor_issues")
        .update(db::values! { notified_at: None::<Timestamp> })
        .await
        .unwrap();
    let issue: i64 = db::table("monitor_issues").value("id").await.unwrap().unwrap();

    assert!(crate::alert::claim(issue).await.unwrap());
    assert!(!crate::alert::claim(issue).await.unwrap());
}

#[laravel::test(app = create)]
async fn more_than_five_new_errors_an_hour_come_as_one_mail_after_the_hour(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2);

    app.travel(1.hour());
    app.tick("monitor").await.unwrap();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(5 * 2 + 2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "2 weitere neue Fehler"
    });
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com")
            && mail.subject() == "2 more new errors"
            && mail
                .text()
                .is_some_and(|text| text.contains("http://localhost/super-admin/monitor/issues"))
    });
}

fn create_without_mail() -> Application {
    configure_with(MonitorServiceProvider::without_mail).create()
}

#[laravel::test(app = create_without_mail)]
async fn without_mail_new_errors_are_recorded_and_not_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_nothing_sent();
    let issues: u64 = db::table("monitor_issues").count().await.unwrap();
    assert_eq!(issues, 1);
}

/// Inserts `rows` time buckets of `routes` routes, ten minutes apart from `days` days ago on, each with a histogram as
/// a busy route has one.
async fn fill_timings(rows: i64, routes: i64, processes: i64, days: i64) {
    let start = laravel::now().timestamp().as_second() - days * 24 * 3600;
    let all: Vec<db::Values> = (1..=rows)
        .map(|n| {
            db::values! {
                kind: "request",
                name: format!("GET /route/{}", n % routes),
                bucket: Timestamp::from_second(start + n / (routes * processes) * 600).unwrap(),
                instance: laravel::str::uuid7(),
                count: 120,
                failures: 1,
                slow: 3,
                total_us: 9_000_000,
                max_us: 2_400_000,
                histogram: "70:3,72:8,74:15,75:22,76:30,77:41,78:52,79:60,80:55,81:44,82:31,83:20,84:12,86:6,88:3,92:2,99:1,110:1,121:1",
            }
        })
        .collect();
    for chunk in all.chunks(500) {
        db::table("monitor_timings").insert(chunk.to_vec()).await.unwrap();
    }
}

/// A stored time bucket of one process at `minute` past the hour `hours_ago`, whose requests took 10 and 30 ms.
async fn bucket_of(name: &str, hours_ago: i64, minute: i64) {
    let at = laravel::now().timestamp().as_second().div_euclid(3600) * 3600 - hours_ago * 3600 + minute * 60;
    let mut histogram = Histogram::default();
    histogram.record(Duration::from_millis(10));
    histogram.record(Duration::from_millis(30));
    db::table("monitor_timings")
        .insert(db::values! {
            kind: "request",
            name: name,
            bucket: Timestamp::from_second(at).unwrap(),
            instance: laravel::str::uuid7(),
            count: 2,
            failures: 1,
            slow: 0,
            total_us: 40_000,
            max_us: 30_000,
            histogram: histogram.encode(),
        })
        .await
        .unwrap();
}

#[laravel::test(app = create)]
async fn a_process_gone_quiet_is_counted_once_however_often_its_hour_is_compacted(app: Application) {
    crate::activate().await.unwrap();
    let monitor = app.resolve::<Monitor>().await;
    let three_hours_ago = laravel::now().minus(3.hours()).timestamp();
    for _ in 0..5 {
        monitor.recorder.record_request(
            &Method::GET,
            "/users/{user}",
            200,
            Duration::from_millis(5),
            three_hours_ago,
        );
    }

    // Each tick writes while nothing more counts; the hour is compacted in between.
    for _ in 0..3 {
        crate::writer::write(&monitor).await.unwrap();
        crate::compaction::compact_closed_hours().await.unwrap();
    }

    let counts: Vec<i64> = db::table("monitor_timings").pluck("count").await.unwrap();
    assert_eq!(counts, [5]);
}

#[laravel::test(app = create)]
async fn hours_well_over_are_compacted_into_a_row_for_each_route(app: Application) {
    for minute in [0, 10, 50] {
        bucket_of("GET /orders", 3, minute).await;
        bucket_of("GET /users", 3, minute).await;
    }
    bucket_of("GET /orders", 1, 50).await;

    app.command("monitor:compact")
        .await
        .assert_successful()
        .assert_error_output_contains("Compacted 6 time buckets.");
    // A late write of a process into a compacted hour is merged into its row on the next run.
    bucket_of("GET /orders", 3, 20).await;
    app.command("monitor:compact").await.assert_successful();

    let rows: Vec<(String, laravel::str::Uuid, i64, i64, i64, i64, String)> = db::table("monitor_timings")
        .select([
            "name",
            "instance",
            "count",
            "failures",
            "total_us",
            "max_us",
            "histogram",
        ])
        .order_by(col("bucket"))
        .order_by(col("name"))
        .get()
        .await
        .unwrap();
    let nil = laravel::str::Uuid::nil();
    let mut eight = Histogram::default();
    for _ in 0..4 {
        eight.record(Duration::from_millis(10));
        eight.record(Duration::from_millis(30));
    }
    let mut six = Histogram::default();
    for _ in 0..3 {
        six.record(Duration::from_millis(10));
        six.record(Duration::from_millis(30));
    }
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        ("GET /orders".to_owned(), nil, 8, 4, 160_000, 30_000, eight.encode())
    );
    assert_eq!(
        rows[1],
        ("GET /users".to_owned(), nil, 6, 3, 120_000, 30_000, six.encode())
    );
    assert_ne!(rows[2].1, nil, "the last full hour stays at ten minutes");
}

// The scheduler runs a task deep in its own frames, which in a debug build take most of a test thread's 2 MiB:
// compacting runs in a task of its own to get through.
#[laravel::test(app = create)]
async fn the_scheduler_compacts_the_closed_hours_at_seven_past(app: Application) {
    app.travel_to(at("2026-12-10T10:07:00Z"));
    for minute in [0, 10, 50] {
        bucket_of("GET /orders", 3, minute).await;
    }

    app.command("schedule:run").await;

    let rows: u64 = db::table("monitor_timings").count().await.unwrap();
    assert_eq!(rows, 1);
}

#[laravel::test(app = create)]
async fn compacting_is_scheduled_hourly(app: Application) {
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("monitor:compact");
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

async fn occurrences() -> Vec<i64> {
    db::table("monitor_issues").pluck("occurrences").await.unwrap()
}

#[laravel::test(app = create)]
async fn a_failed_write_counts_nothing_twice(app: Application) {
    // MySQL commits the test's own transaction on a schema change; PostgreSQL and SQLite show it.
    if db::transaction(async |tx| Ok(tx.driver())).await.unwrap() == db::Driver::MySql {
        return;
    }
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.get("/users/1").await.assert_ok();

    db::query!("alter table monitor_timings rename to monitor_timings_away")
        .statement()
        .await
        .unwrap();
    assert!(app.tick("monitor").await.is_err());
    db::query!("alter table monitor_timings_away rename to monitor_timings")
        .statement()
        .await
        .unwrap();
    app.tick("monitor").await.unwrap();

    assert_eq!(occurrences().await, [1]);
}

#[laravel::test(app = create)]
async fn names_longer_than_their_columns_are_written_cut(app: Application) {
    crate::activate().await.unwrap();
    let monitor = app.resolve::<Monitor>().await;
    let long = format!("/{}", "a".repeat(300));
    let error = laravel::Error::from(std::io::Error::other("x"));
    monitor.recorder.record_request(
        &Method::GET,
        &long,
        500,
        Duration::from_millis(1),
        laravel::now().timestamp(),
    );
    let place = Place::Request {
        method: "GET".into(),
        route: long,
    };
    monitor.recorder.record_error(&error, place, laravel::now().timestamp());

    app.tick("monitor").await.unwrap();
    app.tick("monitor").await.unwrap();

    assert_eq!(occurrences().await, [1]);
    let timings: u64 = db::table("monitor_timings").count().await.unwrap();
    assert_eq!(timings, 1);
}

#[laravel::test(app = create)]
async fn last_seen_never_goes_back(app: Application) {
    crate::activate().await.unwrap();
    let monitor = app.resolve::<Monitor>().await;
    let error = laravel::Error::from(std::io::Error::other("x"));
    let now = laravel::now().timestamp().as_second();
    let (later, earlier) = (
        Timestamp::from_second(now).unwrap(),
        Timestamp::from_second(now - 3600).unwrap(),
    );

    monitor
        .recorder
        .record_error(&error, Place::Task { name: "t".into() }, later);
    app.tick("monitor").await.unwrap();
    // A process whose window is older writes after.
    monitor
        .recorder
        .record_error(&error, Place::Task { name: "t".into() }, earlier);
    app.tick("monitor").await.unwrap();

    let last: Timestamp = db::table("monitor_issues")
        .value("last_seen_at")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last, later);
}

#[laravel::test(app = create)]
async fn a_new_group_two_processes_write_is_announced_as_new(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let (first, second) = (app.resolve::<Monitor>().await, second_process());
    let error = laravel::Error::from(std::io::Error::other("x"));
    for monitor in [&first, &second] {
        monitor
            .recorder
            .record_error(&error, Place::Task { name: "sync".into() }, laravel::now().timestamp());
    }

    // The second writes before the first announces.
    let written_first = crate::writer::write(&first).await.unwrap();
    let written_second = crate::writer::write(&second).await.unwrap();
    crate::alert::announce::<Admin>(&first, &written_first.issues)
        .await
        .unwrap();
    crate::alert::announce::<Admin>(&second, &written_second.issues)
        .await
        .unwrap();

    mails.assert_queued_times::<IssueMail>(2);
    mails.assert_queued_where::<IssueMail>(|mail| mail.subject() == "New error in sync");
}

/// The application while nobody is there to mail: its only administrator left, say.
#[derive(Clone)]
struct Unattended;

impl Authenticatable for Unattended {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        0
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

impl MonitorViewer for Unattended {
    fn may_monitor(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
        std::future::ready(Ok(true))
    }

    fn mail_address(&self) -> Address {
        Address::new("nobody@example.com")
    }

    fn monitor_recipients() -> impl Future<Output = laravel::Result<Vec<Self>>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

#[laravel::test(app = create)]
async fn a_group_written_while_nobody_is_there_to_mail_is_announced_once_someone_is(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let monitor = app.resolve::<Monitor>().await;
    let error = laravel::Error::from(std::io::Error::other("y"));
    let place = || Place::Task { name: "sync".into() };

    monitor
        .recorder
        .record_error(&error, place(), laravel::now().timestamp());
    let written = crate::writer::write(&monitor).await.unwrap();
    crate::alert::announce::<Unattended>(&monitor, &written.issues)
        .await
        .unwrap();
    mails.assert_nothing_sent();

    monitor
        .recorder
        .record_error(&error, place(), laravel::now().timestamp());
    let written = crate::writer::write(&monitor).await.unwrap();
    crate::alert::announce::<Admin>(&monitor, &written.issues)
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(2);
    mails.assert_queued_where::<IssueMail>(|mail| mail.subject() == "New error in sync");
}

#[laravel::test(app = create)]
async fn held_back_groups_wait_for_someone_to_mail_after_the_hour(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();
    let monitor = app.resolve::<Monitor>().await;

    app.travel(1.hour());
    crate::alert::announce::<Unattended>(&monitor, &HashMap::new())
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2);

    app.travel(1.hour());
    crate::alert::announce::<Admin>(&monitor, &HashMap::new())
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2 + 2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com") && mail.subject() == "2 more new errors"
    });
}

#[laravel::test(app = create)]
async fn held_back_groups_of_every_hour_reach_the_mail_after_it(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_hour = 3600 - laravel::now().timestamp().as_second().rem_euclid(3600);
    app.travel((to_hour - 600).seconds());
    let monitor = app.resolve::<Monitor>().await;
    let error = laravel::Error::from(std::io::Error::other("z"));
    let fail = |task: i32| {
        let place = Place::Task {
            name: format!("task-{task}"),
        };
        monitor.recorder.record_error(&error, place, laravel::now().timestamp());
    };

    for task in 0..7 {
        fail(task);
    }
    app.tick("monitor").await.unwrap();
    // The next hour, while the limit is still used up.
    app.travel(15.minutes());
    for task in 7..14 {
        fail(task);
    }
    app.tick("monitor").await.unwrap();
    // After a restart, two hours on: another process sends what both hours held.
    app.travel(1.hour());
    crate::alert::announce::<Admin>(&second_process(), &HashMap::new())
        .await
        .unwrap();

    let subjects: Vec<String> = mails
        .queued::<IssueMail>()
        .iter()
        .map(|mail| mail.subject().to_owned())
        .collect();
    let single = subjects
        .iter()
        .filter(|subject| subject.starts_with("New error"))
        .count();
    let held: usize = subjects
        .iter()
        .filter(|subject| subject.contains("more new"))
        .filter_map(|subject| subject.split_whitespace().next()?.parse::<usize>().ok())
        .sum();
    // Counted in the English mails: each of the 14 groups got a mail of its own or is counted in a mail after the hour.
    assert_eq!(single + held, 14, "{subjects:?}");
}

#[laravel::test(app = create)]
async fn pruning_is_scheduled(app: Application) {
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("monitor:prune");
}

// As compacting, pruning runs in a task of its own to get through the scheduler's frames in a debug build.
#[laravel::test(app = create)]
async fn the_scheduler_prunes_at_its_time(app: Application) {
    app.travel_to(at("2026-12-10T03:17:00Z"));
    fill_timings(500, 1, 1, 30).await;

    app.command("schedule:run").await;

    let left: u64 = db::table("monitor_timings").count().await.unwrap();
    assert_eq!(left, 0);
}

#[laravel::test(app = create)]
async fn pruning_works_through_more_rows_than_one_batch(app: Application) {
    fill_timings(5000, 1, 1, 30).await;

    app.command("monitor:prune").await.assert_successful();

    // From 30 days ago, 5000 ten-minute buckets reach about 34.7 days: the 16 days older than 14 go, 2304 rows, more
    // than two batches.
    let left: u64 = db::table("monitor_timings").count().await.unwrap();
    let expected = (5000 - (6 * 24 * 16)) as u64;
    assert!(left.abs_diff(expected) <= 1, "{left} left, about {expected} expected");
}

/// How big the time buckets get, in a release build: `cargo test --release --features laravel-rust/database-postgres
/// -- --ignored --nocapture size`. 100 routes, a bucket every ten minutes, 14 days, two processes.
#[laravel::test(app = create)]
#[ignore = "a measurement, not a check"]
#[expect(clippy::print_stdout, reason = "a measurement reports what it measured")]
async fn size_of_two_weeks_of_measurements() {
    fill_timings(100 * 6 * 24 * 14 * 2, 100, 2, 14).await;

    let (rows, size): (i64, String) =
        db::query!("select count(*), pg_size_pretty(pg_total_relation_size('monitor_timings')) from monitor_timings")
            .select_one_as()
            .await
            .unwrap()
            .unwrap();
    println!("{rows} rows in monitor_timings take {size} with their indexes");
}

/// How long compacting two weeks of measurements takes the first time, and the reports over them after, in a release
/// build: `cargo test --release
/// --features laravel-rust/database-postgres -- --ignored --nocapture reports_over`.
#[laravel::test(app = create)]
#[ignore = "a measurement, not a check"]
#[expect(clippy::print_stdout, reason = "a measurement reports what it measured")]
async fn reports_over_two_weeks_of_measurements() {
    fill_timings(100 * 6 * 24 * 14 * 2, 100, 2, 14).await;
    let started = Instant::now();
    let compacted = crate::compaction::compact_closed_hours().await.unwrap();
    let rows: u64 = db::table("monitor_timings").count().await.unwrap();
    println!(
        "compacting {compacted} buckets into {rows} rows took {:?}",
        started.elapsed()
    );
    let admin = Admin {
        email: "anna@example.com",
        german: true,
    };
    for period in [
        crate::report::Period::Hour,
        crate::report::Period::Day,
        crate::report::Period::Week,
    ] {
        let filter = crate::report::ReportFilter {
            period: Some(period),
            ..Default::default()
        };
        let started = Instant::now();
        let routes = crate::report::routes(&admin, &filter).await.unwrap();
        let routes_took = started.elapsed();
        let started = Instant::now();
        crate::report::overview(&admin, period).await.unwrap();
        println!(
            "{period:?}: routes {routes_took:?} for {} routes, overview {:?}",
            routes.len(),
            started.elapsed()
        );
    }
}

/// What the monitor adds to a whole request through the application, in a release build: `cargo test --release
/// --features laravel-rust/database-postgres -- --ignored --nocapture --test-threads=1 cost`. Rounds with the monitor
/// on and off take turns, so that the test application slowing down as it runs falls on both alike.
#[laravel::test(app = create)]
#[ignore = "a measurement, not a check"]
#[expect(clippy::print_stdout, reason = "a measurement reports what it measured")]
async fn cost_of_monitoring_a_request(app: Application) {
    const ROUNDS: u32 = 40;
    const REQUESTS: u32 = 250;
    let mut spent = [Duration::ZERO; 2];
    for round in 0..ROUNDS {
        let on = round % 2 == 1;
        if on {
            crate::activate().await.unwrap();
        } else {
            crate::deactivate().await.unwrap();
        }
        let started = std::time::Instant::now();
        for user in 0..REQUESTS {
            app.get(format!("/users/{user}")).await.assert_ok();
        }
        spent[usize::from(on)] += started.elapsed();
    }
    let [off, on] = spent.map(|spent| spent / (ROUNDS / 2 * REQUESTS));
    println!("monitor off: {off:?} a request, on: {on:?} a request");
}

// Signs of life. The scheduler runs here with `schedule:run` at a fixed time, as cron would start it.

fn create_watching() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes())).create()
}

fn at(iso: &str) -> Timestamp {
    iso.parse().unwrap()
}

async fn heartbeat(name: &str) -> crate::heartbeat::HeartbeatRecord {
    crate::heartbeat::HeartbeatRecord::query()
        .filter(crate::heartbeat::HeartbeatRecord::name.eq(name))
        .first()
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("no sign of life of {name}"))
}

/// The error groups of signs of life that didn't come: type, where, how often.
async fn lapses() -> Vec<(String, String, i64)> {
    db::table("monitor_issues")
        .select(["exception_type", "origin", "occurrences"])
        .filter(col("exception_type").like("monitor::%"))
        .order_by(col("origin"))
        .get()
        .await
        .unwrap()
}

/// The origins of the error groups of signs of life that didn't come and aren't resolved.
async fn open_lapses() -> Vec<String> {
    db::table("monitor_issues")
        .filter(col("exception_type").like("monitor::%") & col("resolved_at").is_null())
        .order_by(col("origin"))
        .pluck("origin")
        .await
        .unwrap()
}

/// As if the scheduler had run every minute until `seen`, and started every task but `missing`.
async fn all_but_seen_at(missing: &str, seen: Timestamp) {
    db::table("monitor_heartbeats")
        .filter(col("name").ne(missing))
        .update(db::values! { last_seen_at: seen, due_at: seen.checked_add(6.minutes()).unwrap() })
        .await
        .unwrap();
}

#[laravel::test(app = create_watching)]
async fn the_scheduler_and_each_task_are_expected_by_their_next_run_and_the_grace_period(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));

    app.command("schedule:run").await;

    let scheduler = heartbeat("schedule:run").await;
    assert_eq!(scheduler.kind, crate::heartbeat::HeartbeatKind::Scheduler);
    assert_eq!(scheduler.last_seen_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(scheduler.due_at, Some(at("2026-12-10T10:06:00Z")));
    let hourly = heartbeat("hourly-report").await;
    assert_eq!(hourly.expression.as_deref(), Some("0 * * * *"));
    assert_eq!(hourly.last_ran_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(hourly.due_at, Some(at("2026-12-10T11:05:00Z")));
    // A failing task started all the same.
    assert_eq!(
        heartbeat("nightly-import").await.due_at,
        Some(at("2026-12-10T10:06:00Z"))
    );
    // A task its predicate skips is seen, but didn't run.
    let skipped = heartbeat("never-today").await;
    assert_eq!(skipped.last_seen_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(skipped.last_ran_at, None);
}

#[laravel::test(app = create_watching)]
async fn a_task_that_doesnt_start_by_its_time_is_reported_once_and_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    // The hourly task didn't run at 11:00, and is 5 minutes late at 11:05.
    app.travel_to(at("2026-12-10T11:06:00Z"));

    app.tick("monitor").await.unwrap();
    app.travel(1.minute());
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Die geplante Aufgabe hourly-report ist nicht gelaufen"
    });
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com")
            && mail.subject() == "The scheduled task hourly-report didn't run"
            && mail
                .text()
                .is_some_and(|text| text.contains("/super-admin/monitor/issues/"))
    });
}

#[laravel::test(app = create_watching)]
async fn a_task_that_runs_again_is_reported_again_the_next_time_it_doesnt(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    app.tick("monitor").await.unwrap();

    all_but_seen_at("hourly-report", at("2026-12-10T11:59:00Z")).await;
    app.travel_to(at("2026-12-10T12:00:00Z"));
    app.command("schedule:run").await;
    assert_eq!(heartbeat("hourly-report").await.missed_at, None);
    all_but_seen_at("hourly-report", at("2026-12-10T13:06:00Z")).await;
    app.travel_to(at("2026-12-10T13:06:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 2)]
    );
}

#[laravel::test(app = create_watching)]
async fn a_stopped_scheduler_is_reported_once_without_the_tasks_it_didnt_start(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;

    app.travel_to(at("2026-12-10T11:30:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });

    // Back, it is on time again, and what it didn't start meanwhile isn't reported either.
    app.travel(1.minute());
    app.command("schedule:run").await;
    app.tick("monitor").await.unwrap();
    assert_eq!(heartbeat("schedule:run").await.missed_at, None);
    assert_eq!(lapses().await.len(), 1, "{:?}", lapses().await);
}

#[laravel::test(app = create_watching)]
async fn a_scheduler_that_comes_back_reports_that_it_stopped_when_nobody_checked(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    app.resolve::<Monitor>().await.recorder.switch(false);

    app.travel_to(at("2026-12-10T12:00:00Z"));
    app.command("schedule:run").await;

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-10T12:06:00Z")));
    assert_eq!(
        heartbeat("hourly-report").await.due_at,
        Some(at("2026-12-10T13:05:00Z"))
    );
    // Back already, so its report is settled, and mailed all the same.
    assert_eq!(open_lapses().await, Vec::<String>::new());
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });
}

#[laravel::test(app = create_watching)]
async fn a_scheduler_that_never_ran_is_expected_from_the_first_check(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-10T10:05:00Z")));

    app.travel(6.minutes());
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
}

#[laravel::test(app = create_watching)]
async fn a_daily_task_is_expected_in_utc_as_the_scheduler_runs_it_over_the_clock_changes(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    // 01:30 UTC is 02:30 in Berlin in winter and 03:30 in summer; the clocks there change at 01:00 UTC on 28 March and
    // 31 October 2027. The scheduler reads its times in UTC, and so does the monitor: neither moves the task.
    for (ran, due) in [
        ("2027-03-27T01:30:00Z", "2027-03-28T01:35:00Z"),
        ("2027-03-28T01:30:00Z", "2027-03-29T01:35:00Z"),
        ("2027-10-30T01:30:00Z", "2027-10-31T01:35:00Z"),
        ("2027-10-31T01:30:00Z", "2027-11-01T01:35:00Z"),
    ] {
        // The nights between pass with everything on time, as do the months between the two changes.
        let night = at(ran).checked_sub(1.minute()).unwrap();
        db::table("monitor_heartbeats")
            .update(db::values! { last_seen_at: night, due_at: night.checked_add(6.minutes()).unwrap() })
            .await
            .unwrap();
        app.travel_to(at(ran));
        app.command("schedule:run").await;
        assert_eq!(
            heartbeat("nightly-backup").await.due_at,
            Some(at(due)),
            "after the run at {ran}"
        );
        // The night before the next run passes without a report.
        all_but_seen_at("nightly-backup", at(due)).await;
        app.travel_to(at(due).checked_sub(1.minute()).unwrap());
        app.tick("monitor").await.unwrap();
        assert_eq!(lapses().await, [], "before {due}");
    }

    // Over the change of 28 March, a run that doesn't come is reported all the same.
    app.travel_to(at("2027-03-29T01:36:00Z"));
    all_but_seen_at("nightly-backup", at("2027-03-29T01:36:00Z")).await;
    db::table("monitor_heartbeats")
        .filter(col("name").eq("nightly-backup"))
        .update(db::values! { due_at: at("2027-03-29T01:35:00Z") })
        .await
        .unwrap();
    app.tick("monitor").await.unwrap();
    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "nightly-backup".to_owned(), 1)]
    );
}

#[laravel::test(app = create_watching)]
async fn of_several_processes_that_find_a_task_late_one_reports_it(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    let here = app.resolve::<Monitor>().await;
    let process = || {
        let recorder = crate::recorder::Recorder::new(here.recorder.settings().clone());
        recorder.switch(true);
        Monitor {
            recorder: Arc::new(recorder),
            instance: laravel::str::uuid7(),
            started: Instant::now(),
            writing: Arc::default(),
            digest_checked: Arc::default(),
            pace: Arc::default(),
        }
    };
    let processes = [process(), process(), process()];

    let [first, second, third] = &processes;
    let checked = tokio::join!(
        crate::heartbeat::check(first),
        crate::heartbeat::check(second),
        crate::heartbeat::check(third),
    );
    checked.0.unwrap();
    checked.1.unwrap();
    checked.2.unwrap();
    for process in &processes {
        crate::writer::write(process).await.unwrap();
    }
    app.travel(1.minute());
    for process in &processes {
        crate::heartbeat::check(process).await.unwrap();
        crate::writer::write(process).await.unwrap();
    }

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );
}

/// The schedule isn't public, so the monitor can't tell a task taken out of it from one that no longer starts, such as
/// one a deploy lost: it reports either once, and someone who knows stops watching it.
#[laravel::test(app = create_watching)]
async fn a_task_taken_out_of_the_schedule_is_reported_once_and_stays_quiet_once_forgotten(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    for hour in ["11:06", "12:06", "15:06"] {
        let now = at(&format!("2026-12-10T{hour}:00Z"));
        all_but_seen_at("hourly-report", now).await;
        app.travel_to(now);
        app.tick("monitor").await.unwrap();
    }
    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );

    let admin = Admin {
        email: "anna@example.com",
        german: true,
    };
    crate::heartbeat::forget(&admin, heartbeat("hourly-report").await.id)
        .await
        .unwrap();
    all_but_seen_at("hourly-report", at("2026-12-10T18:06:00Z")).await;
    app.travel_to(at("2026-12-10T18:06:00Z"));
    app.tick("monitor").await.unwrap();

    let names: Vec<String> = db::table("monitor_heartbeats").pluck("name").await.unwrap();
    assert!(!names.contains(&"hourly-report".to_owned()), "{names:?}");
    assert_eq!(lapses().await.len(), 1);
    // Forgetting it settles its report, by whoever forgot it.
    let resolved_by: Option<i64> = db::table("monitor_issues")
        .filter(col("origin").eq("hourly-report"))
        .value("resolved_by")
        .await
        .unwrap()
        .flatten();
    assert_eq!(resolved_by, Some(admin.auth_id()));
}

#[laravel::test]
async fn a_worker_answers_the_job_the_monitor_sends_its_queue() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()).watch_queue("mails"))
        .with_envs([("QUEUE_CONNECTION", "database")])
        .create();
    app.scope(async || {
        let mails = mail::fake();
        crate::activate().await.unwrap();
        app.travel_to(at("2026-12-10T10:00:00Z"));
        app.command("schedule:run").await;
        app.travel(1.minute());
        app.command("schedule:run").await;

        // One job for each queue, not one each minute while it waits.
        let queues: Vec<String> = db::table("jobs").order_by(col("queue")).pluck("queue").await.unwrap();
        assert_eq!(queues, ["default", "mails"]);
        assert_eq!(heartbeat("default").await.due_at, Some(at("2026-12-10T10:05:00Z")));

        app.travel(5.minutes());
        app.tick("monitor").await.unwrap();
        assert_eq!(
            lapses().await,
            [
                ("monitor::QueueStalled".to_owned(), "default".to_owned(), 1),
                ("monitor::QueueStalled".to_owned(), "mails".to_owned(), 1),
            ]
        );
        // Its mail goes out at once, not through a queue nobody takes jobs from.
        mails.assert_sent_where::<IssueMail>(|mail| {
            mail.has_to("ben@example.com") && mail.subject() == "No worker takes the jobs of the queue default"
        });
        assert!(
            mails
                .queued::<IssueMail>()
                .iter()
                .all(|mail| mail.subject().contains("nightly-import"))
        );

        app.command("queue:work --queue=default,mails --stop-when-empty").await;
        let default = heartbeat("default").await;
        assert_eq!(default.last_seen_at, Some(at("2026-12-10T10:06:00Z")));
        assert_eq!((default.sent_at, default.due_at, default.missed_at), (None, None, None));
        // Both queues answered, and so their reports are settled.
        assert_eq!(open_lapses().await, Vec::<String>::new());
        // The monitor's own job isn't one of the application's.
        let window = recorded(&app).await;
        assert!(
            window.buckets.values().all(|bucket| bucket.jobs.is_empty()),
            "{:?}",
            window.buckets
        );
    })
    .await;
}

fn create_queueing() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_envs([("QUEUE_CONNECTION", "database")])
        .create()
}

#[laravel::test(app = create_queueing)]
async fn a_queue_whose_job_still_waits_gets_another_only_after_the_grace_period(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    let sent = || async {
        db::table("monitor_heartbeats")
            .filter(col("kind").eq("queue"))
            .value::<Option<Timestamp>>("sent_at")
            .await
            .unwrap()
            .flatten()
    };
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "queue",
            fingerprint: crate::recorder::Fingerprint::of(&["queue", "default"]).to_hex(),
            name: "default",
            sent_at: at("2026-12-10T09:58:00Z"),
            due_at: at("2026-12-10T10:03:00Z"),
        })
        .await
        .unwrap();

    crate::heartbeat::beat().await.unwrap();
    assert_eq!(sent().await, Some(at("2026-12-10T09:58:00Z")));

    app.travel_to(at("2026-12-10T10:03:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(sent().await, Some(at("2026-12-10T10:03:00Z")));
    // It stays due by when the first was.
    assert_eq!(heartbeat("default").await.due_at, Some(at("2026-12-10T10:03:00Z")));
}

#[laravel::test(app = create_watching)]
async fn switched_off_nothing_is_written_and_switched_on_nothing_old_is_reported(app: Application) {
    let _mails = mail::fake();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    assert_eq!(db::table("monitor_heartbeats").count().await.unwrap(), 0);

    crate::activate().await.unwrap();
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-12T10:00:00Z"));
    crate::activate().await.unwrap();
    app.tick("monitor").await.unwrap();

    assert_eq!(lapses().await, []);
    assert_eq!(heartbeat("hourly-report").await.due_at, None);
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-12T10:05:00Z")));
}

#[laravel::test(app = create)]
async fn pruning_forgets_tasks_the_schedule_no_longer_has(app: Application) {
    let now = laravel::now().timestamp();
    let task = |name: &str, seen: Timestamp| {
        db::values! {
            kind: "task", fingerprint: crate::recorder::Fingerprint::of(&[name]).to_hex(), name: name,
            last_seen_at: seen,
        }
    };
    db::table("monitor_heartbeats")
        .insert([
            task(
                "gone",
                now.checked_sub(laravel::time::SignedDuration::from_hours(31 * 24))
                    .unwrap(),
            ),
            task("kept", now),
        ])
        .await
        .unwrap();

    app.command("monitor:prune").await.assert_successful();

    let names: Vec<String> = db::table("monitor_heartbeats").pluck("name").await.unwrap();
    assert_eq!(names, ["kept"]);
}

#[laravel::test(app = create_watching)]
async fn a_sign_of_life_that_came_back_is_settled_and_mailed_again_when_it_stops_again(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let stopped = || {
        mails
            .sent::<IssueMail>()
            .iter()
            .filter(|mail| mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht")
            .count()
    };
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-10T11:30:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(stopped(), 1);

    app.travel(1.minute());
    app.command("schedule:run").await;
    let settled: Vec<(Option<Timestamp>, Option<i64>)> = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .filter(col("exception_type").eq("monitor::SchedulerStopped"))
        .get()
        .await
        .unwrap();
    assert_eq!(settled, [(Some(at("2026-12-10T11:31:00Z")), None)]);

    app.travel_to(at("2026-12-11T12:00:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(stopped(), 2);
    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 2)]
    );
    assert_eq!(open_lapses().await, ["schedule:run"]);
}

#[laravel::test(app = create_watching)]
async fn a_missed_sign_of_life_is_mailed_at_once_past_the_hours_limit_on_errors(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    // Seven errors: five mails, two held for the mail after the hour.
    app.travel_to(at("2026-12-10T10:05:58Z"));
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:01Z"));
    app.tick("monitor").await.unwrap();

    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });
    assert!(
        mails
            .queued::<IssueMail>()
            .iter()
            .all(|mail| !mail.subject().contains("Scheduler"))
    );
}

#[laravel::test(app = create_watching)]
async fn a_failing_check_keeps_the_errors_written(app: Application) {
    // MySQL commits the test's own transaction on a schema change; PostgreSQL and SQLite show it.
    if db::transaction(async |tx| Ok(tx.driver())).await.unwrap() == db::Driver::MySql {
        return;
    }
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    // As before `laravel migrate` created the table, with the package already updated.
    db::query!("drop table monitor_heartbeats").statement().await.unwrap();
    app.get("/broken-1").await.assert_server_error();

    app.tick("monitor").await.unwrap();

    assert_eq!(db::table("monitor_issues").count().await.unwrap(), 1);
}

/// A mail server that turns away mail to Anna while `REFUSING`, and keeps how often she was tried and who got what.
struct FlakyMailServer;

static REFUSING: AtomicBool = AtomicBool::new(true);
static TRIED_ANNA: AtomicUsize = AtomicUsize::new(0);
static DELIVERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl laravel::mail::Transport for FlakyMailServer {
    fn send(
        &self,
        email: &laravel::mail::Email,
    ) -> impl Future<Output = laravel::Result<laravel::mail::SentMessage>> + Send {
        let to = email.to()[0].email().to_owned();
        if to == "anna@example.com" {
            TRIED_ANNA.fetch_add(1, Ordering::Relaxed);
        }
        std::future::ready(if to == "anna@example.com" && REFUSING.load(Ordering::Relaxed) {
            Err(std::io::Error::other("the mail server is down").into())
        } else {
            DELIVERED.lock().unwrap().push(to);
            Ok(laravel::mail::SentMessage::new("flaky"))
        })
    }
}

/// A mail server that never takes mail to Anna, such as for a colleague who left, and keeps how often she was tried.
struct RefusingMailServer;

static TRIED_GONE_ANNA: AtomicUsize = AtomicUsize::new(0);
static DELIVERED_PAST_HER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl laravel::mail::Transport for RefusingMailServer {
    fn send(
        &self,
        email: &laravel::mail::Email,
    ) -> impl Future<Output = laravel::Result<laravel::mail::SentMessage>> + Send {
        let to = email.to()[0].email().to_owned();
        std::future::ready(if to == "anna@example.com" {
            TRIED_GONE_ANNA.fetch_add(1, Ordering::Relaxed);
            Err(std::io::Error::other("550 mailbox unavailable").into())
        } else {
            DELIVERED_PAST_HER.lock().unwrap().push(to);
            Ok(laravel::mail::SentMessage::new("refusing"))
        })
    }
}

fn mailing_through(mailer: &'static str) -> ApplicationBuilder {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_config(move |config, _| {
            config.mail.default = mailer.to_owned();
            config
                .mail
                .add_mailer(mailer, laravel::config::mail::MailerConfig::custom(mailer));
        })
        .with_services(|app| {
            app.mail().extend("flaky", async |_, _| Ok(FlakyMailServer));
            app.mail().extend("refusing", async |_, _| Ok(RefusingMailServer));
        })
}

fn create_mailing_through_a_flaky_server() -> Application {
    mailing_through("flaky").create()
}

fn create_mailing_through_a_refusing_server() -> Application {
    mailing_through("refusing").create()
}

async fn unreached() -> Vec<String> {
    db::table("monitor_lapse_mails").pluck("address").await.unwrap()
}

#[laravel::test(app = create_mailing_through_a_flaky_server)]
async fn a_missed_sign_of_life_whose_mail_didnt_reach_someone_is_tried_again_for_them_alone(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(*DELIVERED.lock().unwrap(), ["ben@example.com"]);
    assert_eq!(unreached().await, ["anna@example.com"]);

    // A minute later, three processes look at once: one of them tries Anna once more.
    app.travel(1.minute());
    let (first, second, third) = (second_process(), second_process(), second_process());
    let nothing = HashMap::new();
    let looked = tokio::join!(
        crate::alert::announce::<Admin>(&first, &nothing),
        crate::alert::announce::<Admin>(&second, &nothing),
        crate::alert::announce::<Admin>(&third, &nothing),
    );
    for result in [looked.0, looked.1, looked.2] {
        result.unwrap();
    }
    assert_eq!(TRIED_ANNA.load(Ordering::Relaxed), 2);

    // The next try waits five minutes.
    for _ in 0..4 {
        app.travel(1.minute());
        app.tick("monitor").await.unwrap();
    }
    assert_eq!(TRIED_ANNA.load(Ordering::Relaxed), 2);
    REFUSING.store(false, Ordering::Relaxed);
    app.travel(1.minute());
    app.tick("monitor").await.unwrap();

    assert_eq!(*DELIVERED.lock().unwrap(), ["ben@example.com", "anna@example.com"]);
    assert_eq!(unreached().await, Vec::<String>::new());
}

#[laravel::test(app = create_mailing_through_a_refusing_server)]
async fn a_recipient_that_is_never_reached_is_given_up_after_four_more_tries(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:00Z"));
    for _ in 0..120 {
        app.tick("monitor").await.unwrap();
        app.travel(1.minute());
    }

    // After 1, 5, 15 and 60 minutes, then never again; Ben got it once.
    assert_eq!(TRIED_GONE_ANNA.load(Ordering::Relaxed), 5);
    assert_eq!(*DELIVERED_PAST_HER.lock().unwrap(), ["ben@example.com"]);
    assert_eq!(unreached().await, Vec::<String>::new());
}

#[laravel::test(app = create_queueing)]
async fn a_stalled_queue_gets_one_more_job_an_hour_not_one_each_grace_period(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "queue",
            fingerprint: crate::recorder::Fingerprint::of(&["queue", "default"]).to_hex(),
            name: "default",
            sent_at: at("2026-12-10T09:58:00Z"),
            due_at: at("2026-12-10T10:03:00Z"),
            missed_at: at("2026-12-10T10:04:00Z"),
        })
        .await
        .unwrap();

    app.travel_to(at("2026-12-10T10:10:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(db::table("jobs").count().await.unwrap(), 0);

    app.travel_to(at("2026-12-10T10:58:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(db::table("jobs").count().await.unwrap(), 1);
}

/// Each hour and each of the first fifteen days of the month, written out: longer than a short column holds.
const MANY_HOURS: &str =
    "0 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15 * *";

#[laravel::test]
async fn a_task_with_a_long_cron_expression_is_watched() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_schedule(|schedule, _| {
            schedule.call(async || {}).cron(MANY_HOURS).name("many-hours");
        })
        .create();
    app.scope(async || {
        let _mails = mail::fake();
        crate::activate().await.unwrap();
        app.travel_to(at("2026-12-10T10:00:00Z"));

        app.command("schedule:run").await;

        let task = heartbeat("many-hours").await;
        assert_eq!(task.expression.as_deref(), Some(MANY_HOURS));
        assert_eq!(task.due_at, Some(at("2026-12-10T11:05:00Z")));
    })
    .await;
}

/// A deploy that gives a task a new frequency changes the task, it doesn't take one out and add another.
#[laravel::test(app = create_watching)]
async fn a_task_given_a_new_frequency_keeps_its_row_and_reports_nothing(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "task",
            fingerprint: crate::recorder::Fingerprint::of(&["task", "hourly-report"]).to_hex(),
            name: "hourly-report",
            expression: "*/5 * * * *",
            // Its frequency changed this morning already: a second change is no second task.
            previous_expression: "*/10 * * * *",
            expression_changed_at: at("2026-12-10T08:00:00Z"),
            last_seen_at: at("2026-12-10T09:55:00Z"),
            due_at: at("2026-12-10T10:05:00Z"),
        })
        .await
        .unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;

    all_but_seen_at("hourly-report", at("2026-12-10T10:20:00Z")).await;
    app.travel_to(at("2026-12-10T10:20:00Z"));
    app.tick("monitor").await.unwrap();

    let rows: Vec<(String, Option<String>)> = db::table("monitor_heartbeats")
        .select(["name", "expression"])
        .filter(col("name").eq("hourly-report"))
        .get()
        .await
        .unwrap();
    assert_eq!(rows, [("hourly-report".to_owned(), Some("0 * * * *".to_owned()))]);
    assert_eq!(lapses().await, []);
    assert!(!heartbeat_named("hourly-report").await.shares_name);
}

async fn heartbeat_named(name: &str) -> crate::heartbeat::Heartbeat {
    crate::heartbeat::all()
        .await
        .unwrap()
        .into_iter()
        .find(|heartbeat| heartbeat.name == name)
        .unwrap_or_else(|| panic!("no sign of life of {name}"))
}

#[laravel::test(app = create_watching)]
async fn a_sign_of_life_that_flaps_is_mailed_three_times_an_hour_the_third_saying_until_when(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_ben = || {
        mails
            .sent::<IssueMail>()
            .into_iter()
            .filter(|mail| mail.has_to("ben@example.com"))
            .map(|mail| mail.text().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    // The scheduler runs, then stands for seven minutes, eight times over.
    let mut now = at("2026-12-10T10:00:00Z");
    for _ in 0..8 {
        app.travel_to(now);
        app.command("schedule:run").await;
        now = now.checked_add(7.minutes()).unwrap();
        app.travel_to(now);
        app.tick("monitor").await.unwrap();
        now = now.checked_add(1.minute()).unwrap();
    }

    let mailed = to_ben();
    assert_eq!(mailed.len(), 3);
    let until = "until 2026-12-10 11:07 UTC, its outages go without a mail";
    assert!(!mailed[1].contains(until) && mailed[2].contains(until), "{mailed:?}");
    assert_eq!(
        heartbeat_named("schedule:run").await.mails_paused_until,
        Some(at("2026-12-10T11:07:00Z"))
    );

    // From then on, its outages are mailed again.
    app.travel_to(at("2026-12-10T11:08:00Z"));
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-10T11:15:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(to_ben().len(), 4);
    assert_eq!(heartbeat_named("schedule:run").await.mails_paused_until, None);
}

#[laravel::test]
async fn two_tasks_of_one_name_are_warned_about_once() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_schedule(|schedule, _| {
            schedule.call(async || {}).cron("0 1 * * *").name("reports-send");
            schedule.call(async || {}).cron("0 13 * * *").name("reports-send");
        })
        .create();
    app.scope(async || {
        let _mails = mail::fake();
        crate::activate().await.unwrap();
        let shared_at = async || heartbeat("reports-send").await.shared_name_at;
        app.travel_to(at("2026-12-10T01:00:00Z"));
        app.command("schedule:run").await;
        app.travel_to(at("2026-12-10T13:00:00Z"));
        app.command("schedule:run").await;
        // One change is a new frequency.
        assert_eq!(shared_at().await, None);
        assert!(!heartbeat_named("reports-send").await.shares_name);

        // Back to the one before within a day: two tasks.
        app.travel_to(at("2026-12-11T01:00:00Z"));
        app.command("schedule:run").await;
        assert_eq!(shared_at().await, Some(at("2026-12-11T01:00:00Z")));
        app.travel_to(at("2026-12-11T13:00:00Z"));
        app.command("schedule:run").await;
        assert_eq!(shared_at().await, Some(at("2026-12-11T01:00:00Z")));
        assert!(heartbeat_named("reports-send").await.shares_name);

        // Once they have names of their own, the warning goes after a day.
        db::table("monitor_heartbeats")
            .filter(col("name").eq("reports-send"))
            .update(db::values! { expression_changed_at: at("2026-12-10T13:00:00Z") })
            .await
            .unwrap();
        assert!(!heartbeat_named("reports-send").await.shares_name);
    })
    .await;
}

#[laravel::test(app = create_watching)]
async fn a_check_that_read_a_task_as_late_doesnt_mark_it_once_it_came(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:59:00Z")).await;
    app.travel_to(at("2026-12-10T12:00:00Z"));
    // What a check read just before the task started: late since 11:05, not yet marked.
    let read = heartbeat("hourly-report").await;
    assert!(read.missed_at.is_none() && read.due_at < Some(at("2026-12-10T12:00:00Z")));

    app.command("schedule:run").await;
    let marked = crate::heartbeat::mark_missed(read.id, at("2026-12-10T12:00:00Z"))
        .await
        .unwrap();

    assert!(!marked);
    assert_eq!(heartbeat("hourly-report").await.missed_at, None);
}

#[derive(Clone, Default)]
struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

impl Log {
    fn capture(&self) -> tracing::subscriber::DefaultGuard {
        capture_on_this_thread(
            tracing_subscriber::fmt()
                .with_writer(self.clone())
                .with_ansi(false)
                .finish(),
        )
    }

    fn capture_every_level_and_span(&self) -> tracing::subscriber::DefaultGuard {
        capture_on_this_thread(
            tracing_subscriber::fmt()
                .with_writer(self.clone())
                .with_ansi(false)
                .with_max_level(tracing::Level::TRACE)
                .with_span_events(tracing_subscriber::fmt::format::FmtSpan::NEW)
                .finish(),
        )
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl std::io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// While at most one subscriber is set, tracing asks the thread that first reaches a span or event whether anyone wants
/// it, and keeps the answer for every thread: a test on another thread that logs nothing would leave this capture blind
/// to it.
/// A global subscriber that wants nothing yet asks to be asked again keeps tracing asking each thread its own.
fn capture_on_this_thread(subscriber: impl tracing::Subscriber + Send + Sync) -> tracing::subscriber::DefaultGuard {
    static ASK_EACH_THREAD: std::sync::Once = std::sync::Once::new();
    ASK_EACH_THREAD.call_once(|| tracing::subscriber::set_global_default(AskEachThread).unwrap());
    tracing::subscriber::set_default(subscriber)
}

struct AskEachThread;

impl tracing::Subscriber for AskEachThread {
    fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }

    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        false
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, _: &tracing::Event<'_>) {}

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn a_capture_sees_what_another_thread_logged_first() {
    let log = Log::default();
    let capturing = log.capture();
    let log_a_line = || tracing::info!("seen by the capture");

    std::thread::spawn(log_a_line).join().unwrap();
    log_a_line();

    drop(capturing);
    assert!(log.text().contains("seen by the capture"), "{}", log.text());
}

#[laravel::test(app = create_watching)]
async fn a_write_that_cant_look_whether_a_sign_of_life_came_back_logs_it_and_keeps_what_it_wrote(app: Application) {
    // MySQL commits the test's own transaction on a schema change; PostgreSQL and SQLite show it.
    if db::transaction(async |tx| Ok(tx.driver())).await.unwrap() == db::Driver::MySql {
        return;
    }
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    let monitor = app.resolve::<Monitor>().await;
    crate::heartbeat::check(&monitor).await.unwrap();
    db::query!("drop table monitor_heartbeats").statement().await.unwrap();
    let log = Log::default();
    let capturing = log.capture();

    let written = crate::writer::write(&monitor).await;

    drop(capturing);
    written.unwrap();
    assert_eq!(open_lapses().await, ["hourly-report"]);
    assert!(log.text().contains("The monitor couldn't write what it counted."));
}

#[laravel::test(app = create_watching)]
async fn a_report_written_after_its_task_came_back_is_resolved_so_the_next_outage_is_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_ben = || {
        mails
            .sent::<IssueMail>()
            .into_iter()
            .filter(|mail| mail.has_to("ben@example.com"))
            .count()
    };
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    // A check marks the task late; its report waits in the process for the next write.
    let monitor = app.resolve::<Monitor>().await;
    crate::heartbeat::check(&monitor).await.unwrap();
    // The task starts before that write, and finds no report to resolve yet.
    db::table("monitor_heartbeats")
        .filter(col("name").eq("hourly-report"))
        .update(db::values! {
            last_seen_at: at("2026-12-10T11:06:00Z"),
            due_at: at("2026-12-10T12:05:00Z"),
            missed_at: None::<Timestamp>,
        })
        .await
        .unwrap();
    app.tick("monitor").await.unwrap();
    assert_eq!(open_lapses().await, Vec::<String>::new());
    assert_eq!(to_ben(), 1);

    all_but_seen_at("hourly-report", at("2026-12-10T12:06:00Z")).await;
    app.travel_to(at("2026-12-10T12:06:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(open_lapses().await, ["hourly-report"]);
    assert_eq!(to_ben(), 2);
}

const HEALTH_TOKEN: &str = "a-long-random-health-key-of-the-tests";
/// The key as an `.env` file may hold it, with a line break: the endpoint answers the key without it.
const HEALTH_TOKEN_AS_WRITTEN: &str = concat!(" ", "a-long-random-health-key-of-the-tests", "\n");
const PING_URL: &str = "https://hc-ping.example/5f1c2a4e-health";

fn create_checked() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_envs([
            ("MONITOR_HEALTH_TOKEN", HEALTH_TOKEN_AS_WRITTEN),
            ("MONITOR_PING_URL", PING_URL),
        ])
        .create()
}

#[laravel::test(app = create)]
async fn the_health_endpoint_is_closed_without_a_key(app: Application) {
    app.get("/api/health").await.assert_not_found();
    app.get("/api/health").token(HEALTH_TOKEN).await.assert_not_found();
}

#[laravel::test(app = create_checked)]
async fn the_health_endpoint_answers_only_its_key(app: Application) {
    app.get("/api/health").await.assert_not_found();
    app.get("/api/health")
        .token("a-long-random-health-key-of-the-test")
        .await
        .assert_not_found();
    app.get("/api/health").token("").await.assert_not_found();

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_ok()
        .assert_header("content-type", "application/health+json")
        .assert_header("cache-control", "no-store")
        // Not the whole status: it measures the real disk, and warns on a machine whose disk is nearly full. The unit
        // tests in `health` give it a disk of their own.
        .assert_json_path("checks.database:responseTime.0.status", "pass")
        .assert_json_path("checks.database:responseTime.0.observedUnit", "ms")
        .assert_json_path("checks.jobs:failed.0.observedValue", 0);
}

#[laravel::test(app = create_checked)]
async fn wrong_health_keys_are_answered_with_429_past_ten_a_minute(app: Application) {
    for _ in 0..10 {
        app.get("/api/health").token("a-guess").await.assert_not_found();
    }

    app.get("/api/health")
        .token("a-guess")
        .await
        .assert_status(429)
        .assert_header_present("retry-after");
    app.travel(1.minutes());
    app.get("/api/health").token("a-guess").await.assert_not_found();
}

#[laravel::test(app = create_checked)]
async fn the_right_health_key_gets_through_while_wrong_ones_are_held_back(app: Application) {
    for _ in 0..11 {
        app.get("/api/health").token("a-guess").await;
    }

    app.get("/api/health").token(HEALTH_TOKEN).await.assert_ok();
}

fn create_with_a_short_health_key() -> Application {
    configure()
        .with_envs([("MONITOR_HEALTH_TOKEN", "0123456789abcdef0123456789abcde")]) // gitleaks:allow
        .create()
}

#[laravel::test(app = create_with_a_short_health_key)]
#[should_panic(expected = "MONITOR_HEALTH_TOKEN must be at least 32 characters long")]
fn an_application_with_a_short_health_key_doesnt_boot(_app: Application) {}

fn create_with_a_health_key_of_32_characters() -> Application {
    configure()
        .with_envs([("MONITOR_HEALTH_TOKEN", "0123456789abcdef0123456789abcdef")]) // gitleaks:allow
        .create()
}

#[laravel::test(app = create_with_a_health_key_of_32_characters)]
async fn a_health_key_of_32_characters_is_long_enough(app: Application) {
    app.get("/api/health")
        .token("0123456789abcdef0123456789abcdef") // gitleaks:allow
        .await
        .assert_ok();
}

#[laravel::test(app = create_checked)]
async fn the_health_endpoint_fails_while_the_scheduler_is_late_and_warns_for_a_late_task(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    let _http = client::fake();
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_ok()
        .assert_json_path("status", "warn")
        .assert_json_path("checks.scheduler:lastSeen.0.status", "pass")
        .assert_json_path("checks.scheduler:lastSeen.0.componentId", "schedule:run")
        .assert_json_path("checks.task:lastSeen.0.componentId", "hourly-report")
        .assert_json_path("checks.task:lastSeen.0.status", "warn");

    app.travel_to(at("2026-12-10T11:13:00Z"));

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_status(503)
        .assert_header("content-type", "application/health+json")
        .assert_json_path("status", "fail")
        .assert_json_path("checks.scheduler:lastSeen.0.status", "fail");
}

#[laravel::test(app = create_checked)]
async fn each_beat_that_went_through_pings_the_dead_man_s_switch(_app: Application) {
    let http = client::fake();
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();
    crate::heartbeat::beat().await.unwrap();

    http.assert_sent_count(2);
    http.assert_sent(|request| request.method() == Method::GET && request.url() == PING_URL);
}

#[laravel::test(app = create_checked)]
async fn a_beat_that_fails_or_a_monitor_switched_off_sends_no_ping(_app: Application) {
    let http = client::fake();

    crate::heartbeat::beat().await.unwrap();
    crate::activate().await.unwrap();
    db::query!("DROP TABLE monitor_heartbeats").statement().await.unwrap();
    assert!(crate::heartbeat::beat().await.is_err());

    http.assert_nothing_sent();
}

#[laravel::test(app = create_checked)]
async fn a_refused_ping_leaves_the_beat_as_it_went(_app: Application) {
    let http = client::fake().with("hc-ping.example/*", 500);
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();

    http.assert_sent_count(1);
}

#[laravel::test(app = create_watching)]
async fn without_a_ping_url_nothing_is_pinged(_app: Application) {
    let http = client::fake();
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();

    http.assert_nothing_sent();
}

#[laravel::test(app = create_checked)]
async fn the_ping_url_stays_out_of_every_log_line(_app: Application) {
    let _http = client::fake();
    crate::activate().await.unwrap();
    let log = Log::default();
    let capturing = log.capture_every_level_and_span();

    crate::heartbeat::beat().await.unwrap();

    drop(capturing);
    let text = log.text();
    assert!(text.contains("hc-ping.example"), "{text}");
    assert!(!text.contains("5f1c2a4e-health"), "{text}");
}
