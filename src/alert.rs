//! The mail on a new error: sent from the tick after writing, never from a request, once per group however many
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
use crate::http;
use crate::recorder::{Fingerprint, Occurrences};
use crate::viewer::MonitorViewer;

/// How many mails on single errors go out in an hour; the rest wait for the mail after the hour.
const MAILS_AN_HOUR: u32 = 5;
/// How many hours the count of held groups stays in the cache, for a process to send it.
const HELD_FOR: i64 = 3;

/// A text of the monitor's mails, by a key to translate it under and its English. A placeholder `:name` in a
/// translation takes the value of the same name from [`replacements`](Self::replacements).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MailText {
    /// The subject of the mail on an error that came up for the first time.
    NewIssue {
        /// Where it came up: a method and route, a job or a scheduled task.
        origin: String,
    },
    /// The subject of the mail on an error that came back after it was resolved.
    IssueBack {
        /// Where it came back.
        origin: String,
    },
    /// The subject of the mail after an hour with more new errors than get a mail of their own: a plural message by
    /// its [`count`](Self::count).
    MoreIssues {
        /// How many came up without a mail of their own.
        count: u64,
    },
    /// Why the mail after the hour lists no errors.
    Explained,
    /// The label of the error's type.
    Error,
    /// The label of where it happened.
    Place,
    /// The label of where in the code.
    Code,
    /// The label of the link to the monitor.
    Open,
}

impl MailText {
    /// Every key, for an application that checks it translates them all.
    pub const KEYS: &'static [&'static str] = &[
        "monitor.mail.new_issue",
        "monitor.mail.issue_back",
        "monitor.mail.more_issues",
        "monitor.mail.explained",
        "monitor.mail.error",
        "monitor.mail.place",
        "monitor.mail.code",
        "monitor.mail.open",
    ];

    /// The key to translate it under, such as `monitor.mail.new_issue`.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            MailText::NewIssue { .. } => "monitor.mail.new_issue",
            MailText::IssueBack { .. } => "monitor.mail.issue_back",
            MailText::MoreIssues { .. } => "monitor.mail.more_issues",
            MailText::Explained => "monitor.mail.explained",
            MailText::Error => "monitor.mail.error",
            MailText::Place => "monitor.mail.place",
            MailText::Code => "monitor.mail.code",
            MailText::Open => "monitor.mail.open",
        }
    }

    /// The number a plural message is chosen by; none for the others.
    #[must_use]
    pub fn count(&self) -> Option<u64> {
        match self {
            MailText::MoreIssues { count } => Some(*count),
            _ => None,
        }
    }

    /// The values of its placeholders, by name.
    #[must_use]
    pub fn replacements(&self) -> Vec<(&'static str, String)> {
        match self {
            MailText::NewIssue { origin } | MailText::IssueBack { origin } => vec![("origin", origin.clone())],
            MailText::MoreIssues { count } => vec![("count", count.to_string())],
            _ => Vec::new(),
        }
    }

    /// The English.
    #[must_use]
    pub fn english(&self) -> String {
        match self {
            MailText::NewIssue { origin } => format!("New error in {origin}"),
            MailText::IssueBack { origin } => format!("Error back in {origin}"),
            MailText::MoreIssues { count: 1 } => "1 more new error".to_owned(),
            MailText::MoreIssues { count } => format!("{count} more new errors"),
            MailText::Explained => {
                "More new errors came up in the last hour than the monitor mails about one by one.".to_owned()
            }
            MailText::Error => "Error".to_owned(),
            MailText::Place => "Where".to_owned(),
            MailText::Code => "In the code".to_owned(),
            MailText::Open => "Open in the monitor".to_owned(),
        }
    }
}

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
    let recipients = U::monitor_recipients().await?;
    for issue in due {
        if !claim(issue.id).await? || recipients.is_empty() {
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
            let mail = recipient.with_locale(async { issue_mail(recipient, &issue) }).await;
            mail::to(recipient.mail_address()).queue(mail).await?;
        }
    }
    Ok(())
}

/// Whether this process announces the group: the one whose update marks it wins, however many processes saw it. At
/// most once: when queueing the mail fails after, the group stays without one rather than getting two.
pub(crate) async fn claim(issue: i64) -> laravel::Result<bool> {
    let marked = db::table("monitor_issues")
        .filter(col("id").eq(issue) & col("notified_at").is_null())
        .update(values! { notified_at: laravel::now().timestamp() })
        .await?;
    Ok(marked == 1)
}

fn issue_mail<U: MonitorViewer>(recipient: &U, issue: &Due) -> IssueMail {
    let origin = issue.origin();
    let subject = recipient.translate(if issue.returned_at.is_some() {
        MailText::IssueBack { origin: origin.clone() }
    } else {
        MailText::NewIssue { origin: origin.clone() }
    });
    let mut body = format!(
        "{}: {}\n{}: {origin}\n",
        recipient.translate(MailText::Error),
        issue.exception_type,
        recipient.translate(MailText::Place),
    );
    if let Some(location) = &issue.code_location {
        let _ = writeln!(body, "{}: {location}", recipient.translate(MailText::Code));
    }
    if let Ok(link) = route!(http::issue::<U>, issue.id) {
        let _ = write!(body, "\n{}: {link}\n", recipient.translate(MailText::Open));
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
        if !cache::add(&format!("monitor:digest:{hour}"), true, HELD_FOR.hours()).await? {
            continue;
        }
        cache::forget(&format!("monitor:held:{hour}")).await?;
        mail_digest::<U>(u64::try_from(count).unwrap_or_default()).await?;
    }
    Ok(())
}

async fn mail_digest<U: MonitorViewer>(count: u64) -> laravel::Result<()> {
    for recipient in &U::monitor_recipients().await? {
        let mail = recipient
            .with_locale(async {
                let mut body = format!("{}\n", recipient.translate(MailText::Explained));
                if let Ok(link) = route!(http::issues::<U>) {
                    let _ = write!(body, "\n{}: {link}\n", recipient.translate(MailText::Open));
                }
                IssueMail {
                    subject: recipient.translate(MailText::MoreIssues { count }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_has_its_key_listed() {
        let texts = [
            MailText::NewIssue { origin: String::new() },
            MailText::IssueBack { origin: String::new() },
            MailText::MoreIssues { count: 2 },
            MailText::Explained,
            MailText::Error,
            MailText::Place,
            MailText::Code,
            MailText::Open,
        ];

        let keys: Vec<&str> = texts.iter().map(MailText::key).collect();
        assert_eq!(keys, MailText::KEYS);
    }

    #[test]
    fn the_english_fills_in_its_values() {
        assert_eq!(
            MailText::NewIssue { origin: "GET /".into() }.english(),
            "New error in GET /"
        );
        assert_eq!(MailText::MoreIssues { count: 1 }.english(), "1 more new error");
        assert_eq!(
            MailText::MoreIssues { count: 3 }.replacements(),
            [("count", "3".to_owned())]
        );
    }
}
