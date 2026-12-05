//! Who may look at the monitor and who hears from it: the application answers through its user type.

use laravel::mail::Address;

use crate::alert::MailText;

/// The application's user type, as the monitor asks it: who gets the mail on a new error, in which language.
///
/// The monitor knows nothing of roles or logins. Connect an application by implementing this for its user, such as
/// with its super admins as the recipients:
///
/// ```ignore
/// impl MonitorViewer for User {
///     async fn monitor_recipients() -> laravel::Result<Vec<Self>> {
///         User::query().filter(User::is_super_admin.eq(true)).get().await
///     }
///
///     fn translate(&self, text: MailText) -> String {
///         trans_choice_with(text.key(), text.count(), text.replacements())
///     }
/// }
/// ```
pub trait MonitorViewer: Send + Sync + Sized + 'static
where
    for<'a> Address: From<&'a Self>,
{
    /// The people who get a mail when an error comes up for the first time or comes back after it was resolved. None
    /// means no mail.
    fn monitor_recipients() -> impl Future<Output = laravel::Result<Vec<Self>>> + Send;

    /// Runs `work`, building a mail for them, in their language. Without translations, as it is.
    fn speaking<T>(&self, work: impl Future<Output = T> + Send) -> impl Future<Output = T> + Send {
        work
    }

    /// A text of the monitor's mails, in their language: translate [`MailText::key`] with its
    /// [`replacements`](MailText::replacements), and with its [`count`](MailText::count) where it has one. Without
    /// translations, the English.
    fn translate(&self, text: MailText) -> String {
        text.english()
    }
}
