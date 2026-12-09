//! Events the package dispatches when someone resolves an error group or opens it again, for the application's
//! listeners, such as an audit log.
//!
//! Each is dispatched inside the transaction that makes the change. Listen with `#[listener(at_dispatch)]` to act in
//! that transaction, so the change and what the listener writes are kept or undone together. A group the tick opens
//! again because it failed again dispatches nothing: nobody did that.

use laravel::event::Event;

/// An error group was resolved: on its page, with the MCP tool `monitor_issue_resolve` or with `monitor:resolve`.
#[derive(Debug, Clone, Event)]
#[non_exhaustive]
pub struct IssueResolved {
    /// The group.
    pub issue_id: i64,
    /// Who resolved it, `None` on the console.
    pub by: Option<i64>,
}

/// A resolved error group was opened again: on its page or with the MCP tool `monitor_issue_reopen`.
#[derive(Debug, Clone, Event)]
#[non_exhaustive]
pub struct IssueReopened {
    /// The group.
    pub issue_id: i64,
    /// Who opened it again.
    pub by: i64,
}
