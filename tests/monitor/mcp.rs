//! The monitor's tools for MCP clients: for the same people as the pages, with the same answers.

use laravel::db::{self, col};
use laravel::event;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_rust_mcp_access::{ARGUMENT_UNKNOWN, McpAction, Outcome};
use laravel_rust_monitor::events::HeartbeatForgotten;
use laravel_rust_monitor::heartbeat::HeartbeatKind;
use serde_json::Value;

use crate::common::mcp::{call, configure_mcp, create_mcp, rpc, token};
use crate::common::{User, heartbeat, issue, timing};

const NOT_FOUND: &str = "[mcp-access.not_found] Not found.";

/// Every tool, with arguments it would take from someone who may look.
fn every_tool(group: i64, sign: i64) -> [(&'static str, Value); 10] {
    [
        ("monitor_overview", json!({ "period": "week" })),
        ("monitor_issues_list", json!({ "status": "all" })),
        ("monitor_issue_show", json!({ "id": group })),
        ("monitor_issue_resolve", json!({ "id": group })),
        ("monitor_issue_reopen", json!({ "id": group })),
        ("monitor_slow_routes", json!({ "sort": "count" })),
        ("monitor_slow_queries", json!({ "period": "hour" })),
        ("monitor_jobs", json!({ "direction": "asc" })),
        ("monitor_heartbeats", json!({})),
        ("monitor_heartbeat_forget", json!({ "id": sign })),
    ]
}

#[laravel::test(app = create_mcp)]
async fn a_client_without_a_token_is_turned_away(app: Application) -> laravel::Result<()> {
    let group = issue("/orders", 1).await?;
    let sign = heartbeat("task", "reports:send", -3).await?;

    for (tool, arguments) in every_tool(group, sign) {
        rpc(&app, "", "tools/call", json!({ "name": tool, "arguments": arguments }))
            .await
            .assert_unauthorized();
    }

    assert_eq!(resolution(group).await?, None);
    app.assert_database_count("monitor_heartbeats", 1).await;
    assert_eq!(McpAction::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn someone_who_may_not_look_finds_nothing_before_their_arguments_are_read(
    app: Application,
) -> laravel::Result<()> {
    let group = issue("/orders", 1).await?;
    let sign = heartbeat("task", "reports:send", -3).await?;
    let bob = User::member().await?;
    let robot = create!(User {
        name: "Robot",
        email: "robot@example.com",
        password: "secret",
        is_admin: true
    })
    .await?;

    for holder in [&bob, &robot] {
        let token = token(holder).await?;
        for (tool, arguments) in every_tool(group, sign) {
            let refused = call(&app, &token, tool, arguments).await;
            assert_eq!(refused["isError"], json!(true), "{tool}");
            assert_eq!(refused["content"][0]["text"], json!(NOT_FOUND), "{tool}");
        }
        // Arguments that would be refused tell no more, as the right is asked before the arguments are read.
        for (tool, arguments) in [
            ("monitor_overview", json!({ "period": "year" })),
            ("monitor_issues_list", json!({ "page": 0 })),
            ("monitor_issue_show", json!({ "id": "x" })),
            ("monitor_issue_resolve", json!({ "id": "x" })),
            ("monitor_issue_reopen", json!({})),
            ("monitor_slow_routes", json!({ "sort": "median" })),
            ("monitor_slow_queries", json!({ "period": "year" })),
            ("monitor_jobs", json!({ "direction": "up" })),
            ("monitor_heartbeat_forget", json!({ "id": "x" })),
            ("monitor_heartbeats", json!({ "surplus": true })),
            ("monitor_heartbeat_forget", json!({ "id": sign, "surplus": true })),
        ] {
            let refused = call(&app, &token, tool, arguments).await;
            assert_eq!(refused["content"][0]["text"], json!(NOT_FOUND), "{tool}");
        }
    }

    assert_eq!(resolution(group).await?, None);
    app.assert_database_count("monitor_heartbeats", 1).await;
    let logged = McpAction::query().get().await?;
    assert!(logged.iter().all(|action| action.outcome == Outcome::Denied));

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn invalid_arguments_are_named_by_their_field(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;

    for (tool, arguments, field) in [
        ("monitor_issue_resolve", json!({}), "id"),
        ("monitor_issue_show", json!({ "id": 0 }), "id"),
        ("monitor_overview", json!({ "period": "year" }), "period"),
        ("monitor_slow_routes", json!({ "sort": "median" }), "sort"),
        ("monitor_issues_list", json!({ "page": 0 }), "page"),
        ("monitor_issues_list", json!({ "kind": "cron" }), "kind"),
        ("monitor_heartbeat_forget", json!({}), "id"),
        ("monitor_heartbeat_forget", json!({ "id": 0 }), "id"),
    ] {
        let invalid = call(&app, &token, tool, arguments).await;
        assert_eq!(invalid["isError"], json!(true), "{tool}");
        assert!(
            invalid["structuredContent"]["errors"][field][0].is_string(),
            "{tool}: {invalid}"
        );
    }
    for tool in ["monitor_issue_reopen", "monitor_heartbeat_forget"] {
        let missing = call(&app, &token, tool, json!({ "id": 999 })).await;
        assert_eq!(missing["content"][0]["text"], json!(NOT_FOUND), "{tool}");
    }

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn a_field_no_tool_takes_is_refused_by_name_and_changes_nothing(app: Application) -> laravel::Result<()> {
    let group = issue("/orders", 1).await?;
    let sign = heartbeat("task", "reports:send", -3).await?;
    let ada = User::admin().await?;
    let token = token(&ada).await?;

    for (tool, mut arguments) in every_tool(group, sign) {
        arguments["surplus"] = json!(true);
        let refused = call(&app, &token, tool, arguments).await;
        assert_eq!(refused["isError"], json!(true), "{tool}");
        assert_eq!(
            refused["structuredContent"]["errors"],
            json!({ "surplus": [ARGUMENT_UNKNOWN] }),
            "{tool}: {refused}"
        );
    }

    let listed = rpc(&app, &token, "tools/list", json!({})).await.json();
    let tools = listed["result"]["tools"].as_array().cloned().unwrap_or_default();
    assert_eq!(tools.len(), every_tool(group, sign).len());
    assert!(
        tools
            .iter()
            .all(|tool| tool["inputSchema"]["additionalProperties"] == json!(false)),
        "{listed}"
    );
    assert_eq!(resolution(group).await?, None);
    app.assert_database_count("monitor_heartbeats", 1).await;
    let logged = McpAction::query().get().await?;
    assert!(logged.iter().all(|action| action.outcome == Outcome::Invalid));

    // Without the field, each tool does its work.
    let resolved = call(&app, &token, "monitor_issue_resolve", json!({ "id": group })).await;
    assert_eq!(resolved["isError"], json!(false), "{resolved}");
    assert!(resolution(group).await?.is_some());
    for (tool, arguments) in every_tool(group, sign) {
        let done = call(&app, &token, tool, arguments).await;
        assert_eq!(done["isError"], json!(false), "{tool}: {done}");
    }
    app.assert_database_count("monitor_heartbeats", 0).await;

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn the_tools_answer_as_the_pages_do(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;
    let orders = issue("/orders", 1).await?;
    issue("/invoices", 2).await?;
    timing("request", "GET /orders", 5, &[40, 60, 900], 1).await?;
    timing("job", "SendInvoice", 5, &[300], 0).await?;

    let overview = call(&app, &token, "monitor_overview", json!({})).await;
    assert_eq!(overview["isError"], json!(false));
    let overview = &overview["structuredContent"];
    assert_eq!(overview["period"], json!("day"));
    assert_eq!(overview["open_issues"], json!(2));
    assert_eq!(overview["requests"], json!(3));
    assert_eq!(overview["slowest"][0]["name"], json!("GET /orders"));

    let listed = call(&app, &token, "monitor_issues_list", json!({ "kind": "request" })).await;
    let origins: Vec<&Value> = listed["structuredContent"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|group| &group["origin"])
        .collect();
    assert_eq!(origins, [&json!("/orders"), &json!("/invoices")]);
    let page: Vec<&str> = listed["structuredContent"]
        .as_object()
        .into_iter()
        .flat_map(|page| page.keys().map(String::as_str))
        .collect();
    assert_eq!(page, ["data", "current_page", "last_page", "per_page", "total"]);

    let shown = call(&app, &token, "monitor_issue_show", json!({ "id": orders })).await;
    assert_eq!(shown["structuredContent"]["issue"]["id"], json!(orders));
    assert_eq!(shown["structuredContent"]["state"], json!({ "status": "open" }));

    let routes = call(&app, &token, "monitor_slow_routes", json!({ "period": "hour" })).await;
    assert_eq!(routes["structuredContent"]["routes"][0]["count"], json!(3));
    assert_eq!(routes["structuredContent"]["routes"][0]["failures"], json!(1));

    let jobs = call(&app, &token, "monitor_jobs", json!({})).await;
    assert_eq!(jobs["structuredContent"]["jobs"][0]["name"], json!("SendInvoice"));

    let queries = call(&app, &token, "monitor_slow_queries", json!({})).await;
    assert_eq!(queries["structuredContent"], json!({ "queries": [] }));

    heartbeat("task", "reports:send", -3).await?;
    let heartbeats = call(&app, &token, "monitor_heartbeats", json!({})).await;
    assert_eq!(
        heartbeats["structuredContent"]["heartbeats"][0]["name"],
        json!("reports:send")
    );
    assert!(heartbeats["structuredContent"]["heartbeats"][0]["late_since"].is_string());

    // Reading changes nothing, so nothing of it is logged.
    assert_eq!(McpAction::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn a_client_pages_through_the_groups_by_the_argument(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;
    for hours in 1..=26 {
        issue("/invoices", hours).await?;
    }
    let oldest = issue("/orders", 27).await?;

    let first = call(&app, &token, "monitor_issues_list", json!({})).await;
    let first = &first["structuredContent"];
    assert_eq!(first["data"].as_array().map(Vec::len), Some(25));
    assert_eq!(
        (
            &first["current_page"],
            &first["last_page"],
            &first["per_page"],
            &first["total"]
        ),
        (&json!(1), &json!(2), &json!(25), &json!(27))
    );

    let second = call(&app, &token, "monitor_issues_list", json!({ "page": 2 })).await;
    assert_eq!(second["structuredContent"]["current_page"], json!(2));
    assert_eq!(second["structuredContent"]["data"][1]["id"], json!(oldest));
    assert!(!second.to_string().contains("page="), "{second}");

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn resolving_and_reopening_change_the_group_and_are_logged(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;
    let group = issue("/orders", 1).await?;

    let resolved = call(&app, &token, "monitor_issue_resolve", json!({ "id": group })).await;
    assert_eq!(resolved["isError"], json!(false));
    assert_eq!(resolved["structuredContent"]["id"], json!(group));
    assert_eq!(resolution(group).await?, Some(Some(ada.id)));

    call(&app, &token, "monitor_issue_reopen", json!({ "id": group })).await;
    assert_eq!(resolution(group).await?, None);

    let logged = McpAction::query().order_by(McpAction::id.asc()).get().await?;
    let tools: Vec<(&str, Outcome)> = logged
        .iter()
        .map(|action| (action.tool.as_str(), action.outcome))
        .collect();
    assert_eq!(
        tools,
        [
            ("monitor_issue_resolve", Outcome::Done),
            ("monitor_issue_reopen", Outcome::Done)
        ]
    );

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn clients_learn_which_tools_only_read(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;

    let listed = rpc(&app, &token, "tools/list", json!({})).await.json();
    let tools: Vec<(String, bool)> = listed["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| {
            (
                tool["name"].as_str().unwrap_or_default().to_owned(),
                tool["annotations"]["readOnlyHint"] == json!(true),
            )
        })
        .collect();

    assert_eq!(
        tools,
        [
            ("monitor_overview".to_owned(), true),
            ("monitor_issues_list".to_owned(), true),
            ("monitor_issue_show".to_owned(), true),
            ("monitor_issue_resolve".to_owned(), false),
            ("monitor_issue_reopen".to_owned(), false),
            ("monitor_slow_routes".to_owned(), true),
            ("monitor_slow_queries".to_owned(), true),
            ("monitor_jobs".to_owned(), true),
            ("monitor_heartbeats".to_owned(), true),
            ("monitor_heartbeat_forget".to_owned(), false),
        ]
    );
    assert!(
        listed["result"]["tools"][3]["description"]
            .as_str()
            .is_some_and(|text| text.starts_with("Marks an error group resolved."))
    );

    Ok(())
}

/// The application whose language is German.
fn in_german() -> Application {
    configure_mcp().with_env("APP_LOCALE", "de").create()
}

#[laravel::test(app = in_german)]
async fn the_tools_are_described_in_the_language_of_the_application(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;

    let listed = rpc(&app, &token, "tools/list", json!({})).await.json();

    assert_eq!(
        listed["result"]["tools"][4]["description"],
        json!("Öffnet eine erledigte Fehlergruppe wieder.")
    );

    let unknown = call(&app, &token, "monitor_heartbeats", json!({ "surplus": true })).await;
    assert_eq!(
        unknown["structuredContent"]["errors"]["surplus"][0],
        json!("Dieses Feld kennt das Werkzeug nicht.")
    );

    Ok(())
}

#[laravel::test(app = create_mcp)]
async fn forgetting_a_sign_of_life_deletes_it_and_is_logged(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;
    let sign = heartbeat("queue", "mails", -3).await?;
    let events = event::fake();

    let forgotten = call(&app, &token, "monitor_heartbeat_forget", json!({ "id": sign })).await;

    assert_eq!(forgotten["isError"], json!(false));
    assert_eq!(forgotten["structuredContent"]["name"], json!("mails"));
    app.assert_database_count("monitor_heartbeats", 0).await;
    let dispatched = events.dispatched::<HeartbeatForgotten>();
    assert_eq!(dispatched.len(), 1);
    let dispatched = &dispatched[0];
    assert_eq!(
        (
            dispatched.heartbeat_id,
            dispatched.kind,
            dispatched.name.as_str(),
            dispatched.by
        ),
        (sign, HeartbeatKind::Queue, "mails", ada.id)
    );
    let logged = McpAction::query().get().await?;
    assert_eq!(logged.len(), 1);
    assert_eq!(
        (logged[0].tool.as_str(), logged[0].outcome),
        ("monitor_heartbeat_forget", Outcome::Done)
    );

    Ok(())
}

/// Who resolved the group as stored, `Some(None)` for the console; `None` while it is open.
async fn resolution(group: i64) -> laravel::Result<Option<Option<i64>>> {
    let rows: Vec<(Option<Timestamp>, Option<i64>)> = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .filter(col("id").eq(group))
        .get()
        .await?;
    Ok(rows.first().and_then(|(at, by)| at.map(|_| *by)))
}

#[laravel::test(app = create_mcp)]
async fn switched_off_the_tools_are_gone(app: Application) -> laravel::Result<()> {
    let ada = User::admin().await?;
    let token = token(&ada).await?;
    laravel_rust_monitor::deactivate().await?;

    let listed = rpc(&app, &token, "tools/list", json!({})).await.json();
    assert_eq!(listed["result"]["tools"], json!([]));
    let answer = rpc(
        &app,
        &token,
        "tools/call",
        json!({ "name": "monitor_overview", "arguments": {} }),
    )
    .await;
    assert_eq!(
        answer.json()["error"]["message"],
        json!("Unknown tool: monitor_overview")
    );

    Ok(())
}
