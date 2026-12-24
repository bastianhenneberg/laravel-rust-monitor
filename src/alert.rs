//! The mail on a new error, or on a sign of life that didn't come: sent from the tick after writing, never from a
//! request, once per group however many processes saw it. Errors get at most five mails an hour, and what goes over
//! that one mail after the hour. A sign of life that didn't come is mailed straight away, past that limit, and tried
//! again for a recipient it didn't reach.

use std::collections::HashMap;
use std::fmt::Write as _;

use laravel::cache;
use laravel::db::{self, FromRow, col, values};
use laravel::lang;
use laravel::mail::{self, Mailable, Message};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::{SignedDuration, Timestamp};

use crate::Monitor;
use crate::heartbeat::{self, Lapse, LapseMail};
use crate::http;
use crate::recorder::{Fingerprint, Occurrences};
use crate::text;
use crate::viewer::MonitorViewer;

/// How many mails on single errors go out in an hour; the rest wait for the mail after the hour.
const MAILS_AN_HOUR: u32 = 5;
/// How many hours the count of held groups stays in the cache, for a process to send it.
const HELD_FOR: i64 = 3;
/// For how long a report of a missed sign of life that nobody announced yet is looked at again, once a minute.
const LAPSE_RETRIED_FOR: SignedDuration = SignedDuration::from_hours(1);
/// How long after a mail on a missed sign of life failed it is tried again for the recipient it didn't reach, each time
/// a little longer. After the last try it is given up, and logged.
const LAPSE_RETRIES: [SignedDuration; 4] = [
    SignedDuration::from_mins(1),
    SignedDuration::from_mins(5),
    SignedDuration::from_mins(15),
    SignedDuration::from_hours(1),
];
/// The columns of a [`Due`].
const DUE: [&str; 6] = [
    "id",
    "exception_type",
    "code_location",
    "method",
    "origin",
    "returned_at",
];

/// A group to announce, as stored.
#[derive(Debug, FromRow)]
struct Due {
    id: i64,
    exception_type: String,
    code_location: Option<String>,
    method: Option<String>,
    origin: String,
    returned_at: Option<Timestamp>,
}

impl Due {
    fn origin(&self) -> String {
        crate::issue::place(self.method.as_deref(), &self.origin)
    }
}

/// A mail of the monitor. The framework builds it in the language of the address it goes to.
#[derive(Debug)]
pub(crate) enum IssueMail {
    /// An error came up for the first time, or came back after it was resolved.
    Issue {
        exception_type: String,
        code_location: Option<String>,
        origin: String,
        is_back: bool,
        link: Option<String>,
    },
    /// A sign of life didn't come. One that flaps gets no further mail until `paused_until`.
    Lapse {
        lapse: Lapse,
        origin: String,
        paused_until: Option<Timestamp>,
        link: Option<String>,
    },
    /// Errors that went over the hour's mails.
    MoreIssues { count: u64, link: Option<String> },
}

impl IssueMail {
    fn issue<U: MonitorViewer>(issue: &Due) -> Self {
        IssueMail::Issue {
            exception_type: issue.exception_type.clone(),
            code_location: issue.code_location.clone(),
            origin: issue.origin(),
            is_back: issue.returned_at.is_some(),
            link: route!(http::issue::<U>, issue.id).ok(),
        }
    }

    fn lapse<U: MonitorViewer>(issue: &Due, lapse: Lapse, paused_until: Option<Timestamp>) -> Self {
        IssueMail::Lapse {
            lapse,
            origin: issue.origin(),
            paused_until,
            link: route!(http::issue::<U>, issue.id).ok(),
        }
    }

    fn subject(&self) -> String {
        match self {
            IssueMail::Issue {
                origin, is_back: true, ..
            } => lang::get!(text::ISSUE_BACK, origin = origin),
            IssueMail::Issue { origin, .. } => lang::get!(text::NEW_ISSUE, origin = origin),
            IssueMail::Lapse { lapse, origin, .. } => match lapse {
                Lapse::SchedulerStopped => lang::get!(text::SCHEDULER_STOPPED),
                Lapse::QueueStalled => lang::get!(text::QUEUE_STALLED, origin = origin),
                Lapse::TaskMissed => lang::get!(text::TASK_MISSED, origin = origin),
            },
            IssueMail::MoreIssues { count, .. } => lang::choice!(*count, text::ONE_MORE_ISSUE, text::MORE_ISSUES),
        }
    }

    fn body(&self) -> String {
        let mut body = String::new();
        let link = match self {
            IssueMail::Issue {
                exception_type,
                code_location,
                origin,
                link,
                ..
            } => {
                let _ = writeln!(body, "{}: {exception_type}", lang::get!(text::ERROR));
                let _ = writeln!(body, "{}: {origin}", lang::get!(text::PLACE));
                if let Some(location) = code_location {
                    let _ = writeln!(body, "{}: {location}", lang::get!(text::CODE));
                }
                link
            }
            IssueMail::Lapse { paused_until, link, .. } => {
                let _ = writeln!(body, "{}", self.subject());
                if let Some(until) = paused_until {
                    let until = until.strftime("%Y-%m-%d %H:%M UTC");
                    let _ = writeln!(body, "\n{}", lang::get!(text::FLAPPING, until = until));
                }
                link
            }
            IssueMail::MoreIssues { link, .. } => {
                let _ = writeln!(body, "{}", lang::get!(text::EXPLAINED));
                link
            }
        };
        if let Some(link) = link {
            let _ = writeln!(body, "\n{}: {link}", lang::get!(text::OPEN));
        }
        body
    }
}

impl Mailable for IssueMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(self.subject())
            .text(self.body())
            // RFC 3834: sent by a machine, so that no out-of-office reply answers it.
            .header("Auto-Submitted", "auto-generated"))
    }
}

/// Mails the groups that were just written and not announced yet, then the mail after the hour, if one is due. The
/// mails link to the monitor's pages where the application mounted [`routes`](crate::routes), and leave the link out
/// where it didn't.
pub(crate) async fn announce<U: MonitorViewer>(
    monitor: &Monitor,
    written: &HashMap<Fingerprint, Occurrences>,
) -> laravel::Result<()> {
    if monitor.recorder.settings().mail {
        let retry = monitor.pace.first_retry_at(laravel::now().timestamp());
        announce_groups::<U>(written, retry).await?;
        if retry {
            retry_lapse_mails::<U>().await?;
        }
        send_digest::<U>(monitor).await?;
    }
    Ok(())
}

async fn announce_groups<U: MonitorViewer>(
    written: &HashMap<Fingerprint, Occurrences>,
    retry: bool,
) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    if written.is_empty() && !retry {
        return Ok(());
    }
    let fingerprints: Vec<String> = written.keys().map(Fingerprint::to_hex).collect();
    let mut wanted = col("fingerprint").is_in(fingerprints);
    if retry {
        wanted |= col("exception_type").is_in(Lapse::exception_types())
            & col("last_seen_at").gt(now.checked_sub(LAPSE_RETRIED_FOR)?);
    }
    let due: Vec<Due> = db::table("monitor_issues")
        .select(DUE)
        .filter(wanted & col("notified_at").is_null())
        .get()
        .await?;
    if due.is_empty() {
        return Ok(());
    }
    // Without anyone to mail, the groups stay unannounced, for the next time they fail.
    let recipients = U::monitor_recipients().await?;
    if recipients.is_empty() {
        return Ok(());
    }
    for issue in due {
        if let Some(lapse) = Lapse::from_exception_type(&issue.exception_type) {
            mail_lapse(&recipients, &issue, lapse).await?;
            continue;
        }
        if !db::transaction(async |_| claim(issue.id).await).await? {
            continue;
        }
        if rate_limit::attempt("monitor:mail", Limit::per_hour(MAILS_AN_HOUR))
            .await?
            .is_err()
        {
            hold_for_digest().await?;
            continue;
        }
        for recipient in &recipients {
            mail::to(recipient.mail_address())
                .queue(IssueMail::issue::<U>(&issue))
                .await?;
        }
    }
    Ok(())
}

/// Mails a sign of life that didn't come from here, not through a queue: the queue may be the one that stalled. It
/// comes once an outage, so it goes past the hour's limit on errors, but one that flaps gets no more than a few an
/// hour. A recipient it doesn't reach gets it in a later try of its own.
async fn mail_lapse<U: MonitorViewer>(recipients: &[U], issue: &Due, lapse: Lapse) -> laravel::Result<()> {
    let paused_until = match claim_lapse(recipients, issue, lapse).await? {
        None | Some(LapseMail::Paused) => return Ok(()),
        Some(LapseMail::Send) => None,
        Some(LapseMail::Last { paused_until }) => Some(paused_until),
    };
    for recipient in recipients {
        let address = recipient.mail_address();
        let mail = IssueMail::lapse::<U>(issue, lapse, paused_until);
        match mail::to(address.clone()).send(mail).await {
            Ok(_) => {
                db::table("monitor_lapse_mails")
                    .filter(col("issue_id").eq(issue.id) & col("address").eq(address.email()))
                    .delete()
                    .await?;
            }
            Err(error) => {
                tracing::warn!(%error, "The monitor couldn't mail that a sign of life didn't come. It tries again.");
            }
        }
    }
    Ok(())
}

/// Claims the mails on the missed sign of life `issue` for this process, and notes each recipient as not reached yet
/// in the same transaction; none when another process claimed them. A process that stops before it mailed everyone, or
/// that lost the reply to its commit, leaves the others to the later tries.
async fn claim_lapse<U: MonitorViewer>(
    recipients: &[U],
    issue: &Due,
    lapse: Lapse,
) -> laravel::Result<Option<LapseMail>> {
    let now = laravel::now().timestamp();
    let retry_at = now.checked_add(LAPSE_RETRIES[0])?;
    db::transaction(async |_| {
        if !claim(issue.id).await? {
            return Ok(None);
        }
        let mail = heartbeat::lapse_mail(lapse, &issue.origin, now).await?;
        if mail != LapseMail::Paused {
            let unreached: Vec<_> = recipients
                .iter()
                .map(|recipient| {
                    values! {
                        issue_id: issue.id,
                        address: recipient.mail_address().email(),
                        retries: 0,
                        retry_at: retry_at,
                    }
                })
                .collect();
            db::table("monitor_lapse_mails").insert_or_ignore(unreached).await?;
        }
        Ok(Some(mail))
    })
    .await
}

/// A recipient a mail on a missed sign of life didn't reach.
#[derive(Debug, FromRow)]
struct Unreached {
    id: i64,
    issue_id: i64,
    address: String,
    retries: i32,
}

/// Tries the mails on missed signs of life again for the recipients they didn't reach, each that is due once: by the
/// process whose update counts the try.
async fn retry_lapse_mails<U: MonitorViewer>() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let unreached: Vec<Unreached> = db::table("monitor_lapse_mails")
        .select(["id", "issue_id", "address", "retries"])
        .filter(col("retry_at").le(now))
        .get()
        .await?;
    if unreached.is_empty() {
        return Ok(());
    }
    let recipients = U::monitor_recipients().await?;
    for unreached in unreached {
        // None for the last try: its row is forgotten however it ends.
        let next_wait = usize::try_from(unreached.retries)
            .ok()
            .and_then(|tried| LAPSE_RETRIES.get(tried + 1));
        let ours = db::table("monitor_lapse_mails")
            .filter(col("id").eq(unreached.id) & col("retries").eq(unreached.retries))
            .update(values! {
                retries: unreached.retries + 1,
                retry_at: now.checked_add(next_wait.copied().unwrap_or(LAPSE_RETRIES[LAPSE_RETRIES.len() - 1]))?,
            })
            .await?
            == 1;
        if !ours {
            continue;
        }
        let issue: Option<Due> = db::table("monitor_issues")
            .select(DUE)
            .filter(col("id").eq(unreached.issue_id))
            .first()
            .await?;
        let lapse = issue
            .as_ref()
            .and_then(|issue| Lapse::from_exception_type(&issue.exception_type));
        let recipient = recipients
            .iter()
            .find(|recipient| recipient.mail_address().email() == unreached.address);
        let (Some(issue), Some(lapse), Some(recipient)) = (issue, lapse, recipient) else {
            reached(unreached.id).await?;
            continue;
        };
        let mail = IssueMail::lapse::<U>(&issue, lapse, None);
        match mail::to(recipient.mail_address()).send(mail).await {
            Ok(_) => reached(unreached.id).await?,
            Err(error) if next_wait.is_none() => {
                tracing::warn!(%error, "The monitor couldn't mail that a sign of life didn't come, and gave up.");
                reached(unreached.id).await?;
            }
            Err(error) => {
                tracing::warn!(%error, "The monitor couldn't mail that a sign of life didn't come. It tries again.");
            }
        }
    }
    Ok(())
}

/// Forgets a recipient a mail didn't reach: reached since, given up, or no longer one to mail.
async fn reached(id: i64) -> laravel::Result<()> {
    db::table("monitor_lapse_mails")
        .filter(col("id").eq(id))
        .delete()
        .await?;
    Ok(())
}

/// Whether this process announces the group: the one whose update marks it wins, however many processes saw it. Run in
/// a transaction, where the framework doesn't run the update again after a lost connection, and then finds the group
/// marked by its own first run. An error at most once: when queueing its mail fails after, the group stays without one
/// rather than getting two.
pub(crate) async fn claim(issue: i64) -> laravel::Result<bool> {
    let marked = db::table("monitor_issues")
        .filter(col("id").eq(issue) & col("notified_at").is_null())
        .update(values! { notified_at: laravel::now().timestamp() })
        .await?;
    Ok(marked == 1)
}

/// Counts a group that went over the hour's mails, under the hour, for the mail after it. The count lives in the cache,
/// so that any process sends it, even when the one that held it back has restarted since.
async fn hold_for_digest() -> laravel::Result<()> {
    cache::increment_or_add(&format!("monitor:held:{}", current_hour()), 1, HELD_FOR.hours()).await?;
    Ok(())
}

/// Once an hour, each process looks at the hours before that are still in the cache: for each that held groups back,
/// one process sends what all processes held in it.
async fn send_digest<U: MonitorViewer>(monitor: &Monitor) -> laravel::Result<()> {
    let now = current_hour();
    if !monitor.first_look_in(now) {
        return Ok(());
    }
    for hour in now - HELD_FOR + 1..now {
        let Some(count) = cache::get::<i64>(&format!("monitor:held:{hour}")).await? else {
            continue;
        };
        // Without anyone to mail, the count stays, for the next hour's look.
        let recipients = U::monitor_recipients().await?;
        if recipients.is_empty() {
            return Ok(());
        }
        if !cache::add(&format!("monitor:digest:{hour}"), true, HELD_FOR.hours()).await? {
            continue;
        }
        cache::forget(&format!("monitor:held:{hour}")).await?;
        mail_digest(&recipients, u64::try_from(count).unwrap_or_default()).await?;
    }
    Ok(())
}

async fn mail_digest<U: MonitorViewer>(recipients: &[U], count: u64) -> laravel::Result<()> {
    for recipient in recipients {
        let mail = IssueMail::MoreIssues {
            count,
            link: route!(http::issues::<U>).ok(),
        };
        mail::to(recipient.mail_address()).queue(mail).await?;
    }
    Ok(())
}

fn current_hour() -> i64 {
    laravel::now().timestamp().as_second().div_euclid(3600)
}
