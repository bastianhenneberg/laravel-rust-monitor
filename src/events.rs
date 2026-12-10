//! Events the package dispatches when someone resolves an error group, opens it again or stops watching a sign of
//! life, for the application's listeners, such as an audit log.
//!
//! Each is dispatched inside the transaction that makes the change. Listen with `#[listener(at_dispatch)]` to act in
//! that transaction, so the change and what the listener writes are kept or undone together. A group the tick opens
//! again because it failed again dispatches nothing: nobody did that.

use laravel::event::Event;

use crate::heartbeat::HeartbeatKind;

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

/// A sign of life is no longer watched: on the page of signs of life or with the MCP tool `monitor_heartbeat_forget`.
#[derive(Debug, Clone, Event)]
#[non_exhaustive]
pub struct HeartbeatForgotten {
    /// The sign of life's key, which no longer exists.
    pub heartbeat_id: i64,
    /// What gave it.
    pub kind: HeartbeatKind,
    /// `schedule:run`, the queue, or the task's name, as it was when it was forgotten.
    pub name: String,
    /// Who stopped watching it.
    pub by: i64,
}
