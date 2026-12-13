type MonitorPeriod = "hour" | "day" | "week";
type MonitorTimingSort = "p95" | "p99" | "count" | "failures";
type MonitorDirection = "asc" | "desc";
type MonitorTiming = { 
/**
 * The method and route pattern, such as `GET /users/{user}`, or the job's name.
 */
name: string, 
/**
 * How often it ran.
 */
count: number, 
/**
 * How often it failed: a server error, or a failed job.
 */
failures: number, 
/**
 * How often it took longer than its threshold.
 */
slow: number, 
/**
 * The median.
 */
p50_ms: number, 
/**
 * The 95th percentile.
 */
p95_ms: number, 
/**
 * The 99th percentile.
 */
p99_ms: number, 
/**
 * The longest.
 */
max_ms: number, };
type MonitorSlowQuery = { 
/**
 * The connection it ran on.
 */
connection: string, 
/**
 * The query, with placeholders instead of values.
 */
sql: string, 
/**
 * Where the application built it, last seen.
 */
code_location: string, 
/**
 * How often it was slow.
 */
count: number, 
/**
 * The time it took altogether.
 */
total_ms: number, 
/**
 * The longest.
 */
max_ms: number, };
type MonitorOverview = { 
/**
 * The period it covers.
 */
period: MonitorPeriod, 
/**
 * Error groups nobody resolved.
 */
open_issues: number, 
/**
 * Error groups that came up for the first time within the period.
 */
new_issues: number, 
/**
 * Requests within the period.
 */
requests: number, 
/**
 * Of them, how many answered with a server error.
 */
failures: number, 
/**
 * The 95th percentile of all requests, none without requests.
 */
p95_ms: number | null, 
/**
 * The routes with the highest 95th percentile.
 */
slowest: Array<MonitorTiming>, 
/**
 * Signs of life that are late now: the scheduler, a watched queue or a scheduled task.
 */
late_heartbeats: number, };
type MonitorJobsReport = { 
/**
 * Each job that ran.
 */
jobs: Array<MonitorTiming>, 
/**
 * Open error groups of jobs, those that failed last first.
 */
failing: Array<MonitorIssue>, };
type MonitorIssueKind = "request" | "job" | "task";
type MonitorIssueStatus = "open" | "resolved" | "all";
type MonitorIssueState = { "status": "open" } | { "status": "resolved", 
/**
 * When.
 */
at: string, 
/**
 * Who, by their key; none when it was resolved on the console.
 */
by: number | null, };
type MonitorIssue = { 
/**
 * Its key.
 */
id: number, 
/**
 * Where it fails.
 */
kind: MonitorIssueKind, 
/**
 * The error's type, such as `std::io::Error`.
 */
exception_type: string, 
/**
 * The place in the code, `path:line`, without the machine's paths; none when the error didn't say.
 */
code_location: string | null, 
/**
 * The latest message, with every value masked; empty unless the application keeps messages
 * ([`keep_error_messages`](crate::MonitorServiceProvider::keep_error_messages)).
 */
message: string, 
/**
 * The method of the request it failed in last, for a request.
 */
method: string | null, 
/**
 * The route pattern, job or scheduled task it failed in last.
 */
origin: string, 
/**
 * How often it failed.
 */
occurrences: number, 
/**
 * When it failed first.
 */
first_seen_at: string, 
/**
 * When it failed last.
 */
last_seen_at: string, resolved_at: string | null, resolved_by: number | null, };
type MonitorIssueHour = { 
/**
 * The start of the hour.
 */
hour: string, 
/**
 * How often.
 */
count: number, };
type MonitorIssueDetail = { 
/**
 * The group.
 */
issue: MonitorIssue, 
/**
 * Whether it still needs someone.
 */
state: MonitorIssueState, 
/**
 * Each hour it failed in, and how often.
 */
hours: Array<MonitorIssueHour>, };
type MonitorHeartbeatKind = "scheduler" | "queue" | "task";
type MonitorHeartbeat = { 
/**
 * Its key.
 */
id: number, 
/**
 * What gives it.
 */
kind: MonitorHeartbeatKind, 
/**
 * `schedule:run`, the queue, or the task's name.
 */
name: string, 
/**
 * A task's five-field cron expression, in UTC.
 */
expression: string | null, 
/**
 * When it last gave a sign of life: the scheduler ran, a worker took the queue's job, or the scheduler started or
 * skipped the task.
 */
last_seen_at: string | null, 
/**
 * When the scheduler last started the task, rather than skipping it.
 */
last_ran_at: string | null, 
/**
 * By when the next sign of life must come, grace period included; none while nothing is expected.
 */
due_at: string | null, 
/**
 * Since when it is late; none while it is on time.
 */
late_since: string | null, 
/**
 * Until when its outages are not mailed, as it flapped: it was mailed as often as an hour allows.
 */
mails_paused_until: string | null, 
/**
 * Whether two scheduled tasks seem to share its name: within a day the scheduler reported it with two expressions
 * by turns. The monitor watches them as one, so that the run of one hides when the other's is missing.
 */
shares_name: boolean, 
/**
 * Whether forgetting it stops watching it: not the scheduler's or a watched queue's, which come again within a
 * minute.
 */
forgettable: boolean, };
