//! The props of the monitor's pages, with the `ui` feature: one struct per page, whose TypeScript an application's
//! `wayfinder:generate` writes into `@/wayfinder/pages`, where the pages read it.

use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel_rust_wayfinder::Page;
use serde::Serialize;
use ts_rs::TS;

use crate::heartbeat::Heartbeat;
use crate::issue::{self, Issue, IssueKind, IssueState, IssueStatus};
use crate::report::{self, Direction, Period, ReportFilter, TimingSort};
use crate::viewer::MonitorViewer;

/// The monitor's pages, for the tabs between them. A page sends them as `tabs`: an application shares `links`
/// with every page for its layout, and a page's prop of the same name would take its place.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorLinks")]
pub(super) struct Links {
    /// The front page with the figures of a period.
    overview: String,
    /// The error groups.
    issues: String,
    /// The routes with their percentiles.
    routes: String,
    /// The slow queries.
    queries: String,
    /// The jobs with their percentiles.
    jobs: String,
    /// The signs of life.
    heartbeats: String,
}

impl Links {
    pub(super) fn of<U: MonitorViewer>() -> laravel::Result<Self> {
        Ok(Self {
            overview: route!(super::overview::<U>)?,
            issues: route!(super::issues::<U>)?,
            routes: route!(super::routes::<U>)?,
            queries: route!(super::queries::<U>)?,
            jobs: route!(super::jobs::<U>)?,
            heartbeats: route!(super::heartbeats::<U>)?,
        })
    }
}

/// A group in a list, with where it failed and the link to it.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorListedIssue")]
pub(super) struct Listed {
    #[serde(flatten)]
    issue: Issue,
    /// Where it failed, as the page names it: the route, job or task with the place in the code.
    place: String,
    /// The group's page.
    href: String,
}

pub(super) fn listed<U: MonitorViewer>(issues: Vec<Issue>) -> laravel::Result<Vec<Listed>> {
    issues
        .into_iter()
        .map(|issue| {
            Ok(Listed {
                place: issue.place(),
                href: route!(super::issue::<U>, issue.id)?,
                issue,
            })
        })
        .collect()
}

/// One page of a list, with the links to its neighbours.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorPages")]
pub(super) struct Pages {
    /// The page shown, counted from 1.
    current: u64,
    /// The last page, 1 for an empty list.
    last: u64,
    /// How many entries the list has on all its pages.
    total: u64,
    /// The page before, none on the first.
    previous: Option<String>,
    /// The page after, none on the last.
    next: Option<String>,
}

impl Pages {
    pub(super) fn of<T>(found: Paginator<T>) -> (Self, Vec<T>) {
        let pages = Pages {
            current: found.current_page(),
            last: found.last_page(),
            total: found.total(),
            previous: found.previous_page_url(),
            next: found.next_page_url(),
        };
        (pages, found.into_items())
    }
}

/// The front page: the figures of a period.
#[derive(Page)]
#[page("vendor/monitor/Overview")]
pub(super) struct OverviewPage {
    /// The figures of the period asked for.
    pub(super) overview: report::Overview,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// The error groups.
#[derive(Page)]
#[page("vendor/monitor/Issues")]
pub(super) struct IssuesPage {
    /// The groups on this page, those that failed last first.
    pub(super) issues: Vec<Listed>,
    /// Where this page is in the list.
    pub(super) pages: Pages,
    /// What the list was asked for, with the default filled in.
    pub(super) query: IssuesAsked,
    /// The statuses to choose from.
    pub(super) statuses: [IssueStatus; 3],
    /// The kinds to choose from.
    pub(super) kinds: [IssueKind; 3],
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// What the list of error groups was asked for.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorIssuesQuery")]
pub(super) struct IssuesAsked {
    /// The status the groups are filtered by.
    pub(super) status: IssueStatus,
    /// The kind the groups are filtered by, none for all kinds.
    pub(super) kind: Option<IssueKind>,
}

/// One error group with its hourly history.
#[derive(Page)]
#[page("vendor/monitor/Issue")]
pub(super) struct IssuePage {
    pub(super) issue: Issue,
    /// Where it failed, as the page names it.
    pub(super) place: String,
    pub(super) state: IssueState,
    /// Each hour it failed in, and how often.
    pub(super) hours: Vec<issue::IssueHour>,
    /// Where the group is resolved, with `POST`, and opened again, with `DELETE`.
    pub(super) resolution: String,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// The routes with their percentiles.
#[derive(Page)]
#[page("vendor/monitor/Routes")]
pub(super) struct RoutesPage {
    /// The routes within the period, sorted as asked, at most 50.
    pub(super) routes: Vec<report::TimingSummary>,
    /// What the report was asked for.
    pub(super) query: ReportAsked,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// The slow queries.
#[derive(Page)]
#[page("vendor/monitor/Queries")]
pub(super) struct QueriesPage {
    /// The slow queries within the period, those that took longest altogether first, at most 50.
    pub(super) queries: Vec<report::QuerySummary>,
    /// What the report was asked for.
    pub(super) query: ReportAsked,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// The jobs with their percentiles, and the groups of failed jobs.
#[derive(Page)]
#[page("vendor/monitor/Jobs")]
pub(super) struct JobsPage {
    /// The jobs within the period, sorted as asked, at most 50.
    pub(super) jobs: Vec<report::TimingSummary>,
    /// Open error groups of jobs, those that failed last first.
    pub(super) failing: Vec<Listed>,
    /// What the report was asked for.
    pub(super) query: ReportAsked,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// The signs of life of the scheduler, the watched queues and the scheduled tasks.
#[derive(Page)]
#[page("vendor/monitor/Heartbeats")]
pub(super) struct HeartbeatsPage {
    /// The scheduler first, then the queues and the tasks, each by name.
    pub(super) heartbeats: Vec<ListedHeartbeat>,
    /// The tabs to the monitor's pages.
    pub(super) tabs: Links,
}

/// A sign of life in the list, with where it is no longer watched, with `DELETE`, where that stops watching it.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorListedHeartbeat")]
pub(super) struct ListedHeartbeat {
    #[serde(flatten)]
    pub(super) heartbeat: Heartbeat,
    /// Forgotten with `DELETE`; none for the scheduler and the watched queues, which come again within a minute.
    pub(super) forget: Option<String>,
}

/// What a report was asked for, with the defaults filled in.
#[derive(Serialize, TS)]
#[ts(rename = "MonitorReportQuery")]
pub(super) struct ReportAsked {
    /// The period the figures cover.
    period: Period,
    /// The figure the list is sorted by.
    sort: TimingSort,
    /// Which way it is sorted.
    direction: Direction,
}

impl From<&ReportFilter> for ReportAsked {
    fn from(filter: &ReportFilter) -> Self {
        Self {
            period: filter.period.unwrap_or_default(),
            sort: filter.sort.unwrap_or_default(),
            direction: filter.direction.unwrap_or_default(),
        }
    }
}
