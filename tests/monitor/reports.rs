use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::db;
use laravel::testing::prelude::*;

use crate::common::{self, User, issue, timing};

fn counting_queries() -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    count
}

#[laravel::test(app = common::create)]
async fn the_overview_adds_up_every_process_and_names_the_slowest(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    issue("/orders/{order}", 1).await?;
    timing("request", "GET /users/{user}", 5, &[10, 20, 30], 0).await?;
    timing("request", "GET /users/{user}", 5, &[40], 1).await?;
    timing("request", "GET /exports", 30, &[2000], 0).await?;
    timing("request", "GET /old", 60 * 30, &[9000], 0).await?;
    let queries = counting_queries();

    let response = app
        .get("/admin/monitor")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    let overview = response.json();
    assert_eq!(overview["period"], "day");
    assert_eq!(overview["open_issues"], 1);
    assert_eq!(overview["new_issues"], 1);
    assert_eq!(overview["requests"], 5);
    assert_eq!(overview["failures"], 1);
    assert_eq!(overview["slowest"][0]["name"], "GET /exports");
    assert_eq!(overview["slowest"][1]["count"], 4);
    // The error groups and the time buckets; the signed-in user comes with the test request.
    assert_eq!(queries.load(Ordering::SeqCst), 2);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn routes_come_with_percentiles_within_the_bucket_error(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let first_half: Vec<i64> = (1..=50).map(|ms| ms * 10).collect();
    let second_half: Vec<i64> = (51..=100).map(|ms| ms * 10).collect();
    timing("request", "GET /search", 5, &first_half, 0).await?;
    timing("request", "GET /search", 15, &second_half, 0).await?;
    timing("request", "GET /", 5, &[1, 1, 1], 0).await?;

    let response = app
        .get("/admin/monitor/routes?period=hour&sort=count")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    let search = &response.json()[0];
    assert_eq!(search["name"], "GET /search");
    assert_eq!(search["count"], 100);
    for (field, exact) in [("p50_ms", 500.0), ("p95_ms", 950.0), ("p99_ms", 990.0)] {
        let measured = search[field].as_f64().unwrap();
        assert!(
            (measured - exact).abs() / exact < 0.045,
            "{field}: {measured} for {exact}"
        );
    }
    assert_eq!(search["max_ms"], 1000.0);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn slow_queries_are_added_up_by_their_shape(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    for (instance, total, max) in [
        (laravel::str::uuid7(), 300_000, 200_000),
        (laravel::str::uuid7(), 100_000, 100_000),
    ] {
        db::table("monitor_queries")
            .insert(db::values! {
                fingerprint: "f".repeat(64), bucket: laravel::now().timestamp(), instance: instance, connection: "pgsql",
                sql: "select * from orders where id = ?", code_location: "src/orders.rs:3", count: 2, total_us: total,
                max_us: max,
            })
            .await?;
    }

    let response = app
        .get("/admin/monitor/queries")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok().assert_json(json!([{
        "connection": "pgsql",
        "sql": "select * from orders where id = ?",
        "code_location": "src/orders.rs:3",
        "count": 4,
        "total_ms": 400.0,
        "max_ms": 200.0,
    }]));

    Ok(())
}

#[laravel::test(app = common::create)]
async fn jobs_come_with_their_open_failures(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    timing("job", "app::jobs::Import", 5, &[100, 300], 1).await?;
    let failed = issue("app::jobs::Import", 1).await?;
    db::table("monitor_issues")
        .filter(db::col("id").eq(failed))
        .update(db::values! { kind: "job", method: None::<String> })
        .await?;
    issue("/orders/{order}", 1).await?;

    let response = app
        .get("/admin/monitor/jobs")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    assert_eq!(response.json()["jobs"][0]["name"], "app::jobs::Import");
    assert_eq!(response.json()["jobs"][0]["failures"], 1);
    let failing = response.json()["failing"].as_array().unwrap().clone();
    assert_eq!(failing.len(), 1);
    assert_eq!(failing[0]["id"], failed);

    Ok(())
}
