//! The tick that writes what a process counted: error groups add up across processes, the time buckets of each process
//! are its own rows and are overwritten with their totals.

use std::collections::HashMap;
use std::time::Duration;

use laravel::db::{self, col, values};
use laravel::time::Timestamp;

use laravel::mail::Address;

use crate::Monitor;
use crate::alert;
use crate::recorder::{Fingerprint, Occurrences, Place, Timing, Window};
use crate::switch;
use crate::viewer::MonitorViewer;

/// Follows the stored switch, writes the window and forgets what was written, then mails about new error groups. A
/// failed write keeps the window for the next tick.
pub(crate) async fn tick<U: MonitorViewer>() -> laravel::Result<()>
where
    for<'a> Address: From<&'a U>,
{
    switch::follow_switch().await?;
    let monitor = laravel::resolve::<Monitor>().await?;
    let window = monitor.recorder.snapshot();
    write(&monitor, &window).await?;
    monitor.recorder.forget(&window);
    alert::announce::<U>(&monitor, &window.issues).await
}

async fn write(monitor: &Monitor, window: &Window) -> laravel::Result<()> {
    write_issues(&window.issues).await?;
    write_timings(monitor, window).await?;
    write_queries(monitor, window).await
}

async fn write_issues(issues: &HashMap<Fingerprint, Occurrences>) -> laravel::Result<()> {
    if issues.is_empty() {
        return Ok(());
    }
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
                last_seen_at: db::excluded("last_seen_at"),
                code_location: db::excluded("code_location"),
                message: db::excluded("message"),
                method: db::excluded("method"),
                origin: db::excluded("origin"),
                // A resolved group that comes back is open again, and to be announced again.
                resolved_at: db::raw!("null"),
                resolved_by: db::raw!("null"),
                notified_at: db::raw!("case when monitor_issues.resolved_at is null then monitor_issues.notified_at end"),
            },
        )
        .await?;

    let fingerprints: Vec<String> = issues.keys().map(|fingerprint| fingerprint.to_hex()).collect();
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
