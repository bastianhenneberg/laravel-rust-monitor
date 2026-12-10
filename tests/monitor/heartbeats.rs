use laravel::db;
use laravel::event;
use laravel::testing::prelude::*;

use laravel_rust_monitor::events::HeartbeatForgotten;
use laravel_rust_monitor::heartbeat::HeartbeatKind;

use crate::common::{self, User, heartbeat};

#[laravel::test(app = common::create)]
async fn a_guest_is_asked_to_sign_in(app: Application) -> laravel::Result<()> {
    common::switched_on().await?;
    let id = heartbeat("task", "reports:send", 10).await?;

    app.get("/admin/monitor/heartbeats")
        .header("accept", "application/json")
        .await
        .assert_unauthorized();
    app.delete(format!("/admin/monitor/heartbeats/{id}"))
        .header("accept", "application/json")
        .await
        .assert_unauthorized();

    app.assert_database_count("monitor_heartbeats", 1).await;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn to_someone_who_may_not_look_the_signs_of_life_arent_there(app: Application) -> laravel::Result<()> {
    let bob = User::member().await?;
    let id = heartbeat("task", "reports:send", 10).await?;
    let events = event::fake();

    app.get("/admin/monitor/heartbeats")
        .header("accept", "application/json")
        .acting_as(&bob)
        .await
        .assert_not_found();
    // The right is asked before the input is read.
    for target in [id.to_string(), "abc".to_owned()] {
        app.delete(format!("/admin/monitor/heartbeats/{target}"))
            .header("accept", "application/json")
            .acting_as(&bob)
            .await
            .assert_not_found();
    }

    app.assert_database_count("monitor_heartbeats", 1).await;
    assert!(events.dispatched::<HeartbeatForgotten>().is_empty());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_signs_of_life_are_listed_the_scheduler_first_and_say_what_is_late(
    app: Application,
) -> laravel::Result<()> {
    let ada = User::admin().await?;
    heartbeat("task", "reports:send", -3).await?;
    heartbeat("queue", "default", 4).await?;
    heartbeat("scheduler", "schedule:run", 2).await?;

    let response = app
        .get("/admin/monitor/heartbeats")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    let listed: Vec<(String, String, bool)> = response
        .json()
        .as_array()
        .into_iter()
        .flatten()
        .map(|heartbeat| {
            (
                heartbeat["kind"].as_str().unwrap_or_default().to_owned(),
                heartbeat["name"].as_str().unwrap_or_default().to_owned(),
                heartbeat["late_since"].is_string(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("scheduler".to_owned(), "schedule:run".to_owned(), false),
            ("queue".to_owned(), "default".to_owned(), false),
            ("task".to_owned(), "reports:send".to_owned(), true),
        ]
    );
    assert_eq!(response.json()[2]["expression"], "0 * * * *");
    assert!(response.json()[0].get("fingerprint").is_none());

    let overview = app
        .get("/admin/monitor")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;
    assert_eq!(overview.json()["late_heartbeats"], 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_sign_of_life_is_forgotten_by_who_asked(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let gone = heartbeat("task", "reports:send", -3).await?;
    let kept = heartbeat("task", "invoices:sync", 10).await?;
    let events = event::fake();

    let response = app
        .delete(format!("/admin/monitor/heartbeats/{gone}"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    assert_eq!(response.json()["name"], "reports:send");
    let left: Vec<i64> = db::table("monitor_heartbeats").pluck("id").await?;
    assert_eq!(left, [kept]);
    let forgotten = events.dispatched::<HeartbeatForgotten>();
    assert_eq!(forgotten.len(), 1);
    let forgotten = &forgotten[0];
    assert_eq!(
        (
            forgotten.heartbeat_id,
            forgotten.kind,
            forgotten.name.as_str(),
            forgotten.by
        ),
        (gone, HeartbeatKind::Task, "reports:send", ada.id)
    );

    for missing in [gone.to_string(), "abc".to_owned()] {
        app.delete(format!("/admin/monitor/heartbeats/{missing}"))
            .header("accept", "application/json")
            .acting_as(&ada)
            .await
            .assert_not_found();
    }
    assert_eq!(events.dispatched::<HeartbeatForgotten>().len(), 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn switched_off_the_signs_of_life_are_gone(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = heartbeat("task", "reports:send", 10).await?;
    laravel_rust_monitor::deactivate().await?;

    app.get("/admin/monitor/heartbeats")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();
    app.delete(format!("/admin/monitor/heartbeats/{id}"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();

    app.assert_database_count("monitor_heartbeats", 1).await;
    Ok(())
}
