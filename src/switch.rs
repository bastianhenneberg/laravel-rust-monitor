//! The package's one switch: whether the monitor counts anything.

use laravel::feature::{self, flag};

use crate::Monitor;

/// The switch for the monitor in the whole installation, stored application-wide under `monitor`, off until switched
/// on.
///
/// Off, every hook returns after reading one atomic value: nothing is counted, written or sent. What is stored stays
/// and can still be looked at. Switch it with [`activate`] and [`deactivate`], which take effect in the calling
/// process at once and in every other server process and queue worker with its next write, within seconds.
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
    feature::activate(recording).await?;
    follow_switch().await
}

/// Switch the monitor off.
///
/// # Errors
///
/// When the switch can't be stored.
pub async fn deactivate() -> laravel::Result<()> {
    feature::deactivate(recording).await?;
    follow_switch().await
}

/// Whether the monitor is switched on, as stored.
///
/// # Errors
///
/// When the switch can't be read.
pub async fn is_active() -> laravel::Result<bool> {
    feature::active(recording).await
}

/// Reads the stored switch into this process's recorder.
pub(crate) async fn follow_switch() -> laravel::Result<()> {
    let on = is_active().await?;
    laravel::resolve::<Monitor>().await?.recorder.switch(on);
    Ok(())
}
