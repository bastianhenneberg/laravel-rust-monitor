//! The package's one switch: whether the monitor counts anything.

use laravel::feature::{self, RequireFeature, flag};

use crate::Monitor;

/// The switch for the monitor in the whole installation, stored application-wide under `monitor`, off until switched
/// on.
///
/// Off, the monitor is gone: every hook returns after reading one atomic value, so nothing is counted, written or
/// sent; its routes answer `404`, [`menu`](crate::menu) lists nothing, and its MCP tools are missing. What is stored
/// stays, and is there again once it is back on. Switch it with [`activate`] and [`deactivate`], which take effect in
/// the calling process at once and in every other server process and queue worker with its next write, within
/// seconds.
#[flag(name = "monitor")]
pub(crate) fn switched_on() -> bool {
    false
}

/// Switch the monitor on. Signs of life are expected afresh: the scheduler within the grace period, each task from its
/// next run on.
///
/// # Errors
///
/// When the switch can't be stored.
pub async fn activate() -> laravel::Result<()> {
    feature::activate(switched_on).await?;
    crate::heartbeat::expect_afresh().await?;
    follow_switch().await
}

/// Switch the monitor off.
///
/// # Errors
///
/// When the switch can't be stored.
pub async fn deactivate() -> laravel::Result<()> {
    feature::deactivate(switched_on).await?;
    follow_switch().await
}

/// Whether the monitor is switched on, as stored.
///
/// # Errors
///
/// When the switch can't be read.
pub async fn is_active() -> laravel::Result<bool> {
    feature::active(switched_on).await
}

/// Reads the stored switch into this process's recorder.
pub(crate) async fn follow_switch() -> laravel::Result<()> {
    let on = is_active().await?;
    laravel::resolve::<Monitor>().await?.recorder.switch(on);
    Ok(())
}

/// Lets the monitor's routes answer while it is switched on, and `404` otherwise.
pub(crate) fn while_switched_on() -> RequireFeature<switched_on> {
    RequireFeature::new(switched_on).otherwise(async || laravel::abort(404))
}
