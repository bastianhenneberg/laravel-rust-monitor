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
slowest: Array<MonitorTiming>, };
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
 * The latest message, with every value masked.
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
