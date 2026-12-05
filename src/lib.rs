//! Watches a Laravel for Rust application in production, from inside the application.
#![warn(
    missing_docs,
    missing_debug_implementations,
    clippy::clone_on_ref_ptr,
    clippy::missing_errors_doc,
    clippy::must_use_candidate
)]

mod switch;

use laravel::foundation::ServiceProvider;

pub use switch::{activate, deactivate, is_active, recording};

/// Adds the monitor to an application. Add it in the app's `with_providers`.
#[derive(Debug, Default)]
pub struct MonitorServiceProvider;

impl MonitorServiceProvider {
    /// The monitor with its defaults.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl ServiceProvider for MonitorServiceProvider {}
