//! Where the monitor listens: a middleware at the front of the `web` and `api` groups for pages, the error handler's
//! reporters for failures of requests, the database's query listener, and the events of jobs and scheduled tasks.

use std::time::Instant;

use laravel::container::Inject;
use laravel::db::QueryInfo;
use laravel::event::Event;
use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::queue::events::{JobFailed, JobOutcome, JobProcessed};
use laravel::schedule::events::ScheduledTaskFailed;

use crate::Monitor;
use crate::recorder::Place;

tokio::task_local! {
    /// The method and route of the request being handled, for the error reporter. Unlike a context value it stays
    /// with the request's own task: a job the request dispatches doesn't fail under the request's route.
    static ROUTE: (Method, String);
}

/// Measures each request that matched a route, from the start of its group's middleware to its response.
#[middleware]
pub(crate) async fn record_requests(monitor: Inject<Monitor>, request: Request, next: Next) -> Response {
    let Some(route) = request.current_route().filter(|_| monitor.recorder.is_on()) else {
        return next.run(request).await;
    };
    let place = (request.method().clone(), route.uri().to_owned());
    let started = Instant::now();

    let (response, (method, route)) = ROUTE
        .scope(place, async {
            let response = next.run(request).await;
            (response, ROUTE.with(Clone::clone))
        })
        .await;

    let status = response.status().as_u16();
    monitor
        .recorder
        .record_request(&method, &route, status, started.elapsed(), laravel::now().timestamp());
    response
}

/// Counts a request's server failure under its route. Failures of jobs and scheduled tasks reach the error handler,
/// too, but are counted from their own events, which name the job or task and fire once a job has failed for good.
pub(crate) fn report(monitor: &Monitor, error: &laravel::Error) {
    if !monitor.recorder.is_on() {
        return;
    }
    if let Ok(place) = ROUTE.try_with(|(method, route)| Place::Request {
        method: method.to_string(),
        route: route.clone(),
    }) {
        monitor.recorder.record_error(error, place, laravel::now().timestamp());
    }
}

pub(crate) fn query(monitor: &Monitor, query: &QueryInfo) {
    monitor.recorder.record_query(query, laravel::now().timestamp());
}

pub(crate) fn job_processed(monitor: &Monitor, event: &Event<JobProcessed>) {
    let failed = matches!(event.outcome, JobOutcome::Failed);
    monitor
        .recorder
        .record_job(&event.job.name, failed, *event.duration, laravel::now().timestamp());
}

pub(crate) fn job_failed(monitor: &Monitor, event: &Event<JobFailed>) {
    let place = Place::Job {
        name: event.job.name.clone(),
    };
    monitor
        .recorder
        .record_error(&event.error, place, laravel::now().timestamp());
}

pub(crate) fn task_failed(monitor: &Monitor, event: &Event<ScheduledTaskFailed>) {
    if let Some(error) = &event.result.error {
        let place = Place::Task {
            name: event.result.task.name.clone(),
        };
        monitor.recorder.record_error(error, place, laravel::now().timestamp());
    }
}
