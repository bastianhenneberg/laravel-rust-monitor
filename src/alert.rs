//! The mail on a new error: sent from the tick after writing, never from a request, once per group however many
//! processes saw it, at most five an hour, and what goes over that as one mail after the hour.

use std::collections::HashMap;
use std::fmt::Write as _;

use laravel::cache;
use laravel::db::{self, FromRow, col, values};
use laravel::mail::{self, Address, Mailable, Message};
use laravel::rate_limit::{self, Limit};
use laravel::time::ToSpan;
use laravel::url;

use crate::Monitor;
use crate::recorder::{Fingerprint, Occurrences};
use crate::viewer::MonitorViewer;

/// How many mails on single errors go out in an hour; the rest wait for the mail after the hour.
const MAILS_AN_HOUR: u32 = 5;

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
    fingerprint: String,
    exception_type: String,
    code_location: Option<String>,
    method: Option<String>,
    origin: String,
    occurrences: i64,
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

/// Mails the groups that were just written and not announced yet, then the mail after the hour, if one is due.
pub(crate) async fn announce<U: MonitorViewer>(
    monitor: &Monitor,
    written: &HashMap<Fingerprint, Occurrences>,
) -> laravel::Result<()>
where
    for<'a> Address: From<&'a U>,
{
    if monitor.recorder.settings().mail {
        announce_groups::<U>(monitor, written).await?;
        send_digest::<U>(monitor).await?;
    }
    Ok(())
}

async fn announce_groups<U: MonitorViewer>(
    monitor: &Monitor,
    written: &HashMap<Fingerprint, Occurrences>,
) -> laravel::Result<()>
where
    for<'a> Address: From<&'a U>,
{
    if written.is_empty() {
        return Ok(());
    }
    let fingerprints: Vec<String> = written.keys().map(|fingerprint| fingerprint.to_hex()).collect();
    let due: Vec<Due> = db::table("monitor_issues")
        .select([
            "id",
            "fingerprint",
            "exception_type",
            "code_location",
            "method",
            "origin",
            "occurrences",
        ])
        .filter(col("fingerprint").is_in(fingerprints) & col("notified_at").is_null())
        .get()
        .await?;
    if due.is_empty() {
        return Ok(());
    }
    let recipients = U::monitor_recipients().await?;
    let seen_in_window: HashMap<String, u64> = written
        .iter()
        .map(|(fingerprint, issue)| (fingerprint.to_hex(), issue.count))
        .collect();
    for issue in due {
        if !claim(issue.id).await? || recipients.is_empty() {
            continue;
        }
        if rate_limit::attempt("monitor:mail", Limit::per_hour(MAILS_AN_HOUR))
            .await?
            .is_err()
        {
            hold_for_digest(monitor).await?;
            continue;
        }
        let seen_now = seen_in_window.get(&issue.fingerprint).copied().unwrap_or_default();
        let back = u64::try_from(issue.occurrences).is_ok_and(|seen| seen > seen_now);
        for recipient in &recipients {
            let mail = recipient.speaking(async { issue_mail(recipient, &issue, back) }).await;
            mail::to(recipient).queue(mail).await?;
        }
    }
    Ok(())
}

/// Whether this process announces the group: the one whose update marks it wins, however many processes saw it.
pub(crate) async fn claim(issue: i64) -> laravel::Result<bool> {
    let marked = db::table("monitor_issues")
        .filter(col("id").eq(issue) & col("notified_at").is_null())
        .update(values! { notified_at: laravel::now().timestamp() })
        .await?;
    Ok(marked == 1)
}

fn issue_mail<U: MonitorViewer>(recipient: &U, issue: &Due, back: bool) -> IssueMail
where
    for<'a> Address: From<&'a U>,
{
    let origin = issue.origin();
    let subject = recipient.translate(if back {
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
    let _ = write!(
        body,
        "\n{}: {}\n",
        recipient.translate(MailText::Open),
        issue_url(issue.id)
    );
    IssueMail { subject, body }
}

fn issue_url(issue: i64) -> String {
    url::to(&format!("/monitor/issues/{issue}"))
}

/// Counts a group that went over the hour's mails, under the hour, for the mail after it.
async fn hold_for_digest(monitor: &Monitor) -> laravel::Result<()> {
    let hour = current_hour();
    cache::increment_or_add(&format!("monitor:held:{hour}"), 1, 2.hours()).await?;
    *monitor.held_since() = Some(hour);
    Ok(())
}

/// Once an hour with held groups is over, one process sends what all processes held in it.
async fn send_digest<U: MonitorViewer>(monitor: &Monitor) -> laravel::Result<()>
where
    for<'a> Address: From<&'a U>,
{
    let hour = {
        let mut held = monitor.held_since();
        match *held {
            Some(hour) if hour < current_hour() => {
                *held = None;
                hour
            }
            _ => return Ok(()),
        }
    };
    if !cache::add(&format!("monitor:digest:{hour}"), true, 2.hours()).await? {
        return Ok(());
    }
    let Some(count) = cache::pull::<i64>(&format!("monitor:held:{hour}")).await? else {
        return Ok(());
    };
    let count = u64::try_from(count).unwrap_or_default();
    for recipient in &U::monitor_recipients().await? {
        let mail = recipient
            .speaking(async {
                IssueMail {
                    subject: recipient.translate(MailText::MoreIssues { count }),
                    body: format!(
                        "{}\n\n{}: {}\n",
                        recipient.translate(MailText::Explained),
                        recipient.translate(MailText::Open),
                        url::to("/monitor")
                    ),
                }
            })
            .await;
        mail::to(recipient).queue(mail).await?;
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
