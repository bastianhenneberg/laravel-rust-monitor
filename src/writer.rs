//! The tick that writes what a process counted: error groups add up across processes, the time buckets of each process
//! are its own rows and are overwritten with their totals.

use std::collections::HashMap;
use std::time::Duration;

use laravel::db::{self, Driver, col, values};
use laravel::time::Timestamp;

use crate::Monitor;
use crate::alert;
use crate::heartbeat;
use crate::recorder::{Fingerprint, Occurrences, Place, Timing, Window};
use crate::switch;
use crate::viewer::MonitorViewer;

/// Follows the stored switch, looks for late signs of life once a minute, then writes what was counted.
pub(crate) async fn tick<U: MonitorViewer>() -> laravel::Result<()> {
    switch::follow_switch().await?;
    let monitor = laravel::resolve::<Monitor>().await?;
    if monitor.recorder.is_on() {
        // A failing check, such as before `laravel migrate` created its table, mustn't keep the errors from being
        // written.
        logged(heartbeat::check(&monitor).await);
    }
    flush::<U>().await
}

/// Logs what went wrong where the monitor works inside someone else's run, such as the scheduler's, which it mustn't
/// fail.
pub(crate) fn logged(result: laravel::Result<()>) {
    if let Err(error) = result {
        tracing::warn!(%error, "The monitor couldn't write what it counted.");
    }
}

/// Starts `work` in a task of its own, which begins at the foot of a thread's stack instead of deep in the scheduler's
/// frames, and waits for it. In a debug build of laravel-rust 0.4 those take most of the 2 MiB of a runtime's or a
/// test's thread, and the monitor's writes, its mails, pruning, compacting and a job the `sync` queue runs at once went
/// past it. The work's future is made and boxed only in the new task: made here, it would take a frame of its size on
/// the deep stack first.
pub(crate) async fn in_own_task<T, Work>(work: impl FnOnce() -> Work + Send + 'static) -> laravel::Result<T>
where
    T: Send + 'static,
    Work: Future<Output = laravel::Result<T>> + Send + 'static,
{
    laravel::task::spawn(async move { Box::pin(work()).await }).await?
}

/// [`in_own_task`], with what went wrong [`logged`].
pub(crate) async fn logged_in_own_task<Work>(work: impl FnOnce() -> Work + Send + 'static)
where
    Work: Future<Output = laravel::Result<()>> + Send + 'static,
{
    logged(in_own_task(work).await);
}

/// Writes what was counted, then mails about new error groups.
pub(crate) async fn flush<U: MonitorViewer>() -> laravel::Result<()> {
    let monitor = laravel::resolve::<Monitor>().await?;
    let written = write(&monitor).await?;
    alert::announce::<U>(&monitor, &written.issues).await
}

/// Writes the window in one transaction and forgets what was written: a failed write changes nothing and keeps the
/// window for the next one. One write at a time in a process.
pub(crate) async fn write(monitor: &Monitor) -> laravel::Result<Window> {
    let _writing = monitor.writing.lock().await;
    let window = monitor.recorder.snapshot();
    db::transaction(async |tx| {
        write_issues(tx.driver(), &window.issues).await?;
        write_timings(monitor, &window).await?;
        write_queries(monitor, &window).await
    })
    .await?;
    monitor.recorder.forget(&window, laravel::now().timestamp());
    // Written is written: what fails after the commit is logged, so that the caller, such as the scheduler's return,
    // goes on.
    logged(heartbeat::settle_returned(&window.issues).await);
    if window.overflow > 0 {
        tracing::warn!(
            dropped = window.overflow,
            "The monitor kept no more slow queries or error groups in this window than its limit."
        );
    }
    Ok(window)
}

/// Writes the error groups of a window, adding to the occurrences of those already stored, then counts their hours.
async fn write_issues(driver: Driver, issues: &HashMap<Fingerprint, Occurrences>) -> laravel::Result<()> {
    if issues.is_empty() {
        return Ok(());
    }
    let now = laravel::now().timestamp();
    let rows: Vec<_> = issues
        .iter()
        .map(|(fingerprint, issue)| {
            let (kind, method, origin) = match &issue.place {
                Place::Request { method, route } => ("request", Some(method.as_str()), route.as_str()),
                Place::Job { name } => ("job", None, name.as_str()),
                Place::Task { name } => ("task", None, name.as_str()),
            };
            values! {
                kind: kind,
                fingerprint: fingerprint.to_hex(),
                exception_type: issue.exception_type.as_str(),
                code_location: issue.location.as_deref(),
                message: issue.message.as_str(),
                method: method,
                origin: origin,
                occurrences: count(issue.count),
                first_seen_at: issue.first_at,
                last_seen_at: issue.last_at,
            }
        })
        .collect();
    db::table("monitor_issues")
        .upsert(
            rows,
            ["fingerprint"],
            values! {
                occurrences: col("monitor_issues.occurrences") + db::excluded("occurrences"),
                last_seen_at: later_last_seen(driver),
                code_location: db::excluded("code_location"),
                message: db::excluded("message"),
                method: db::excluded("method"),
                origin: db::excluded("origin"),
                // A resolved group that comes back is open again, and to be announced again as back. MySQL assigns
                // from left to right with the new values, so these read `resolved_at` before it is cleared.
                returned_at: db::raw!("case when monitor_issues.resolved_at is null then monitor_issues.returned_at else {now} end"),
                notified_at: db::raw!("case when monitor_issues.resolved_at is null then monitor_issues.notified_at end"),
                resolved_at: db::raw!("null"),
                resolved_by: db::raw!("null"),
            },
        )
        .await?;
    count_hours(issues).await
}

/// Adds each group's occurrences to the count of the hour it failed last in.
async fn count_hours(issues: &HashMap<Fingerprint, Occurrences>) -> laravel::Result<()> {
    let fingerprints: Vec<String> = issues.keys().map(Fingerprint::to_hex).collect();
    let ids: Vec<(i64, String)> = db::table("monitor_issues")
        .select(["id", "fingerprint"])
        .filter(col("fingerprint").is_in(fingerprints))
        .get::<(i64, String)>()
        .await?;
    let by_fingerprint: HashMap<String, i64> = ids.into_iter().map(|(id, fingerprint)| (fingerprint, id)).collect();
    let counts: Vec<_> = issues
        .iter()
        .filter_map(|(fingerprint, issue)| {
            let id = by_fingerprint.get(&fingerprint.to_hex())?;
            Some(values! { issue_id: *id, hour: hour_of(issue.last_at), count: count(issue.count) })
        })
        .collect();
    if counts.is_empty() {
        return Ok(());
    }
    db::table("monitor_issue_counts")
        .upsert(
            counts,
            ["issue_id", "hour"],
            values! { count: col("monitor_issue_counts.count") + db::excluded("count") },
        )
        .await?;
    Ok(())
}

/// The later of the stored and the incoming `last_seen_at`, as a process may write an older window after another wrote
/// a newer one.
fn later_last_seen(driver: Driver) -> db::Raw {
    match driver {
        Driver::Sqlite => db::raw!("max(monitor_issues.last_seen_at, excluded.last_seen_at)"),
        Driver::MariaDb => db::raw!("greatest(monitor_issues.last_seen_at, values(last_seen_at))"),
        _ => db::raw!("greatest(monitor_issues.last_seen_at, excluded.last_seen_at)"),
    }
}

async fn write_timings(monitor: &Monitor, window: &Window) -> laravel::Result<()> {
    let mut rows = Vec::new();
    for (bucket, stats) in &window.buckets {
        let bucket = Timestamp::from_second(*bucket)?;
        for (method, routes) in &stats.requests {
            for (route, timing) in routes {
                rows.push(timing_row(
                    "request",
                    format!("{method} {route}"),
                    bucket,
                    monitor,
                    timing,
                ));
            }
        }
        for (job, timing) in &stats.jobs {
            rows.push(timing_row("job", job.clone(), bucket, monitor, timing));
        }
    }
    for chunk in rows.chunks(500) {
        db::table("monitor_timings")
            .upsert(
                chunk.to_vec(),
                ["kind", "name", "bucket", "instance"],
                ["count", "failures", "slow", "total_us", "max_us", "histogram"],
            )
            .await?;
    }
    Ok(())
}

fn timing_row(kind: &str, name: String, bucket: Timestamp, monitor: &Monitor, timing: &Timing) -> db::Values {
    values! {
        kind: kind,
        name: name,
        bucket: bucket,
        instance: monitor.instance,
        count: count(timing.count),
        failures: count(timing.failures),
        slow: count(timing.slow),
        total_us: micros(timing.total),
        max_us: micros(timing.max),
        histogram: timing.histogram.encode(),
    }
}

async fn write_queries(monitor: &Monitor, window: &Window) -> laravel::Result<()> {
    let mut rows = Vec::new();
    for (bucket, stats) in &window.buckets {
        let bucket = Timestamp::from_second(*bucket)?;
        for (fingerprint, query) in &stats.queries {
            rows.push(values! {
                fingerprint: fingerprint.to_hex(),
                bucket: bucket,
                instance: monitor.instance,
                connection: query.connection.as_str(),
                sql: query.sql.as_str(),
                code_location: query.location.as_str(),
                count: count(query.count),
                total_us: micros(query.total),
                max_us: micros(query.max),
            });
        }
    }
    for chunk in rows.chunks(500) {
        db::table("monitor_queries")
            .upsert(
                chunk.to_vec(),
                ["fingerprint", "bucket", "instance"],
                ["code_location", "count", "total_us", "max_us"],
            )
            .await?;
    }
    Ok(())
}

fn hour_of(at: Timestamp) -> Timestamp {
    let second = at.as_second();
    Timestamp::from_second(second - second.rem_euclid(3600)).unwrap_or(at)
}

fn count(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn micros(duration: Duration) -> i64 {
    i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
}
