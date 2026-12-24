//! The monitor's tools for MCP clients, on laravel-rust-mcp-access: the same as the pages, through the same functions,
//! for the same people.
//!
//! Each tool first asks the application whether the token's holder may look at the monitor, and answers "not found"
//! to anyone who may not, before it reads its arguments. Resolving and reopening a group and forgetting a sign of life
//! are logged by laravel-rust-mcp-access, as every tool that changes something.

use std::marker::PhantomData;
use std::sync::Arc;

use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel_rust_mcp_access::{Called, Effect, McpHolder, McpRequest, SwitchedOn, Tool, arguments};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::heartbeat;
use crate::issue::{self, Issue, IssueFilter, IssueKind, IssueStatus};
use crate::report::{self, Direction, Period, ReportFilter, TimingSort};
use crate::text::MonitorText;
use crate::viewer::{MonitorViewer, allowed};

/// A holder of MCP tokens who may be someone the monitor asks: the application's user behind a token.
///
/// ```no_run
/// # mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/viewer.rs")); }
/// # use user::User;
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Area { Admin }
/// # impl laravel_rust_mcp_access::McpArea for Area {
/// #     const ALL: &'static [Self] = &[Area::Admin];
/// #     fn ability(self) -> laravel_rust_api_tokens::Ability {
/// #         laravel_rust_api_tokens::Ability::new("admin", "Administration")
/// #     }
/// # }
/// # impl laravel_rust_api_tokens::HasApiTokens for User {
/// #     type Key = i64;
/// #     async fn find_token_holder(_: &str, _: i64) -> laravel::Result<Option<Self>> { Ok(None) }
/// #     fn token_holder_id(&self) -> i64 { self.id }
/// #     async fn may_use_tokens(&self) -> laravel::Result<bool> { Ok(true) }
/// #     async fn may_grant(&self, _: &laravel_rust_api_tokens::Ability) -> laravel::Result<bool> { Ok(true) }
/// # }
/// # impl laravel_rust_mcp_access::McpHolder for User {
/// #     type Area = Area;
/// #     fn holder_name(&self) -> String { self.email.clone() }
/// #     async fn may_use_mcp(&self) -> laravel::Result<bool> { Ok(true) }
/// #     async fn may_reach(&self, _: Area, _: laravel_rust_mcp_access::Reach<'_>) -> laravel::Result<bool> {
/// #         Ok(true)
/// #     }
/// # }
/// use laravel_rust_monitor::mcp::MonitorHolder;
///
/// impl MonitorHolder for User {
///     type Viewer = User;
///
///     fn monitor_viewer(&self) -> Option<&User> {
///         Some(self)
///     }
/// }
/// # fn main() {}
/// ```
pub trait MonitorHolder: McpHolder {
    /// The application's user, who the monitor asks whether they may look.
    type Viewer: MonitorViewer;

    /// The person behind the token; none for a holder who is no person, such as a service account, whom the tools
    /// answer "not found", since resolving a group names who did it.
    fn monitor_viewer(&self) -> Option<&Self::Viewer>;

    /// A tool's description in the holder's language: the person's translation, or the English without one.
    fn describe(&self, text: MonitorText) -> String {
        match self.monitor_viewer() {
            Some(viewer) => viewer.translate(text),
            None => text.english(),
        }
    }
}

/// The monitor's tools, in `area` of the application.
///
/// They are `monitor_overview`, `monitor_issues_list`, `monitor_issue_show`, `monitor_issue_resolve`,
/// `monitor_issue_reopen`, `monitor_slow_routes`, `monitor_slow_queries`, `monitor_jobs`, `monitor_heartbeats` and
/// `monitor_heartbeat_forget`. Put them in an area only
/// the people who may look at the monitor reach, so that nobody else sees them listed.
#[must_use]
pub fn tools<H: MonitorHolder>(area: H::Area) -> Vec<Arc<dyn Tool<H>>> {
    Action::ALL
        .iter()
        .map(|&action| {
            Arc::new(MonitorTool::<H> {
                action,
                area,
                holder: PhantomData,
            }) as Arc<dyn Tool<H>>
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Action {
    Overview,
    Issues,
    Issue,
    Resolve,
    Reopen,
    Routes,
    Queries,
    Jobs,
    Heartbeats,
    ForgetHeartbeat,
}

impl Action {
    const ALL: [Self; 10] = [
        Action::Overview,
        Action::Issues,
        Action::Issue,
        Action::Resolve,
        Action::Reopen,
        Action::Routes,
        Action::Queries,
        Action::Jobs,
        Action::Heartbeats,
        Action::ForgetHeartbeat,
    ];

    fn name(self) -> &'static str {
        match self {
            Action::Overview => "monitor_overview",
            Action::Issues => "monitor_issues_list",
            Action::Issue => "monitor_issue_show",
            Action::Resolve => "monitor_issue_resolve",
            Action::Reopen => "monitor_issue_reopen",
            Action::Routes => "monitor_slow_routes",
            Action::Queries => "monitor_slow_queries",
            Action::Jobs => "monitor_jobs",
            Action::Heartbeats => "monitor_heartbeats",
            Action::ForgetHeartbeat => "monitor_heartbeat_forget",
        }
    }

    fn text(self) -> MonitorText {
        match self {
            Action::Overview => MonitorText::OverviewTool,
            Action::Issues => MonitorText::IssuesTool,
            Action::Issue => MonitorText::IssueTool,
            Action::Resolve => MonitorText::ResolveTool,
            Action::Reopen => MonitorText::ReopenTool,
            Action::Routes => MonitorText::RoutesTool,
            Action::Queries => MonitorText::QueriesTool,
            Action::Jobs => MonitorText::JobsTool,
            Action::Heartbeats => MonitorText::HeartbeatsTool,
            Action::ForgetHeartbeat => MonitorText::HeartbeatForgetTool,
        }
    }

    fn schema(self) -> Value {
        let period =
            json!({ "type": "string", "enum": [Period::Hour, Period::Day, Period::Week], "default": Period::Day });
        let timings = json!({
            "type": "object",
            "properties": {
                "period": period,
                "sort": {
                    "type": "string",
                    "enum": [TimingSort::P95, TimingSort::P99, TimingSort::Count, TimingSort::Failures],
                    "default": TimingSort::P95,
                },
                "direction": {
                    "type": "string",
                    "enum": [Direction::Desc, Direction::Asc],
                    "default": Direction::Desc,
                },
            },
        });
        let one = json!({
            "type": "object",
            "properties": { "id": { "type": "integer", "minimum": 1 } },
            "required": ["id"],
        });
        match self {
            Action::Overview | Action::Queries => json!({ "type": "object", "properties": { "period": period } }),
            Action::Issues => json!({
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": [IssueStatus::Open, IssueStatus::Resolved, IssueStatus::All],
                        "default": IssueStatus::Open,
                    },
                    "kind": { "type": "string", "enum": [IssueKind::Request, IssueKind::Job, IssueKind::Task] },
                    "page": { "type": "integer", "minimum": 1, "default": 1 },
                },
            }),
            Action::Issue | Action::Resolve | Action::Reopen | Action::ForgetHeartbeat => one,
            Action::Routes | Action::Jobs => timings,
            Action::Heartbeats => json!({ "type": "object", "properties": {} }),
        }
    }

    /// Asks for the right first, then reads the arguments, then does what the page does.
    async fn run<H: MonitorHolder>(self, holder: &H, input: Value) -> laravel::Result<Value> {
        let viewer = holder.monitor_viewer().or_abort(404)?;
        allowed(viewer).await?;
        match self {
            Action::Overview => {
                let filter: ReportFilter = arguments(input).await?;
                answer(report::overview(viewer, filter.period.unwrap_or_default()).await?)
            }
            Action::Issues => answer(IssuesPage::of(
                issue::list(viewer, &arguments::<IssueFilter>(input).await?).await?,
            )),
            Action::Issue => answer(issue::show(viewer, id(input).await?).await?),
            Action::Resolve => answer(issue::resolve(viewer, id(input).await?).await?),
            Action::Reopen => answer(issue::reopen(viewer, id(input).await?).await?),
            Action::Routes => named("routes", report::routes(viewer, &arguments(input).await?).await?),
            Action::Queries => {
                let filter: ReportFilter = arguments(input).await?;
                named(
                    "queries",
                    report::queries(viewer, filter.period.unwrap_or_default()).await?,
                )
            }
            Action::Jobs => answer(report::jobs(viewer, &arguments(input).await?).await?),
            Action::Heartbeats => named("heartbeats", heartbeat::list(viewer).await?),
            Action::ForgetHeartbeat => answer(heartbeat::forget(viewer, id(input).await?).await?),
        }
    }
}

struct MonitorTool<H: McpHolder> {
    action: Action,
    area: H::Area,
    holder: PhantomData<fn() -> H>,
}

impl<H: MonitorHolder> Tool<H> for MonitorTool<H> {
    fn name(&self) -> &'static str {
        self.action.name()
    }

    fn area(&self) -> H::Area {
        self.area
    }

    fn effect(&self) -> Effect {
        match self.action {
            Action::Resolve | Action::Reopen => Effect::Updates,
            Action::ForgetHeartbeat => Effect::Deletes,
            _ => Effect::Reads,
        }
    }

    fn description(&self, user: &H) -> String {
        user.describe(self.action.text())
    }

    fn input_schema(&self) -> Map<String, Value> {
        match self.action.schema() {
            Value::Object(schema) => schema,
            _ => Map::new(),
        }
    }

    fn call<'a>(&'a self, user: &'a H, arguments: Value, _: &'a McpRequest) -> Called<'a> {
        Box::pin(self.action.run(user, arguments))
    }

    fn is_switched_on(&self) -> SwitchedOn<'_> {
        Box::pin(crate::is_active())
    }
}

/// One page of error groups without the page's URLs, which lead nowhere for a client: it asks for another page with
/// the argument `page`.
#[derive(Serialize)]
struct IssuesPage {
    data: Vec<Issue>,
    current_page: u64,
    last_page: u64,
    per_page: u64,
    total: u64,
}

impl IssuesPage {
    fn of(found: Paginator<Issue>) -> Self {
        IssuesPage {
            current_page: found.current_page(),
            last_page: found.last_page(),
            per_page: found.per_page(),
            total: found.total(),
            data: found.into_items(),
        }
    }
}

/// The error group or sign of life a tool works on.
#[laravel::input]
struct One {
    #[validate(required, min_value(1))]
    id: Option<i64>,
}

async fn id(input: Value) -> laravel::Result<i64> {
    Ok(arguments::<One>(input).await?.id.unwrap_or_default())
}

fn answer(value: impl Serialize) -> laravel::Result<Value> {
    Ok(serde_json::to_value(value)?)
}

/// A list under `name`: clients take only an object as structured content.
fn named(name: &str, list: impl Serialize) -> laravel::Result<Value> {
    Ok(json!({ name: answer(list)? }))
}
