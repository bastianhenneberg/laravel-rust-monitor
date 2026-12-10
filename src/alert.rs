//! The mail on a new error, or on a sign of life that didn't come: sent from the tick after writing, never from a request, once per group however many
//! processes saw it, at most five an hour, and what goes over that as one mail after the hour.

use std::collections::HashMap;
use std::fmt::Write as _;

use laravel::cache;
use laravel::db::{self, FromRow, col, values};
use laravel::mail::{self, Mailable, Message};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;

use crate::Monitor;
use crate::heartbeat::Lapse;
use crate::http;
use crate::recorder::{Fingerprint, Occurrences};
use crate::text::MonitorText;
use crate::viewer::MonitorViewer;

/// How many mails on single errors go out in an hour; the rest wait for the mail after the hour.
const MAILS_AN_HOUR: u32 = 5;
/// How many hours the count of held groups stays in the cache, for a process to send it.
const HELD_FOR: i64 = 3;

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
        match &self.method {
            Some(method) => format!("{method} {}", self.origin),
            None => self.origin.clone(),
        }
    }
}

/// The mail on one error group, as its recipient reads it.
#[derive(Debug)]
pub(crate) struct IssueMail {
    subject: String,
    body: String,
}

impl Mailable for IssueMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(&self.subject)
            .text(&self.body)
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
        announce_groups::<U>(written).await?;
        send_digest::<U>(monitor).await?;
    }
    Ok(())
}

async fn announce_groups<U: MonitorViewer>(written: &HashMap<Fingerprint, Occurrences>) -> laravel::Result<()> {
    if written.is_empty() {
        return Ok(());
    }
    let fingerprints: Vec<String> = written.keys().map(|fingerprint| fingerprint.to_hex()).collect();
    let due: Vec<Due> = db::table("monitor_issues")
        .select([
            "id",
            "exception_type",
            "code_location",
            "method",
            "origin",
            "returned_at",
        ])
        .filter(col("fingerprint").is_in(fingerprints) & col("notified_at").is_null())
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
        if !claim(issue.id).await? {
            continue;
        }
        if rate_limit::attempt("monitor:mail", Limit::per_hour(MAILS_AN_HOUR))
            .await?
            .is_err()
        {
            hold_for_digest().await?;
            continue;
        }
        // A sign of life that didn't come may be the queue's own worker: its mail goes out from here, not through it.
        let lapse = Lapse::from_exception_type(&issue.exception_type).is_some();
        for recipient in &recipients {
            let mail = recipient.with_locale(async { issue_mail(recipient, &issue) }).await;
            let to = mail::to(recipient.mail_address());
            if lapse {
                to.send(mail).await?;
            } else {
                to.queue(mail).await?;
            }
        }
    }
    Ok(())
}

/// Whether this process announces the group: the one whose update marks it wins, however many processes saw it. At
/// most once: when sending or queueing the mail fails after, the group stays without one rather than getting two.
pub(crate) async fn claim(issue: i64) -> laravel::Result<bool> {
    let marked = db::table("monitor_issues")
        .filter(col("id").eq(issue) & col("notified_at").is_null())
        .update(values! { notified_at: laravel::now().timestamp() })
        .await?;
    Ok(marked == 1)
}

fn issue_mail<U: MonitorViewer>(recipient: &U, issue: &Due) -> IssueMail {
    let origin = issue.origin();
    if let Some(lapse) = Lapse::from_exception_type(&issue.exception_type) {
        return lapse_mail(recipient, issue, lapse, origin);
    }
    let subject = recipient.translate(if issue.returned_at.is_some() {
        MonitorText::IssueBack { origin: origin.clone() }
    } else {
        MonitorText::NewIssue { origin: origin.clone() }
    });
    let mut body = format!(
        "{}: {}\n{}: {origin}\n",
        recipient.translate(MonitorText::Error),
        issue.exception_type,
        recipient.translate(MonitorText::Place),
    );
    if let Some(location) = &issue.code_location {
        let _ = writeln!(body, "{}: {location}", recipient.translate(MonitorText::Code));
    }
    if let Ok(link) = route!(http::issue::<U>, issue.id) {
        let _ = write!(body, "\n{}: {link}\n", recipient.translate(MonitorText::Open));
    }
    IssueMail { subject, body }
}

/// The mail on a sign of life that didn't come: what is late, and where to see the signs of life.
fn lapse_mail<U: MonitorViewer>(recipient: &U, issue: &Due, lapse: Lapse, origin: String) -> IssueMail {
    let subject = recipient.translate(match lapse {
        Lapse::SchedulerStopped => MonitorText::SchedulerStopped,
        Lapse::QueueStalled => MonitorText::QueueStalled { origin },
        Lapse::TaskMissed => MonitorText::TaskMissed { origin },
    });
    let mut body = format!("{subject}\n");
    if let Ok(link) = route!(http::issue::<U>, issue.id) {
        let _ = write!(body, "\n{}: {link}\n", recipient.translate(MonitorText::Open));
    }
    IssueMail { subject, body }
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
        let mail = recipient
            .with_locale(async {
                let mut body = format!("{}\n", recipient.translate(MonitorText::Explained));
                if let Ok(link) = route!(http::issues::<U>) {
                    let _ = write!(body, "\n{}: {link}\n", recipient.translate(MonitorText::Open));
                }
                IssueMail {
                    subject: recipient.translate(MonitorText::MoreIssues { count }),
                    body,
                }
            })
            .await;
        mail::to(recipient.mail_address()).queue(mail).await?;
    }
    Ok(())
}

fn current_hour() -> i64 {
    laravel::now().timestamp().as_second().div_euclid(3600)
}
