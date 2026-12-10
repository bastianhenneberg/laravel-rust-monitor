//! The monitor's pages for a browser, and `laravel monitor:ui`, which writes them into the application.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_rust_monitor::assert_ui_current;

use crate::common::{self, User, counting_queries, heartbeat, issue, timing};

/// The TypeScript the pages read their props from, as `wayfinder:generate` writes it into an application: checked in
/// at `resources/js/wayfinder`, so the pages are type-checked here. `MONITOR_BLESS=1` writes it anew.
#[laravel::test(app = common::create)]
async fn the_types_of_the_pages_are_current(app: Application) -> laravel::Result<()> {
    let command = if std::env::var_os("MONITOR_BLESS").is_some() {
        "wayfinder:generate"
    } else {
        "wayfinder:generate --check"
    };

    app.command(command).await.assert_successful();

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_front_page_shows_the_figures_and_links_its_parts(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    issue("/orders/{order}", 1).await?;
    timing("request", "GET /orders/{order}", 5, &[20, 40], 1).await?;
    heartbeat("task", "reports:send", -3).await?;

    app.get("/admin/monitor?period=week")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Overview")
        .equals("overview.period", "week")
        .equals("overview.open_issues", 1)
        .equals("overview.requests", 2)
        .equals("overview.slowest.0.name", "GET /orders/{order}")
        .equals("overview.late_heartbeats", 1)
        .satisfies("links.overview", |link: String| link.ends_with("/admin/monitor"))
        .satisfies("links.issues", |link: String| link.ends_with("/admin/monitor/issues"))
        .satisfies("links.routes", |link: String| link.ends_with("/admin/monitor/routes"))
        .satisfies("links.queries", |link: String| link.ends_with("/admin/monitor/queries"))
        .satisfies("links.jobs", |link: String| link.ends_with("/admin/monitor/jobs"))
        .satisfies("links.heartbeats", |link: String| {
            link.ends_with("/admin/monitor/heartbeats")
        });

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_signs_of_life_show_with_where_each_is_forgotten(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    heartbeat("scheduler", "schedule:run", 3).await?;
    heartbeat("queue", "default", 3).await?;
    let unwatched = heartbeat("queue", "imports", 3).await?;
    let id = heartbeat("task", "reports:send", -3).await?;

    app.get("/admin/monitor/heartbeats")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Heartbeats")
        .has_count("heartbeats", 4)
        .equals("heartbeats.3.name", "reports:send")
        .equals("heartbeats.3.kind", "task")
        .satisfies("heartbeats.3.late_since", |late: String| !late.is_empty())
        .satisfies("heartbeats.3.forget", move |link: String| {
            link.ends_with(&format!("/admin/monitor/heartbeats/{id}"))
        })
        // The scheduler and a watched queue come again within a minute: forgetting them would stop nothing.
        .equals("heartbeats.0.forget", json!(null))
        .equals("heartbeats.0.forgettable", false)
        .equals("heartbeats.1.name", "default")
        .equals("heartbeats.1.forget", json!(null))
        .equals("heartbeats.2.name", "imports")
        .satisfies("heartbeats.2.forget", move |link: String| {
            link.ends_with(&format!("/admin/monitor/heartbeats/{unwatched}"))
        });

    Ok(())
}

#[laravel::test(app = common::create)]
async fn forgetting_on_the_page_leads_back_with_a_toast(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = heartbeat("task", "reports:send", -3).await?;
    let page = "/admin/monitor/heartbeats";

    app.delete(format!("{page}/{id}"))
        .acting_as(&ada)
        .header("accept", "text/html, application/xhtml+xml")
        .header("referer", page)
        .follow_redirects()
        .await
        .assert_inertia()
        .component("vendor/monitor/Heartbeats")
        .has_count("heartbeats", 0)
        .flash(
            "toast",
            json!({ "type": "success", "message": "monitor.heartbeat.forgotten" }),
        );

    app.assert_database_count("monitor_heartbeats", 0).await;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_list_of_groups_links_each_and_pages_through_them(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let first = issue("/orders/{order}", 1).await?;
    for hours in 2..=26 {
        issue("/invoices", hours).await?;
    }

    app.get("/admin/monitor/issues")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Issues")
        .has_count("issues", 25)
        .equals("issues.0.id", first)
        .equals("issues.0.place", "GET /orders/{order}")
        .satisfies("issues.0.href", move |href: String| {
            href.ends_with(&format!("/admin/monitor/issues/{first}"))
        })
        .equals("pages.total", 26)
        .satisfies("pages.next", |next: String| {
            next.ends_with("/admin/monitor/issues?page=2")
        })
        .equals("query", json!({ "status": "open", "kind": null }))
        .equals("statuses", json!(["open", "resolved", "all"]))
        .equals("kinds", json!(["request", "job", "task"]));

    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_group_shows_its_page_with_where_it_is_resolved(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;

    app.get(format!("/admin/monitor/issues/{id}"))
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Issue")
        .equals("issue.id", id)
        .equals("place", "GET /orders/{order}")
        .equals("state", json!({ "status": "open" }))
        .satisfies("resolution", move |link: String| {
            link.ends_with(&format!("/admin/monitor/issues/{id}/resolution"))
        });

    Ok(())
}

#[laravel::test(app = common::create)]
async fn resolving_on_the_page_leads_back_with_a_toast(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    let page = format!("/admin/monitor/issues/{id}");
    let resolution = format!("{page}/resolution");

    app.post(&resolution)
        .acting_as(&ada)
        .header("accept", "text/html, application/xhtml+xml")
        .header("referer", &page)
        .follow_redirects()
        .await
        .assert_inertia()
        .component("vendor/monitor/Issue")
        .equals("state.status", "resolved")
        .flash(
            "toast",
            json!({ "type": "success", "message": "monitor.issue.resolved" }),
        );

    let resolved_by: Option<i64> = db::table("monitor_issues").value("resolved_by").await?.flatten();
    assert_eq!(resolved_by, Some(ada.id));

    app.delete(&resolution)
        .acting_as(&ada)
        .header("accept", "text/html, application/xhtml+xml")
        .header("referer", &page)
        .follow_redirects()
        .await
        .assert_inertia()
        .equals("state.status", "open")
        .flash(
            "toast",
            json!({ "type": "success", "message": "monitor.issue.reopened" }),
        );

    let resolved_at: Option<Timestamp> = db::table("monitor_issues").value("resolved_at").await?.flatten();
    assert_eq!(resolved_at, None);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_reports_show_what_was_asked_for(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    timing("request", "GET /fast", 5, &[5, 5, 5], 0).await?;
    timing("request", "GET /slow", 5, &[900], 0).await?;
    timing("job", "SendInvoice", 5, &[300], 1).await?;

    app.get("/admin/monitor/routes?sort=p95&direction=asc")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Routes")
        .equals("routes.0.name", "GET /fast")
        .equals("routes.1.name", "GET /slow")
        .equals("query", json!({ "period": "day", "sort": "p95", "direction": "asc" }));
    app.get("/admin/monitor/queries?period=hour")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Queries")
        .has_count("queries", 0)
        .equals("query.period", "hour");
    app.get("/admin/monitor/jobs")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .component("vendor/monitor/Jobs")
        .equals("jobs.0.name", "SendInvoice")
        .has_count("failing", 0);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_client_that_asks_for_json_still_gets_json(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;

    let response = app
        .post(format!("/admin/monitor/issues/{id}/resolution"))
        .header("accept", "application/json")
        .acting_as(&ada)
        .await;

    response.assert_ok();
    assert_eq!(response.json()["id"], id);
    assert!(response.json()["resolved_at"].is_string());

    Ok(())
}

#[laravel::test(app = common::create)]
async fn each_page_asks_the_database_at_most_twice(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let id = issue("/orders/{order}", 1).await?;
    timing("request", "GET /orders/{order}", 5, &[20], 0).await?;
    timing("job", "SendInvoice", 5, &[300], 1).await?;
    let pages = [
        ("/admin/monitor".to_owned(), 2),
        ("/admin/monitor/issues".to_owned(), 2),
        (format!("/admin/monitor/issues/{id}"), 2),
        ("/admin/monitor/routes".to_owned(), 1),
        ("/admin/monitor/queries".to_owned(), 1),
        ("/admin/monitor/jobs".to_owned(), 2),
        ("/admin/monitor/heartbeats".to_owned(), 1),
    ];

    for (page, expected) in pages {
        let queries = counting_queries();
        app.get(&page).acting_as(&ada).await.assert_inertia();
        assert_eq!(queries.load(Ordering::SeqCst), expected, "{page}");
    }

    Ok(())
}

/// The shadcn/ui components the pages use, as an application that has them keeps them.
const SHADCN: [&str; 2] = ["badge", "button"];

fn base_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

/// An application in a folder of its own, emptied at the start of each run.
fn in_folder(name: &str) -> Application {
    let _ = fs::remove_dir_all(base_path(name));
    common::configure()
        .with_envs([("APP_BASE_PATH", base_path(name).to_string_lossy().into_owned())])
        .create()
}

fn with_shadcn() -> Application {
    in_folder("monitor-ui")
}

fn without_badge() -> Application {
    in_folder("monitor-ui-without-badge")
}

fn with_own_files() -> Application {
    in_folder("monitor-ui-own-files")
}

fn shadcn_components(js: &Path, names: &[&str]) -> std::io::Result<()> {
    fs::create_dir_all(js.join("components/ui"))?;
    for name in names {
        fs::write(js.join(format!("components/ui/{name}.tsx")), "export {};")?;
    }
    Ok(())
}

#[laravel::test(app = with_shadcn)]
async fn the_command_writes_the_pages_and_replaces_an_older_copy(app: Application) -> laravel::Result<()> {
    let js = base_path("monitor-ui").join("resources/js");
    shadcn_components(&js, &SHADCN)?;
    let left_over = js.join("vendor/monitor/old/Removed.tsx");
    fs::create_dir_all(left_over.parent().unwrap())?;
    fs::write(
        &left_over,
        "// Generated by laravel-rust-monitor 0.0.1. Don't edit this file.\n",
    )?;
    fs::write(js.join("app.tsx"), "// the application's own")?;

    app.command("monitor:ui").await.assert_successful();

    assert!(!left_over.exists());
    assert!(!js.join("vendor/monitor/old").exists());
    assert_eq!(fs::read_to_string(js.join("app.tsx"))?, "// the application's own");
    let page = fs::read_to_string(js.join("pages/vendor/monitor/Overview.tsx"))?;
    assert!(page.starts_with("// Generated by laravel-rust-monitor "), "{page}");
    assert_ui_current(&js);

    fs::write(js.join("vendor/monitor/i18n.ts"), "// changed by hand")?;
    let outdated = std::panic::catch_unwind(|| assert_ui_current(&js)).unwrap_err();
    let message = outdated.downcast_ref::<String>().unwrap();
    assert!(message.contains("vendor/monitor/i18n.ts"), "{message}");
    assert!(message.ends_with("Run `laravel monitor:ui`."), "{message}");

    Ok(())
}

#[laravel::test(app = without_badge)]
async fn the_command_names_the_missing_shadcn_components_and_writes_nothing(app: Application) -> laravel::Result<()> {
    let js = base_path("monitor-ui-without-badge").join("resources/js");
    shadcn_components(&js, &["button"])?;

    app.command("monitor:ui")
        .await
        .assert_failed()
        .assert_error_output_contains("`npx shadcn@latest add badge`");

    assert!(!js.join("pages/vendor/monitor").exists());

    Ok(())
}

#[laravel::test(app = with_own_files)]
async fn the_command_replaces_no_file_of_the_applications_own(app: Application) -> laravel::Result<()> {
    let js = base_path("monitor-ui-own-files").join("resources/js");
    shadcn_components(&js, &SHADCN)?;
    let own_page = js.join("pages/vendor/monitor/Overview.tsx");
    fs::create_dir_all(own_page.parent().unwrap())?;
    fs::write(&own_page, "// my own front page")?;

    app.command("monitor:ui")
        .await
        .assert_failed()
        .assert_error_output_contains("pages/vendor/monitor/Overview.tsx")
        .assert_error_output_contains("Move or delete it, then run `laravel monitor:ui` again.");

    assert_eq!(fs::read_to_string(&own_page)?, "// my own front page");
    assert!(!js.join("vendor/monitor/i18n.ts").exists());

    Ok(())
}
