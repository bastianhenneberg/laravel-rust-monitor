use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

use crate::common::{self, heartbeat, issue};

#[laravel::test(app = common::create)]
async fn the_snapshot_says_what_failed_since(app: Application) -> laravel::Result<()> {
    let _ = app;
    issue("/orders/{order}", 1).await?;
    issue("/before", 30).await?;
    heartbeat("scheduler", "schedule:run", -2).await?;

    let snapshot = laravel_rust_monitor::snapshot(laravel::now().minus(2.hours()).timestamp()).await?;

    assert!(snapshot.is_db_ok);
    assert!(snapshot.db_latency.is_some());
    assert_eq!(snapshot.queue_size, Some(0));
    assert_eq!(snapshot.failed_jobs_total, Some(0));
    assert_eq!(
        snapshot
            .issues_since
            .iter()
            .map(|issue| issue.origin.as_str())
            .collect::<Vec<_>>(),
        ["/orders/{order}"]
    );
    assert_eq!(snapshot.slow_queries_since, []);
    let [scheduler] = &*snapshot.heartbeats else {
        panic!("{:?}", snapshot.heartbeats)
    };
    assert_eq!(scheduler.name, "schedule:run");
    assert!(scheduler.late_since.is_some());
    let disk = snapshot.disk.expect("the disk under storage");
    assert!(disk.total_bytes > 0 && disk.free_bytes <= disk.total_bytes, "{disk:?}");

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_snapshot_says_how_the_queue_stands(app: Application) -> laravel::Result<()> {
    let _ = app;
    let due = Timestamp::from_second(laravel::now().timestamp().as_second() - 90)?;
    for available_at in [due, laravel::now().timestamp()] {
        db::table("jobs")
            .insert(db::values! {
                queue: "default", payload: "{}", attempts: 0, available_at: available_at, created_at: available_at,
            })
            .await?;
    }

    let snapshot = laravel_rust_monitor::snapshot(laravel::now().timestamp()).await?;

    assert_eq!(snapshot.queue_size, Some(2));
    assert_eq!(snapshot.queue_oldest_pending, Some(due));

    Ok(())
}
