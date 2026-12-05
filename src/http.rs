//! The monitor's routes: the front page, error groups, routes, queries and jobs, answered as JSON. Each one asks the
//! application through [`MonitorViewer::may_monitor`] first and answers `404` to someone who may not look.

use std::marker::PhantomData;

use laravel::http::{Middleware, Next};
use laravel::prelude::*;

use crate::issue::{self, Issue, IssueDetail, IssueFilter};
use crate::report::{self, JobsReport, Overview, QuerySummary, ReportFilter, TimingSummary};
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
) -> laravel::Result<Json<Overview>> {
    Ok(Json(
        report::overview(&*viewer, filter.period.unwrap_or_default()).await?,
    ))
}

/// `GET /monitor/issues`: the error groups, open ones unless asked otherwise.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a page beyond the last.
pub async fn issues<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<IssueFilter>,
) -> laravel::Result<Json<laravel::pagination::Paginator<Issue>>> {
    Ok(Json(issue::list(&*viewer, &filter).await?))
}

/// `GET /monitor/issues/{issue}`: one group with its hourly history.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn issue<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
) -> laravel::Result<Json<IssueDetail>> {
    Ok(Json(issue::show(&*viewer, id).await?))
}

/// `POST /monitor/issues/{issue}/resolution`: the group is resolved by the person asking.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn resolve<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
) -> laravel::Result<Json<Issue>> {
    Ok(Json(issue::resolve(&*viewer, id).await?))
}

/// `DELETE /monitor/issues/{issue}/resolution`: the group is open again.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor, and for a group that isn't there.
pub async fn reopen<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Params(id): Params<i64>,
) -> laravel::Result<Json<Issue>> {
    Ok(Json(issue::reopen(&*viewer, id).await?))
}

/// `GET /monitor/routes`: the routes with their percentiles.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn routes<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
) -> laravel::Result<Json<Vec<TimingSummary>>> {
    Ok(Json(report::routes(&*viewer, &filter).await?))
}

/// `GET /monitor/queries`: the slow queries.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn queries<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
) -> laravel::Result<Json<Vec<QuerySummary>>> {
    Ok(Json(
        report::queries(&*viewer, filter.period.unwrap_or_default()).await?,
    ))
}

/// `GET /monitor/jobs`: the jobs with their percentiles, and the groups of failed jobs.
///
/// # Errors
///
/// `404` to someone who may not look at the monitor.
pub async fn jobs<U: MonitorViewer>(
    viewer: Authenticated<U>,
    Query(filter): Query<ReportFilter>,
) -> laravel::Result<Json<JobsReport>> {
    Ok(Json(report::jobs(&*viewer, &filter).await?))
}
