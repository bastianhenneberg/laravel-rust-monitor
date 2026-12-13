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
use laravel::rate_limit::{self, Limit};
use laravel_rust_support::{ClientKey, same_hash, sha256_hex};
use serde::Serialize;

use crate::health::{self, Outside, Status};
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

/// The health endpoint: the application's health for a checker outside it, such as an uptime service.
///
/// It answers `application/health+json` (draft-inadarei-api-health-check): `200` while it passes or warns, `503` when
/// it fails. Mount it where the application chooses, outside the monitor's pages, as a checker has no session:
///
/// ```no_run
/// # fn mount(routing: &mut laravel::routing::Routing) {
/// routing.api(|route| {
///     route.get("/health", laravel_rust_monitor::http::health);
/// });
/// # }
/// ```
///
/// It is closed, answering `404`, until `MONITOR_HEALTH_TOKEN` is set, and then to every request that doesn't send that
/// key as its bearer token. The key must be at least 32 characters long, or the application doesn't start. Wrong keys
/// count per client (an IPv6 address by its `/64`); the right key is always let through. It answers whether the monitor
/// is switched on or off.
///
/// # Errors
///
/// `404` while it is closed to the request; `429` with `Retry-After` to a wrong key once the client sent ten within a
/// minute; when reading the monitor's tables fails.
pub async fn health(request: Request) -> laravel::Result<Response> {
    let config = laravel::config::config();
    let key = config.section::<Outside>().health_token().or_abort(404)?;
    let is_key = request
        .bearer_token()
        .is_some_and(|given| same_hash(&sha256_hex(key), &sha256_hex(given)));
    if !is_key {
        // Only wrong keys count: a neighbor in the same `/64` must not keep the checker's own key out.
        let failures = format!("monitor-health:{}", ClientKey::from(request.ip()));
        let failure_limit = Limit::per_minute(FAILED_HEALTH_CHECKS_PER_MINUTE);
        rate_limit::check(&failures, failure_limit).await??;
        rate_limit::hit(&failures, failure_limit).await?;
        return Err(laravel::abort(404));
    }
    let report = health::report().await?;
    let status = if report.status == Status::Fail { 503 } else { 200 };
    Ok(Json(report).with_status(status).with_headers([
        ("content-type", "application/health+json"),
        ("cache-control", "no-store"),
    ]))
}

/// Wrong keys a client may send the health endpoint within a minute.
const FAILED_HEALTH_CHECKS_PER_MINUTE: u32 = 10;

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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
            tabs: Links::of::<U>()?,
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
