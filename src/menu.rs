//! The package's page for the application's menu, as data: where it shows up is the application's decision.

use laravel::feature::Feature;
use laravel::prelude::*;

use crate::MonitorViewer;

pub use laravel_rust_support::MenuItem;

/// The pages of the package for viewers of type `U`, in menu order: the overview.
///
/// Show it to whom [`may_monitor`](crate::MonitorViewer::may_monitor) says yes: everyone else gets `404` there. None
/// while the monitor is [switched off](crate::deactivate), which it is until switched on.
///
/// # Errors
///
/// When the switch can't be read, or [`routes`](crate::routes) aren't mounted.
pub async fn menu<U: MonitorViewer>() -> laravel::Result<Vec<MenuItem>> {
    if !crate::is_active().await? {
        return Ok(Vec::new());
    }

    Ok(vec![MenuItem::new(
        "monitor.title",
        route!(crate::http::overview::<U>)?,
        <crate::switch::switched_on as Feature>::NAME,
    )])
}
