//! The package's one switch: whether the monitor counts anything.

use laravel::feature::{self, flag};

/// The switch for the monitor in the whole installation, stored application-wide under `monitor`, off until switched
/// on.
#[flag(name = "monitor")]
pub fn recording() -> bool {
    false
}

/// Switch the monitor on.
///
/// # Errors
///
/// When the switch can't be stored.
pub async fn activate() -> laravel::Result<()> {
    feature::activate(recording).await
}

/// Switch the monitor off.
///
/// # Errors
///
/// When the switch can't be stored.
pub async fn deactivate() -> laravel::Result<()> {
    feature::deactivate(recording).await
}

/// Whether the monitor is switched on, as stored.
///
/// # Errors
///
/// When the switch can't be read.
pub async fn is_active() -> laravel::Result<bool> {
    feature::active(recording).await
}
