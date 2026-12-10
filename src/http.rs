//! The monitor's routes: the front page, error groups, routes, queries, jobs and signs of life.
//!
//! Each one asks the application through [`MonitorViewer::may_monitor`] first and answers `404` to someone who may not
//! look.
//!
//! A client that asks for JSON gets JSON. Without the `ui` feature every client gets JSON. With it, a browser gets the
//! page, and after a change, such as resolving a group, the page it came from with `flash.toast`, such as
//! `{ "type": "success", "message": "monitor.issue.resolved" }`: a key of the package's own wording.

use std::marker::PhantomData;

use laravel::http::{Middleware, Next};
#[cfg(feature = "ui")]
use laravel::inertia;
use laravel::pagination::Paginator;
use laravel::prelude::*;
use serde::Serialize;

use crate::heartbeat::{self, Heartbeat};
use crate::issue::{self, Issue, IssueFilter, IssueKind, IssueState, IssueStatus};
use crate::report::{self, Direction, Period, ReportFilter, TimingSort};
use crate::viewer::{MonitorViewer, allowed};

/// Lets only someone who may look at the monitor through, before a route reads its input: `404` for everyone else.
/// Behind the framework's `Authenticate`, which sends a guest to the login.
pub(crate) struct MayMonitor<U>(PhantomData<fn() -> U>);

impl<U> MayMonitor<U> {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

impl<U: MonitorViewer> Middleware for MayMonitor<U> {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let viewer = request.user::<U>().await?.or_abort(404)?;
        allowed(&viewer).await?;
        Ok(next.run(request).await)
    }
}

/// `GET /monitor`: the front page.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn overview<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
    request: Request,
) -> laravel::Result<Response> {
    let overview = report::overview(&*viewer, filter.period.unwrap_or_default()).await?;
    answer(&request, "vendor/monitor/Overview", overview, |overview| {
        Ok(OverviewPage {
            overview,
            links: Links::of::<U>()?,
        })
    })
}

/// `GET /monitor/issues`: the error groups, open ones unless asked otherwise.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a page beyond the last.
pub async fn issues<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<IssueFilter>,
    request: Request,
) -> laravel::Result<Response> {
    let found = issue::list(&*viewer, &filter).await?.with_query_string();
    answer(&request, "vendor/monitor/Issues", found, |found| {
        let (pages, issues) = Pages::of(found);
        Ok(IssuesPage {
            issues: listed::<U>(issues)?,
            pages,
            query: IssuesAsked {
                status: filter.status.unwrap_or_default(),
                kind: filter.kind,
            },
            statuses: [IssueStatus::Open, IssueStatus::Resolved, IssueStatus::All],
            kinds: [IssueKind::Request, IssueKind::Job, IssueKind::Task],
            links: Links::of::<U>()?,
        })
    })
}

/// `GET /monitor/issues/{issue}`: one group with its hourly history.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn issue<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let detail = issue::show(&*viewer, id).await?;
    answer(&request, "vendor/monitor/Issue", detail, |detail| {
        Ok(IssuePage {
            place: detail.issue.place(),
            resolution: route!(resolve::<U>, id)?,
            issue: detail.issue,
            state: detail.state,
            hours: detail.hours,
            links: Links::of::<U>()?,
        })
    })
}

/// `POST /monitor/issues/{issue}/resolution`: the group is resolved by the person asking.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn resolve<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let issue = issue::resolve(&*viewer, id).await?;
    changed(&request, issue, "monitor.issue.resolved")
}

/// `DELETE /monitor/issues/{issue}/resolution`: the group is open again.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn reopen<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let issue = issue::reopen(&*viewer, id).await?;
    changed(&request, issue, "monitor.issue.reopened")
}

/// `GET /monitor/routes`: the routes with their percentiles.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn routes<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
    request: Request,
) -> laravel::Result<Response> {
    let routes = report::routes(&*viewer, &filter).await?;
    answer(&request, "vendor/monitor/Routes", routes, |routes| {
        Ok(RoutesPage {
            routes,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        })
    })
}

/// `GET /monitor/queries`: the slow queries.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn queries<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
    request: Request,
) -> laravel::Result<Response> {
    let queries = report::queries(&*viewer, filter.period.unwrap_or_default()).await?;
    answer(&request, "vendor/monitor/Queries", queries, |queries| {
        Ok(QueriesPage {
            queries,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        })
    })
}

/// `GET /monitor/jobs`: the jobs with their percentiles, and the groups of failed jobs.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn jobs<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
    request: Request,
) -> laravel::Result<Response> {
    let report = report::jobs(&*viewer, &filter).await?;
    answer(&request, "vendor/monitor/Jobs", report, |report| {
        Ok(JobsPage {
            jobs: report.jobs,
            failing: listed::<U>(report.failing)?,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        })
    })
}

/// `GET /monitor/heartbeats`: the signs of life of the scheduler, the watched queues and the scheduled tasks.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn heartbeats<U: MonitorViewer>(viewer: Authenticated<U>, request: Request) -> laravel::Result<Response> {
    let heartbeats = heartbeat::list(&*viewer).await?;
    answer(&request, "vendor/monitor/Heartbeats", heartbeats, |heartbeats| {
        Ok(HeartbeatsPage {
            heartbeats: heartbeats
                .into_iter()
                .map(|heartbeat| {
                    Ok(ListedHeartbeat {
                        forget: heartbeat
                            .forgettable
                            .then(|| route!(forget_heartbeat::<U>, heartbeat.id))
                            .transpose()?,
                        heartbeat,
                    })
                })
                .collect::<laravel::Result<_>>()?,
            links: Links::of::<U>()?,
        })
    })
}

/// `DELETE /monitor/heartbeats/{heartbeat}`: the sign of life is no longer watched, until it comes again.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a sign of life that isn't there.
pub async fn forget_heartbeat<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let heartbeat = heartbeat::forget(&*viewer, id).await?;
    changed(&request, heartbeat, "monitor.heartbeat.forgotten")
}

/// `data` as JSON to a client that asks for it, otherwise the page `component` with what `page` makes of `data`.
#[cfg_attr(
    not(feature = "ui"),
    expect(clippy::unnecessary_wraps, reason = "only making the page can fail")
)]
fn answer<T: Serialize, P: Serialize>(
    request: &Request,
    component: &'static str,
    data: T,
    page: impl FnOnce(T) -> laravel::Result<P>,
) -> laravel::Result<Response> {
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        return Ok(inertia::render(component, page(data)?).into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = (request, component, page);
    Ok(Json(data).into_response())
}

/// What changed as JSON to a client that asks for it, otherwise back to the page with `toast`.
#[cfg_attr(
    not(feature = "ui"),
    expect(clippy::unnecessary_wraps, reason = "only the toast can fail")
)]
fn changed(request: &Request, changed: impl Serialize, toast: &'static str) -> laravel::Result<Response> {
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        inertia::flash(
            "toast",
            crate::ui::Toast {
                r#type: "success",
                message: toast,
            },
        )?;
        return Ok(Redirect::back().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = (request, toast);
    Ok(Json(changed).into_response())
}

/// The monitor's pages, for the tabs between them.
#[derive(Serialize)]
struct Links {
    overview: String,
    issues: String,
    routes: String,
    queries: String,
    jobs: String,
    heartbeats: String,
}

impl Links {
    fn of<U: MonitorViewer>() -> laravel::Result<Self> {
        Ok(Self {
            overview: route!(overview::<U>)?,
            issues: route!(issues::<U>)?,
            routes: route!(routes::<U>)?,
            queries: route!(queries::<U>)?,
            jobs: route!(jobs::<U>)?,
            heartbeats: route!(heartbeats::<U>)?,
        })
    }
}

/// A group in a list, with where it failed and the link to it.
#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    issue: Issue,
    place: String,
    href: String,
}

fn listed<U: MonitorViewer>(issues: Vec<Issue>) -> laravel::Result<Vec<Listed>> {
    issues
        .into_iter()
        .map(|issue| {
            Ok(Listed {
                place: issue.place(),
                href: route!(self::issue::<U>, issue.id)?,
                issue,
            })
        })
        .collect()
}

/// One page of a list, with the links to its neighbours.
#[derive(Serialize)]
struct Pages {
    current: u64,
    last: u64,
    total: u64,
    previous: Option<String>,
    next: Option<String>,
}

impl Pages {
    fn of<T>(found: Paginator<T>) -> (Self, Vec<T>) {
        let pages = Pages {
            current: found.current_page(),
            last: found.last_page(),
            total: found.total(),
            previous: found.previous_page_url(),
            next: found.next_page_url(),
        };
        (pages, found.into_items())
    }
}

#[derive(Serialize)]
struct OverviewPage {
    overview: report::Overview,
    links: Links,
}

#[derive(Serialize)]
struct IssuesPage {
    issues: Vec<Listed>,
    pages: Pages,
    query: IssuesAsked,
    statuses: [IssueStatus; 3],
    kinds: [IssueKind; 3],
    links: Links,
}

#[derive(Serialize)]
struct IssuesAsked {
    status: IssueStatus,
    kind: Option<IssueKind>,
}

#[derive(Serialize)]
struct IssuePage {
    issue: Issue,
    place: String,
    state: IssueState,
    hours: Vec<issue::IssueHour>,
    /// Where the group is resolved, with `POST`, and opened again, with `DELETE`.
    resolution: String,
    links: Links,
}

#[derive(Serialize)]
struct RoutesPage {
    routes: Vec<report::TimingSummary>,
    query: ReportAsked,
    links: Links,
}

#[derive(Serialize)]
struct QueriesPage {
    queries: Vec<report::QuerySummary>,
    query: ReportAsked,
    links: Links,
}

#[derive(Serialize)]
struct JobsPage {
    jobs: Vec<report::TimingSummary>,
    failing: Vec<Listed>,
    query: ReportAsked,
    links: Links,
}

#[derive(Serialize)]
struct HeartbeatsPage {
    heartbeats: Vec<ListedHeartbeat>,
    links: Links,
}

/// A sign of life in the list, with where it is no longer watched, with `DELETE`, where that stops watching it.
#[derive(Serialize)]
struct ListedHeartbeat {
    #[serde(flatten)]
    heartbeat: Heartbeat,
    forget: Option<String>,
}

/// What a report was asked for, with the defaults filled in.
#[derive(Serialize)]
struct ReportAsked {
    period: Period,
    sort: TimingSort,
    direction: Direction,
}

impl From<&ReportFilter> for ReportAsked {
    fn from(filter: &ReportFilter) -> Self {
        Self {
            period: filter.period.unwrap_or_default(),
            sort: filter.sort.unwrap_or_default(),
            direction: filter.direction.unwrap_or_default(),
        }
    }
}
