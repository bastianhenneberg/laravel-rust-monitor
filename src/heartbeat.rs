//! Signs of life: whether the scheduler runs, whether a worker takes the jobs of each watched queue, and whether each
//! scheduled task starts by its time.
//!
//! Nobody tells the monitor what to expect. Each time the scheduler starts or skips a task, the task's cron expression
//! comes with the event, as the scheduler built it from the task's frequency, and the monitor works out when the task is
//! due next. The monitor's own task, `monitor:heartbeat`, runs every minute: it is the scheduler's sign of life, and it
//! sends each watched queue a small job, whose worker answers. Whatever is later than its time plus the grace period is
//! reported once, as an error group, and so reaches the mail like any error.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use laravel::db::{self, col, values};
use laravel::model::model;
use laravel::prelude::*;
use laravel::queue::{Queueable, job};
use laravel::schedule::TaskInfo;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::Monitor;
use crate::events::HeartbeatForgotten;
use crate::masking;
use crate::recorder::{Fingerprint, Place};
use crate::switch;
use crate::viewer::{MonitorViewer, allowed};

/// The monitor's own scheduled task, every minute.
pub(crate) const HEARTBEAT_TASK: &str = "monitor:heartbeat";
/// The name of the job a watched queue's worker answers.
pub(crate) const HEARTBEAT_JOB: &str = "monitor.heartbeat";
/// The queue a job goes to when it names none: the connection's default queue.
pub(crate) const DEFAULT_QUEUE: &str = "default";
/// What the scheduler is listed as.
const SCHEDULER: &str = "schedule:run";
const EVERY_MINUTE: &str = "* * * * *";
/// How many characters of a task's name are kept, as for the error groups.
const NAME_LENGTH: usize = 240;

/// What gives a sign of life.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorHeartbeatKind"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HeartbeatKind {
    /// The scheduler, `schedule:run`, every minute.
    Scheduler,
    /// A worker that takes the jobs of a queue.
    Queue,
    /// A scheduled task, by its cron expression.
    Task,
}

/// A sign of life as the monitor shows it.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorHeartbeat"))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Heartbeat {
    /// Its key.
    pub id: i64,
    /// What gives it.
    pub kind: HeartbeatKind,
    /// `schedule:run`, the queue, or the task's name.
    pub name: String,
    /// A task's five-field cron expression, in UTC.
    pub expression: Option<String>,
    /// When it last gave a sign of life: the scheduler ran, a worker took the queue's job, or the scheduler started or
    /// skipped the task.
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    pub last_seen_at: Option<Timestamp>,
    /// When the scheduler last started the task, rather than skipping it.
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    pub last_ran_at: Option<Timestamp>,
    /// By when the next sign of life must come, grace period included; none while nothing is expected.
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    pub due_at: Option<Timestamp>,
    /// Since when it is late; none while it is on time.
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    pub late_since: Option<Timestamp>,
}

/// The row a sign of life is kept in.
#[model(table = "monitor_heartbeats")]
pub(crate) struct HeartbeatRecord {
    pub(crate) id: i64,
    pub(crate) kind: HeartbeatKind,
    pub(crate) fingerprint: String,
    pub(crate) name: String,
    pub(crate) expression: Option<String>,
    pub(crate) last_seen_at: Option<Timestamp>,
    pub(crate) last_ran_at: Option<Timestamp>,
    pub(crate) sent_at: Option<Timestamp>,
    pub(crate) due_at: Option<Timestamp>,
    pub(crate) missed_at: Option<Timestamp>,
}

impl Heartbeat {
    fn of(record: HeartbeatRecord, now: Timestamp) -> Self {
        Self {
            late_since: record.missed_at.or(record.due_at.filter(|due| *due < now)),
            id: record.id,
            kind: record.kind,
            name: record.name,
            expression: record.expression,
            last_seen_at: record.last_seen_at,
            last_ran_at: record.last_ran_at,
            due_at: record.due_at,
        }
    }
}

/// What one process remembers so that it writes and checks no more than once a minute.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    written: Mutex<HashMap<(String, bool), i64>>,
    checked: Mutex<Option<i64>>,
    expects_scheduler: AtomicBool,
}

impl Pace {
    /// Whether this process still has to write the sign of life `fingerprint` in `minute`; marks it written.
    fn first_write_in(&self, fingerprint: &str, ran: bool, minute: i64) -> bool {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.insert((fingerprint.to_owned(), ran), minute) != Some(minute)
    }

    /// Whether this process still has to check in `minute`; marks it checked.
    fn first_check_in(&self, minute: i64) -> bool {
        let mut checked = self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        checked.replace(minute) != Some(minute)
    }
}

/// The signs of life, the scheduler first, then the queues, then the tasks, each by name.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn list<U: MonitorViewer>(viewer: &U) -> laravel::Result<Vec<Heartbeat>> {
    allowed(viewer).await?;
    all().await
}

pub(crate) async fn all() -> laravel::Result<Vec<Heartbeat>> {
    let now = laravel::now().timestamp();
    let mut heartbeats: Vec<Heartbeat> = HeartbeatRecord::query()
        .get()
        .await?
        .into_iter()
        .map(|record| Heartbeat::of(record, now))
        .collect();
    heartbeats.sort_by(|a, b| (a.kind, &a.name, &a.expression).cmp(&(b.kind, &b.name, &b.expression)));
    Ok(heartbeats)
}

/// Stops watching the sign of life `id`, such as of a task the schedule no longer has. It is watched again from its
/// next sign of life on.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor or there is no such sign of life; when the database fails.
pub async fn forget<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<Heartbeat> {
    allowed(viewer).await?;
    let record = HeartbeatRecord::query().find(id).await?.or_abort(404)?;
    let heartbeat = Heartbeat::of(record, laravel::now().timestamp());
    let by = viewer.auth_id();
    db::transaction(async |_| {
        db::table("monitor_heartbeats")
            .filter(col("id").eq(id))
            .delete()
            .await?;
        HeartbeatForgotten { heartbeat_id: id, by }.dispatch().await
    })
    .await?;
    Ok(heartbeat)
}

/// Writes that the scheduler started a task, `ran`, or skipped it or failed before it, with when it is due next. At
/// most once a minute for each task and process, however often a sub-minute task repeats.
pub(crate) async fn seen(monitor: &Monitor, task: &TaskInfo, ran: bool) -> laravel::Result<()> {
    if !monitor.recorder.is_on() {
        switch::follow_switch().await?;
        if !monitor.recorder.is_on() {
            return Ok(());
        }
    }
    let sign = Sign::of(task);
    let now = laravel::now().timestamp();
    if !monitor.pace.first_write_in(&sign.fingerprint, ran, minute_of(now)) {
        return Ok(());
    }
    if sign.kind == HeartbeatKind::Scheduler {
        scheduler_back(monitor, now).await?;
    }
    let due_at = next_run(sign.expression, now).and_then(|next| late_after(monitor, next));
    let mut updates = vec!["name", "expression", "last_seen_at", "due_at", "missed_at"];
    if ran {
        updates.push("last_ran_at");
    }
    db::table("monitor_heartbeats")
        .upsert(
            values! {
                kind: sign.kind,
                fingerprint: sign.fingerprint.as_str(),
                name: sign.name.as_str(),
                expression: (sign.kind == HeartbeatKind::Task).then_some(sign.expression),
                last_seen_at: now,
                last_ran_at: ran.then_some(now),
                due_at: due_at,
                missed_at: None::<Timestamp>,
            },
            ["fingerprint"],
            updates,
        )
        .await?;
    Ok(())
}

/// The monitor's task every minute: it sends each watched queue its job, then looks for what is late.
pub(crate) async fn beat() -> laravel::Result<()> {
    let monitor = laravel::resolve::<Monitor>().await?;
    if !monitor.recorder.is_on() {
        return Ok(());
    }
    for queue in &monitor.recorder.settings().watched_queues {
        send_to(&monitor, queue).await?;
    }
    check(&monitor).await
}

/// Sends `queue` the job its worker answers, unless the last one is still waiting within the grace period: a stopped
/// worker finds one job for each grace period, not one for each minute.
async fn send_to(monitor: &Monitor, queue: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let fingerprint = Sign::queue_fingerprint(queue);
    let due_at = late_after(monitor, now);
    let waited = monitor.recorder.settings().late_after;
    let resend = col("sent_at").is_null() | col("sent_at").le(now.checked_sub(waited)?);
    // A job sent while the last is still waiting keeps the time the last was due by. MySQL assigns from left to
    // right, so `due_at` reads `sent_at` before it changes.
    let sent = db::table("monitor_heartbeats")
        .filter(col("fingerprint").eq(fingerprint.as_str()) & resend)
        .update(values! {
            due_at: db::raw!("case when sent_at is null then {due_at} else due_at end"),
            sent_at: now,
        })
        .await?
        == 1
        || db::table("monitor_heartbeats")
            .insert_or_ignore(values! {
                kind: HeartbeatKind::Queue,
                fingerprint: fingerprint.as_str(),
                name: queue,
                sent_at: now,
                due_at: due_at,
            })
            .await?
            == 1;
    if !sent {
        return Ok(());
    }
    let job = QueueHeartbeat { fingerprint }.dispatch();
    if queue == DEFAULT_QUEUE {
        job.await?;
    } else {
        job.on_queue(queue).await?;
    }
    Ok(())
}

/// The job a watched queue's worker answers: the queue is alive.
#[derive(Queueable)]
pub(crate) struct QueueHeartbeat {
    fingerprint: String,
}

#[job(name = "monitor.heartbeat")]
impl QueueHeartbeat {
    async fn handle(self) -> laravel::Result<()> {
        db::table("monitor_heartbeats")
            .filter(col("fingerprint").eq(self.fingerprint))
            .update(values! {
                last_seen_at: laravel::now().timestamp(),
                sent_at: None::<Timestamp>,
                due_at: None::<Timestamp>,
                missed_at: None::<Timestamp>,
            })
            .await?;
        Ok(())
    }
}

/// Reports what is late, once a minute in each process: each sign of life once until it comes again, by the one
/// process that marks it. While the scheduler is late, the tasks it didn't start are marked without a report of their
/// own: the scheduler's says it all.
pub(crate) async fn check(monitor: &Monitor) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    if !monitor.pace.first_check_in(minute_of(now)) {
        return Ok(());
    }
    expect_scheduler(monitor, now).await?;
    let late = HeartbeatRecord::query()
        .filter(HeartbeatRecord::missed_at.is_null())
        .filter(HeartbeatRecord::due_at.lt(now))
        .get()
        .await?;
    if late.is_empty() {
        return Ok(());
    }
    let scheduler_stopped = late.iter().any(|record| record.kind == HeartbeatKind::Scheduler)
        || HeartbeatRecord::query()
            .filter(HeartbeatRecord::kind.eq(HeartbeatKind::Scheduler))
            .filter(HeartbeatRecord::missed_at.is_not_null())
            .exists()
            .await?;
    for record in late {
        if mark_missed(record.id, now).await? && !(scheduler_stopped && record.kind == HeartbeatKind::Task) {
            record_lapse(monitor, &record, now);
        }
    }
    Ok(())
}

/// When the scheduler comes back after it was late, reports that it stopped, unless a check did already, and marks the
/// tasks it didn't start meanwhile without a report of their own. Without it, an application whose only process is
/// the scheduler would never hear that it stopped, and one with others would hear of every task.
async fn scheduler_back(monitor: &Monitor, now: Timestamp) -> laravel::Result<()> {
    let Some(scheduler) = HeartbeatRecord::query()
        .filter(HeartbeatRecord::kind.eq(HeartbeatKind::Scheduler))
        .filter(HeartbeatRecord::missed_at.is_not_null() | HeartbeatRecord::due_at.lt(now))
        .first()
        .await?
    else {
        return Ok(());
    };
    if scheduler.missed_at.is_none() && mark_missed(scheduler.id, now).await? {
        record_lapse(monitor, &scheduler, now);
    }
    db::table("monitor_heartbeats")
        .filter(col("kind").eq(HeartbeatKind::Task) & col("missed_at").is_null() & col("due_at").lt(now))
        .update(values! { missed_at: now })
        .await?;
    Ok(())
}

/// Marks the sign of life `id` missed; whether this process marked it, and so reports it.
async fn mark_missed(id: i64, now: Timestamp) -> laravel::Result<bool> {
    let marked = db::table("monitor_heartbeats")
        .filter(col("id").eq(id) & col("missed_at").is_null())
        .update(values! { missed_at: now })
        .await?;
    Ok(marked == 1)
}

/// Expects the scheduler from this process's first check on, so that one that never ran is reported, too.
async fn expect_scheduler(monitor: &Monitor, now: Timestamp) -> laravel::Result<()> {
    if monitor.pace.expects_scheduler.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    db::table("monitor_heartbeats")
        .insert_or_ignore(values! {
            kind: HeartbeatKind::Scheduler,
            fingerprint: Sign::scheduler_fingerprint().as_str(),
            name: SCHEDULER,
            due_at: late_after(monitor, now),
        })
        .await?;
    Ok(())
}

fn record_lapse(monitor: &Monitor, record: &HeartbeatRecord, at: Timestamp) {
    let lapse = Lapse::of(record.kind);
    let place = match record.kind {
        HeartbeatKind::Queue => Place::Job {
            name: record.name.clone(),
        },
        _ => Place::Task {
            name: record.name.clone(),
        },
    };
    monitor.recorder.record_lapse(
        Fingerprint::of(&["heartbeat", lapse.exception_type(), &record.name]),
        lapse.exception_type(),
        record.expression.as_deref().unwrap_or_default(),
        place,
        at,
    );
}

/// Forgets what was expected while the monitor was off, so that switching it on reports nothing that happened before:
/// each task is watched again from its next run, and the scheduler is expected within the grace period.
pub(crate) async fn expect_afresh() -> laravel::Result<()> {
    let monitor = laravel::resolve::<Monitor>().await?;
    let nothing = None::<Timestamp>;
    let scheduler = HeartbeatKind::Scheduler;
    let due_at = late_after(&monitor, laravel::now().timestamp());
    db::table("monitor_heartbeats")
        .update(values! {
            sent_at: nothing,
            due_at: db::raw!("case when kind = {scheduler} then {due_at} end"),
            missed_at: nothing,
        })
        .await?;
    Ok(())
}

/// What a missed sign of life is reported as: the type of its error group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lapse {
    SchedulerStopped,
    QueueStalled,
    TaskMissed,
}

impl Lapse {
    const ALL: [Self; 3] = [Lapse::SchedulerStopped, Lapse::QueueStalled, Lapse::TaskMissed];

    fn of(kind: HeartbeatKind) -> Self {
        match kind {
            HeartbeatKind::Scheduler => Lapse::SchedulerStopped,
            HeartbeatKind::Queue => Lapse::QueueStalled,
            HeartbeatKind::Task => Lapse::TaskMissed,
        }
    }

    pub(crate) fn exception_type(self) -> &'static str {
        match self {
            Lapse::SchedulerStopped => "monitor::SchedulerStopped",
            Lapse::QueueStalled => "monitor::QueueStalled",
            Lapse::TaskMissed => "monitor::TaskMissed",
        }
    }

    /// The lapse an error group of type `exception_type` reports, if it reports one.
    pub(crate) fn from_exception_type(exception_type: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|lapse| lapse.exception_type() == exception_type)
    }
}

/// A task's sign of life as the scheduler reports it, the monitor's own task standing for the scheduler.
struct Sign<'a> {
    kind: HeartbeatKind,
    name: String,
    expression: &'a str,
    fingerprint: String,
}

impl<'a> Sign<'a> {
    fn of(task: &'a TaskInfo) -> Self {
        if task.name == HEARTBEAT_TASK {
            return Self {
                kind: HeartbeatKind::Scheduler,
                name: SCHEDULER.to_owned(),
                expression: EVERY_MINUTE,
                fingerprint: Self::scheduler_fingerprint(),
            };
        }
        let name = masking::truncated(&task.name, NAME_LENGTH);
        Self {
            kind: HeartbeatKind::Task,
            fingerprint: Fingerprint::of(&["task", &name, &task.expression]).to_hex(),
            name,
            expression: &task.expression,
        }
    }

    fn scheduler_fingerprint() -> String {
        Fingerprint::of(&["scheduler"]).to_hex()
    }

    fn queue_fingerprint(queue: &str) -> String {
        Fingerprint::of(&["queue", queue]).to_hex()
    }
}

/// When a task of the five-field cron `expression` is due next after `after`, in UTC. As the scheduler reads it, a
/// task that names both days of the month and days of the week runs on either.
fn next_run(expression: &str, after: Timestamp) -> Option<Timestamp> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = fields[..] else {
        return None;
    };
    let either = if day != "*" && weekday != "*" {
        vec![[minute, hour, day, month, "*"], [minute, hour, "*", month, weekday]]
    } else {
        vec![[minute, hour, day, month, weekday]]
    };
    let after = cronexpr::jiff::Timestamp::from_second(after.as_second()).ok()?;
    let next = either
        .iter()
        .filter_map(|fields| {
            let crontab = cronexpr::parse_crontab(&format!("{} UTC", fields.join(" "))).ok()?;
            Some(crontab.find_next(after).ok()?.timestamp().as_second())
        })
        .min()?;
    Timestamp::from_second(next).ok()
}

/// `at` plus the grace period.
fn late_after(monitor: &Monitor, at: Timestamp) -> Option<Timestamp> {
    at.checked_add(monitor.recorder.settings().late_after).ok()
}

fn minute_of(at: Timestamp) -> i64 {
    at.as_second().div_euclid(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> Timestamp {
        iso.parse().unwrap()
    }

    #[test]
    fn a_task_is_due_at_the_next_time_its_expression_names() {
        assert_eq!(
            next_run("17 3 * * *", at("2026-12-10T03:17:00Z")),
            Some(at("2026-12-11T03:17:00Z"))
        );
        assert_eq!(
            next_run("* * * * *", at("2026-12-10T03:17:20Z")),
            Some(at("2026-12-10T03:18:00Z"))
        );
        assert_eq!(next_run("not a cron", at("2026-12-10T03:17:00Z")), None);
    }

    #[test]
    fn a_task_on_days_of_the_month_and_of_the_week_is_due_on_either() {
        // The 15th, or a Monday: after Thursday the 10th comes Monday the 14th.
        assert_eq!(
            next_run("0 8 15 * 1", at("2026-12-10T09:00:00Z")),
            Some(at("2026-12-14T08:00:00Z"))
        );
    }

    #[test]
    fn a_process_writes_a_sign_of_life_once_a_minute() {
        let pace = Pace::default();

        assert!(pace.first_write_in("a", true, 1));
        assert!(!pace.first_write_in("a", true, 1));
        assert!(pace.first_write_in("a", false, 1));
        assert!(pace.first_write_in("b", true, 1));
        assert!(pace.first_write_in("a", true, 2));
        assert!(pace.first_check_in(1));
        assert!(!pace.first_check_in(1));
        assert!(pace.first_check_in(2));
    }

    #[test]
    fn a_lapse_is_known_by_its_type() {
        for lapse in Lapse::ALL {
            assert_eq!(Lapse::from_exception_type(lapse.exception_type()), Some(lapse));
        }
        assert_eq!(Lapse::from_exception_type("std::io::Error"), None);
    }
}
