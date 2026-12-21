//! The queries each of the monitor's pages costs, as a page and as JSON, with little and with much measured. Its own
//! binary, as `db::listen` hears every query of the process.

#[cfg_attr(
    feature = "mcp",
    expect(
        dead_code,
        reason = "the shared test application; this binary leaves out its MCP part"
    )
)]
#[path = "monitor/common.rs"]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{User, heartbeat, issue, timing};
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

/// Counts the queries from now on.
fn counting_queries() -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    count
}

/// The queries of `url` for `ada`, as JSON and, with the pages, as a page; each counted on a second visit.
async fn cost(app: &Application, ada: &User, url: &str) -> Vec<(&'static str, usize)> {
    let mut costs = Vec::new();
    app.get(url)
        .header("accept", "application/json")
        .acting_as(ada)
        .await
        .assert_ok();
    let queries = counting_queries();
    app.get(url)
        .header("accept", "application/json")
        .acting_as(ada)
        .await
        .assert_ok();
    costs.push(("json", queries.load(Ordering::SeqCst)));

    #[cfg(feature = "ui")]
    costs.push(("page", page_cost(app, ada, url).await));

    costs
}

/// The queries of `url` as a page for `ada`, counted on a second visit.
#[cfg(feature = "ui")]
async fn page_cost(app: &Application, ada: &User, url: &str) -> usize {
    app.get(url).acting_as(ada).await.assert_inertia();
    let queries = counting_queries();
    app.get(url).acting_as(ada).await.assert_inertia();

    queries.load(Ordering::SeqCst)
}

/// One of each thing a page lists for each of `numbers`: error groups of requests and jobs, routes and jobs with their
/// times, slow queries, heartbeats, and an hour in the history of the group `id`, that many hours ago.
async fn measured(numbers: std::ops::Range<i64>, id: i64) -> laravel::Result<()> {
    let hour = laravel::now().timestamp().as_second() / 3600 * 3600;
    for n in numbers {
        issue(&format!("/n{n}"), 1).await?;
        let failing = issue(&format!("Send{n}"), 1).await?;
        db::table("monitor_issues")
            .filter(db::col("id").eq(failing))
            .update(values! { kind: "job" })
            .await?;
        timing("request", &format!("GET /n{n}"), 5, &[20, 40], 0).await?;
        timing("job", &format!("Send{n}"), 5, &[300], 1).await?;
        db::table("monitor_queries")
            .insert(values! {
                fingerprint: laravel::str::random(64), bucket: laravel::now().timestamp(),
                instance: laravel::str::uuid7(), connection: "pgsql", sql: format!("select * from t{n}"),
                code_location: "src/orders.rs:3", count: 2, total_us: 3000, max_us: 2000,
            })
            .await?;
        heartbeat("task", &format!("beat:{n}"), 30).await?;
        db::table("monitor_issue_counts")
            .insert(values! { issue_id: id, hour: Timestamp::from_second(hour - n * 3600)?, count: 2 })
            .await?;
    }

    Ok(())
}

#[laravel::test(app = common::create)]
async fn each_page_costs_the_same_queries_however_much_it_lists(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    let pages = [
        "/admin/monitor".to_owned(),
        "/admin/monitor/issues".to_owned(),
        format!("/admin/monitor/issues/{id}"),
        "/admin/monitor/routes".to_owned(),
        "/admin/monitor/queries".to_owned(),
        "/admin/monitor/jobs".to_owned(),
        "/admin/monitor/heartbeats".to_owned(),
    ];

    measured(0..1, id).await?;
    let mut few = Vec::new();
    for page in &pages {
        few.push(cost(&app, &ada, page).await);
    }
    measured(1..7, id).await?;
    let mut many = Vec::new();
    for page in &pages {
        many.push(cost(&app, &ada, page).await);
    }

    assert_eq!(many, few);
    // The overview reads the error groups and the time buckets, an error group itself and its hours, the jobs their
    // times and their failing groups; the other pages read one table each.
    let budgets = [2, 2, 2, 1, 1, 2, 1];
    for (page, (costs, budget)) in pages.iter().zip(few.iter().zip(budgets)) {
        assert!(costs.iter().all(|(_, used)| *used == budget), "{page}: {costs:?}");
    }

    Ok(())
}
