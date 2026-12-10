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
use laravel::prelude::*;
use serde::Serialize;

use crate::heartbeat;
use crate::issue::{self, IssueFilter};
#[cfg(feature = "ui")]
use crate::issue::{IssueKind, IssueStatus};
use crate::report::{self, ReportFilter};
use crate::viewer::{MonitorViewer, allowed};

#[cfg(feature = "ui")]
mod pages;
#[cfg(feature = "ui")]
use pages::{
    HeartbeatsPage, IssuePage, IssuesAsked, IssuesPage, JobsPage, Links, ListedHeartbeat, OverviewPage, Pages,
    QueriesPage, ReportAsked, RoutesPage, listed,
};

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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = OverviewPage {
            overview,
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(overview).into_response())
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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let (pages, issues) = Pages::of(found);
        let page = IssuesPage {
            issues: listed::<U>(issues)?,
            pages,
            query: IssuesAsked {
                status: filter.status.unwrap_or_default(),
                kind: filter.kind,
            },
            statuses: [IssueStatus::Open, IssueStatus::Resolved, IssueStatus::All],
            kinds: [IssueKind::Request, IssueKind::Job, IssueKind::Task],
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(found).into_response())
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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = IssuePage {
            place: detail.issue.place(),
            resolution: route!(resolve::<U>, id)?,
            issue: detail.issue,
            state: detail.state,
            hours: detail.hours,
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(detail).into_response())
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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = RoutesPage {
            routes,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(routes).into_response())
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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = QueriesPage {
            queries,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(queries).into_response())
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
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = JobsPage {
            jobs: report.jobs,
            failing: listed::<U>(report.failing)?,
            query: ReportAsked::from(&filter),
            links: Links::of::<U>()?,
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(report).into_response())
}

/// `GET /monitor/heartbeats`: the signs of life of the scheduler, the watched queues and the scheduled tasks.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn heartbeats<U: MonitorViewer>(viewer: Authenticated<U>, request: Request) -> laravel::Result<Response> {
    let heartbeats = heartbeat::list(&*viewer).await?;
    #[cfg(feature = "ui")]
    if !request.wants_json() {
        let page = HeartbeatsPage {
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
        };
        return Ok(page.render().into_response());
    }
    #[cfg(not(feature = "ui"))]
    let _ = request;
    Ok(Json(heartbeats).into_response())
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
