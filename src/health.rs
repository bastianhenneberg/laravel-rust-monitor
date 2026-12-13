//! A snapshot of the application's health for a report somewhere else, such as a monitoring service the application
//! sends it to on a schedule: whether the database answers, how the queue stands, how much disk space is left, whether
//! the scheduler, the queues and the scheduled tasks are on time, and what failed or was slow since the last report.
//!
//! The same, as a checker outside the application reads it: the health endpoint's report, in the format of
//! draft-inadarei-api-health-check, and the ping that tells a dead man's switch the application is alive.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::time::{Duration, Instant};

use laravel::config::Section;
use laravel::config::app::App;
use laravel::db::{self, col};
use laravel::time::Timestamp;
use laravel_rust_support::REMOVED;
use serde::Serialize;

use crate::Monitor;
use crate::heartbeat::{self, Heartbeat, HeartbeatKind};
use crate::issue::{Issue, IssueRecord};
use crate::report::{QuerySummary, slow_queries};

/// How many error groups a snapshot names.
const ISSUES: u64 = 50;

/// The application's health now, and what failed or was slow since a moment.
#[derive(Debug, Serialize)]
#[non_exhaustive]
pub struct HealthSnapshot {
    /// Whether the database answered.
    pub is_db_ok: bool,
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
    let mut snapshot = current().await?;
    if snapshot.is_db_ok {
        snapshot.issues_since = IssueRecord::query()
            .filter(IssueRecord::last_seen_at.ge(since))
            .order_by(IssueRecord::last_seen_at.desc())
            .limit(ISSUES)
            .get()
            .await?
            .into_iter()
            .map(Issue::from)
            .collect();
        snapshot.slow_queries_since = slow_queries(since).await?;
    }
    Ok(snapshot)
}

/// The application's health now, without what failed or was slow before.
async fn current() -> laravel::Result<HealthSnapshot> {
    let monitor = laravel::resolve::<Monitor>().await?;
    let disk = disk_space(&laravel::config::config().section::<App>().storage_path(""));
    let asked = Instant::now();
    let is_db_ok = db::query!("select 1").select().await.is_ok();
    let db_latency = is_db_ok.then(|| asked.elapsed());
    if !is_db_ok {
        return Ok(HealthSnapshot {
            is_db_ok,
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

    Ok(HealthSnapshot {
        is_db_ok,
        db_latency,
        queue_size,
        queue_oldest_pending,
        failed_jobs_total,
        uptime: monitor.started.elapsed(),
        disk,
        issues_since: Vec::new(),
        slow_queries_since: Vec::new(),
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

/// What the monitor tells checkers outside the application, from the environment.
#[derive(Clone, Section)]
pub(crate) struct Outside {
    /// The URL `monitor:heartbeat` calls each minute, the dead man's switch of a service such as Healthchecks.io.
    #[env("MONITOR_PING_URL")]
    pub(crate) ping_url: Option<String>,
    /// The key the health endpoint asks for as a bearer token; without one it is closed.
    #[env("MONITOR_HEALTH_TOKEN")]
    pub(crate) health_token: Option<String>,
}

impl Outside {
    pub(crate) fn ping_url(&self) -> Option<&str> {
        self.ping_url.as_deref().map(str::trim).filter(|url| !url.is_empty())
    }

    pub(crate) fn health_token(&self) -> Option<&str> {
        self.health_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
    }

    /// Refuses a health key shorter than [`HEALTH_TOKEN_LENGTH`], so the application doesn't start with a key that can
    /// be guessed.
    pub(crate) fn check(&self) -> laravel::Result<()> {
        match self.health_token() {
            Some(token) if token.chars().count() < HEALTH_TOKEN_LENGTH => Err(laravel::Error::msg(format!(
                "MONITOR_HEALTH_TOKEN must be at least {HEALTH_TOKEN_LENGTH} characters long; give it a long random \
                 key, such as `openssl rand -hex 32`."
            ))),
            _ => Ok(()),
        }
    }
}

/// The shortest key the health endpoint takes: 32 hexadecimal characters hold 128 bits, the least OWASP ASVS asks of a
/// secret token.
pub(crate) const HEALTH_TOKEN_LENGTH: usize = 32;

impl fmt::Debug for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted = |secret: &Option<String>| secret.as_ref().map(|_| REMOVED);
        f.debug_struct("Outside")
            .field("ping_url", &redacted(&self.ping_url))
            .field("health_token", &redacted(&self.health_token))
            .finish()
    }
}

/// From how much of the disk in use the report warns.
const DISK_WARN_PERCENT: u64 = 90;

/// The application's health as the health endpoint answers it (draft-inadarei-api-health-check §3): `fail` when the
/// database doesn't answer or the scheduler or a watched queue is late, `warn` when a scheduled task is late or the disk
/// is nearly full, else `pass`.
#[derive(Debug, Serialize)]
pub(crate) struct HealthReport {
    pub(crate) status: Status,
    checks: BTreeMap<&'static str, Vec<Check>>,
}

/// How a check, or the whole application, stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    #[serde(skip_serializing_if = "Option::is_none")]
    component_id: Option<String>,
    component_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_value: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_unit: Option<&'static str>,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    time: Option<Timestamp>,
}

impl Check {
    fn new(component_type: &'static str, status: Status) -> Self {
        Self {
            component_id: None,
            component_type,
            observed_value: None,
            observed_unit: None,
            status,
            time: None,
        }
    }

    fn observed(mut self, value: u64, unit: &'static str) -> Self {
        self.observed_value = Some(value);
        self.observed_unit = Some(unit);
        self
    }
}

/// The application's health as the health endpoint answers it; five queries, none when the database doesn't answer.
pub(crate) async fn report() -> laravel::Result<HealthReport> {
    Ok(HealthReport::of(&current().await?))
}

impl HealthReport {
    fn of(snapshot: &HealthSnapshot) -> Self {
        let mut checks = BTreeMap::new();
        let database = if snapshot.is_db_ok { Status::Pass } else { Status::Fail };
        let mut answered = Check::new("datastore", database);
        if let Some(latency) = snapshot.db_latency {
            answered = answered.observed(u64::try_from(latency.as_millis()).unwrap_or(u64::MAX), "ms");
        }
        checks.insert("database:responseTime", vec![answered]);
        if let Some(waiting) = snapshot.queue_size {
            checks.insert(
                "jobs:waiting",
                vec![Check::new("component", Status::Pass).observed(waiting, "jobs")],
            );
        }
        if let Some(failed) = snapshot.failed_jobs_total {
            checks.insert(
                "jobs:failed",
                vec![Check::new("component", Status::Pass).observed(failed, "jobs")],
            );
        }
        if let Some(disk) = snapshot.disk.filter(|disk| disk.total_bytes > 0) {
            let used = (disk.total_bytes - disk.free_bytes.min(disk.total_bytes)) * 100 / disk.total_bytes;
            let status = if used >= DISK_WARN_PERCENT {
                Status::Warn
            } else {
                Status::Pass
            };
            checks.insert(
                "disk:utilization",
                vec![Check::new("system", status).observed(used, "percent")],
            );
        }
        for heartbeat in &snapshot.heartbeats {
            let (key, when_late) = match heartbeat.kind {
                HeartbeatKind::Scheduler => ("scheduler:lastSeen", Status::Fail),
                HeartbeatKind::Queue => ("queue:lastSeen", Status::Fail),
                HeartbeatKind::Task => ("task:lastSeen", Status::Warn),
            };
            let status = if heartbeat.late_since.is_some() {
                when_late
            } else {
                Status::Pass
            };
            let mut check = Check::new("component", status);
            check.component_id = Some(heartbeat.name.clone());
            check.time = heartbeat.last_seen_at;
            checks.entry(key).or_insert_with(Vec::new).push(check);
        }
        let status = checks
            .values()
            .flatten()
            .map(|check| check.status)
            .max()
            .unwrap_or(Status::Pass);
        Self { status, checks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A healthy application on a disk of 100 bytes, `used` of them taken.
    fn on_a_disk_with(used: u64) -> HealthSnapshot {
        HealthSnapshot {
            is_db_ok: true,
            db_latency: Some(Duration::from_millis(2)),
            queue_size: Some(0),
            queue_oldest_pending: None,
            failed_jobs_total: Some(0),
            uptime: Duration::from_secs(60),
            disk: Some(DiskSpace {
                free_bytes: 100 - used,
                total_bytes: 100,
            }),
            issues_since: Vec::new(),
            slow_queries_since: Vec::new(),
            heartbeats: Vec::new(),
        }
    }

    #[test]
    fn a_healthy_application_passes_until_its_disk_is_nine_tenths_full() {
        assert_eq!(HealthReport::of(&on_a_disk_with(89)).status, Status::Pass);
        assert_eq!(HealthReport::of(&on_a_disk_with(90)).status, Status::Warn);
    }

    #[test]
    fn a_disk_the_system_cant_measure_leaves_the_status_alone() {
        let snapshot = HealthSnapshot {
            disk: None,
            ..on_a_disk_with(100)
        };

        assert_eq!(HealthReport::of(&snapshot).status, Status::Pass);
    }
}
