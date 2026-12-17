//! Pruning and compacting what was written, and how big and slow two weeks of measurements get.

use super::*;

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
