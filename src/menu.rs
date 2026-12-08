//! The package's page for the application's menu, as data: where it shows up is the application's decision.

use laravel::feature::Feature;
use laravel::prelude::*;
use serde::Serialize;

use crate::MonitorViewer;

/// A page of the package an application may list in its menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MenuItem {
    /// The key of its name in the package's wording, `monitor.title`.
    pub label: &'static str,
    /// Where it is, as the application mounted [`routes`](crate::routes).
    pub href: String,
    /// The stored name of the flag that switches the monitor, `monitor`.
    pub flag: &'static str,
}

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

    Ok(vec![MenuItem {
        label: "monitor.title",
        href: route!(crate::http::overview::<U>)?,
        flag: <crate::switch::switched_on as Feature>::NAME,
    }])
}
