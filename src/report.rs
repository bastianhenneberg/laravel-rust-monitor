//! What the stored measurements say over a period.
//!
//! Pages and jobs with their percentiles, merged from the time buckets of every process, and the slow queries by
//! their shape. Each function first asks the application whether
//! the person may look at the monitor.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::time::Duration;

use laravel::db::{self, col};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::histogram::Histogram;
use crate::issue::{Issue, IssueKind, IssueRecord};
use crate::viewer::{MonitorViewer, allowed};

/// How many routes, jobs or queries a list shows.
const LIST_LENGTH: usize = 50;
/// How many of the slowest routes the overview names.
const SLOWEST: usize = 5;

/// How far back a report looks.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorPeriod"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Period {
    /// The last hour.
    Hour,
    /// The last 24 hours.
    #[default]
    Day,
    /// The last seven days.
    Week,
}

impl Period {
    /// The moment the period starts at, from now.
    #[must_use]
    pub fn since(self) -> Timestamp {
        let hours = match self {
            Period::Hour => 1,
            Period::Day => 24,
            Period::Week => 7 * 24,
        };
        laravel::now().minus(hours.hours()).timestamp()
    }
}

/// What a report covers and how its list is sorted, as the URL's query asks.
///
/// More choices may come, so build one from its default and set what you need:
///
/// ```
/// use laravel_rust_monitor::report::{Period, ReportFilter, TimingSort};
///
/// let mut filter = ReportFilter::default();
/// filter.period = Some(Period::Week);
/// filter.sort = Some(TimingSort::Count);
/// ```
#[laravel::query]
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct ReportFilter {
    /// How far back; the last 24 hours unless asked.
    pub period: Option<Period>,
    /// What the list is sorted by; the 95th percentile unless asked.
    pub sort: Option<TimingSort>,
    /// Which way; the largest first unless asked.
    pub direction: Option<Direction>,
}

/// Which way a list is sorted.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorDirection"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Direction {
    /// The smallest first.
    Asc,
    /// The largest first.
    #[default]
    Desc,
}

/// What a list of routes or jobs is sorted by.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorTimingSort"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TimingSort {
    /// The 95th percentile.
    #[default]
    P95,
    /// The 99th percentile.
    P99,
    /// How often it ran.
    Count,
    /// How often it failed.
    Failures,
}

/// A route or a job over a period. Durations are in milliseconds, percentiles within 4.5 % of the exact value.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorTiming"))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct TimingSummary {
    /// The method and route pattern, such as `GET /users/{user}`, or the job's name.
    pub name: String,
    /// How often it ran.
    pub count: u64,
    /// How often it failed: a server error, or a failed job.
    pub failures: u64,
    /// How often it took longer than its threshold.
    pub slow: u64,
    /// The median.
    pub p50_ms: f64,
    /// The 95th percentile.
    pub p95_ms: f64,
    /// The 99th percentile.
    pub p99_ms: f64,
    /// The longest.
    pub max_ms: f64,
}

/// A slow query over a period, by its shape.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorSlowQuery"))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct QuerySummary {
    /// The connection it ran on.
    pub connection: String,
    /// The query, with placeholders instead of values.
    pub sql: String,
    /// Where the application built it, last seen.
    pub code_location: String,
    /// How often it was slow.
    pub count: u64,
    /// The time it took altogether.
    pub total_ms: f64,
    /// The longest.
    pub max_ms: f64,
}

/// The monitor's front page.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorOverview"))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Overview {
    /// The period it covers.
    pub period: Period,
    /// Error groups nobody resolved.
    pub open_issues: u64,
    /// Error groups that came up for the first time within the period.
    pub new_issues: u64,
    /// Requests within the period.
    pub requests: u64,
    /// Of them, how many answered with a server error.
    pub failures: u64,
    /// The 95th percentile of all requests, none without requests.
    pub p95_ms: Option<f64>,
    /// The routes with the highest 95th percentile.
    pub slowest: Vec<TimingSummary>,
    /// Signs of life that are late now: the scheduler, a watched queue or a scheduled task.
    pub late_heartbeats: u64,
}

/// Jobs over a period: their timings, and the groups of jobs that failed and nobody resolved.
#[cfg_attr(feature = "typescript", derive(ts_rs::TS), ts(rename = "MonitorJobsReport"))]
#[derive(Debug, Serialize)]
#[non_exhaustive]
pub struct JobsReport {
    /// Each job that ran.
    pub jobs: Vec<TimingSummary>,
    /// Open error groups of jobs, those that failed last first.
    pub failing: Vec<Issue>,
}

/// The front page: open and new error groups, requests and failures, and the slowest routes.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn overview<U: MonitorViewer>(viewer: &U, period: Period) -> laravel::Result<Overview> {
    allowed(viewer).await?;
    let since = period.since();
    let now = laravel::now().timestamp();
    let (open_issues, new_issues, late_heartbeats): (Option<i64>, Option<i64>, Option<i64>) =
        db::table("monitor_issues")
            .select([
                db::raw!("sum(case when resolved_at is null then 1 else 0 end)"),
                db::raw!("sum(case when first_seen_at >= {since} then 1 else 0 end)"),
                db::raw!("(select count(*) from monitor_heartbeats where missed_at is not null or due_at < {now})"),
            ])
            .first()
            .await?
            .unwrap_or_default();

    let rows = timings("request", since).await?;
    let mut all = Histogram::default();
    let (mut requests, mut failures, mut longest_us) = (0, 0, 0);
    for row in &rows {
        all.merge(&Histogram::decode(&row.histogram));
        longest_us = longest_us.max(row.max_us);
        requests += count(row.count);
        failures += count(row.failures);
    }
    let mut routes = summaries(rows);
    sort(&mut routes, TimingSort::P95);
    routes.truncate(SLOWEST);

    Ok(Overview {
        period,
        open_issues: count(open_issues.unwrap_or_default()),
        new_issues: count(new_issues.unwrap_or_default()),
        requests,
        failures,
        p95_ms: all
            .percentile(0.95)
            .map(|p95| millis(p95).min(micros_as_millis(longest_us))),
        slowest: routes,
        late_heartbeats: count(late_heartbeats.unwrap_or_default()),
    })
}

/// The routes within the period, sorted as `filter` asks, at most 50: the first 50 in that order.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn routes<U: MonitorViewer>(viewer: &U, filter: &ReportFilter) -> laravel::Result<Vec<TimingSummary>> {
    allowed(viewer).await?;
    let mut routes = summaries(timings("request", filter.period.unwrap_or_default().since()).await?);
    sort_as_asked(&mut routes, filter);
    routes.truncate(LIST_LENGTH);
    Ok(routes)
}

/// The slow queries within the period, the ones that took longest altogether first, at most 50.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn queries<U: MonitorViewer>(viewer: &U, period: Period) -> laravel::Result<Vec<QuerySummary>> {
    allowed(viewer).await?;
    slow_queries(period.since()).await
}

/// The jobs within the period, sorted as `filter` asks, and the open groups of failed jobs.
///
/// # Errors
///
/// `404` when `viewer` may not look at the monitor; when the database fails.
pub async fn jobs<U: MonitorViewer>(viewer: &U, filter: &ReportFilter) -> laravel::Result<JobsReport> {
    allowed(viewer).await?;
    let mut jobs = summaries(timings("job", filter.period.unwrap_or_default().since()).await?);
    sort_as_asked(&mut jobs, filter);
    jobs.truncate(LIST_LENGTH);
    let failing = IssueRecord::query()
        .filter(IssueRecord::kind.eq(IssueKind::Job) & IssueRecord::resolved_at.is_null())
        .order_by(IssueRecord::last_seen_at.desc())
        .limit(LIST_LENGTH as u64)
        .get()
        .await?
        .into_iter()
        .map(Issue::from)
        .collect();
    Ok(JobsReport { jobs, failing })
}

/// The slow queries since `since`, the ones that took longest altogether first, at most 50.
pub(crate) async fn slow_queries(since: Timestamp) -> laravel::Result<Vec<QuerySummary>> {
    let rows: Vec<(String, String, String, i64, i64, i64)> = db::table("monitor_queries")
        .select([
            col("connection").max(),
            col("sql").max(),
            col("code_location").max(),
            col("count").sum(),
            col("total_us").sum(),
            col("max_us").max(),
        ])
        .filter(col("bucket").ge(since))
        .group_by(["fingerprint"])
        .order_by(col("total_us").sum().desc())
        .limit(LIST_LENGTH as u64)
        .get()
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(connection, sql, code_location, runs, total_us, max_us)| QuerySummary {
                connection,
                sql,
                code_location,
                count: count(runs),
                total_ms: micros_as_millis(total_us),
                max_ms: micros_as_millis(max_us),
            },
        )
        .collect())
}

/// One time bucket of a route or job, as stored: ten minutes of one process, or a whole compacted hour.
#[derive(Debug, db::FromRow)]
struct TimingRow {
    name: String,
    count: i64,
    failures: i64,
    slow: i64,
    max_us: i64,
    histogram: String,
}

/// The time buckets since `since` of `kind`, `request` or `job`.
async fn timings(kind: &str, since: Timestamp) -> laravel::Result<Vec<TimingRow>> {
    db::table("monitor_timings")
        .select(["name", "count", "failures", "slow", "max_us", "histogram"])
        .filter(col("kind").eq(kind) & col("bucket").ge(since))
        .get()
        .await
}

/// The rows of each name added up: counts summed, histograms merged, the longest kept.
fn summaries(rows: Vec<TimingRow>) -> Vec<TimingSummary> {
    let mut by_name: BTreeMap<String, (TimingRow, Histogram)> = BTreeMap::new();
    for row in rows {
        let histogram = Histogram::decode(&row.histogram);
        match by_name.get_mut(&row.name) {
            Some((sum, merged)) => {
                sum.count += row.count;
                sum.failures += row.failures;
                sum.slow += row.slow;
                sum.max_us = sum.max_us.max(row.max_us);
                merged.merge(&histogram);
            }
            None => {
                by_name.insert(row.name.clone(), (row, histogram));
            }
        }
    }
    by_name
        .into_values()
        .map(|(row, histogram)| {
            let max_ms = micros_as_millis(row.max_us);
            // A bucket's estimate can lie above the longest time measured in it; the measured one is exact.
            let percentile = |quantile| histogram.percentile(quantile).map_or(0.0, millis).min(max_ms);
            TimingSummary {
                p50_ms: percentile(0.5),
                p95_ms: percentile(0.95),
                p99_ms: percentile(0.99),
                max_ms,
                count: count(row.count),
                failures: count(row.failures),
                slow: count(row.slow),
                name: row.name,
            }
        })
        .collect()
}

fn sort_as_asked(timings: &mut [TimingSummary], filter: &ReportFilter) {
    sort(timings, filter.sort.unwrap_or_default());
    if filter.direction == Some(Direction::Asc) {
        timings.reverse();
    }
}

/// The largest first.
fn sort(timings: &mut [TimingSummary], by: TimingSort) {
    match by {
        TimingSort::P95 => timings.sort_by(|a, b| b.p95_ms.total_cmp(&a.p95_ms)),
        TimingSort::P99 => timings.sort_by(|a, b| b.p99_ms.total_cmp(&a.p99_ms)),
        TimingSort::Count => timings.sort_by_key(|timing| Reverse(timing.count)),
        TimingSort::Failures => timings.sort_by_key(|timing| Reverse(timing.failures)),
    }
}

fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

/// A duration in milliseconds, to a tenth.
fn millis(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10_000.0).round() / 10.0
}

fn micros_as_millis(micros: i64) -> f64 {
    millis(Duration::from_micros(u64::try_from(micros).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_percentile_lies_above_the_longest_time_measured() {
        let mut histogram = Histogram::default();
        histogram.record(Duration::from_millis(632));
        let row = TimingRow {
            name: "POST /login".to_owned(),
            count: 1,
            failures: 0,
            slow: 0,
            max_us: 632_000,
            histogram: histogram.encode(),
        };

        let summary = &summaries(vec![row])[0];

        assert_eq!(summary.max_ms, 632.0);
        assert_eq!([summary.p50_ms, summary.p95_ms, summary.p99_ms], [632.0; 3]);
    }
}
