//! What the monitor says in its mails and the descriptions of its MCP tools, in English.
//!
//! The English text is the key of its translation in `lang`, which the framework looks up with `lang::get!`.

/// The subject of the mail on an error that came up for the first time.
pub(crate) const NEW_ISSUE: &str = "New error in :origin";
/// The subject of the mail on an error that came back after it was resolved.
pub(crate) const ISSUE_BACK: &str = "Error back in :origin";
/// The subject of the mail after an hour with more new errors than get a mail of their own.
pub(crate) const MORE_ISSUES: &str = ":count more new errors";
/// [`MORE_ISSUES`] for one, its singular for `lang::choice!`.
pub(crate) const ONE_MORE_ISSUE: &str = "1 more new error";
/// The subject of the mail when the scheduler gave no sign of life in time.
pub(crate) const SCHEDULER_STOPPED: &str = "The scheduler isn't running";
/// The subject of the mail when no worker took the job the monitor sent a queue in time.
pub(crate) const QUEUE_STALLED: &str = "No worker takes the jobs of the queue :origin";
/// The subject of the mail when the scheduler didn't start a scheduled task by its time.
pub(crate) const TASK_MISSED: &str = "The scheduled task :origin didn't run";
/// The line in the last mail within the hour on a sign of life that flaps, with the time of the next one in UTC.
pub(crate) const FLAPPING: &str = "It keeps failing and coming back: until :until, its outages go without a mail.";
/// Why the mail after the hour lists no errors.
pub(crate) const EXPLAINED: &str = "More new errors came up in the last hour than the monitor mails about one by one.";
/// The label of the error's type.
pub(crate) const ERROR: &str = "Error";
/// The label of where it happened.
pub(crate) const PLACE: &str = "Where";
/// The label of where in the code.
pub(crate) const CODE: &str = "In the code";
/// The label of the link to the monitor.
pub(crate) const OPEN: &str = "Open in the monitor";

/// What the monitor's MCP tools do.
#[cfg(feature = "mcp")]
pub(crate) mod tools {
    /// `monitor_overview`.
    pub(crate) const OVERVIEW: &str = "The monitor at a glance over the last hour, day or week: open and new errors, \
        requests, the share that failed, the 95th percentile of the response time and the slowest pages.";
    /// `monitor_issues_list`.
    pub(crate) const ISSUES: &str = "The error groups, one for each place in the code that fails, those that failed \
        last first, 25 to a page: open ones unless asked otherwise, narrowed down by where they fail.";
    /// `monitor_issue_show`.
    pub(crate) const ISSUE: &str = "One error group with how often it failed in each hour of the last seven days.";
    /// `monitor_issue_resolve`.
    pub(crate) const RESOLVE: &str = "Marks an error group resolved. If it fails again, it is open again and \
        announced again by mail.";
    /// `monitor_issue_reopen`.
    pub(crate) const REOPEN: &str = "Opens a resolved error group again.";
    /// `monitor_slow_routes`.
    pub(crate) const ROUTES: &str = "The pages with their response times over the last hour, day or week: count, \
        failures, median, 95th and 99th percentile and longest, within 4.5 % of the exact value.";
    /// `monitor_slow_queries`.
    pub(crate) const QUERIES: &str = "The database queries that took longer than their threshold, by their shape \
        with every value as `?`, the longest altogether first.";
    /// `monitor_jobs`.
    pub(crate) const JOBS: &str = "The queued jobs with their run times over the last hour, day or week, and the \
        open error groups of jobs that failed for good.";
    /// `monitor_heartbeats`.
    pub(crate) const HEARTBEATS: &str = "The signs of life of the scheduler, the watched queues and each scheduled \
        task: when each came last, by when the next must come, and since when it is late.";
    /// `monitor_heartbeat_forget`.
    pub(crate) const FORGET_HEARTBEAT: &str = "Stops watching a sign of life, such as of a task the schedule no \
        longer has. It is watched again once it comes again.";
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    /// The text of each constant above, as its source spells it.
    fn texts() -> BTreeSet<String> {
        let source = include_str!("text.rs");
        let source = source.split("#[cfg(test)]").next().unwrap_or_default();
        source
            .split(": &str = \"")
            .skip(1)
            .map(|rest| rest.split("\";\n").next().unwrap_or_default())
            .map(|literal| literal.split("\\\n").map(str::trim_start).collect())
            .collect()
    }

    #[test]
    fn every_text_is_translated_into_german() {
        let german: BTreeMap<String, serde_json::Value> =
            serde_json::from_str(include_str!("../lang/de.json")).unwrap();
        let mut texts = texts();
        // The translation of a text with a count stands under its plural.
        assert!(texts.remove(super::ONE_MORE_ISSUE));

        assert_eq!(german.keys().cloned().collect::<BTreeSet<_>>(), texts);
    }
}
