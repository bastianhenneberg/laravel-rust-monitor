# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows [Semantic Versioning](https://semver.org).

## 0.16.3 – 2027-01-02

### Upgrading

Raise the version and run `laravel monitor:ui`; nothing in your code changes, and there is no migration. If your
application keeps error messages with `keep_error_messages()`, messages stored before stay as they are until
`monitor:prune` deletes them, and an error whose message is kept shorter from now on may be listed once more, beside its
old group.

### Fixed

- A kept error message loses a quoted text right after a word, too: `column'Anna Schmidt'` is `column?`. Before, the
  quote was read as an apostrophe and the text stayed. Two apostrophes that look like such a quote now take what stands
  between them along: `can't read the customers' orders` is `can? orders`.
- The German signs of life fit a phone's screen while a queue is watched: the status is `Worker antwortet`.

### Documentation

- The guide says what a kept message of a failed query can still hold: for a syntax error MySQL and MariaDB repeat a
  piece of the query in their reason, and with it a value written into the query there.

## 0.16.2 – 2026-12-29

### Upgrading

Raise the version and run `laravel monitor:ui`; nothing in your code changes, and there is no migration. If your
application keeps error messages with `keep_error_messages()`, messages stored before stay as they are until
`monitor:prune` deletes them, and an error whose message is kept shorter from now on may be listed once more, beside its
old group.

### Fixed

- A kept error message loses all of a quoted text that holds an apostrophe. Before, what followed the apostrophe could
  stay in it.
- A kept error message of a failed query leaves the query out, and with it the values written into it. The database's
  reason stays, and for a syntax error MySQL and MariaDB repeat a piece of the query in it (`near '…'`): a value
  written into the query there can stay, as before. Bound values are never part of it.
- A slow query on PostgreSQL loses numbers with an underscore after the prefix or in the exponent, too: `0x_FF` and
  `1.5e1_0` are each one `?`.
- The signs of life fit a phone's screen when a scheduled task has a long name: the name breaks. Before, it pushed the
  column that says whether the task is late past the edge.

## 0.16.1 – 2026-12-28

Text written into a slow query no longer stays in `monitor_queries`, but for three spellings the guide names.

### Upgrading

Raise the version; nothing in your code changes, and there is no migration. What was stored before stays until
`monitor:prune` deletes it, once it is older than `keep_measurements_for` allows. If your application writes values
into its queries instead of binding them, empty `monitor_queries` once: it holds nothing but the slow queries.

### Fixed

- A slow query is masked by the rules of the database it ran on. Before, parts of a text written into the query could
  be stored and shown: with `\'` or in double quotes on MySQL and MariaDB, in `$$…$$` or `E'…\'…'` on PostgreSQL, and
  on every database after a quote in a comment or in a quoted name. Bound values were never affected.
- Hexadecimal, octal and binary numbers, exponents and digits after `_` go as well: `0xFF`, `1.5e-7` and `1_000` are
  each one `?`.

### Changed

- Comments in a query aren't kept any more, and quoted names are kept as they are, with their digits. A query this or
  the fix changes counts as a new one from now on, beside its old rows.
- On MySQL and MariaDB a query ends where a `/*! … */` begins that holds a quote or a comment: the server's version
  decides whether it counts, so what follows can't be read.

### Documentation

- The guide names the three spellings of text that can't be told apart from the query alone.
- The guide says what `laravel feature:purge` does to the monitor's switch: without names it switches the monitor off.

## 0.16.0 – 2026-12-27

The package runs on laravel-rust 0.7, with `mcp` on laravel-rust-mcp-access 0.16.

### Upgrading

- Upgrade the application to laravel-rust 0.7 first, as its `docs/upgrade.md` describes for 0.6 and 0.7, and raise this
  dependency to `0.16` in the same step, with `mcp` together with `laravel-rust-mcp-access` 0.16 and
  `laravel-rust-api-tokens` 0.11. An application that collects the menu entries of several of this author's packages in
  one list raises them in the same step: `MenuItem` is one type only where they use the same `laravel-rust-support`,
  here 0.3.
- With `ui`, raise `laravel-rust-wayfinder` to `0.6`, run `laravel monitor:ui`, then `laravel wayfinder:generate`.
- There is no migration, and the new plurals and singulars of laravel-rust 0.6 change no table and no route parameter
  of the package.

### Changed

- **Breaking:** the package needs `laravel-rust` 0.7, with `ui` `laravel-rust-wayfinder` 0.6 and with `mcp`
  `laravel-rust-mcp-access` 0.16, and its `MenuItem` is that of `laravel-rust-support` 0.3.

## 0.15.1 – 2026-12-26

### Fixed

- With `mcp`, the monitor's tools refuse a field they don't take under its own name instead of passing over it, so a
  misspelled filter no longer answers as if it had been applied. What resolving, reopening or forgetting did is rolled
  back. It needs laravel-rust-mcp-access 0.15.2, which the dependency now names, and each tool's schema says
  `additionalProperties: false`.

## 0.15.0 – 2026-12-26

With `mcp`, the monitor's tools run on laravel-rust-mcp-access 0.15, whose areas have a label made with `text!("…")`.

### Upgrading

- Raise this dependency to `0.15`, with `mcp` together with `laravel-rust-mcp-access` 0.15 and
  `laravel-rust-api-tokens` 0.10 (see their CHANGELOGs), and wrap the label of the monitor area's ability in `text!`:
  `Ability::new("monitor", text!("Monitor"))`. Without `mcp` nothing changes.
- With `ui`, run `laravel monitor:ui`, as after every update. There is no new migration.

### Changed

- **Breaking:** with `mcp`, `MonitorHolder` and `mcp::tools` build on `laravel-rust-mcp-access` 0.15.

## 0.14.0 – 2026-12-25

The monitor's tools run on laravel-rust-mcp-access 0.14.

### Upgrading

- Raise this dependency to `0.14`, with `mcp` together with `laravel-rust-mcp-access` 0.14. Without `mcp` nothing
  changes.
- With `ui`, run `laravel monitor:ui`, as after every update. There is no new migration.

### Changed

- **Breaking:** with `mcp`, `MonitorHolder` and `mcp::tools` build on `laravel-rust-mcp-access` 0.14. An agent that
  calls the tools through an entrance of the application finds what the person it acts as may see, and what it resolves
  is recorded as theirs.

## 0.13.0 – 2026-12-24

An outage is reported although the database's reply was lost, and the monitor's texts are translated by the framework,
with their German in the package.

### Upgrading

- Raise this dependency to `0.13`, with `mcp` together with `laravel-rust-mcp-access` 0.13 and
  `laravel-rust-api-tokens` 0.9. An application that collects the menu entries of several of this author's packages
  in one list raises them in the same step: `MenuItem` is one type only where they use the same `laravel-rust-support`,
  here 0.2.
- Remove `translate` and `with_locale` from your `MonitorViewer`, and `describe` from your `MonitorHolder`, together
  with the use of `MonitorText`: all four are gone. Give the address its language instead, and the framework builds the
  mail in it: `Address::new(&self.email).with_locale(&self.locale)`. Without one a mail is in `APP_LOCALE`.
- German comes with the package, so the translations under `monitor.mail.*` and `monitor.mcp.*` in your application can
  go. For another language or your own wording, put the English text in your `lang/<locale>.json`, as listed in the
  package's `lang/de.json`. The MCP tools are described in the language `lang::set_locale` chose for the request.
- An application with a route of its own at `/up` names it with `ignore_route("/up")`, or its requests are counted.
  The framework's `routing.health("/up")` needs nothing: it answers before the monitor sees the request.
- With `ui`, run `laravel monitor:ui` and `laravel wayfinder:generate`, as after every update. There is no new
  migration.

### Fixed

- A task, a queue or a scheduler that didn't give a sign of life in time is reported and mailed although the
  connection to the database dropped meanwhile. laravel-rust 0.5 runs a statement once more on a new connection, which
  then found the outage marked by its own first run and took it for another process's: it stayed marked as missed,
  with no report and no mail. The same kept the mail on a new error and the job that checks a queue from being sent.
  Each claim now runs in a transaction, where the framework runs nothing again, and an outage is marked and reported in
  one.
- A process that stops, or loses the reply to its commit, before it mailed everyone about an outage leaves the
  remaining recipients to the later tries.
- The pages take the wording an application gives them from laravel-rust-localization 0.9 too, which shares every text
  by its whole key. They looked for the groups of earlier versions only, and showed their own.

### Changed

- `MenuItem` is from `laravel-rust-support` 0.2, as in this author's other packages from now on.
- `/up` is no longer left out of the timings by default.
- The health check groups the clients that send a wrong key with the framework's `Request::ip_network`; an IPv6 client
  still counts by its `/64`.

### Removed

- `MonitorText`, `MonitorViewer::translate`, `MonitorViewer::with_locale` and `MonitorHolder::describe`.

## 0.12.0 – 2026-12-23

The package runs on `laravel-rust` 0.5, with `laravel-rust-wayfinder` 0.5 and `laravel-rust-mcp-access` 0.12 for the
features that use them.

### Upgrading

This release requires laravel-rust 0.5. Upgrade the application to laravel-rust 0.5 first, as its `docs/upgrade.md`
describes, and raise this dependency to `0.12` in the same step, with `laravel-rust-mcp-access` 0.12 if the application
uses `mcp`: an application on laravel-rust 0.5 can't use a package built for 0.4. With `ui`, raise
`laravel-rust-wayfinder` to 0.5 as well and run `laravel monitor:ui`. Nothing else changes in the application.

### Changed

- The monitor's work in the scheduler's run, its writes and mails after each task, the heartbeat, `monitor:prune` and
  `monitor:compact`, runs where the scheduler calls it again instead of in a task it started for that. laravel-rust 0.5
  keeps large futures off the stack in debug builds, so a scheduled run no longer overflows it.

## 0.11.3 – 2026-12-18

### Documentation

- The README is short: what the package does, a quick start, when to take another monitor instead, its status and a
  screenshot, with a note at the top that this is a community package, not made by Laravel. The reference moved to the
  guide on docs.rs (`docs/guide.md`, the crate documentation), whose examples compile as doctests.
- The crate metadata links the documentation and says it is a community package.
- The quick start first names what the package needs, with Laravel for Rust 0.4 and Rust 1.99, and its steps run in
  the order shown.

### Security

- Requires `laravel-rust-mcp-access` 0.11.2 or newer, with its fixes that keep secrets out of the MCP log. This
  package's own lock file doesn't change an application's: an application whose `Cargo.lock` holds an older version runs
  `cargo update -p laravel-rust-mcp-access`.

## 0.11.2 – 2026-12-17

Nothing changes in how you use the crate.

### Changed

- The routes that answer with a page or JSON decide that in one place.
- The service provider reads as what it sets up: the schedule, the hooks, the listeners for jobs and for scheduled
  tasks.

## 0.11.1 – 2026-12-17

### Fixed

- In a debug build, the scheduler no longer overflows its stack when it runs `monitor:prune` or `monitor:compact`: a
  test of the application that runs `schedule:run` at their time aborted. laravel-rust 0.4 runs a scheduled command in
  frames that take most of the 2 MiB of a thread's stack there. Both commands now do their work in a task of their own,
  which starts at the foot of the stack, as the monitor's listeners on the scheduler's events already did. Those, and
  the sign of life, now make their work only in that task too: made before, it lay on the deep stack first. A release
  build, with its smaller frames, wasn't affected.

## 0.11.0 – 2026-12-17

### Upgrading

- Requires laravel-rust 0.4 and, with `ui`, laravel-rust-wayfinder 0.4; with `mcp`, laravel-rust-mcp-access 0.11,
  together with every other package of the application that runs on it, in its version for laravel-rust 0.4.
  laravel-rust 0.4 closes several request and WebSocket memory amplification paths. Your code changes only where
  laravel-rust's own upgrade guide says so.

### Changed

- Reads when a scheduled task is due next with cronexpr 2, the version laravel-rust 0.4's scheduler uses, so an
  application builds one copy of it instead of two. A task is due when it was before, a task that names both days of
  the month and days of the week on either, as the scheduler runs it.

### Fixed

- In a debug build, the scheduler no longer overflows its stack when a scheduled task fails, or when the monitor's own
  task runs the queue's sign of life at once on the `sync` queue. laravel-rust 0.4 runs a task and its events in frames
  that take most of the 2 MiB of a runtime's worker thread there. The monitor's listeners on the scheduler's events
  and its own task now run their work, noting a task, writing what it counted and its mails, in a task of their own,
  which starts at the foot of the stack.

### Documentation

- The examples of the crate's documentation compile as doctests instead of being `ignore`d: the provider, `routes`,
  `MonitorViewer` and `MonitorHolder`, each with the user model the README's examples share.

## 0.10.1 – 2026-12-16

### Changed

- The routes of laravel-rust-devtools, which it serves at `/_devtools` from `/_devtools-routes`, are left out of the
  timings by default, next to `/up`: its toolbar's own requests, such as each trace's summary, no longer show up among
  the slowest pages. Their errors still count, as on every route left out; `ignore_route` adds more as before.

### Documentation

- The README's examples compile as doctests instead of being `ignore`d: `docs/readme-examples.md` has each one with
  what it needs around it, and `tests/readme.rs` keeps both READMEs showing the same code. The crate ships the file,
  so its doctests compile from the published crate too.

## 0.10.0 – 2026-12-16

The feature `mcp` runs on laravel-rust-mcp-access 0.10.

### Upgrading

1. Raise this dependency to `0.10`, and with `mcp` laravel-rust-mcp-access to `0.10` in the same step, following the
   "Upgrading" part of its changelog, together with every other package of the application that runs on it, in its
   version for laravel-rust-mcp-access 0.10 (laravel-rust-authentication 0.16, laravel-rust-audit 0.10): with two
   versions of laravel-rust-mcp-access the application doesn't compile.
2. A `MonitorHolder` is an `McpHolder`, whose `may_reach` now takes a `Reach` as its second argument.
3. laravel-rust-mcp-access 0.10 runs a writing tool again when the database ends it for a conflict with another call.
   The tools that resolve or reopen an error group and forget a sign of life dispatch `IssueResolved`,
   `IssueReopened` and `HeartbeatForgotten` in their transaction. A listener registered with `at_dispatch` runs with
   every attempt: what it does outside the database, such as sending a mail, belongs in `db::after_commit`. Other
   listeners run once, after the commit.

### Changed

- Requires laravel-rust-mcp-access 0.10 with `mcp`.

### Documentation

- The statement in the upgrade note for 0.9 that clears the kept messages names the three types of a missed sign of
  life instead of every type starting with `monitor::`, which also matched an error of an application module called
  `monitor`.

## 0.9.0 – 2026-12-13

An error is kept by its type and place unless the application asks for its message, the health endpoint takes only a
long key and counts wrong ones, and the feature `mcp` runs on laravel-rust-mcp-access 0.9.

### Upgrading

1. Raise this dependency to `0.9`, and with `mcp` laravel-rust-mcp-access to `0.9` in the same step, together with every
   other package of the application that runs on it, in its version for laravel-rust-mcp-access 0.9 (laravel-rust-audit
   0.9, laravel-rust-authentication 0.15): with two versions of laravel-rust-mcp-access the application doesn't
   compile.
2. The monitor no longer keeps an error's message. To keep it as before, with its values masked, add
   `.keep_error_messages()` to the provider; read its note first, as masking keeps every word that doesn't look like a
   value. Messages kept before stay until their group fails again or is pruned; this clears them at once, and keeps
   what late signs of life note, their schedule:

   ```sql
   UPDATE monitor_issues SET message = ''
   WHERE exception_type NOT IN ('monitor::SchedulerStopped', 'monitor::QueueStalled', 'monitor::TaskMissed');
   ```
3. Give `MONITOR_HEALTH_TOKEN` at least 32 characters, such as `openssl rand -hex 32`: with a shorter key the
   application doesn't start.
4. `HealthSnapshot::db_ok` is `is_db_ok`, also in its JSON.
5. `MenuItem` is laravel-rust-support's, re-exported here: it has the same fields, but is made with `MenuItem::new`.
6. With `ui`, run `laravel monitor:ui`, then `laravel wayfinder:generate`.

### Added

- `MonitorServiceProvider::keep_error_messages`: keep the latest message of each error group, with its values masked.

### Changed

- Requires laravel-rust-mcp-access 0.9 with `mcp`, and laravel-rust-support 0.1.2.
- An error group keeps its type and place in the code, not its message. Masking replaces only what looks like a value,
  so a word such as a name, or a password written without a separator, stayed in the stored message. Groups without
  a place are still told apart by their masked message, of which only the hash is stored. The error's page says that
  the message isn't kept.
- The health endpoint answers `429` with `Retry-After` to a wrong key once a client sent ten within a minute; an IPv6
  client counts by its `/64`. The right key always gets through, so a neighbor's guesses can't keep a checker out. A
  key shorter than 32 characters stops the boot.
- `HealthSnapshot::db_ok` is called `is_db_ok`.
- `MenuItem` is laravel-rust-support's, with the same fields but `#[non_exhaustive]`. The debug output of the
  configuration says `[removed]` for a secret, as the other packages do.
- The fingerprint of a group is laravel-rust-support's SHA-256 of the same bytes, so groups keep their rows; the
  crate no longer depends on `sha2`.
- The pages find the language of a locale such as `pt_BR`, and a placeholder such as `:count` no longer replaces the
  start of `:counter`. A locale named like a property of every object, such as `constructor`, falls back to
  English.

### Documentation

- The README follows the line of the packages: the steps "4. Connect users" and "5. What only your application
  knows", and the sections "The routes", "Without Inertia" and "Configuration". It names the routes of the signs of
  life, says that a viewer's id is an `i64`, and points to the Upgrading notes here.
- docs.rs names the items of each feature; the README is compiled as a doctest. CI checks American spelling and
  looks for unused crates and files.

### Semver

A minor release: the tools take laravel-rust-mcp-access's `McpHolder` and `Tool`, `db_ok` and `MenuItem` changed, an
error's message is no longer kept unless asked for, and a short health key stops the boot. In hindsight, 0.6.1 should
have been a minor release too: renaming the pages' prop `links` to `tabs` broke an application's TypeScript, although
no Rust code.

## 0.8.0 – 2026-12-12

Checks from outside the application, and the feature `mcp` runs on laravel-rust-mcp-access 0.8.

### Upgrading

1. Raise this dependency to `0.8`, and with `mcp` laravel-rust-mcp-access to `0.8` in the same step, together with every
   other package of the application that runs on it, in its version for laravel-rust-mcp-access 0.8: with two versions
   of laravel-rust-mcp-access the application doesn't compile. Its own notes say what changes for the endpoint.
2. To use the checks from outside, set `MONITOR_PING_URL` and `MONITOR_HEALTH_TOKEN`, and mount
   `laravel_rust_monitor::http::health` where a checker reaches it, as the README's "Checks from outside" shows.
   Without them nothing changes.

### Added

- A dead man's switch: with `MONITOR_PING_URL` set, `monitor:heartbeat` calls that URL each minute after a beat that
  went through, so a service such as Healthchecks.io raises the alarm when the whole application stops, which nobody
  inside it can report. The ping follows no redirect, and as its URL holds the check's key, traces and logs name only
  its scheme and host.
- A health endpoint for checkers outside the application, `laravel_rust_monitor::http::health`: the application's
  health as `application/health+json` (draft-inadarei-api-health-check), `503` when it fails. It is closed, answering
  `404`, until `MONITOR_HEALTH_TOKEN` is set, and then answers only that key as a bearer token; spaces and line
  breaks around the key as set don't count.

### Changed

- Requires laravel-rust-mcp-access 0.8 with `mcp`.

### Semver

A minor release: the tools take laravel-rust-mcp-access's `McpHolder` and `Tool`, so the package and the application
have to share one version of it. Every function of the package and its signature stay.

## 0.7.0 – 2026-12-12

The feature `mcp` runs on laravel-rust-mcp-access 0.7. A minor release although nothing else changes: the tools take
its `McpHolder` and `Tool`, so the package and the application have to share one version of it.

### Upgrading

1. Raise this dependency to `0.7`, and with `mcp` laravel-rust-mcp-access to `0.7` in the same step, together with every
   other package of the application that runs on it (laravel-rust-authentication 0.13 and laravel-rust-audit 0.7): with
   two versions of laravel-rust-mcp-access the application doesn't compile. Its own notes say what changes for the
   endpoint.
2. With `ui`, run `laravel monitor:ui`, so the pages are those of the new version.

### Changed

- Requires laravel-rust-mcp-access 0.7 with `mcp`.

## 0.6.1 – 2026-12-11

### Fixed

- The pages send their tabs as `tabs`, not `links`. Inertia lays a page's props over the shared ones, so an application
  that shares `links` with every page, for its layout, lost them on the monitor's pages: its links to the profile and to
  sign out went to the page itself, and signing out left the person signed in. Run `laravel monitor:ui` to take the
  pages anew, and then `laravel wayfinder:generate` for their props. Code of your own that reads the pages' `links`
  or hands `links` to `MonitorTabs` uses `tabs` instead; `npm run types:check` names each place.

## 0.6.0 – 2026-12-11

The pages' props are typed in Rust: each page is a struct the application's `wayfinder:generate` writes as TypeScript,
so a page and the handler that renders it can't drift apart unnoticed.

### Upgrading

1. Raise this dependency to `0.6`, and laravel-rust-mcp-access to `0.6` where you use `mcp`.
2. With `ui`, register laravel-rust-wayfinder's `WayfinderServiceProvider` (0.3) if the application doesn't yet, run
   `laravel monitor:ui`, which writes the pages anew and removes `vendor/monitor/types.ts`, and then
   `laravel wayfinder:generate` for their props in `@/wayfinder/pages`.
3. Code of your own that imported from `@/vendor/monitor/types` imports the generated types from `@/wayfinder/pages`
   instead. Renamed: `Period` is `MonitorPeriod`, `TimingSort` `MonitorTimingSort`, `IssueKind` `MonitorIssueKind`,
   `IssueStatus` `MonitorIssueStatus`, `HeartbeatKind` `MonitorHeartbeatKind`, the direction `'asc' | 'desc'`
   `MonitorDirection`, and `MonitorHeartbeat`, a sign of life in the list with its `forget` link,
   `MonitorListedHeartbeat`. `MonitorLinks`, `MonitorTiming`, `MonitorSlowQuery`, `MonitorIssue`, `MonitorListedIssue`
   and `MonitorReportQuery` keep their names. The constant `DEFAULT_PERIOD` is gone; the default period is `'day'`.

The routes answer the same JSON and send the pages the same props as before.

### Changed

- `ui` brings `typescript` and the optional dependency laravel-rust-wayfinder 0.3: the seven pages are
  `#[derive(Page)]` structs, and the types only the pages use are described too (`MonitorLinks`,
  `MonitorListedIssue`, `MonitorPages`, `MonitorIssuesQuery`, `MonitorListedHeartbeat`, `MonitorReportQuery`).
- The pages read their props from `@/wayfinder/pages`; `vendor/monitor/types.ts` is gone.
- Requires laravel-rust-mcp-access 0.6 with `mcp`.
- The test of a tick's queries no longer counts one more depending on the time of day.

## 0.5.1 – 2026-12-10

### Fixed

- `events::HeartbeatForgotten` says which sign of life was forgotten: it carries its `kind` and `name` besides
  `heartbeat_id`. When it is dispatched, the row is gone, so a listener such as an audit log could not look them up.
  `forget` reads the row locked in the transaction that deletes it, so the event names the sign of life as it was
  deleted, even while the scheduler writes to it.

## 0.5.0 – 2026-12-10

The monitor watches that the application's background work runs at all: the scheduler, a worker for each watched
queue, and each scheduled task by its time.

### Upgrading

1. Raise this dependency to `0.5` and run `laravel migrate`: it creates `monitor_heartbeats`, `monitor_lapse_mails`
   and an index on `monitor_issues`.
2. With `ui`, run `laravel monitor:ui`: it writes the new page `Heartbeats.tsx` and the changed ones.
3. Translate the new keys of `MonitorText::KEYS`: `monitor.mail.scheduler_stopped`, `monitor.mail.queue_stalled`,
   `monitor.mail.task_missed`, `monitor.mail.flapping`, `monitor.mcp.heartbeats` and `monitor.mcp.heartbeat_forget`.
4. Run the scheduler and a queue worker, as the package expects them now: a scheduler that doesn't run is reported
   five minutes after the first check. An application whose jobs run only on other queues watches them with
   `watch_queue`.

### Added

- Signs of life. The package schedules `monitor:heartbeat` every minute: the scheduler's sign of life, which also
  sends each watched queue a small job its worker answers. Each scheduled task is expected by the next time its cron
  expression names, which the scheduler reports with each start or skip, plus a grace period. What is late is reported
  once as an error group, `monitor::SchedulerStopped`, `monitor::QueueStalled` or `monitor::TaskMissed`, and mailed
  once an outage: at once from the tick rather than through the queue, which may be the one that stalled, past the
  hour's limit on error mails. A recipient the mail server turns away is tried again on their own, after 1, 5, 15 and
  60 minutes, then given up and logged. A sign of life that comes again resolves its group, so the next outage is
  mailed again; one that flaps gets no more than three mails within the hour from the first, the third saying until
  when its outages go without one, as `Heartbeat::mails_paused_until` does on the page.
- A task is known by its name: a new frequency changes it without a report. A task taken out of the schedule, or
  renamed, is reported once as not run, until someone stops watching it. Two tasks of one name share a row, so the
  run of one hides the other's missing one: when a name goes back to its expression before within a day, the monitor
  warns once in the log and on the page, as `Heartbeat::shares_name` says. Give such tasks names of their own.
- `MonitorServiceProvider::late_after` sets the grace period, 5 minutes unless set; `watch_queue` watches a queue
  beside the default one.
- The page `/monitor/heartbeats` with `DELETE /monitor/heartbeats/{heartbeat}` to stop watching one, such as a task
  the schedule no longer has, which resolves its report; the page offers it where it stops something, as
  `Heartbeat::forgettable` says. The `heartbeat` module with `list` and `forget`; `events::HeartbeatForgotten`.
- The MCP tools `monitor_heartbeats` and `monitor_heartbeat_forget`.
- `Overview::late_heartbeats` and `HealthSnapshot::heartbeats`.
- `MonitorText::SchedulerStopped`, `QueueStalled`, `TaskMissed`, `Flapping`, `HeartbeatsTool` and
  `HeartbeatForgetTool`.

### Changed

- `monitor:prune` also forgets scheduled tasks not seen for the time the error history is kept.
- `activate` expects every sign of life afresh, so switching the monitor on after a pause reports nothing that happened
  while it was off.
- The front page asks the database no more often: the late signs of life come with the figures it read already.
- Adds cronexpr, the crate and version the framework's scheduler already finds a task's next run with.

### Semver

A minor release: new public items, a new migration, and new variants of the `#[non_exhaustive]` `MonitorText`. Every
function and its signature stay.

## 0.4.0 – 2026-12-09

The package runs on laravel-rust 0.3, whose own database drivers replace sqlx.

### Upgrading

1. Upgrade the application to laravel-rust 0.3 first, as its `docs/upgrade.md` describes, and raise this dependency
   to `0.4` in the same step: the earlier releases of this package need laravel-rust 0.2.
2. Nothing changes in how you use the package. Its migrations take the framework's renamed `Transaction`
   and run unchanged, under the names they had, so `laravel migrate` runs none of them again.
3. An error group whose message holds a name the shared list masks and the own list didn't, such as `privateKey=` or
   `recovery_codes=`, starts once as a new group: its message is masked differently, which gives it a new fingerprint.
   Resolve the old group once the new one shows.

### Added

- The health snapshot says how much space the disk under `storage` has left: `HealthSnapshot::disk`, a `DiskSpace`
  with `free_bytes` and `total_bytes`, on Unix; none elsewhere. It reads it with rustix, which comes with the framework
  on Unix.
- `events::IssueResolved` and `events::IssueReopened`, dispatched in the transaction that resolves or reopens an error
  group, on its page, with the MCP tool or on the console, so an application's audit log can say who did it.

### Changed

- Requires laravel-rust 0.3; with the `mcp` feature, laravel-rust-mcp-access 0.5.
- Which names mark a secret in a message, such as `password=` or `api-key:`, comes from `laravel-rust-support`, the
  list the audit log, the MCP log and the developer tools share. It masks everything the own list did, and more:
  `crypt`, `bearer`, `certificate` and `sessid` anywhere in a name, whole words such as `pin`, `otp` and `jwt`, and a
  last word `key` or `code` (`privateKey: ?`, `recovery_codes=?`, but not `primary_key`). A message that masks
  differently gets a new fingerprint, so an error group whose message held such a name starts once as a new group.
- `laravel monitor:ui` and `assert_ui_current` come from the same crate, with the same messages. Where they differ: a
  file the command can't write, read or remove is an error line and exit code 1, as a missing component is, instead
  of failing the command; a file where the command needs a folder is named as in the way, instead of failing with
  "Not a directory"; a package folder that can't be read fails `assert_ui_current`, where it was passed over; a page
  reached through a symbolic link counts as outdated, as the command won't write through it.

### Semver

A minor release: the framework's types are part of the public API, and they are those of laravel-rust 0.3. Every
function of the package and its signature stay.

## 0.3.1 – 2026-12-09

### Fixed

- The mail after the hour waits for someone to send it to. When `monitor_recipients` returned nobody at the
  hour's look, the count of the groups held back was used up and the mail was lost for good. The count now stays, and
  a later look sends it while it is kept, three hours.

### Documentation

- The README says under Limitations that the switch holds `true` or `false`: the framework counts any other
  value stored for `monitor` in the `features` table as on. Change it only through the package or `laravel::feature`.

## 0.3.0 – 2026-12-08

Switched off, the monitor is gone, not only silent: its pages answer `404` and its tools are missing.

### Upgrading

1. Raise the dependency to `0.3`. With the feature `mcp`, raise laravel-rust-mcp-access and laravel-rust-api-tokens to
   `0.4` along with it; their changelogs say what a holder and an administration now answer.
2. Look at what was recorded only while the monitor is on: off, its pages answer `404`. Switch it on with
   `activate()` or `monitor:enable`.
3. Show the monitor in your menu with `menu::<User>().await?` instead of a link of your own, if you like.

### Added

- `menu::<U>()`: the monitor's page for the application's menu, none while it is off.
- `prune_daily_at` on the provider: when `monitor:prune` runs, 03:17 UTC unless set.

### Changed

- Off, the routes answer `404`, through the framework's `RequireFeature` in front of `Authenticate`, and the MCP
  tools are missing from `tools/list`, through laravel-rust-mcp-access's `Tool::is_switched_on`. What was recorded
  stays, and is there again once the monitor is on.
- Requires laravel-rust-mcp-access 0.4 with `mcp`.

## 0.2.1 – 2026-12-07

### Fixed

- A new error group written while there is nobody to mail stays unannounced and is mailed the next time it fails,
  instead of never.

## 0.2.0 – 2026-12-07

Updating from 0.1.0: with the feature `mcp`, raise laravel-rust-mcp-access to `0.3` and laravel-rust-api-tokens to `0.3`
along with it, and run `laravel migrate` for the column the API tokens gain. Without the feature nothing changes.

### Changed

- The feature `mcp` takes laravel-rust-mcp-access 0.3. `mcp::tools` returns that package's `Tool`, so this is a
  breaking release for applications with the feature, though their code doesn't change.

## 0.1.0 – 2026-12-06

### Added

- `MonitorServiceProvider` and the switch, stored application-wide under the feature flag `monitor`, with `activate`,
  `deactivate` and `is_active`.
- Counting in memory, written every ten seconds: pages by method and route pattern (count, failures, slow ones,
  total, maximum, an exponential histogram for percentiles), jobs by name, slow queries by their shape and where they
  were built, and server errors of requests, failed jobs and failed scheduled tasks grouped by where they happen.
  Values are masked before anything is kept.
- The tables `monitor_issues`, `monitor_issue_counts`, `monitor_timings` and `monitor_queries`.
- A resolved error group that comes back is open again and marked to be announced again.
- `monitor:prune`, scheduled daily on one server: deletes measurements after 14 days, hourly error counts and
  resolved groups not seen again after 30 days, in batches.
- A mail on a new error group, and on one that comes back after it was resolved, to the people
  `MonitorViewer::monitor_recipients` names, in their language through `MonitorViewer::translate` and the keys of
  `MonitorText`. Sent from the tick, never from a request, once per group however many processes saw it, at most five an
  hour; what goes over that comes as one mail after the hour. Plain text with `Auto-Submitted: auto-generated`
  (RFC 3834), naming the error's type, where it happened and the place in the code, never its message.
- `MonitorServiceProvider` is generic over the application's user type, which implements `MonitorViewer`.
- `MonitorServiceProvider` settings: `slow_requests_after`, `slow_route_after`, `slow_queries_after`,
  `slow_jobs_after`, `ignore_route`, `ignore_table`, `keep_measurements_for`, `keep_issue_history_for` and `without_mail`.
- `routes::<User>()`, the monitor's pages as JSON, mounted under a prefix the application chooses: the overview, the
  error groups with their hourly history, resolving them and opening them again, routes and jobs with their
  percentiles, and slow queries; the links to other pages of a list keep its filters. Behind the framework's `Authenticate`; to anyone `MonitorViewer::may_monitor` refuses
  they answer `404` before reading their input. The mails link to these pages where they are mounted.
- The same as functions for an application's own pages or tools: `issue::list`, `show`, `resolve` and `reopen`,
  `report::overview`, `routes`, `queries` and `jobs`, each asking `MonitorViewer::may_monitor` first.
- `snapshot`: a typed `HealthSnapshot` of the database, the queue, failed jobs, uptime, and the error groups and slow
  queries since a moment, for an application to report wherever it reports its health.
- `monitor:compact`, scheduled hourly on one server: an hour's ten-minute buckets of every process become one row
  for each route and job once the hour is more than an hour over, so that a week's report stays under 100 ms with 100
  routes on two processes.
- `monitor:issues`, `monitor:resolve`, `monitor:enable` and `monitor:disable` on the console.
- An error group comes as a plain `issue::Issue`; the table behind it stays the package's own, so that no application
  writes the columns grouping and mail rely on. The types the functions return and the choices and filters they take are
  `#[non_exhaustive]`, so that a figure, a choice or a filter can come later without a break; a filter is built from
  its default.
- Each write is one transaction: a write that fails counts nothing twice. Names longer than their columns are cut.
  A process writes a time bucket again only while it may still count, so a process gone quiet isn't counted twice
  once its hour is compacted.
- An error group is the place in the code it fails at; its type is shown, spelled as `std::…`, and only tells groups
  apart where the error names no place.
- URLs in messages keep their scheme, host and path shape and lose their query; file paths, relative ones included,
  keep only their extension; a secret after its name and a lone `=` or `:` is masked, and so are long tokens without digits.
- The mail on a group that came back says so from what is stored, not from what one process saw.
- Works on PostgreSQL, MySQL and SQLite: the tests run on all three, MySQL as 8.4. MariaDB has its own SQL where it
  differs, but no tests yet.
- The `ui` feature: the monitor's pages for a browser, rendered with Inertia, which `laravel monitor:ui` writes into
  `resources/js/pages/vendor/monitor` and `resources/js/vendor/monitor`, and `assert_ui_current` for a test that fails
  until it ran after an update. An overview with four figures and the slowest pages, the error groups with an hourly
  history over seven days, and slow pages, slow queries and jobs over the last hour, day or week, in English and
  German. Resolving and opening a group again leads back with a toast. A client that asks for JSON still gets JSON.
  Each page asks the database at most twice.
- Routes and jobs are sorted either way with `direction=asc` or `desc`.
- The `typescript` feature: `ts_rs::TS` for the types the pages show, named `MonitorIssue`, `MonitorTiming`,
  `MonitorSlowQuery`, `MonitorOverview` and so on.
- The module `http` is public, so an application links to the monitor's pages with `route!`, such as
  `route!(laravel_rust_monitor::http::overview::<User>)` for a menu.
- No percentile is shown above the longest time measured: the histogram's estimate is capped by it.
- The `mcp` feature: the monitor's tools for MCP clients on laravel-rust-mcp-access 0.2.3 or newer, `mcp::tools(area)` in an area of
  the application: `monitor_overview`, `monitor_issues_list`, `monitor_issue_show`, `monitor_issue_resolve`,
  `monitor_issue_reopen`, `monitor_slow_routes`, `monitor_slow_queries` and `monitor_jobs`. The token's holder names
  the person behind it through `MonitorHolder`; each tool asks the same `MonitorViewer::may_monitor` as the pages,
  before it reads its arguments, answers "not found" to anyone who may not look, and answers what the page's JSON
  does. Lists come under a name, such as `{ "routes": [...] }`; the error groups come a page at a time with
  `current_page`, `last_page`, `per_page` and `total`, and the next page through the argument `page`. Resolving and
  reopening are logged. The descriptions are `MonitorText`s, translated as the mails are.
- A README in English and German: installing, the settings, who may look, the pages, mail, MCP, the health snapshot,
  the console and the limits.

### Known limits

- Errors outside a request, a job or a scheduled task, such as in a console command or a tick, are not counted;
  neither are errors of requests outside the `web` and `api` middleware groups or in global middleware, which have no
  route yet.
- The scheduler runs no ticks: it reads the switch before each task and writes after it, so a task's failure and its
  slow queries arrive right after the task.
- A group's mail goes out at most once: when queueing it fails, the group stays without one rather than getting two.
- Past 500 routes or jobs in ten minutes, the rest count under `(others)`; past 500 slow queries or 200 new error
  groups in one write, the rest are logged as a warning.
- Beyond the last two hours, a report's period starts at a whole hour, as the hours are compacted.

