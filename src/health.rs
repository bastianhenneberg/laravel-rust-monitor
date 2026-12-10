//! A snapshot of the application's health for a report somewhere else, such as a monitoring service the application
//! sends it to on a schedule: whether the database answers, how the queue stands, how much disk space is left, whether
//! the scheduler, the queues and the scheduled tasks are on time, and what failed or was slow since the last report.

use std::path::Path;
use std::time::{Duration, Instant};

use laravel::config::app::App;
use laravel::db::{self, col};
use laravel::time::Timestamp;
use serde::Serialize;

use crate::Monitor;
use crate::heartbeat::{self, Heartbeat};
use crate::issue::{Issue, IssueRecord};
use crate::report::{QuerySummary, slow_queries};

/// How many error groups a snapshot names.
const ISSUES: u64 = 50;

/// The application's health now, and what failed or was slow since a moment.
#[derive(Debug, Serialize)]
#[non_exhaustive]
pub struct HealthSnapshot {
    /// Whether the database answered.
    pub db_ok: bool,
    /// How long it took to answer, when it did.
    pub db_latency: Option<Duration>,
    /// Jobs waiting in the database queue; none when the application queues elsewhere.
    pub queue_size: Option<u64>,
    /// When the job waiting longest was due; none when none waits or the application queues elsewhere.
    pub queue_oldest_pending: Option<Timestamp>,
    /// Failed jobs kept in the database; none when the application keeps them elsewhere.
    pub failed_jobs_total: Option<u64>,
    /// How long this process has been running.
    pub uptime: Duration,
    /// The space on the disk that holds the application's `storage` directory, or would hold it; none where the system
    /// can't tell, such as on Windows.
    pub disk: Option<DiskSpace>,
    /// Error groups that failed since the moment asked for, those that failed last first, at most 50.
    pub issues_since: Vec<Issue>,
    /// Slow queries since the moment asked for, the ones that took longest altogether first, at most 50.
    pub slow_queries_since: Vec<QuerySummary>,
    /// The signs of life of the scheduler, the watched queues and the scheduled tasks; none when the database didn't
    /// answer.
    pub heartbeats: Vec<Heartbeat>,
}

/// The space on a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct DiskSpace {
    /// Bytes the application may still write: what is left, without what the system keeps for its administrator.
    pub free_bytes: u64,
    /// The disk's size in bytes.
    pub total_bytes: u64,
}

/// The application's health now, and what failed or was slow since `since`. For the application's own code; it asks
/// nobody's permission.
///
/// The queue fields read the framework's `jobs` and `failed_jobs` tables, and are none when they can't, as for an
/// application that queues in Redis.
///
/// # Errors
///
/// When the database answers but reading the monitor's tables fails.
pub async fn snapshot(since: Timestamp) -> laravel::Result<HealthSnapshot> {
    let monitor = laravel::resolve::<Monitor>().await?;
    let disk = disk_space(&laravel::config::config().section::<App>().storage_path(""));
    let asked = Instant::now();
    let db_ok = db::query!("select 1").select().await.is_ok();
    let db_latency = db_ok.then(|| asked.elapsed());
    if !db_ok {
        return Ok(HealthSnapshot {
            db_ok,
            db_latency,
            queue_size: None,
            queue_oldest_pending: None,
            failed_jobs_total: None,
            uptime: monitor.started.elapsed(),
            disk,
            issues_since: Vec::new(),
            slow_queries_since: Vec::new(),
            heartbeats: Vec::new(),
        });
    }

    let waiting = db::table("jobs").filter(col("reserved_at").is_null());
    let queue_size = waiting.clone().count().await.ok();
    let queue_oldest_pending = waiting.min("available_at").await.ok().flatten();
    let failed_jobs_total = db::table("failed_jobs").count().await.ok();
    let issues_since = IssueRecord::query()
        .filter(IssueRecord::last_seen_at.ge(since))
        .order_by(IssueRecord::last_seen_at.desc())
        .limit(ISSUES)
        .get()
        .await?
        .into_iter()
        .map(Issue::from)
        .collect();

    Ok(HealthSnapshot {
        db_ok,
        db_latency,
        queue_size,
        queue_oldest_pending,
        failed_jobs_total,
        uptime: monitor.started.elapsed(),
        disk,
        issues_since,
        slow_queries_since: slow_queries(since).await?,
        heartbeats: heartbeat::all().await?,
    })
}

/// The space on the disk under `path`, or under the nearest directory above it that exists, where `storage` would be.
#[cfg(unix)]
fn disk_space(path: &Path) -> Option<DiskSpace> {
    let disk = path.ancestors().find_map(|path| rustix::fs::statvfs(path).ok())?;
    Some(DiskSpace {
        free_bytes: disk.f_bavail.saturating_mul(disk.f_frsize),
        total_bytes: disk.f_blocks.saturating_mul(disk.f_frsize),
    })
}

#[cfg(not(unix))]
fn disk_space(_: &Path) -> Option<DiskSpace> {
    None
}
