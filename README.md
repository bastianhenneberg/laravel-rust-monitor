# Laravel Rust Monitor

Watches an application built with [Laravel for Rust](https://laravel.com/rust/docs) in production, from inside the application: errors of real users grouped by where they happen, slow pages with their percentiles, slow queries and failed jobs, stored in the application's own database, with a mail when an error comes up.

This is a community package. It is not made, maintained or endorsed by Laravel. Deutsch: [README.de.md](https://github.com/bastianhenneberg/laravel-rust-monitor/blob/main/README.de.md).

**Early release.** This package is young, and its API may still change before 1.0. Versions follow semver: a change that breaks your code comes with a new minor version (0.x) and a note in CHANGELOG.md. It is already in use in a real application. Report vulnerabilities privately as described in [SECURITY.md](https://github.com/bastianhenneberg/laravel-rust-monitor/blob/main/SECURITY.md).

```rust,ignore
use laravel_rust_monitor::MonitorServiceProvider;

providers.add(MonitorServiceProvider::<User>::new().slow_route_after("/exports/*", 30.seconds()));
routing.web(|route| route.prefix("/admin").group(laravel_rust_monitor::routes::<User>));
```

- **Errors grouped by place.** A server error of a request, a failed job and a failed scheduled task each count under the place in the code they come from, with how often and since when; resolved, a group that fails again is open again.
- **Signs of life.** The scheduler, a worker for each watched queue and each scheduled task by its time: what is late is reported as an error group and mailed, without a line of configuration, as the schedule itself says when each task is due.
- **Slow pages, queries and jobs.** Pages by method and route pattern with p50, p95 and p99, jobs by name, queries by their shape and where the application built them.
- **No values, only shapes.** Route patterns instead of paths, queries with placeholders, an error's type and place in the code without its message. The message, with every value masked, is kept only when you ask for it. The mail names the error's type and place, never its message.
- **Cheap in the request.** Counting happens in the process's memory; a tick writes it every ten seconds, outside any request. Switched off, every hook returns after reading one atomic value.
- **Your users, your rules.** The monitor knows nothing of roles: your user type says who may look and who gets the mail. To anyone else its pages and tools answer `404`, before they read any input.
- **Pages, JSON, console and MCP.** The same functions behind the Inertia pages, the JSON answers, the `monitor:*` commands and, with `mcp`, the tools for MCP clients.

## Requirements

- Rust 1.99 or newer
- `laravel-rust` 0.3 with a database driver, and the `features` table (`laravel::feature::table!()`), where the switch is kept
- PostgreSQL, MySQL 8 or SQLite; the tests run on all three
- For the queue figures of the [health snapshot](#health-snapshot), the framework's `jobs` and `failed_jobs` tables; without them those figures are left out
- With `ui`: `laravel-rust-wayfinder` 0.3 in the application, for the pages' types (its `WayfinderServiceProvider` and `laravel wayfinder:generate`), and `react` 19 and `@inertiajs/react` 3

| Feature | Default | What it does |
| --- | --- | --- |
| `ui` | no | The pages, rendered with Inertia, their props typed in Rust for `wayfinder:generate`, and `laravel monitor:ui`. Without it the same routes answer JSON. |
| `typescript` | no | `ts_rs::TS` for the types the pages show, with a `Monitor` prefix (`MonitorIssue`, `MonitorOverview`, …), for an application that writes its own pages against the JSON. `ui` brings it along. |
| `mcp` | no | The monitor's tools for MCP clients, on [`laravel-rust-mcp-access`](https://crates.io/crates/laravel-rust-mcp-access) 0.10. |

## 1. Install

```sh
cargo add laravel-rust-monitor                              # counting, mail, JSON routes, console
cargo add laravel-rust-monitor --features ui     # with the pages
cargo add laravel-rust-monitor --features ui,mcp # and the tools for MCP clients
```

With `ui`, run `laravel monitor:ui` afterwards: it writes the pages into `resources/js` (see [Pages](#pages)). They are built from your application's [shadcn/ui](https://ui.shadcn.com) components `badge` and `button`; while one is missing, the command writes nothing and names the ones to add:

```sh
npx shadcn@latest add badge button
```

## 2. Register the provider

```rust,ignore
use laravel::prelude::*;
use laravel_rust_monitor::MonitorServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(
        MonitorServiceProvider::<User>::new()
            .slow_requests_after(1.seconds())
            .slow_route_after("/exports/*", 30.seconds())
            .slow_queries_after(100.milliseconds()),
    );
});
```

Without settings, a page is slow from 1 s, a query from 100 ms and a job from 5 s; `/up`, the routes of laravel-rust-devtools (`/_devtools-routes`) and the framework's own tables (`jobs`, `sessions`, `cache`, `cache_locks`) are left out; measurements are kept for 14 days, the history of errors for 30.

| Setting | What it does |
| --- | --- |
| `slow_requests_after(duration)` | A page is slow from this on. |
| `slow_route_after(route, duration)` | The pages of `route`, a pattern as the router writes it (`/exports/{export}`) or a prefix ending in `*`, are slow only from this on; the first that matches wins. |
| `slow_queries_after(duration)` | A query is recorded from this on; faster ones are not recorded at all. |
| `slow_jobs_after(duration)` | A job is slow from this on. |
| `ignore_route(route)` | Leaves a route's pages out of the timings; its errors are still counted. |
| `ignore_table(table)` | Leaves slow queries on a table out. |
| `keep_measurements_for(duration)` | How long the timings and slow queries are kept. |
| `keep_issue_history_for(duration)` | How long the hourly error counts, and resolved groups that didn't come back, are kept. Open groups stay until someone resolves them. |
| `without_mail()` | Sends no mail; errors are still recorded and shown. |
| `keep_error_messages()` | Also keeps the latest message of each error group, with its values masked. Masking replaces what looks like a value (numbers, ids, e-mail addresses, quoted text, long tokens, the value after a secret's name), so a word stays a word: `login failed for password hunter` is kept as it is. Off unless set. |
| `late_after(duration)` | The grace period of the [signs of life](#signs-of-life): the scheduler, a queue or a task counts as not running once it is this late; 5 minutes unless set. |
| `watch_queue(queue)` | Also watches that a worker takes the jobs of `queue`; the default queue is always watched. |

The provider schedules `monitor:prune` daily at 03:17 UTC, or at the time `prune_daily_at("HH:MM")` sets, and `monitor:compact` hourly, each on one runner, and `monitor:heartbeat` every minute on every runner, so run your scheduler as usual.

## 3. Migrate

```sh
laravel migrate
```

This creates `monitor_issues`, `monitor_issue_counts`, `monitor_timings`, `monitor_queries` and `monitor_heartbeats`.

## 4. Connect users

Implement `MonitorViewer` for your user type. The monitor asks it first on every page, function and tool, so that losing the right takes effect at once. It takes a user whose id is an `i64` (`Authenticatable<Id = i64>`), as `resolved_by` stores it: an application from `laravel new --rust` has `u64` ids, which PostgreSQL can't store unsigned anyway, so give the model `i64`.

```rust,ignore
use laravel::mail::Address;
use laravel_rust_localization::{in_locale_of, trans_choice, trans_with};
use laravel_rust_monitor::{MonitorText, MonitorViewer};

impl MonitorViewer for User {
    async fn may_monitor(&self) -> laravel::Result<bool> {
        Ok(self.is_super_admin)
    }

    async fn monitor_recipients() -> laravel::Result<Vec<Self>> {
        User::query().filter(User::is_super_admin.eq(true)).get().await
    }

    fn mail_address(&self) -> Address {
        Address::from(self)
    }

    async fn with_locale<T>(&self, work: impl Future<Output = T> + Send) -> T {
        in_locale_of(self, work).await
    }

    fn translate(&self, text: MonitorText) -> String {
        match text.count() {
            Some(count) => trans_choice(text.key(), count, text.replacements()),
            None => trans_with(text.key(), text.replacements()),
        }
    }
}
```

`with_locale` builds a mail in the recipient's locale, and `translate` gives a text of the monitor in their language, here with [`laravel-rust-localization`](https://crates.io/crates/laravel-rust-localization). Without them, mails and tool descriptions are in English. The keys are `MonitorText::KEYS`; a test in your application that compares them with your translation files both ways keeps them from drifting apart.

## 5. What only your application knows

Where the pages go, and behind which prefix, is yours to choose:

```rust,ignore
routing.web(|route| {
    route.prefix("/admin").group(laravel_rust_monitor::routes::<User>);
});
```

Under the prefix you choose come `/monitor` (the overview), `/monitor/issues` and `/monitor/issues/{issue}`, `POST` and `DELETE /monitor/issues/{issue}/resolution` (resolve and open again), `/monitor/routes`, `/monitor/queries`, `/monitor/jobs`, and `/monitor/heartbeats` with `DELETE /monitor/heartbeats/{heartbeat}` (stop watching a sign of life); [The routes](#the-routes) lists what each answers. They sign guests in through the framework's `Authenticate`, and answer `404` to anyone `may_monitor` refuses. A client that asks for JSON gets JSON, with or without `ui`. The mails link to these pages where they are mounted.

## 6. Switch it on

The monitor counts nothing until it is switched on. The switch is the feature flag `monitor`, for the whole installation:

```sh
laravel monitor:enable
laravel monitor:disable
```

From your own code, `laravel_rust_monitor::activate()`, `deactivate()` and `is_active()` do the same, such as behind a switch on an administrator's page. The calling process follows at once, every other server process and queue worker with its next write, within seconds. Off, the monitor is gone: its pages answer `404`, `menu()` lists nothing and its tools are missing. What was recorded stays, and is there again once it is on.

`laravel_rust_monitor::menu::<User>().await?` lists the monitor's page for your menu, with its label key, link and flag; show it to whom `may_monitor` says yes.

## Pages

With the `ui` feature the pages come with the crate. Run `laravel monitor:ui` after installing and after every update: it writes them to `resources/js/pages/vendor/monitor` and `resources/js/vendor/monitor`, replacing what an earlier version wrote, and Vite builds them with your own pages. Check the files in.

The pages read their props from `@/wayfinder/pages`, which `laravel wayfinder:generate` writes from the package's Rust types; their names begin with `Monitor`. Run it after `monitor:ui`, as after every update of the package.

The command replaces and removes only files that start with its line `// Generated by laravel-rust-monitor …`. A file of your own where a page goes, or a symbolic link on the way, stops it before it writes anything, with a message naming the path.

So that no update goes unnoticed, add a test:

```rust,ignore
#[test]
fn the_pages_of_the_packages_are_current() {
    laravel_rust_monitor::assert_ui_current("resources/js");
}
```

Their lists are drawn by your application's table, so they look like all of your lists: render the monitor's pages inside `MonitorUi` and hand it your table.

```tsx
import { MonitorUi } from '@/vendor/monitor/ui';

<MonitorUi DataTable={DataTable}>{page}</MonitorUi>
```

`DataTable` takes `MonitorTableProps` from the same file: columns, rows, a label, the text for no rows, and with `query` and `pages` the server sorts, filters and pages the list; its `filters` come as data, `MonitorTableFilter`. The pages also need `react` 19 and `@inertiajs/react` 3. The hourly history of an error is a plain SVG, without a chart library.

After resolving or reopening a group the package flashes a toast, `flash.toast`, whose `message` is a key such as `monitor.issue.resolved`. The wording of the toasts alone is in `@/vendor/monitor/toasts`, small enough to load with every page; the rest comes with the pages, in German and English (`vendor/monitor/i18n`). Any text can be overridden under the same key in the translations your pages share.

Who resolved or reopened which group is for your audit log: the package dispatches `events::IssueResolved` (with `by`, `None` on the console) and `events::IssueReopened` in the transaction that makes the change, from the page, the MCP tool and the console alike. Listen with `#[listener(at_dispatch)]` to write the entry in that transaction. A group the tick opens again because it failed again dispatches nothing.

## Mail

When an error group comes up for the first time, or comes back after it was resolved, everyone `monitor_recipients` names gets a mail in their language. It is sent from the tick, never from a request, once per group however many processes saw it, at most five an hour; what goes over that comes as one mail after the hour. A [sign of life](#signs-of-life) that didn't come is mailed past that limit, once an outage, and no more than three times an hour for one that flaps. The mail is plain text with `Auto-Submitted: auto-generated` (RFC 3834) and names the error's type, where it happened and the place in the code, never its message, which could hold a user's data.

## Signs of life

A monitor inside the application sees errors only of work that runs. Whether the work runs at all, it watches through signs of life, as Healthchecks.io, Cronitor or Oh Dear do from outside, with an expected time and a grace period:

- **The scheduler.** The package schedules `monitor:heartbeat` every minute; each run is the scheduler's sign of life. A scheduler that never ran is expected from the first check on.
- **Each watched queue.** Every minute `monitor:heartbeat` sends the default queue, and each `watch_queue`, a small job; the worker that takes it answers. A job still waiting gets no second one until the grace period is over, and a queue reported as stalled gets one more an hour, in case the last was lost: a stopped worker finds a handful of jobs, not one for each minute.
- **Each scheduled task.** Nobody tells the monitor what to expect: each time the scheduler starts or skips a task, the task's cron expression comes with the event, as the scheduler built it from `daily_at`, `hourly` and the rest, and the monitor works out when the task is due next. A task is learned at its first run, and known by its name: a deploy that gives it a new frequency changes it without a word, and it is due by the new one. Two tasks of one name, such as the same command at 01:00 and at 13:00, share that row, and the run of one hides that the other's didn't come. When a name goes back to the expression it had before within a day, the monitor warns once, in the log and on the page: give them names of their own, as `on_one_runner` asks anyway. A frequency changed and changed back within the day warns as well. A skipped task, by its `when`, by another runner or by its overlap lock, counts as seen: the scheduler had it in hand.

Every minute each server process and queue worker, and `monitor:heartbeat` itself, looks for what is later than its time plus the grace period, with one indexed query, and with one more for reports nobody announced yet and mails to try again. Each time the scheduler starts or skips a task, at most once a minute in each process, the monitor writes its row with one upsert and up to three updates of a single row by a unique index: one resolves an open report, two keep the expression before a change. A worker's answer costs one update and one more for the report. A write that holds a report of a missed sign of life looks once more whether it came back meanwhile. What is late is reported once, as an error group of its kind (`monitor::SchedulerStopped`, `monitor::QueueStalled`, `monitor::TaskMissed`), and so reaches the [mail](#mail). Unlike an error's, its mail goes out from the tick at once, not through the queue, which may be the one that stalled, and past the hour's limit on mails, as it comes once an outage. When the mail server turns it away, it is tried again for the recipients it didn't reach, and for them alone: after 1, 5, 15 and 60 minutes, each time by one process, then it is given up and logged. The framework doesn't let a package tell a lasting refusal from a passing one, so an address that no longer exists is tried those four times as well. A sign of life that flaps, stopping and coming back, gets no more than three mails within the hour from the first; the third says until when its outages go without one, and so does the page. When the sign of life comes again, its error group is resolved, so that the next time it stops is a new outage, reported and mailed again. While the scheduler is late, the tasks it didn't start are not reported on their own. A scheduler that comes back after no one checked, such as where it is the only process, reports that it stopped when it comes back.

The page `/monitor/heartbeats` lists them, with each one's schedule, last sign of life, last run and the time it is due by; the front page counts what is late, and so does `HealthSnapshot::heartbeats`. A task taken out of the schedule is reported once as not run, by intent: the framework doesn't make the schedule public, so the monitor can't tell a task someone removed from one that no longer starts, such as one a deploy lost or a feature switch dropped, and keeping quiet would hide exactly the second. This holds for a task taken out or renamed, not for one given a new frequency. Whoever removed it stops watching it on that page or with the MCP tool, which resolves its report, and nothing more is said; the page offers that only for tasks and for queues no longer watched, as the scheduler and a watched queue come again within a minute; otherwise `monitor:prune` forgets it after the error history's time. It is watched again from its next run.

The scheduler reads all times in UTC, `daily_at` included, and the monitor works out the next run in UTC as well, so a clock change for summer time moves neither and causes no false alarm and no missed run. Several server processes and workers checking at once report a late sign of life once: each marks it late only if nobody did before. Stopping to watch one dispatches `events::HeartbeatForgotten` with its kind and name, for your audit log. Switched on after a pause, the monitor expects everything afresh: the scheduler within the grace period, each task from its next run. A `blocking` task holds up the tasks after it in the same `schedule:run`, `monitor:heartbeat` included; as cron starts `schedule:run` every minute, the next one carries on, and only a task that blocks for longer than the grace period makes the scheduler look stopped.

## MCP

With `mcp`, `laravel_rust_monitor::mcp::tools(area)` gives the monitor's tools for one area of your [`laravel-rust-mcp-access`](https://crates.io/crates/laravel-rust-mcp-access) setup: `monitor_overview`, `monitor_issues_list`, `monitor_issue_show`, `monitor_issue_resolve`, `monitor_issue_reopen`, `monitor_slow_routes`, `monitor_slow_queries`, `monitor_jobs`, `monitor_heartbeats` and `monitor_heartbeat_forget`. Put them in an area only the people who may look at the monitor reach, so that nobody else sees them listed.

Your token holder names the person behind a token through `MonitorHolder`. A holder who is no person, such as a service account, finds nothing, because resolving a group records who did it:

```rust,ignore
use laravel_rust_monitor::mcp::MonitorHolder;

impl MonitorHolder for User {
    type Viewer = User;

    fn monitor_viewer(&self) -> Option<&User> {
        Some(self)
    }
}

let mut tools = my_tools();
tools.extend(laravel_rust_monitor::mcp::tools::<User>(Area::Admin));
```

Each tool asks `may_monitor` before it reads its arguments and answers "not found" to anyone who may not look. The tools answer what the pages' JSON does; lists come under a name, such as `{ "routes": [...] }`, and the error groups a page at a time with `current_page`, `last_page`, `per_page` and `total`, the next page through the argument `page`. Resolving, reopening and forgetting a sign of life are logged by `laravel-rust-mcp-access`, reading is not. The tools' descriptions are `MonitorText`s, translated as the mails are.

## Health snapshot

`laravel_rust_monitor::snapshot(since)` returns a typed `HealthSnapshot`: whether the database answers and how fast, the jobs waiting and how long the oldest has waited, the failed jobs kept, the process's uptime, the free and total space of the disk under `storage` (on Unix; none elsewhere), the [signs of life](#signs-of-life), and the error groups and slow queries since `since`. It asks nobody's permission, so it is for your own code, such as a job that reports the application's health to a monitoring service every few minutes. Move `since` on only after the report went through, and nothing is lost when one fails.

## Checks from outside

What the monitor watches from inside can't report that the whole application stopped. Two things let a service outside it notice, each off until its variable is set:

- **A dead man's switch.** With `MONITOR_PING_URL` set, such as the ping URL of a check at Healthchecks.io, Cronitor or Better Stack, `monitor:heartbeat` calls it with a `GET` each minute after it went through: the scheduler ran, the database answered and the signs of life were checked. A beat that failed sends none, nor does a monitor that is [switched off](#6-switch-it-on), so pause the check there too. When the pings stop, because the scheduler, the database or the whole server did, the service raises the alarm. A ping may take 5 seconds and follows no redirect. Its URL holds the check's key, so traces and logs name only its scheme and host.
- **A health endpoint.** `laravel_rust_monitor::http::health` answers the application's health as `application/health+json`, in the format of [draft-inadarei-api-health-check](https://datatracker.ietf.org/doc/draft-inadarei-api-health-check/): `fail` and `503` when the database doesn't answer or the scheduler or a watched queue is late, `warn` and `200` when a scheduled task is late or the disk is at least 90 % full, else `pass` and `200`, with a check for each (`database:responseTime`, `jobs:waiting`, `jobs:failed`, `disk:utilization`, `scheduler:lastSeen`, `queue:lastSeen`, `task:lastSeen`) and `Cache-Control: no-store`. It costs five queries. Mount it among the API routes, as a checker has no session, and leave it out of the slow pages:

  ```rust,ignore
  routing.api(|route| {
      route.get("/health", laravel_rust_monitor::http::health);
  });
  // MonitorServiceProvider::<User>::new().ignore_route("/api/health")
  ```

  It is closed, answering `404` as a path that doesn't exist, until `MONITOR_HEALTH_TOKEN` is set, and then to every request that doesn't send that key as its bearer token (`Authorization: Bearer …`), compared in constant time. Give it a long random key, such as `openssl rand -hex 32`; spaces and line breaks around it don't count, and a key shorter than 32 characters keeps the application from starting. A client that sent ten wrong keys within a minute gets `429` with `Retry-After` for every further wrong key until the minute is over; an IPv6 client counts by its `/64`. The right key always gets through: it is long and random, so guessing it is hopeless anyway, and the limit only keeps the load down, while a neighbor in the same `/64` can't keep your checker out. It answers whether the monitor is switched on or off. An open `/up` that only says the server answers, as Laravel's, is a one-line route of your own.

## The routes

| Method | Path | With `ui` | As JSON |
| --- | --- | --- | --- |
| GET | `/monitor` | the overview | the figures of the period (`?period=hour`, `day`, `week`) |
| GET | `/monitor/issues` | the error groups | the groups with their filters and pages |
| GET | `/monitor/issues/{issue}` | one group with its hours | the group, its state and hours |
| POST | `/monitor/issues/{issue}/resolution` | back, with a toast | the group, resolved |
| DELETE | `/monitor/issues/{issue}/resolution` | back, with a toast | the group, open again |
| GET | `/monitor/routes` | the pages by route | the routes with their percentiles |
| GET | `/monitor/queries` | the slow queries | the queries by their shape |
| GET | `/monitor/jobs` | the jobs | the jobs and the groups of failed ones |
| GET | `/monitor/heartbeats` | the signs of life | the signs of life |
| DELETE | `/monitor/heartbeats/{heartbeat}` | back, with a toast | the sign of life, no longer watched |

`routes` mounts all of them; the [health endpoint](#checks-from-outside) is `http::health`, mounted on its own. A client that asks for JSON (`Accept: application/json`) always gets JSON.

## Console

| Command | What it does |
| --- | --- |
| `monitor:enable`, `monitor:disable` | Switches the monitor on or off for the whole installation. |
| `monitor:issues` | Lists the open error groups. |
| `monitor:resolve {id}` | Resolves an error group, by nobody. |
| `monitor:prune` | Deletes what is past its keeping, in batches. Scheduled daily by the package. |
| `monitor:compact` | Makes one row per route and job from an hour's ten-minute buckets of every process. Scheduled hourly. |
| `monitor:ui` | Writes the pages into `resources/js` (with `ui`). |

## Without Inertia

Leave the `ui` feature off: the same routes answer JSON for pages of your own (see [The routes](#the-routes)), and `report::overview`, `report::routes`, `report::queries`, `report::jobs`, `issue::list`, `issue::show` and `heartbeat::list` return the same data as typed values, each asking `may_monitor` first. With `typescript` their types come as TypeScript too.

## Configuration

| Variable | Default | What it does |
| --- | --- | --- |
| `MONITOR_PING_URL` | none | The URL `monitor:heartbeat` calls each minute, the dead man's switch of a service such as Healthchecks.io. |
| `MONITOR_HEALTH_TOKEN` | none | The bearer token the health endpoint takes, at least 32 characters; without it the endpoint answers `404`. |

The thresholds and what is kept are the provider's settings, in [2. Register the provider](#2-register-the-provider).

## Updating

After `cargo update`, run `laravel monitor:ui` with `ui`, so the pages in `resources/js` match the new version; `assert_ui_current` fails until you do. A new minor version says under "Upgrading" in CHANGELOG.md what to change.

## Limitations

- **Only errors with a place to count them.** Errors in a request, a job or a scheduled task are counted. Errors in a console command or a tick are not; neither are those of requests outside the `web` and `api` middleware groups or in global middleware, which have no route yet.
- **Scheduled tasks are written after they run.** The scheduler runs no ticks: the monitor reads the switch before each task and writes after it, so a task's failure and its slow queries arrive right after the task.
- **Signs of life need one process that checks.** When the whole application stops, server, workers and scheduler, nobody is left to report it: the [checks from outside](#checks-from-outside) cover that. A task is watched only from its first run on, and a task whose overlap lock is stuck counts as skipped, not as missed; the page shows its last run apart from its last sign of life.
- **One mail per group, at most.** When queueing a group's mail fails, the group stays without one rather than getting two.
- **Bounded memory.** Past 500 routes or jobs in ten minutes, the rest count under `(others)`; past 500 slow queries or 200 new error groups in one write, the rest are logged as a warning.
- **Whole hours further back.** Beyond the last two hours, a report's period starts at a whole hour, as the hours are compacted.
- **The switch holds `true` or `false`.** The framework counts any other value stored for `monitor` in the `features` table as on, and replaces one that isn't JSON with the default, off. Change the switch only through the package or `laravel::feature`, never by hand in the table.

## Developing

```sh
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --all-features --locked             # needs a database at DATABASE_URL
cargo test --no-default-features --locked      # the core alone
cargo deny check
scripts/rust-like-ci.sh                        # CI's Rust jobs with the Rust CI pins, in Docker, with its own PostgreSQL
npm ci && npm run types:check && npm run check && npm test   # the pages, against stand-ins for shadcn/ui
```

## License

MIT. See `LICENSE`.
