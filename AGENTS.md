# laravel-rust-monitor

An open-source Laravel for Rust package that watches an application in production from inside it: errors of real
users grouped by where they happen, slow pages with their percentiles, slow queries and failed jobs, stored in the
application's own database, a mail on a new error, a page for the people the application lets look, and the same as MCP
tools. The crate is meant to be read and reused by others, so it is held to library standards, not application
standards. It follows the `laravel-rust-packages` pattern of all our packages: a headless core, optional features for
the pages and MCP, one switch, the same layout, CI and README as the others.

## Layout

- The crate is the repository root: `src/`, its migrations in `database/migrations/`, tests of the public API in
  `tests/`, inner workings in the modules' own tests (`src/tests.rs` runs the hooks inside a test application, with
  the migrations in `tests/migrations/`).
- `.agents/skills/` — agent skills (see Skills below).

## Commands

- Lint: `cargo clippy --all-targets --all-features --locked -- -D warnings`, and the core alone with
  `--no-default-features`
- Test: `cargo test --all-features --locked` and `cargo test --no-default-features --locked`. The tests need
  PostgreSQL at `DATABASE_URL`, each test on its own copy of the database.
- Format: `cargo fmt --all`
- Docs: `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --features laravel-rust/database-postgres
  --locked` (the package picks no database driver; an application does)
- Package: `cargo package --locked --features laravel-rust/database-postgres`
- Features: `scripts/check-features.sh` lints the library and its tests with every combination of them, as CI's job
  Features does.
- Dependencies: `cargo deny check`; `scripts/deny-like-ci.sh` runs it as CI does (needs Docker).
- CI's Rust: `scripts/rust-like-ci.sh` runs the Rust, Core alone and Features jobs with the Rust CI pins
  (`.github/rust-version`), in Docker, with a PostgreSQL of its own. Run it on a clean checkout: `cargo package`
  refuses uncommitted changes.

## Skills

Load the relevant skill under `.agents/skills/` (Claude Code finds them through `.claude/skills`; `skills-lock.json`
pins the ones installed with `npx skills add`):

- `writing-laravel-rust-apps` — locating the version-matched framework docs (`scripts/docs-path.mjs`), structure and
  Rust style. Never guess a Laravel for Rust API from Laravel for PHP.
- `database-and-models`, `queues-and-workflows`, `auth-and-authorization`, `validation-and-input`,
  `inertia-frontend`, `testing-laravel-rust-apps` — the framework parts this crate builds on.
- `upgrading-laravel-rust` — raising laravel-rust to a new release, with the upgrade guide its docs bring.
- `ai-sdk` — agents and tools with the framework's AI SDK, which this crate doesn't use.
- `rust-best-practices` — general Rust: borrowing, errors, clippy, docs.

When skills disagree, the Laravel for Rust skills win for anything the framework covers.

## Rules for the crate

- Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/checklist.html) and the
  [Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/). The public API reads like Laravel's:
  names say the effect, no boolean arguments, every public item documented.
- Lints live in `Cargo.toml` (the Pragmatic Rust Guidelines' set, plus: no `unsafe`, no
  `unwrap`/`expect`/`panic!`/`todo!` outside tests, no `#[allow]`); `lib.rs` adds `missing_docs` and
  `missing_debug_implementations`. Fix a lint rather than silencing it; when silencing is right, use
  `#[expect(.., reason = "..")]`.
- Errors are `laravel::Result`; no panics in library code.
- The hot path stays cheap: a hook reads one atomic value when the monitor is off, and otherwise only counts in
  memory under a short lock. No database query, no mail, no call into code of the application inside a request.
- Keep the shape, never the values: route patterns instead of paths, queries with placeholders and without bindings,
  messages with every value masked; no headers, bodies, query strings, users or IP addresses. Every masking rule has a
  test.
- The package knows nothing of an application's roles or login: who may look, the application answers through the
  package's traits.
- Every new dependency is justified (license, maintenance, why the framework doesn't cover it) in a comment next to
  it; `cargo deny check` stays green.
- No dead code, leftovers or comments that narrate the code; comments only for a non-obvious *why*.
- Every text exists in English and German.
- Semver: anything public (types, functions, routes, page props, translation keys, tables) changes only in a new minor
  version while the crate is 0.x, with a `CHANGELOG.md` entry.
