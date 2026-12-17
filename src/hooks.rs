//! Where the monitor listens: a middleware at the front of the `web` and `api` groups for pages, the error handler's
//! reporters for failures of requests, the database's query listener, and the events of jobs and scheduled tasks.

use std::time::Instant;

use laravel::container::{Inject, Registrar};
use laravel::db::QueryInfo;
use laravel::event::Event;
use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::queue::events::{JobFailed, JobOutcome, JobProcessed};
use laravel::schedule::events::{
    ScheduledTaskFailed, ScheduledTaskFinished, ScheduledTaskSkipped, ScheduledTaskStarting,
};

use crate::heartbeat::{self, HEARTBEAT_JOB};
use crate::recorder::Place;
use crate::{Monitor, MonitorViewer, switch, writer};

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
    let (method, route) = (request.method().clone(), route.uri().to_owned());
    let started = Instant::now();

    let response = ROUTE.scope((method.clone(), route.clone()), next.run(request)).await;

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

fn job_processed(monitor: &Monitor, event: &Event<JobProcessed>) {
    if event.job.name == HEARTBEAT_JOB {
        return;
    }
    let failed = matches!(event.outcome, JobOutcome::Failed);
    monitor
        .recorder
        .record_job(&event.job.name, failed, *event.duration, laravel::now().timestamp());
}

fn job_failed(monitor: &Monitor, event: &Event<JobFailed>) {
    let place = Place::Job {
        name: event.job.name.clone(),
    };
    monitor
        .recorder
        .record_error(&event.error, place, laravel::now().timestamp());
}

fn task_failed(monitor: &Monitor, event: &Event<ScheduledTaskFailed>) {
    if let Some(error) = &event.result.error {
        let place = Place::Task {
            name: event.result.task.name.clone(),
        };
        monitor.recorder.record_error(error, place, laravel::now().timestamp());
    }
}

/// Counts each job that ran, and groups the failures of those that failed for good.
pub(crate) fn listen_to_jobs(app: &mut Registrar, monitor: &Monitor) {
    let processed = monitor.clone();
    app.events().listen(move |event: Event<JobProcessed>| {
        job_processed(&processed, &event);
        async {}
    });
    let failed = monitor.clone();
    app.events().listen(move |event: Event<JobFailed>| {
        job_failed(&failed, &event);
        async {}
    });
}

/// Takes each scheduled task that starts or is skipped as a sign of life, groups the failures, and writes what was
/// counted once a task is done: the scheduler's process has no tick of its own.
pub(crate) fn listen_to_tasks<U: MonitorViewer>(app: &mut Registrar, monitor: Monitor) {
    let starting = monitor.clone();
    app.events().listen(move |event: Event<ScheduledTaskStarting>| {
        let monitor = starting.clone();
        writer::logged_in_own_task(move || task_started(monitor, event))
    });
    let skipped = monitor.clone();
    app.events().listen(move |event: Event<ScheduledTaskSkipped>| {
        let monitor = skipped.clone();
        writer::logged_in_own_task(move || async move { heartbeat::seen(&monitor, &event.task, false).await })
    });
    app.events().listen(|event: Event<ScheduledTaskFinished>| async move {
        if event.result.error.is_none() {
            writer::logged_in_own_task(writer::flush::<U>).await;
        }
    });
    let failing = monitor;
    app.events().listen(move |event: Event<ScheduledTaskFailed>| {
        task_failed(&failing, &event);
        let monitor = failing.clone();
        writer::logged_in_own_task(move || async move {
            writer::logged(heartbeat::seen(&monitor, &event.result.task, false).await);
            writer::flush::<U>().await
        })
    });
}

/// A scheduled task started, so it and the scheduler are alive. Ticks don't run in the scheduler: it reads the switch
/// before each task, and writes after it.
async fn task_started(monitor: Monitor, event: Event<ScheduledTaskStarting>) -> laravel::Result<()> {
    writer::logged(switch::follow_switch().await);
    heartbeat::seen(&monitor, &event.task, true).await
}
