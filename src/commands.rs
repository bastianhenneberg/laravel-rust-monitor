//! The monitor's console commands.

use std::time::Duration;

use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::db::{self, Condition, col};
use laravel::time::Timestamp;

use crate::Monitor;
use crate::compaction;
use crate::heartbeat::HeartbeatKind;
use crate::issue::{self, Issue, IssueRecord};
use crate::switch;
use crate::writer;

/// How many rows one delete removes, so that pruning a big table never holds a long lock.
const PRUNE_BATCH: u64 = 1000;

/// Switch the monitor on in every process: it counts and mails from its next tick on, within seconds.
#[command("monitor:enable")]
pub async fn enable(console: &mut Console) -> laravel::Result<()> {
    switch::activate().await?;
    console.success("The monitor is on.");
    Ok(())
}

/// Switch the monitor off in every process: it counts and mails nothing; what it stored stays.
#[command("monitor:disable")]
pub async fn disable(console: &mut Console) -> laravel::Result<()> {
    switch::deactivate().await?;
    console.success("The monitor is off.");
    Ok(())
}

/// List the open error groups, those that failed last first.
#[command("monitor:issues")]
pub async fn issues(
    /// How many to show.
    #[arg(long, default_value_t = 25)]
    limit: u64,
    console: &mut Console,
) -> laravel::Result<()> {
    let open: Vec<Issue> = IssueRecord::query()
        .filter(IssueRecord::resolved_at.is_null())
        .order_by(IssueRecord::last_seen_at.desc())
        .limit(limit)
        .get()
        .await?
        .into_iter()
        .map(Issue::from)
        .collect();
    console.table(
        ["Id", "Last", "Times", "Where", "Error", "Code"],
        open.iter().map(|issue| {
            [
                issue.id.to_string(),
                issue.last_seen_at.to_string(),
                issue.occurrences.to_string(),
                issue.place(),
                issue.exception_type.clone(),
                issue.code_location.clone().unwrap_or_default(),
            ]
        }),
    );
    Ok(())
}

/// Mark an error group resolved; if it fails again, it is open again and announced again.
#[command("monitor:resolve")]
pub async fn resolve(
    /// The group's id, as `monitor:issues` lists it.
    id: i64,
    console: &mut Console,
) -> laravel::Result<()> {
    let Some(found) = IssueRecord::query().find(id).await? else {
        console.error(format!("There is no error group {id}."));
        return Ok(());
    };
    issue::resolved(found, None).await?;
    console.success(format!("Error group {id} is resolved."));
    Ok(())
}

/// Merge the time buckets of every hour that ended more than an hour ago into one row for each route and job, so
/// that reports over days and weeks stay fast. Scheduled hourly by the monitor.
#[command("monitor:compact")]
pub async fn compact(console: &mut Console) -> laravel::Result<()> {
    let compacted = writer::in_own_task(compaction::compact_closed_hours).await?;
    console.success(format!("Compacted {compacted} time buckets."));
    Ok(())
}

/// Delete measurements, error history and tasks not seen past the time the monitor keeps them. Scheduled daily by the
/// monitor.
#[command("monitor:prune")]
pub async fn prune(console: &mut Console, monitor: Inject<Monitor>) -> laravel::Result<()> {
    let settings = monitor.recorder.settings();
    let (measurements, history) = (settings.keep_measurements, settings.keep_history);
    let deleted = writer::in_own_task(move || prune_old(measurements, history)).await?;
    console.success(format!("Deleted {deleted} old rows."));
    Ok(())
}

/// Time buckets and slow queries older than `measurements`, hourly counts older than `history`, resolved error
/// groups not seen for `history`, and scheduled tasks not seen for `history`, as the schedule no longer has them; open
/// groups stay until someone resolves them.
pub(crate) async fn prune_old(measurements: Duration, history: Duration) -> laravel::Result<u64> {
    let measured = before(measurements)?;
    let seen = before(history)?;
    let mut deleted = 0;
    deleted += delete_in_batches("monitor_timings", "bucket", measured, None).await?;
    deleted += delete_in_batches("monitor_queries", "bucket", measured, None).await?;
    deleted += delete_in_batches("monitor_issue_counts", "hour", seen, None).await?;
    deleted += delete_in_batches(
        "monitor_issues",
        "last_seen_at",
        seen,
        Some(col("resolved_at").is_not_null()),
    )
    .await?;
    deleted += delete_in_batches(
        "monitor_heartbeats",
        "last_seen_at",
        seen,
        Some(col("kind").eq(HeartbeatKind::Task)),
    )
    .await?;
    Ok(deleted)
}

fn before(age: Duration) -> laravel::Result<Timestamp> {
    Ok(laravel::now().timestamp().checked_sub(age)?)
}

/// Deletes the rows whose `column` lies before `cutoff`, oldest first, about [`PRUNE_BATCH`] at a time: each batch
/// ends at the time of the batch's last row, which works on every database, as a delete with a limit doesn't.
async fn delete_in_batches(
    table: &str,
    column: &str,
    cutoff: Timestamp,
    also: Option<Condition>,
) -> laravel::Result<u64> {
    let old = || match &also {
        Some(also) => col(column).lt(cutoff) & also.clone(),
        None => col(column).lt(cutoff),
    };
    let mut deleted = 0;
    loop {
        let last: Option<Timestamp> = db::table(table)
            .filter(old())
            .order_by(col(column))
            .offset(PRUNE_BATCH - 1)
            .value(column)
            .await?;
        let batch = match last {
            Some(last) => old() & col(column).le(last),
            None => old(),
        };
        deleted += db::table(table).filter(batch).delete().await?;
        if last.is_none() {
            return Ok(deleted);
        }
    }
}
