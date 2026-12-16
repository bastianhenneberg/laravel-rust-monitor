use laravel::db;
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

use laravel_rust_monitor::events::{IssueReopened, IssueResolved};

use crate::common::{self, User, issue};

const PAGES: [&str; 7] = [
    "/admin/monitor",
    "/admin/monitor/issues",
    "/admin/monitor/routes",
    "/admin/monitor/queries",
    "/admin/monitor/jobs",
    "/admin/monitor/heartbeats",
    "/admin/monitor/issues/1",
];

#[laravel::test(app = common::create)]
async fn a_guest_is_asked_to_sign_in(app: Application) -> laravel::Result<()> {
    common::switched_on().await?;
    for page in PAGES {
        app.get(page)
            .header("accept", "application/json")
            .await
            .assert_unauthorized();
    }
    app.post("/admin/monitor/issues/1/resolution")
        .header("accept", "application/json")
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test(app = common::create)]
async fn to_someone_who_may_not_look_the_monitor_isnt_there(app: Application) -> laravel::Result<()> {
    let bob = User::member().await?;
    let id = issue("/orders/{order}", 1).await?;

    for page in PAGES {
        app.get(page)
            .header("accept", "application/json")
            .acting_as(&bob)
            .await
            .assert_not_found();
    }
    let resolution = format!("/admin/monitor/issues/{id}/resolution");
    app.post(&resolution)
        .header("accept", "application/json")
        .acting_as(&bob)
        .await
        .assert_not_found();
    app.delete(&resolution)
        .header("accept", "application/json")
        .acting_as(&bob)
        .await
        .assert_not_found();
    // The right is asked before the input is read.
    app.get("/admin/monitor/issues?status=bogus")
        .header("accept", "application/json")
        .acting_as(&bob)
        .await
        .assert_not_found();

    let resolved_at: Option<Timestamp> = db::table("monitor_issues").value("resolved_at").await?.flatten();
    assert_eq!(resolved_at, None);

    Ok(())
}

// As the framework's query filters do, a value that doesn't fit falls back to its default instead of refusing the page.
#[laravel::test(app = common::create)]
async fn a_list_asked_for_wrongly_shows_its_default(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let open = issue("/orders/{order}", 1).await?;

    for query in ["status=bogus", "kind=nothing", "page=0"] {
        let response = app
            .get(format!("/admin/monitor/issues?{query}"))
            .header("accept", "application/json")
            .acting_as(&ada)
            .await;
        response.assert_ok();
        assert_eq!(response.json()["current_page"], 1, "{query}");
        assert_eq!(response.json()["data"][0]["id"], open, "{query}");
    }
    let overview = app
        .get("/admin/monitor?period=year")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;
    assert_eq!(overview.json()["period"], "day");
    app.get("/admin/monitor/routes?sort=fastest")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_ok();
    app.get("/admin/monitor/issues/abc")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = common::create)]
async fn open_groups_are_listed_those_that_failed_last_first(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let older = issue("/orders/{order}", 5).await?;
    let newer = issue("/invoices", 1).await?;
    let resolved = issue("/old", 2).await?;
    db::table("monitor_issues")
        .filter(db::col("id").eq(resolved))
        .update(db::values! { resolved_at: laravel::now().timestamp() })
        .await?;

    let response = app
        .get("/admin/monitor/issues")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    let ids: Vec<i64> = response.json()["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [newer, older]);
    let first = &response.json()["data"][0];
    assert_eq!(first["origin"], "/invoices");
    assert_eq!(first["message"], "order ? not found");
    assert!(first.get("fingerprint").is_none());

    let all = app
        .get("/admin/monitor/issues?status=resolved")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;
    assert_eq!(all.json()["data"][0]["id"], resolved);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_group_shows_its_hours(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    let hour = Timestamp::from_second(laravel::now().timestamp().as_second() / 3600 * 3600)?;
    db::table("monitor_issue_counts")
        .insert(db::values! { issue_id: id, hour: hour, count: 3 })
        .await?;

    let response = app
        .get(format!("/admin/monitor/issues/{id}"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    assert_eq!(response.json()["issue"]["id"], id);
    assert_eq!(response.json()["state"], json!({ "status": "open" }));
    assert_eq!(response.json()["hours"][0]["count"], 3);
    app.get("/admin/monitor/issues/999")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_group_is_resolved_by_who_asked_and_opened_again(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    let resolution = format!("/admin/monitor/issues/{id}/resolution");
    let events = event::fake();

    app.post(&resolution)
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_ok();
    let (resolved_at, resolved_by): (Option<Timestamp>, Option<i64>) = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .first()
        .await?
        .unwrap();
    assert!(resolved_at.is_some());
    assert_eq!(resolved_by, Some(ada.id));
    let resolved = events.dispatched::<IssueResolved>();
    assert_eq!(resolved.len(), 1);
    assert_eq!((resolved[0].issue_id, resolved[0].by), (id, Some(ada.id)));

    let response = app
        .delete(&resolution)
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;
    response.assert_ok();
    let (resolved_at, resolved_by): (Option<Timestamp>, Option<i64>) = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .first()
        .await?
        .unwrap();
    assert_eq!((resolved_at, resolved_by), (None, None));
    let reopened = events.dispatched::<IssueReopened>();
    assert_eq!(reopened.len(), 1);
    assert_eq!((reopened[0].issue_id, reopened[0].by), (id, ada.id));
    app.post("/admin/monitor/issues/999/resolution")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();
    assert_eq!(events.dispatched::<IssueResolved>().len(), 1);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_json_page_links_keep_the_filters(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    for hours in 1..=26 {
        issue("/invoices", hours).await?;
    }

    let response = app
        .get("/admin/monitor/issues?status=all&kind=request")
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    let next = response.json()["next_page_url"].as_str().unwrap_or_default().to_owned();
    assert!(
        next.ends_with("/admin/monitor/issues?status=all&kind=request&page=2"),
        "{next}"
    );

    Ok(())
}

#[laravel::test(app = common::create)]
async fn switched_off_the_monitor_is_gone_and_comes_back_with_what_it_kept(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    laravel_rust_monitor::deactivate().await?;

    for page in PAGES {
        app.get(page)
            .header("accept", "application/json")
            .acting_as(&ada)
            .await
            .assert_not_found();
    }
    app.post(format!("/admin/monitor/issues/{id}/resolution"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_not_found();
    assert_eq!(laravel_rust_monitor::menu::<User>().await?, Vec::new());

    laravel_rust_monitor::activate().await?;
    app.get(format!("/admin/monitor/issues/{id}"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await
        .assert_ok();
    let [item] = laravel_rust_monitor::menu::<User>()
        .await?
        .try_into()
        .expect("one page");
    assert_eq!((item.label, item.flag), ("monitor.title", "monitor"));
    assert!(item.href.ends_with("/admin/monitor"), "{}", item.href);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_upgrade_note_clears_the_messages_of_errors_only(_app: Application) -> laravel::Result<()> {
    let changelog = include_str!("../../CHANGELOG.md");
    let clearing = changelog
        .split("\n## 0.9.0")
        .nth(1)
        .and_then(|section| section.split("\n## ").next())
        .and_then(|section| section.split("```sql\n").nth(1))
        .and_then(|rest| rest.split("```").next())
        .map(|statement| statement.lines().map(str::trim).collect::<Vec<_>>().join(" "))
        .expect("the upgrade note for 0.9 shows its statement");
    let error = issue("GET /orders/{order}", 1).await?;
    let error_of_a_module_named_monitor = issue("GET /orders", 1).await?;
    db::table("monitor_issues")
        .filter(db::col("id").eq(error_of_a_module_named_monitor))
        .update(db::values! { exception_type: "monitor::orders::SyncFailed" })
        .await?;
    let mut lapses = Vec::new();
    for exception_type in [
        "monitor::SchedulerStopped",
        "monitor::QueueStalled",
        "monitor::TaskMissed",
    ] {
        let lapse = issue("orders:sync", 1).await?;
        db::table("monitor_issues")
            .filter(db::col("id").eq(lapse))
            .update(db::values! { kind: "task", exception_type: exception_type, message: "0 * * * *" })
            .await?;
        lapses.push(lapse);
    }

    db::default_connection()?
        .query(db::AssertSqlSafe(clearing))
        .statement()
        .await?;

    let message = |id: i64| {
        db::table("monitor_issues")
            .filter(db::col("id").eq(id))
            .value::<String>("message")
    };
    assert_eq!(message(error).await?.as_deref(), Some(""));
    assert_eq!(message(error_of_a_module_named_monitor).await?.as_deref(), Some(""));
    for lapse in lapses {
        assert_eq!(message(lapse).await?.as_deref(), Some("0 * * * *"));
    }

    Ok(())
}
