//! Error groups: one for each place in the code that fails.
//!
//! Each group says how often and since when it fails, and whether someone resolved it. Each function here first asks the application whether the person may look at the monitor,
//! then finds the group, and only then reads the rest of what was asked.

use laravel::db::{self, FromRow, col};
use laravel::model::{model, update};
use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::viewer::{MonitorViewer, allowed};

const PER_PAGE: u64 = 25;
/// How far back the hourly history of a group reaches.
const HISTORY_HOURS: i64 = 7 * 24;

/// Where an error group fails.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssueKind"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    /// A request answered with a server error.
    Request,
    /// A queued job failed for good.
    Job,
    /// A scheduled task failed.
    Task,
}

/// One place in the code that fails, as the monitor keeps it.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssue"))]
#[model(table = "monitor_issues")]
pub struct Issue {
    /// Its key.
    pub id: i64,
    /// Where it fails.
    pub kind: IssueKind,
    #[serde(skip)]
    fingerprint: String,
    /// The error's type, such as `std::io::Error`.
    pub exception_type: String,
    /// The place in the code, `path:line`, without the machine's paths; none when the error didn't say.
    pub code_location: Option<String>,
    /// The latest message, with every value masked.
    pub message: String,
    /// The method of the request it failed in last, for a request.
    pub method: Option<String>,
    /// The route pattern, job or scheduled task it failed in last.
    pub origin: String,
    /// How often it failed.
    pub occurrences: i64,
    /// When it failed first.
    #[cfg_attr(feature = "typescript", ts(as = "String"))]
    pub first_seen_at: Timestamp,
    /// When it failed last.
    #[cfg_attr(feature = "typescript", ts(as = "String"))]
    pub last_seen_at: Timestamp,
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    resolved_at: Option<Timestamp>,
    resolved_by: Option<i64>,
    #[serde(skip)]
    notified_at: Option<Timestamp>,
    #[serde(skip)]
    returned_at: Option<Timestamp>,
}

/// Whether an error group still needs someone.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssueState"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IssueState {
    /// Nobody resolved it, or it came back since.
    Open,
    /// Resolved, and it didn't come back.
    Resolved {
        /// When.
        #[cfg_attr(feature = "typescript", ts(as = "String"))]
        at: Timestamp,
        /// Who, by their key; none when it was resolved on the console.
        by: Option<i64>,
    },
}

impl Issue {
    /// Where it failed last: a method and route pattern, a job or a scheduled task.
    #[must_use]
    pub fn place(&self) -> String {
        match &self.method {
            Some(method) => format!("{method} {}", self.origin),
            None => self.origin.clone(),
        }
    }

    /// Whether it still needs someone.
    #[must_use]
    pub fn state(&self) -> IssueState {
        match self.resolved_at {
            Some(at) => IssueState::Resolved {
                at,
                by: self.resolved_by,
            },
            None => IssueState::Open,
        }
    }
}

/// Which error groups a list shows.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssueStatus"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    /// The ones that still need someone.
    #[default]
    Open,
    /// The resolved ones.
    Resolved,
    /// All of them.
    All,
}

/// What a list of error groups is narrowed to, as the URL's query asks.
#[laravel::query]
#[derive(Debug, Default)]
pub struct IssueFilter {
    /// Open, resolved or all; open unless asked.
    pub status: Option<IssueStatus>,
    /// Only the groups that fail there.
    pub kind: Option<IssueKind>,
    /// The page, from 1.
    #[validate(min_value(1))]
    pub page: Option<u64>,
}

/// A group with its failures by the hour over the last seven days, oldest first.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssueDetail"))]
#[derive(Debug, Serialize)]
pub struct IssueDetail {
    /// The group.
    pub issue: Issue,
    /// Whether it still needs someone.
    pub state: IssueState,
    /// Each hour it failed in, and how often.
    pub hours: Vec<IssueHour>,
}

/// How often a group failed in one hour.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorIssueHour"))]
#[derive(Debug, Serialize, FromRow)]
pub struct IssueHour {
    /// The start of the hour.
    #[cfg_attr(feature = "typescript", ts(as = "String"))]
    pub hour: Timestamp,
    /// How often.
    pub count: i64,
}

/// The error groups `filter` asks for, those that failed last first, 25 to a page.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn list<U: MonitorViewer>(viewer: &U, filter: &IssueFilter) -> laravel::Result<Paginator<Issue>> {
    allowed(viewer).await?;
    let mut query = Issue::query();
    query = match filter.status.unwrap_or_default() {
        IssueStatus::Open => query.filter(Issue::resolved_at.is_null()),
        IssueStatus::Resolved => query.filter(Issue::resolved_at.is_not_null()),
        IssueStatus::All => query,
    };
    if let Some(kind) = filter.kind {
        query = query.filter(Issue::kind.eq(kind));
    }
    query
        .order_by(Issue::last_seen_at.desc())
        .order_by(Issue::id.desc())
        .paginate(PER_PAGE)
        .page(filter.page)
        .await
}

/// The group `id` with its hourly history.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor or there is no such group; when the database fails.
pub async fn show<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<IssueDetail> {
    let issue = find(viewer, id).await?;
    let since = laravel::now().minus(HISTORY_HOURS.hours()).timestamp();
    let hours = db::table("monitor_issue_counts")
        .select(["hour", "count"])
        .filter(col("issue_id").eq(id) & col("hour").ge(since))
        .order_by(col("hour"))
        .get()
        .await?;
    Ok(IssueDetail {
        state: issue.state(),
        issue,
        hours,
    })
}

/// Marks the group `id` resolved by `viewer`; if it fails again, it is open again and announced again.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor or there is no such group; when the database fails.
pub async fn resolve<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<Issue> {
    let issue = find(viewer, id).await?;
    resolved(issue, Some(viewer.auth_id())).await
}

/// Opens the resolved group `id` again.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor or there is no such group; when the database fails.
pub async fn reopen<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<Issue> {
    let mut issue = find(viewer, id).await?;
    update!(issue {
        resolved_at: None,
        resolved_by: None
    })
    .await?;
    Ok(issue)
}

/// Marks `issue` resolved by `by`, nobody for the console.
/// Writes only the two columns, so that failures the tick counts meanwhile aren't overwritten.
pub(crate) async fn resolved(mut issue: Issue, by: Option<i64>) -> laravel::Result<Issue> {
    update!(issue {
        resolved_at: laravel::now().timestamp(),
        resolved_by: by
    })
    .await?;
    Ok(issue)
}

async fn find<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<Issue> {
    allowed(viewer).await?;
    Issue::query().find(id).await?.or_abort(404)
}
