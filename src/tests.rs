//! The hooks inside a running application: what a request, a failure, a query and a job leave in the recorder.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::queue::{Queueable, job};
use laravel::testing::prelude::*;

use crate::recorder::{Place, Window};
use crate::{Monitor, MonitorServiceProvider};

laravel::db::migrations!(fn test_migrations = "tests/migrations");

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_migrations(test_migrations())
        .with_providers(|providers| {
            providers.add(
                MonitorServiceProvider::new()
                    .slow_queries_after(Duration::ZERO)
                    .ignore_route("/health/*"),
            );
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/users/{user}", async || "a user");
                route.get("/health/ping", async || "pong");
                route.get("/up", async || "up");
                route.get("/fail", fail);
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
            });
        })
        .with_schedule(|schedule, _| {
            schedule.call(nightly_import).every_minute().name("nightly-import");
        })
        .refresh_database()
}

async fn nightly_import() -> laravel::Result<()> {
    Err(std::io::Error::other("file 2026-12-05.csv is missing").into())
}

fn create() -> Application {
    configure().create()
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

    assert!(
        recorded(&app)
            .await
            .buckets
            .values()
            .all(|bucket| bucket.requests.is_empty())
    );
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

#[laravel::test(app = create)]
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
    let app = configure().with_envs([("QUEUE_CONNECTION", "database")]).create();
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

#[laravel::test(app = create)]
async fn a_failed_scheduled_task_is_grouped_by_its_name(app: Application) {
    crate::activate().await.unwrap();

    app.command("schedule:run").await;

    let window = recorded(&app).await;
    assert_eq!(window.issues.len(), 1, "{:?}", window.issues);
    let issue = window.issues.values().next().unwrap();
    assert_eq!(
        issue.place,
        Place::Task {
            name: "nightly-import".into()
        }
    );
    assert_eq!(issue.message, "file ?-?-?.csv is missing");
}

fn counting_queries() -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    count
}

#[laravel::test(app = create)]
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
    crate::activate().await.unwrap();
    for user in 0..20 {
        app.get(format!("/users/{user}")).await.assert_ok();
        app.get("/api/ping").await.assert_ok();
        app.get("/fail").await.assert_server_error();
        app.get("/query").await.assert_ok();
    }
    app.get("/panic").await.assert_server_error();
    let queries = counting_queries();

    app.tick("monitor").await.unwrap();

    // The groups, their ids, their hourly counts, the time buckets and the slow queries; the switch comes from the
    // cache.
    assert_eq!(queries.load(Ordering::SeqCst), 5);
}

#[laravel::test(app = create)]
async fn a_tick_while_off_writes_nothing(app: Application) {
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let issues: u64 = db::table("monitor_issues").count().await.unwrap();
    let timings: u64 = db::table("monitor_timings").count().await.unwrap();
    assert_eq!((issues, timings), (0, 0));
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
