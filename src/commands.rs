//! The monitor's console commands.

use std::time::Duration;

use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::db::{self, Condition, col};
use laravel::time::Timestamp;

use crate::Monitor;

/// How many rows one delete removes, so that pruning a big table never holds a long lock.
const PRUNE_BATCH: u64 = 1000;

/// Delete measurements and error history past the time the monitor keeps them. Scheduled daily by the monitor.
#[command("monitor:prune")]
pub async fn prune(console: &mut Console, monitor: Inject<Monitor>) -> laravel::Result<()> {
    let settings = monitor.recorder.settings();
    let deleted = prune_old(settings.keep_measurements, settings.keep_history).await?;
    console.success(format!("Deleted {deleted} old rows."));
    Ok(())
}

/// Time buckets and slow queries older than `measurements`, hourly counts older than `history`, and resolved error
/// groups not seen for `history`; open ones stay until someone resolves them.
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
