//! Signs of life: whether the scheduler runs, whether a worker takes the jobs of each watched queue, and whether each
//! scheduled task starts by its time.
//!
//! Nobody tells the monitor what to expect. Each time the scheduler starts or skips a task, the task's cron expression
//! comes with the event, as the scheduler built it from the task's frequency, and the monitor works out when the task
//! is due next. The monitor's own task, `monitor:heartbeat`, runs every minute: it is the scheduler's sign of life, and
//! it sends each watched queue a small job, whose worker answers. Whatever is later than its time plus the grace period
//! is reported once, as an error group, and so reaches the mail like any error.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use laravel::db::{self, col, values};
use laravel::http::client;
use laravel::model::model;
use laravel::prelude::*;
use laravel::queue::{Queueable, job};
use laravel::schedule::TaskInfo;
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::Monitor;
use crate::events::HeartbeatForgotten;
use crate::health::Outside;
use crate::masking;
use crate::recorder::{Fingerprint, NAME_LENGTH, Occurrences, Place};
use crate::switch;
use crate::viewer::{MonitorViewer, allowed};
use crate::writer;

/// The monitor's own scheduled task, every minute.
pub(crate) const HEARTBEAT_TASK: &str = "monitor:heartbeat";
/// The name of the job a watched queue's worker answers.
pub(crate) const HEARTBEAT_JOB: &str = "monitor.heartbeat";
/// The queue a job goes to when it names none: the connection's default queue.
pub(crate) const DEFAULT_QUEUE: &str = "default";
/// What the scheduler is listed as.
const SCHEDULER: &str = "schedule:run";
const EVERY_MINUTE: &str = "* * * * *";
/// How long the ping to a dead man's switch may take: the scheduler waits for it.
const PING_TIMEOUT: SignedDuration = SignedDuration::from_secs(5);
/// How often a queue that is reported as stalled gets another job, in case its last one was lost.
const RESEND_WHILE_MISSED: SignedDuration = SignedDuration::from_hours(1);
/// How many outages of one sign of life are mailed within the hour from the first: one that flaps doesn't flood.
const LAPSE_MAILS_AN_HOUR: i32 = 3;
const LAPSE_MAILS_WITHIN: SignedDuration = SignedDuration::from_hours(1);
/// Within how long a task's name that goes back to the expression it had before is taken for two tasks.
const SHARED_NAME_WITHIN: SignedDuration = SignedDuration::from_hours(24);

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
    /// Until when its outages are not mailed, as it flapped: it was mailed as often as an hour allows.
    #[cfg_attr(feature = "typescript", ts(as = "Option<String>"))]
    pub mails_paused_until: Option<Timestamp>,
    /// Whether two scheduled tasks seem to share its name: within a day the scheduler reported it with two expressions
    /// by turns. The monitor watches them as one, so that the run of one hides when the other's is missing.
    pub shares_name: bool,
    /// Whether forgetting it stops watching it: not the scheduler's or a watched queue's, which come again within a
    /// minute.
    pub forgettable: bool,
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
    pub(crate) previous_expression: Option<String>,
    pub(crate) expression_changed_at: Option<Timestamp>,
    pub(crate) shared_name_at: Option<Timestamp>,
    pub(crate) lapse_mails: i32,
    pub(crate) lapse_mails_since: Option<Timestamp>,
}

impl Heartbeat {
    fn of(record: HeartbeatRecord, monitor: &Monitor, now: Timestamp) -> Self {
        Self {
            forgettable: match record.kind {
                HeartbeatKind::Scheduler => false,
                HeartbeatKind::Queue => !monitor.recorder.settings().watched_queues.contains(&record.name),
                HeartbeatKind::Task => true,
            },
            late_since: record.missed_at.or(record.due_at.filter(|due| *due < now)),
            mails_paused_until: record
                .lapse_mails_since
                .filter(|_| record.lapse_mails >= LAPSE_MAILS_AN_HOUR)
                .and_then(|since| since.checked_add(LAPSE_MAILS_WITHIN).ok())
                .filter(|until| *until > now),
            shares_name: record.shared_name_at.is_some()
                && record.expression_changed_at.is_some_and(|changed| {
                    now.checked_sub(SHARED_NAME_WITHIN)
                        .is_ok_and(|day_ago| changed > day_ago)
                }),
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
    lapses_retried: Mutex<Option<i64>>,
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

    /// Whether this process still has to look again at the reports of missed signs of life, for one nobody announced
    /// yet and for a mail on one that is to be tried again, in the minute of `at`; marks it looked at.
    pub(crate) fn first_retry_at(&self, at: Timestamp) -> bool {
        let mut retried = self.lapses_retried.lock().unwrap_or_else(PoisonError::into_inner);
        retried.replace(minute_of(at)) != Some(minute_of(at))
    }

    /// Lets the next look at the reports of missed signs of life happen in this minute, too: one was just written.
    fn look_for_lapses_again(&self) {
        *self.lapses_retried.lock().unwrap_or_else(PoisonError::into_inner) = None;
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
    let monitor = laravel::resolve::<Monitor>().await?;
    let now = laravel::now().timestamp();
    let mut heartbeats: Vec<Heartbeat> = HeartbeatRecord::query()
        .get()
        .await?
        .into_iter()
        .map(|record| Heartbeat::of(record, &monitor, now))
        .collect();
    heartbeats.sort_by(|a, b| (a.kind, &a.name, &a.expression).cmp(&(b.kind, &b.name, &b.expression)));
    Ok(heartbeats)
}

/// Stops watching the sign of life `id`, such as of a task the schedule no longer has, and resolves its open report by
/// `viewer`. It is watched again from its next sign of life on.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor or there is no such sign of life; when the database fails.
pub async fn forget<U: MonitorViewer>(viewer: &U, id: i64) -> laravel::Result<Heartbeat> {
    allowed(viewer).await?;
    let monitor = laravel::resolve::<Monitor>().await?;
    let by = viewer.auth_id();
    db::transaction(async |_| {
        let record = HeartbeatRecord::query()
            .lock_for_update()
            .find(id)
            .await?
            .or_abort(404)?;
        let heartbeat = Heartbeat::of(record, &monitor, laravel::now().timestamp());
        db::table("monitor_heartbeats")
            .filter(col("id").eq(id))
            .delete()
            .await?;
        db::table("monitor_issues")
            .filter(
                col("fingerprint").eq(lapse_fingerprint(Lapse::of(heartbeat.kind), &heartbeat.name).to_hex())
                    & col("resolved_at").is_null(),
            )
            .update(values! { resolved_at: laravel::now().timestamp(), resolved_by: by })
            .await?;
        HeartbeatForgotten {
            heartbeat_id: id,
            kind: heartbeat.kind,
            name: heartbeat.name.clone(),
            by,
        }
        .dispatch()
        .await?;
        Ok(heartbeat)
    })
    .await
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
    if sign.kind == HeartbeatKind::Task {
        note_expression(&sign, now).await?;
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
    came_back(sign.kind, &sign.name).await
}

/// Keeps the expression a task had before it changed, so that two tasks of one name show: the scheduler reports them
/// by turns, each with its own expression. A task given a new frequency changes it once. One whose expression goes back
/// to the one before within a day is taken for two, and warned about once.
async fn note_expression(sign: &Sign<'_>, now: Timestamp) -> laravel::Result<()> {
    let changes = col("fingerprint").eq(sign.fingerprint.as_str()) & col("expression").ne(sign.expression);
    let day_ago = now.checked_sub(SHARED_NAME_WITHIN)?;
    let shared = db::transaction(async |_| {
        let shared = db::table("monitor_heartbeats")
            .filter(
                changes.clone()
                    & col("shared_name_at").is_null()
                    & col("previous_expression").eq(sign.expression)
                    & col("expression_changed_at").gt(day_ago),
            )
            .update(values! { shared_name_at: now })
            .await?
            == 1;
        db::table("monitor_heartbeats")
            .filter(changes)
            .update(values! { previous_expression: db::raw!("expression"), expression_changed_at: now })
            .await?;
        Ok(shared)
    })
    .await?;
    if shared {
        tracing::warn!(
            task = %sign.name,
            "Two scheduled tasks seem to share a name, so the monitor watches them as one. \
             Give them names of their own."
        );
    }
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
    check(&monitor).await?;
    ping().await;
    Ok(())
}

/// Tells the dead man's switch at `MONITOR_PING_URL` that the application is alive, after a beat that went through: a
/// beat that failed, or an application that stopped, sends none, and the switch raises the alarm. A ping that fails is
/// logged without its URL, which holds the switch's key; the switch's alarm is its report.
async fn ping() {
    let config = laravel::config::config();
    let Some(url) = config.section::<Outside>().ping_url() else {
        return;
    };
    let ping = client::get(url)
        .redact_url()
        .timeout(PING_TIMEOUT)
        .configure_transport(|transport| transport.redirect(client::reqwest::redirect::Policy::none()));
    match ping.await {
        Ok(response) if response.successful() => {}
        Ok(response) => tracing::warn!(status = response.status().as_u16(), "MONITOR_PING_URL refused the ping"),
        Err(_) => tracing::warn!("The ping didn't reach MONITOR_PING_URL"),
    }
}

/// Sends `queue` the job its worker answers, unless the last one is still waiting within the grace period: a stopped
/// worker finds one job for each grace period, not one for each minute. Once the queue is reported, one more an hour
/// is enough, in case the last was lost.
async fn send_to(monitor: &Monitor, queue: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let fingerprint = Sign::queue_fingerprint(queue);
    let due_at = late_after(monitor, now);
    let waited = monitor.recorder.settings().late_after;
    let resend = col("sent_at").is_null()
        | (col("missed_at").is_null() & col("sent_at").le(now.checked_sub(waited)?))
        | col("sent_at").le(now.checked_sub(RESEND_WHILE_MISSED)?);
    // In a transaction, as `mark_missed`: the row counts say whether this process sends the job.
    let sent = db::transaction(async |_| {
        // A job sent while the last is still waiting keeps the time the last was due by. MySQL assigns from left to
        // right, so `due_at` reads `sent_at` before it changes.
        let sent_again = db::table("monitor_heartbeats")
            .filter(col("fingerprint").eq(fingerprint.as_str()) & resend)
            .update(values! {
                due_at: db::raw!("case when sent_at is null then {due_at} else due_at end"),
                sent_at: now,
            })
            .await?
            == 1;
        Ok(sent_again
            || db::table("monitor_heartbeats")
                .insert_or_ignore(values! {
                    kind: HeartbeatKind::Queue,
                    fingerprint: fingerprint.as_str(),
                    name: queue,
                    sent_at: now,
                    due_at: due_at,
                })
                .await?
                == 1)
    })
    .await?;
    if !sent {
        return Ok(());
    }
    let job = QueueHeartbeat {
        fingerprint,
        queue: queue.to_owned(),
    }
    .dispatch();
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
    queue: String,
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
        came_back(HeartbeatKind::Queue, &self.queue).await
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
        if scheduler_stopped && record.kind == HeartbeatKind::Task {
            mark_missed(record.id, now).await?;
        } else {
            report_missed(monitor, &record, now).await?;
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
    if scheduler.missed_at.is_none() {
        report_missed(monitor, &scheduler, now).await?;
    }
    db::table("monitor_heartbeats")
        .filter(col("kind").eq(HeartbeatKind::Task) & col("missed_at").is_null() & col("due_at").lt(now))
        .update(values! { missed_at: now })
        .await?;
    Ok(())
}

/// Marks the sign of life `record` missed and writes its report, both or neither: the process whose update marks it
/// writes the report, and no other looks at it again, so a mark without its report would keep the outage quiet.
///
/// In a transaction the framework doesn't run a statement again after a lost connection. Outside one, a second run of
/// the update would find the row marked by the first, and take the outage for reported by another process. Here a lost
/// connection either undoes both, and the next check reports the outage, or kept both, and the next look at unannounced
/// reports mails it.
pub(crate) async fn report_missed(monitor: &Monitor, record: &HeartbeatRecord, now: Timestamp) -> laravel::Result<()> {
    let marked = db::transaction(async |tx| {
        let marked = mark_missed(record.id, now).await?;
        if marked {
            writer::write_issues(tx.driver(), &HashMap::from([lapse_of(record, now)])).await?;
        }
        Ok(marked)
    })
    .await?;
    if marked {
        monitor.pace.look_for_lapses_again();
    }
    Ok(())
}

/// Marks the sign of life `id` missed; whether this marked it. Only while it is still late: it may have come since the
/// check read it.
async fn mark_missed(id: i64, now: Timestamp) -> laravel::Result<bool> {
    let marked = db::table("monitor_heartbeats")
        .filter(col("id").eq(id) & col("missed_at").is_null() & col("due_at").lt(now))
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

/// Resolves the open report of a sign of life that came, by nobody: the next time it is late is a new outage, opened
/// and mailed again. Its row was written first, the mark taken away with the new time it is due by in one step, so
/// that no check in between finds it late by its old one.
async fn came_back(kind: HeartbeatKind, name: &str) -> laravel::Result<()> {
    db::table("monitor_issues")
        .filter(col("fingerprint").eq(lapse_fingerprint(Lapse::of(kind), name).to_hex()) & col("resolved_at").is_null())
        .update(values! { resolved_at: laravel::now().timestamp() })
        .await?;
    Ok(())
}

/// Whether an outage of the sign of life `name` reported as `lapse` gets a mail: no more than a few within the hour
/// from the first, counted where all processes see it. Counts in the transaction that claims the mail.
pub(crate) async fn lapse_mail(lapse: Lapse, name: &str, now: Timestamp) -> laravel::Result<LapseMail> {
    let hour_ago = now.checked_sub(LAPSE_MAILS_WITHIN)?;
    let this = col("kind").eq(lapse.kind()) & col("name").eq(name);
    let afresh = col("lapse_mails_since").is_null() | col("lapse_mails_since").le(hour_ago);
    // MySQL assigns from left to right, so both read `lapse_mails_since` before it changes.
    let counted = db::table("monitor_heartbeats")
        .filter(this.clone() & (afresh | col("lapse_mails").lt(LAPSE_MAILS_AN_HOUR)))
        .update(values! {
            lapse_mails: db::raw!(
                "case when lapse_mails_since is null or lapse_mails_since <= {hour_ago} then 1 else lapse_mails + 1 end"
            ),
            lapse_mails_since: db::raw!(
                "case when lapse_mails_since is null or lapse_mails_since <= {hour_ago} \
                 then {now} else lapse_mails_since end"
            ),
        })
        .await?
        == 1;
    if !counted {
        return Ok(LapseMail::Paused);
    }
    let record = HeartbeatRecord::query()
        .filter(HeartbeatRecord::kind.eq(lapse.kind()))
        .filter(HeartbeatRecord::name.eq(name))
        .first()
        .await?;
    Ok(match record {
        Some(HeartbeatRecord {
            lapse_mails,
            lapse_mails_since: Some(since),
            ..
        }) if lapse_mails >= LAPSE_MAILS_AN_HOUR => LapseMail::Last {
            paused_until: since.checked_add(LAPSE_MAILS_WITHIN)?,
        },
        _ => LapseMail::Send,
    })
}

/// Whether an outage gets a mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LapseMail {
    Send,
    /// The last within the hour, which says that the outages until then go without one.
    Last {
        paused_until: Timestamp,
    },
    Paused,
}

fn lapse_fingerprint(lapse: Lapse, name: &str) -> Fingerprint {
    Fingerprint::of(&["heartbeat", lapse.exception_type(), name])
}

/// The report of a sign of life that didn't come, as an error group of its own.
fn lapse_of(record: &HeartbeatRecord, at: Timestamp) -> (Fingerprint, Occurrences) {
    let lapse = Lapse::of(record.kind);
    let place = match record.kind {
        HeartbeatKind::Queue => Place::Job {
            name: record.name.clone(),
        },
        _ => Place::Task {
            name: record.name.clone(),
        },
    };
    let expression = record.expression.as_deref().unwrap_or_default();
    (
        lapse_fingerprint(lapse, &record.name),
        Occurrences {
            exception_type: lapse.exception_type().to_owned(),
            location: None,
            message: masking::truncated(expression, NAME_LENGTH),
            place: place.truncated(NAME_LENGTH),
            count: 1,
            first_at: at,
            last_at: at,
        },
    )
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

    fn kind(self) -> HeartbeatKind {
        match self {
            Lapse::SchedulerStopped => HeartbeatKind::Scheduler,
            Lapse::QueueStalled => HeartbeatKind::Queue,
            Lapse::TaskMissed => HeartbeatKind::Task,
        }
    }

    /// The types of the error groups that report a missed sign of life.
    pub(crate) fn exception_types() -> [&'static str; 3] {
        Self::ALL.map(Self::exception_type)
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

/// A task's sign of life as the scheduler reports it, the monitor's own task standing for the scheduler. A task is
/// known by its name: given a new frequency, it keeps its row and is due by its new expression.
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
            fingerprint: Fingerprint::of(&["task", &name]).to_hex(),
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
    fn a_task_on_every_other_day_and_a_day_of_the_week_is_due_on_either_as_the_scheduler_runs_it() {
        // cron alone would read `*/2` as every day and wait for a Monday on an odd day, the 21st.
        assert_eq!(
            next_run("0 8 */2 * 1", at("2026-12-10T09:00:00Z")),
            Some(at("2026-12-11T08:00:00Z"))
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
