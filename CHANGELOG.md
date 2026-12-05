# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows [Semantic Versioning](https://semver.org).

## [Unreleased]

### Added

- `MonitorServiceProvider` and the switch `recording`, stored application-wide under `monitor`, with `activate`,
  `deactivate` and `is_active`.
- Counting in memory, written every ten seconds: pages by method and route pattern (count, failures, slow ones,
  total, maximum, an exponential histogram for percentiles), jobs by name, slow queries by their shape and where they
  were built, and server errors of requests, failed jobs and failed scheduled tasks grouped by where they happen.
  Values are masked before anything is kept.
- The tables `monitor_issues`, `monitor_issue_counts`, `monitor_timings` and `monitor_queries`.
- `MonitorServiceProvider` settings: `slow_requests_after`, `slow_route_after`, `slow_queries_after`,
  `slow_jobs_after`, `ignore_route` and `ignore_table`.

### Known limits

- Errors outside a request, a job or a scheduled task, such as in a console command or a tick, are not counted.

