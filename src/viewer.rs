//! Who may look at the monitor and who hears from it: the application answers through its user type.

use laravel::auth::Authenticatable;
use laravel::mail::Address;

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
/// use laravel::mail::Address;
/// use laravel_rust_monitor::MonitorViewer;
///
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
///         Address::new(&self.email).with_locale(&self.locale)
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

    /// Where their mail goes, and in which language: the one the address
    /// [prefers](laravel::mail::Address::with_locale), or else the application's. When the application already sends
    /// mail to its users, it is `Address::from(self)`.
    fn mail_address(&self) -> Address;
}

/// Goes on when `viewer` may look at the monitor; `404` otherwise, as if it weren't there.
pub(crate) async fn allowed<U: MonitorViewer>(viewer: &U) -> laravel::Result<()> {
    laravel::abort_unless(viewer.may_monitor().await?, 404)
}
