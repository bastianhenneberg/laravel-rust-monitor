//! The texts the monitor shows people, which the application translates.

/// A text the monitor shows people in their language, in its mails and the descriptions of its MCP tools.
///
/// Each has a key to translate it under and its English. A placeholder `:name` in a translation takes the value of the
/// same name from [`replacements`](Self::replacements).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MonitorText {
    /// The subject of the mail on an error that came up for the first time.
    NewIssue {
        /// Where it came up: a method and route, a job or a scheduled task.
        origin: String,
    },
    /// The subject of the mail on an error that came back after it was resolved.
    IssueBack {
        /// Where it came back.
        origin: String,
    },
    /// The subject of the mail after an hour with more new errors than get a mail of their own: a plural message by
    /// its [`count`](Self::count).
    MoreIssues {
        /// How many came up without a mail of their own.
        count: u64,
    },
    /// The subject of the mail when the scheduler gave no sign of life in time.
    SchedulerStopped,
    /// The subject of the mail when no worker took the job the monitor sent a queue in time.
    QueueStalled {
        /// The queue.
        origin: String,
    },
    /// The subject of the mail when the scheduler didn't start a scheduled task by its time.
    TaskMissed {
        /// The task.
        origin: String,
    },
    /// The line in the last mail within the hour on a sign of life that flaps: its outages go without a mail until
    /// then.
    Flapping {
        /// When its outages are mailed again, in UTC.
        until: String,
    },
    /// Why the mail after the hour lists no errors.
    Explained,
    /// The label of the error's type.
    Error,
    /// The label of where it happened.
    Place,
    /// The label of where in the code.
    Code,
    /// The label of the link to the monitor.
    Open,
    /// What the MCP tool `monitor_overview` does.
    OverviewTool,
    /// What the MCP tool `monitor_issues_list` does.
    IssuesTool,
    /// What the MCP tool `monitor_issue_show` does.
    IssueTool,
    /// What the MCP tool `monitor_issue_resolve` does.
    ResolveTool,
    /// What the MCP tool `monitor_issue_reopen` does.
    ReopenTool,
    /// What the MCP tool `monitor_slow_routes` does.
    RoutesTool,
    /// What the MCP tool `monitor_slow_queries` does.
    QueriesTool,
    /// What the MCP tool `monitor_jobs` does.
    JobsTool,
    /// What the MCP tool `monitor_heartbeats` does.
    HeartbeatsTool,
    /// What the MCP tool `monitor_heartbeat_forget` does.
    HeartbeatForgetTool,
}

impl MonitorText {
    /// Every key, for an application that checks it translates them all.
    pub const KEYS: &'static [&'static str] = &[
        "monitor.mail.new_issue",
        "monitor.mail.issue_back",
        "monitor.mail.more_issues",
        "monitor.mail.scheduler_stopped",
        "monitor.mail.queue_stalled",
        "monitor.mail.task_missed",
        "monitor.mail.flapping",
        "monitor.mail.explained",
        "monitor.mail.error",
        "monitor.mail.place",
        "monitor.mail.code",
        "monitor.mail.open",
        "monitor.mcp.overview",
        "monitor.mcp.issues",
        "monitor.mcp.issue",
        "monitor.mcp.resolve",
        "monitor.mcp.reopen",
        "monitor.mcp.routes",
        "monitor.mcp.queries",
        "monitor.mcp.jobs",
        "monitor.mcp.heartbeats",
        "monitor.mcp.heartbeat_forget",
    ];

    /// The key to translate it under, such as `monitor.mail.new_issue`.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            MonitorText::NewIssue { .. } => "monitor.mail.new_issue",
            MonitorText::IssueBack { .. } => "monitor.mail.issue_back",
            MonitorText::MoreIssues { .. } => "monitor.mail.more_issues",
            MonitorText::SchedulerStopped => "monitor.mail.scheduler_stopped",
            MonitorText::QueueStalled { .. } => "monitor.mail.queue_stalled",
            MonitorText::TaskMissed { .. } => "monitor.mail.task_missed",
            MonitorText::Flapping { .. } => "monitor.mail.flapping",
            MonitorText::Explained => "monitor.mail.explained",
            MonitorText::Error => "monitor.mail.error",
            MonitorText::Place => "monitor.mail.place",
            MonitorText::Code => "monitor.mail.code",
            MonitorText::Open => "monitor.mail.open",
            MonitorText::OverviewTool => "monitor.mcp.overview",
            MonitorText::IssuesTool => "monitor.mcp.issues",
            MonitorText::IssueTool => "monitor.mcp.issue",
            MonitorText::ResolveTool => "monitor.mcp.resolve",
            MonitorText::ReopenTool => "monitor.mcp.reopen",
            MonitorText::RoutesTool => "monitor.mcp.routes",
            MonitorText::QueriesTool => "monitor.mcp.queries",
            MonitorText::JobsTool => "monitor.mcp.jobs",
            MonitorText::HeartbeatsTool => "monitor.mcp.heartbeats",
            MonitorText::HeartbeatForgetTool => "monitor.mcp.heartbeat_forget",
        }
    }

    /// The number a plural message is chosen by; none for the others.
    #[must_use]
    pub fn count(&self) -> Option<u64> {
        match self {
            MonitorText::MoreIssues { count } => Some(*count),
            _ => None,
        }
    }

    /// The values of its placeholders, by name.
    #[must_use]
    pub fn replacements(&self) -> Vec<(&'static str, String)> {
        match self {
            MonitorText::NewIssue { origin }
            | MonitorText::IssueBack { origin }
            | MonitorText::QueueStalled { origin }
            | MonitorText::TaskMissed { origin } => vec![("origin", origin.clone())],
            MonitorText::MoreIssues { count } => vec![("count", count.to_string())],
            MonitorText::Flapping { until } => vec![("until", until.clone())],
            _ => Vec::new(),
        }
    }

    /// The English.
    #[must_use]
    pub fn english(&self) -> String {
        match self {
            MonitorText::NewIssue { origin } => format!("New error in {origin}"),
            MonitorText::IssueBack { origin } => format!("Error back in {origin}"),
            MonitorText::MoreIssues { count: 1 } => "1 more new error".to_owned(),
            MonitorText::MoreIssues { count } => format!("{count} more new errors"),
            MonitorText::SchedulerStopped => "The scheduler isn't running".to_owned(),
            MonitorText::QueueStalled { origin } => format!("No worker takes the jobs of the queue {origin}"),
            MonitorText::TaskMissed { origin } => format!("The scheduled task {origin} didn't run"),
            MonitorText::Flapping { until } => {
                format!("It keeps failing and coming back: until {until}, its outages go without a mail.")
            }
            MonitorText::Explained => {
                "More new errors came up in the last hour than the monitor mails about one by one.".to_owned()
            }
            MonitorText::Error => "Error".to_owned(),
            MonitorText::Place => "Where".to_owned(),
            MonitorText::Code => "In the code".to_owned(),
            MonitorText::Open => "Open in the monitor".to_owned(),
            MonitorText::OverviewTool => {
                "The monitor at a glance over the last hour, day or week: open and new errors, \
                requests, the share that failed, the 95th percentile of the response time and the slowest pages."
                    .to_owned()
            }
            MonitorText::IssuesTool => {
                "The error groups, one for each place in the code that fails, those that failed \
                last first, 25 to a page: open ones unless asked otherwise, narrowed down by where they fail."
                    .to_owned()
            }
            MonitorText::IssueTool => {
                "One error group with how often it failed in each hour of the last seven days.".to_owned()
            }
            MonitorText::ResolveTool => "Marks an error group resolved. If it fails again, it is open again and \
                announced again by mail."
                .to_owned(),
            MonitorText::ReopenTool => "Opens a resolved error group again.".to_owned(),
            MonitorText::RoutesTool => "The pages with their response times over the last hour, day or week: count, \
                failures, median, 95th and 99th percentile and longest, within 4.5 % of the exact value."
                .to_owned(),
            MonitorText::QueriesTool => "The database queries that took longer than their threshold, by their shape \
                with every value as `?`, the longest altogether first."
                .to_owned(),
            MonitorText::JobsTool => "The queued jobs with their run times over the last hour, day or week, and the \
                open error groups of jobs that failed for good."
                .to_owned(),
            MonitorText::HeartbeatsTool => "The signs of life of the scheduler, the watched queues and each scheduled \
                task: when each came last, by when the next must come, and since when it is late."
                .to_owned(),
            MonitorText::HeartbeatForgetTool => "Stops watching a sign of life, such as of a task the schedule no \
                longer has. It is watched again once it comes again."
                .to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_has_its_key_listed() {
        let texts = [
            MonitorText::NewIssue { origin: String::new() },
            MonitorText::IssueBack { origin: String::new() },
            MonitorText::MoreIssues { count: 2 },
            MonitorText::SchedulerStopped,
            MonitorText::QueueStalled { origin: String::new() },
            MonitorText::TaskMissed { origin: String::new() },
            MonitorText::Flapping { until: String::new() },
            MonitorText::Explained,
            MonitorText::Error,
            MonitorText::Place,
            MonitorText::Code,
            MonitorText::Open,
            MonitorText::OverviewTool,
            MonitorText::IssuesTool,
            MonitorText::IssueTool,
            MonitorText::ResolveTool,
            MonitorText::ReopenTool,
            MonitorText::RoutesTool,
            MonitorText::QueriesTool,
            MonitorText::JobsTool,
            MonitorText::HeartbeatsTool,
            MonitorText::HeartbeatForgetTool,
        ];

        let keys: Vec<&str> = texts.iter().map(MonitorText::key).collect();
        assert_eq!(keys, MonitorText::KEYS);
    }

    #[test]
    fn the_english_fills_in_its_values() {
        assert_eq!(
            MonitorText::NewIssue { origin: "GET /".into() }.english(),
            "New error in GET /"
        );
        assert_eq!(MonitorText::MoreIssues { count: 1 }.english(), "1 more new error");
        assert_eq!(
            MonitorText::MoreIssues { count: 3 }.replacements(),
            [("count", "3".to_owned())]
        );
    }
}
