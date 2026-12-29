//! What the hooks leave in the recorder, and what a tick writes of it: requests, failures, queries and jobs.

use super::*;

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
        issue.location.as_deref().unwrap().starts_with("src/tests/mod.rs:"),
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
        issue.location.as_deref().unwrap().starts_with("src/tests/mod.rs:"),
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
    assert!(code_location.unwrap().starts_with("src/tests/mod.rs:"));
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

/// The framework writes the whole query into the error of a failed one: this fails when it words that another way.
#[laravel::test(app = create_keeping_messages)]
async fn the_kept_message_of_a_failed_query_leaves_the_query_out(app: Application) {
    crate::activate().await.unwrap();

    app.get("/failed-query").await.assert_server_error();

    let window = recorded(&app).await;
    let message = &window.issues.values().next().unwrap().message;
    assert_ne!(message, "");
    for part in ["Connection", "SQL", "Anna"] {
        assert!(!message.contains(part), "{message}");
    }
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
    assert!(query.location.starts_with("src/tests/mod.rs:"), "{}", query.location);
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

/// Each query runs on the database it is written for, which answers with the text it holds: so the test also says that
/// the database reads the query as the masking does.
#[laravel::test(app = create)]
async fn text_written_into_a_slow_query_is_never_kept(app: Application) {
    crate::activate().await.unwrap();
    let connection = db::default_connection().unwrap();
    let queries: &[(&'static str, &str)] = match connection.driver() {
        Driver::Postgres => &[
            (r"select E'it\'s secret' as probe", "select E? as probe"),
            ("select $$it's secret$$ as probe", "select ? as probe"),
            ("select $tag$a $$ secret$tag$ as probe", "select ? as probe"),
            (r"select 'c:\' || 'secret' as probe", "select ? || ? as probe"),
            ("select /* a /* b */ don't */ 'secret' as probe", "select ? as probe"),
        ],
        Driver::MySql | Driver::MariaDb => &[
            (r"select 'it\'s secret' as probe", "select ? as probe"),
            (r#"select "it's secret" as probe"#, "select ? as probe"),
            ("select # don't\n'secret' as probe", "select ? as probe"),
        ],
        Driver::Sqlite => &[
            ("select 'it''s secret' as probe", "select ? as probe"),
            ("select /* don't */ 'secret' as probe", "select ? as probe"),
            (r"select 'c:\' || 'secret' as probe", "select ? || ? as probe"),
        ],
    };

    for (query, _) in queries {
        let text = connection.query(*query).scalar::<String>().await.unwrap().unwrap();
        assert!(text.contains("secret"), "{query} -> {text}");
    }
    app.tick("monitor").await.unwrap();

    let kept: Vec<String> = db::table("monitor_queries").pluck("sql").await.unwrap();
    for (query, shape) in queries {
        assert!(kept.iter().any(|sql| sql == shape), "{query} -> {kept:?}");
    }
    assert!(kept.iter().all(|sql| !sql.contains("secret")), "{kept:?}");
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

async fn occurrences() -> Vec<i64> {
    db::table("monitor_issues").pluck("occurrences").await.unwrap()
}

#[laravel::test(app = create)]
async fn a_failed_write_counts_nothing_twice(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.get("/users/1").await.assert_ok();

    // Hides the real table without a schema change, on which MySQL and MariaDB commit the test's own transaction.
    db::query!("create temporary table monitor_timings (id integer)")
        .statement()
        .await
        .unwrap();
    assert!(app.tick("monitor").await.is_err());
    let driver = db::transaction(async |tx| Ok(tx.driver())).await.unwrap();
    if matches!(driver, db::Driver::MySql | db::Driver::MariaDb) {
        db::query!("drop temporary table monitor_timings")
            .statement()
            .await
            .unwrap();
    } else {
        db::query!("drop table monitor_timings").statement().await.unwrap();
    }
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
