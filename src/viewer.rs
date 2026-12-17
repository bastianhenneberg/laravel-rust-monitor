//! Who may look at the monitor and who hears from it: the application answers through its user type.

use laravel::auth::Authenticatable;
use laravel::mail::Address;

use crate::text::MonitorText;

/// The application's user type, as the monitor asks it: who may look at it, who gets the mail on a new error, in
/// which language.
///
/// The monitor knows nothing of roles or logins. Connect an application by implementing this for its user, such as
/// with its super admins as the recipients:
///
/// ```no_run
/// # mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/user.rs")); }
/// # use user::User;
/// # use laravel::prelude::*;
/// # impl From<&User> for Address {
/// #     fn from(user: &User) -> Self { Self::new(&user.email) }
/// # }
/// # use laravel::mail::Address;
/// # use laravel_rust_localization::{trans_choice, trans_with};
/// # use laravel_rust_monitor::{MonitorText, MonitorViewer};
/// impl MonitorViewer for User {
///     async fn may_monitor(&self) -> laravel::Result<bool> {
///         Ok(self.is_super_admin)
///     }
///
///     async fn monitor_recipients() -> laravel::Result<Vec<Self>> {
///         User::query().filter(User::is_super_admin.eq(true)).get().await
///     }
///
///     fn mail_address(&self) -> Address {
///         Address::from(self)
///     }
///
///     fn translate(&self, text: MonitorText) -> String {
///         match text.count() {
///             Some(count) => trans_choice(text.key(), count, text.replacements()),
///             None => trans_with(text.key(), text.replacements()),
///         }
///     }
/// }
/// # fn main() {}
/// ```
pub trait MonitorViewer: Authenticatable<Id = i64> {
    /// Whether they may look at the monitor, resolve its errors and open them again. Asked first on every page,
    /// function and tool, so that losing it takes effect at once; to someone who may not, the monitor isn't there.
    fn may_monitor(&self) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// The people who get a mail when an error comes up for the first time or comes back after it was resolved. None
    /// means no mail.
    fn monitor_recipients() -> impl Future<Output = laravel::Result<Vec<Self>>> + Send;

    /// Where their mail goes, such as `Address::from(self)` when the application already sends mail to its users.
    fn mail_address(&self) -> Address;

    /// Runs `work`, building a mail for them, in their locale, as Laravel's `withLocale` does. Without translations,
    /// as it is.
    fn with_locale<T>(&self, work: impl Future<Output = T> + Send) -> impl Future<Output = T> + Send {
        work
    }

    /// A text of the monitor, in their language: translate [`MonitorText::key`] with its
    /// [`replacements`](MonitorText::replacements), and with its [`count`](MonitorText::count) where it has one.
    /// Without translations, the English.
    fn translate(&self, text: MonitorText) -> String {
        text.english()
    }
}

/// Goes on when `viewer` may look at the monitor; `404` otherwise, as if it weren't there.
pub(crate) async fn allowed<U: MonitorViewer>(viewer: &U) -> laravel::Result<()> {
    laravel::abort_unless(viewer.may_monitor().await?, 404)
}
