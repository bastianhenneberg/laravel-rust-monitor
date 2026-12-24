# Laravel Rust Monitor

Production monitoring inside a [Laravel for Rust](https://github.com/laravel/rust-framework) application: grouped
errors, slow pages, queries and jobs, and signs of life of the scheduler and the queues, in your own database.

This is a community package. It is not made, maintained or endorsed by Laravel.

[![crates.io](https://img.shields.io/crates/v/laravel-rust-monitor.svg)](https://crates.io/crates/laravel-rust-monitor)
[![docs.rs](https://img.shields.io/docsrs/laravel-rust-monitor)](https://docs.rs/laravel-rust-monitor)
[![CI](https://github.com/bastianhenneberg/laravel-rust-monitor/actions/workflows/ci.yml/badge.svg)](https://github.com/bastianhenneberg/laravel-rust-monitor/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/crates/l/laravel-rust-monitor.svg)](LICENSE)

[Deutsch](README.de.md)

![The monitor's overview: open errors, requests, response time and the slowest pages](https://raw.githubusercontent.com/bastianhenneberg/laravel-rust-monitor/main/docs/images/overview.png)

- **Errors grouped by place.** A failed request, job or scheduled task counts under the place in the code it comes
  from; a resolved group that fails again opens again.
- **Signs of life.** The scheduler, a worker for each watched queue and each scheduled task by its time. What is late
  becomes an error group, without configuration: the schedule says when each task is due.
- **Slow pages, queries and jobs**, pages by route pattern with p50, p95 and p99, queries by their shape.
- **Shapes, not values.** Route patterns instead of paths, queries with placeholders, an error's type and place
  without its message, unless you ask for the message with its values masked.
- **A mail on a new error**, at most five an hour, in each recipient's language: English and
  German come with the package, others with your translations.
- **Written outside the request.** Requests, queries and jobs are counted in the process's memory, and a tick writes
  them to the database about every 10 seconds and when the process stops. A process that is killed, such as by the
  out-of-memory killer, loses what it counted since its last tick.
- **Checks from outside**: a ping to a dead man's switch and a health endpoint.
- **Pages, JSON, console and MCP**: Inertia pages with the `ui` feature, the same data as JSON, `monitor:*` commands
  and, with `mcp`, tools for MCP clients.

Tested on PostgreSQL, MySQL and SQLite.

## Quick start

Laravel for Rust 0.5 · Rust 1.99. You need PostgreSQL, MySQL 8.4 or SQLite with its driver, the framework's `features`
table (`laravel::feature::table!()`), which a new application doesn't have, and a user model with an `i64` id (a new
application's is `u64`) that implements `MonitorViewer`: who may look, and who gets the mail. For the pages (`ui`) you
need Inertia with React, `laravel-rust-wayfinder` 0.5 with its provider, the shadcn/ui components `laravel monitor:ui`
names, and a `DataTable` component of your own, handed to the pages with `<MonitorUi DataTable={…}>`.

```sh
cargo add laravel-rust-monitor --features ui
```

```rust
use laravel_rust_monitor::MonitorServiceProvider;

providers.add(MonitorServiceProvider::<User>::new().slow_route_after("/exports/*", 30.seconds()));
routing.web(|route| route.prefix("/admin").group(laravel_rust_monitor::routes::<User>));
```

```sh
laravel monitor:ui           # writes the pages into resources/js
laravel wayfinder:generate   # writes the pages' prop types
laravel migrate
laravel monitor:enable
```

The [guide on docs.rs](https://docs.rs/laravel-rust-monitor) sets everything up step by step and says what the monitor
watches, what it keeps and what it costs.

## Why this and not Flare, Sentry or a schedule monitor

- [`flareapp-laravel`](https://crates.io/crates/flareapp-laravel) sends errors, logs and traces to Flare, a hosted
  service. Take it if you want a hosted error tracker with its own interface.
- The framework exports traces over OpenTelemetry, to Sentry or Grafana among others. Take that for traces of single
  requests across services.
- [`spatie-laravel-schedule-monitor`](https://crates.io/crates/spatie-laravel-schedule-monitor) records scheduled
  tasks you register with it, and can ping Oh Dear. Take it if scheduled tasks are all you want watched.

This package keeps everything in the application's own database and sends nothing out but its mails and the ping you set
up. It watches errors,
slow pages and queries, the scheduler, the queues and every scheduled task together, and its pages sit in your
application, behind your own permissions.

## Status

Early and moving with Laravel for Rust (0.x). A minor version can break your code; every break is listed in the
[CHANGELOG](CHANGELOG.md) with the steps to upgrade. Security fixes go to the latest minor version: report a
vulnerability privately as described in [SECURITY.md](SECURITY.md).

## License

MIT, see [LICENSE](LICENSE).
