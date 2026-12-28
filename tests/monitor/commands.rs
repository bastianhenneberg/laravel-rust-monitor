use laravel::db;
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

use laravel_rust_monitor::events::IssueResolved;

use crate::common::{self, issue};

// A test reads a switch once: the framework keeps what it read for the rest of the request.
#[laravel::test(app = common::create)]
async fn the_monitor_is_switched_on_on_the_console(app: Application) -> laravel::Result<()> {
    app.command("monitor:enable")
        .await
        .assert_successful()
        .assert_error_output_contains("The monitor is on.");

    assert!(laravel_rust_monitor::is_active().await?);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_monitor_is_switched_off_on_the_console(app: Application) -> laravel::Result<()> {
    app.command("monitor:enable").await.assert_successful();
    app.command("monitor:disable")
        .await
        .assert_successful()
        .assert_error_output_contains("The monitor is off.");

    assert!(!laravel_rust_monitor::is_active().await?);

    Ok(())
}

/// The guide says so, and how to purge without it.
#[laravel::test(app = common::create)]
async fn purging_every_flag_switches_the_monitor_off(app: Application) -> laravel::Result<()> {
    let is_active = async || app.scope(laravel_rust_monitor::is_active).await;
    app.command("monitor:enable").await.assert_successful();

    app.command("feature:purge --except-defined").await.assert_successful();
    app.command("feature:purge --except monitor").await.assert_successful();
    assert!(is_active().await?);

    app.command("feature:purge").await.assert_successful();
    assert!(!is_active().await?);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn open_groups_are_listed_and_resolved_on_the_console(app: Application) -> laravel::Result<()> {
    let id = issue("/orders/{order}", 1).await?;
    let events = event::fake();

    app.command("monitor:issues")
        .await
        .assert_successful()
        .assert_output_contains("GET /orders/{order}");
    app.command(&format!("monitor:resolve {id}")).await.assert_successful();

    let (resolved_at, resolved_by): (Option<Timestamp>, Option<i64>) = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .first()
        .await?
        .unwrap();
    assert!(resolved_at.is_some());
    assert_eq!(resolved_by, None);
    let resolved = events.dispatched::<IssueResolved>();
    assert_eq!((resolved.len(), resolved[0].issue_id, resolved[0].by), (1, id, None));
    app.command("monitor:issues")
        .await
        .assert_successful()
        .assert_output_missing("GET /orders/{order}");
    app.command("monitor:resolve 999")
        .await
        .assert_error_output_contains("There is no error group 999.");

    Ok(())
}

fn pruning_at_dawn() -> Application {
    common::configure_with(|| laravel_rust_monitor::MonitorServiceProvider::new().prune_daily_at("05:35")).create()
}

#[laravel::test(app = pruning_at_dawn)]
async fn the_pruning_runs_at_the_time_the_application_set(app: Application) -> laravel::Result<()> {
    let listed = app.command("schedule:list").await;
    listed.assert_successful();

    let pruning: Vec<&str> = listed
        .output()
        .lines()
        .filter(|line| line.contains("monitor:prune"))
        .collect();
    assert!(pruning.iter().any(|line| line.contains("35 5 * * *")), "{pruning:?}");

    Ok(())
}
