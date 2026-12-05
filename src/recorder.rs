//! Counting in the process: every hook adds to a small window in memory, which a tick writes to the database.
//! Nothing here waits for the database, sends mail or calls code of the application, so the lock is only ever held
//! for a few map operations.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use laravel::db::QueryInfo;
use laravel::http::Method;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::histogram::Histogram;
use crate::masking;
use crate::settings::Settings;

/// The length of a time bucket, in seconds.
pub(crate) const BUCKET_SECONDS: i64 = 600;
/// How many different routes, jobs and slow queries one bucket keeps, and how many error groups one window keeps;
/// the rest only counts as [`Window::overflow`].
const MAX_ENTRIES: usize = 500;
const MAX_ISSUES: usize = 200;

/// What the monitor counts, shared by its hooks and its tick.
#[derive(Debug)]
pub(crate) struct Recorder {
    on: AtomicBool,
    settings: Settings,
    window: Mutex<Window>,
}

/// What was counted since the last write, by time bucket.
#[derive(Clone, Debug, Default)]
pub(crate) struct Window {
    pub(crate) buckets: BTreeMap<i64, Bucket>,
    pub(crate) issues: HashMap<Fingerprint, Occurrences>,
    pub(crate) overflow: u64,
}

/// One time bucket of one process: requests by method and route, jobs by name, slow queries by fingerprint.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bucket {
    pub(crate) requests: HashMap<Method, HashMap<String, Timing>>,
    pub(crate) jobs: HashMap<String, Timing>,
    pub(crate) queries: HashMap<Fingerprint, SlowQuery>,
}

/// The durations of one route or job in one bucket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) count: u64,
    pub(crate) failures: u64,
    pub(crate) slow: u64,
    pub(crate) total: Duration,
    pub(crate) max: Duration,
    pub(crate) histogram: Histogram,
}

/// One query shape that was slow in one bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlowQuery {
    pub(crate) connection: String,
    pub(crate) sql: String,
    pub(crate) location: String,
    pub(crate) count: u64,
    pub(crate) total: Duration,
    pub(crate) max: Duration,
}

/// Where an error happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Request { method: String, route: String },
    Job { name: String },
    Task { name: String },
}

/// An error group as counted in this window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Occurrences {
    pub(crate) exception_type: String,
    pub(crate) location: Option<String>,
    pub(crate) message: String,
    pub(crate) place: Place,
    pub(crate) count: u64,
    pub(crate) first_at: Timestamp,
    pub(crate) last_at: Timestamp,
}

/// The SHA-256 of what makes a group the same group.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Fingerprint([u8; 32]);

impl Fingerprint {
    fn of(parts: &[&str]) -> Self {
        let mut hasher = Sha256::new();
        for part in parts {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        Self(hasher.finalize().into())
    }

    pub(crate) fn to_hex(self) -> String {
        self.0.iter().fold(String::with_capacity(64), |mut hex, byte| {
            use fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Recorder {
    pub(crate) fn new(settings: Settings) -> Self {
        Self {
            on: AtomicBool::new(false),
            settings,
            window: Mutex::default(),
        }
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub(crate) fn switch(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    pub(crate) fn record_request(&self, method: &Method, route: &str, status: u16, elapsed: Duration, at: Timestamp) {
        if !self.is_on() || self.settings.ignores_route(route) {
            return;
        }
        let slow = elapsed >= self.settings.slow_request_threshold(route);
        let failed = status >= 500;
        let bucket = bucket_of(at);
        let mut window = self.window();
        let Window { buckets, overflow, .. } = &mut *window;
        let routes = buckets
            .entry(bucket)
            .or_default()
            .requests
            .entry(method.clone())
            .or_default();
        if let Some(timing) = routes.get_mut(route) {
            timing.add(elapsed, failed, slow);
        } else if routes.len() < MAX_ENTRIES {
            routes.entry(route.to_owned()).or_default().add(elapsed, failed, slow);
        } else {
            *overflow += 1;
        }
    }

    pub(crate) fn record_job(&self, name: &str, failed: bool, elapsed: Duration, at: Timestamp) {
        if !self.is_on() {
            return;
        }
        let slow = elapsed >= self.settings.slow_job;
        let bucket = bucket_of(at);
        let mut window = self.window();
        let Window { buckets, overflow, .. } = &mut *window;
        let jobs = &mut buckets.entry(bucket).or_default().jobs;
        if let Some(timing) = jobs.get_mut(name) {
            timing.add(elapsed, failed, slow);
        } else if jobs.len() < MAX_ENTRIES {
            jobs.entry(name.to_owned()).or_default().add(elapsed, failed, slow);
        } else {
            *overflow += 1;
        }
    }

    pub(crate) fn record_query(&self, query: &QueryInfo, at: Timestamp) {
        if !self.is_on() || *query.elapsed < self.settings.slow_query {
            return;
        }
        let sql = masking::sql(&query.sql);
        if self.settings.ignores_query(&sql) {
            return;
        }
        let location = masking::location(query.location);
        let fingerprint = Fingerprint::of(&[&query.connection, &sql]);
        let elapsed = *query.elapsed;
        let bucket = bucket_of(at);
        let mut window = self.window();
        let Window { buckets, overflow, .. } = &mut *window;
        let queries = &mut buckets.entry(bucket).or_default().queries;
        if let Some(slow) = queries.get_mut(&fingerprint) {
            slow.count += 1;
            slow.total += elapsed;
            slow.max = slow.max.max(elapsed);
            slow.location = location;
        } else if queries.len() < MAX_ENTRIES {
            queries.insert(
                fingerprint,
                SlowQuery {
                    connection: query.connection.clone(),
                    sql,
                    location,
                    count: 1,
                    total: elapsed,
                    max: elapsed,
                },
            );
        } else {
            *overflow += 1;
        }
    }

    pub(crate) fn record_error(&self, error: &laravel::Error, place: Place, at: Timestamp) {
        if !self.is_on() {
            return;
        }
        let text = error.to_string();
        let (location, message) = match masking::panic_site(&text) {
            Some((location, message)) => (Some(location), message),
            None => (error.location().map(masking::location), text.as_str()),
        };
        self.record_failure(error.type_name(), location, message, place, at);
    }

    fn record_failure(
        &self,
        exception_type: &str,
        location: Option<String>,
        message: &str,
        place: Place,
        at: Timestamp,
    ) {
        let message = masking::message(message);
        let (kind, name) = match &place {
            Place::Request { .. } => ("request", ""),
            Place::Job { name } => ("job", name.as_str()),
            Place::Task { name } => ("task", name.as_str()),
        };
        let fingerprint = match &location {
            Some(location) => Fingerprint::of(&[kind, name, exception_type, location]),
            None => Fingerprint::of(&[kind, name, exception_type, &message]),
        };
        let mut window = self.window();
        let Window { issues, overflow, .. } = &mut *window;
        if let Some(occurrences) = issues.get_mut(&fingerprint) {
            occurrences.count += 1;
            occurrences.last_at = at;
            occurrences.place = place;
        } else if issues.len() < MAX_ISSUES {
            issues.insert(
                fingerprint,
                Occurrences {
                    exception_type: exception_type.to_owned(),
                    location,
                    message,
                    place,
                    count: 1,
                    first_at: at,
                    last_at: at,
                },
            );
        } else {
            *overflow += 1;
        }
    }

    /// A copy of the window to write; [`forget`](Self::forget) it once written.
    pub(crate) fn snapshot(&self) -> Window {
        self.window().clone()
    }

    /// Drops what `written` held: its error counts, its overflow and every bucket but the newest, which keeps adding
    /// up until a newer one starts, as a bucket's row is overwritten with its total each time.
    pub(crate) fn forget(&self, written: &Window) {
        let mut window = self.window();
        let newest = window.buckets.keys().next_back().copied();
        window
            .buckets
            .retain(|bucket, _| Some(*bucket) == newest || !written.buckets.contains_key(bucket));
        for (fingerprint, done) in &written.issues {
            if let Some(occurrences) = window.issues.get_mut(fingerprint) {
                occurrences.count = occurrences.count.saturating_sub(done.count);
                if occurrences.count == 0 {
                    window.issues.remove(fingerprint);
                }
            }
        }
        window.overflow = window.overflow.saturating_sub(written.overflow);
    }

    fn window(&self) -> MutexGuard<'_, Window> {
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Timing {
    fn add(&mut self, elapsed: Duration, failed: bool, slow: bool) {
        self.count += 1;
        self.failures += u64::from(failed);
        self.slow += u64::from(slow);
        self.total += elapsed;
        self.max = self.max.max(elapsed);
        self.histogram.record(elapsed);
    }
}

/// The start of the bucket `at` falls in, in seconds since the epoch.
pub(crate) fn bucket_of(at: Timestamp) -> i64 {
    let second = at.as_second();
    second - second.rem_euclid(BUCKET_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Timestamp = Timestamp::UNIX_EPOCH;

    fn recorder() -> Recorder {
        let recorder = Recorder::new(Settings::default());
        recorder.switch(true);
        recorder
    }

    #[test]
    fn requests_add_up_by_method_and_route() {
        let recorder = recorder();
        recorder.record_request(&Method::GET, "/users/{user}", 200, Duration::from_millis(20), AT);
        recorder.record_request(&Method::GET, "/users/{user}", 500, Duration::from_millis(1500), AT);
        recorder.record_request(&Method::POST, "/users/{user}", 200, Duration::from_millis(5), AT);

        let window = recorder.snapshot();
        let bucket = window.buckets.values().next().unwrap();
        let shown = &bucket.requests[&Method::GET]["/users/{user}"];
        assert_eq!((shown.count, shown.failures, shown.slow), (2, 1, 1));
        assert_eq!(shown.max, Duration::from_millis(1500));
        assert_eq!(bucket.requests[&Method::POST]["/users/{user}"].count, 1);
    }

    #[test]
    fn nothing_is_counted_while_off() {
        let recorder = recorder();
        recorder.switch(false);
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), AT);
        recorder.record_job("SendMail", false, Duration::from_millis(1), AT);

        assert!(recorder.snapshot().buckets.is_empty());
    }

    #[test]
    fn the_same_failure_counts_into_one_group() {
        let recorder = recorder();
        let here = Some("src/a.rs:1".to_owned());
        let place = || Place::Request {
            method: "GET".into(),
            route: "/".into(),
        };
        recorder.record_failure("app::Error", here.clone(), "user 1 missing", place(), AT);
        recorder.record_failure("app::Error", here.clone(), "user 2 missing", place(), AT);
        recorder.record_failure("app::Other", here.clone(), "user 2 missing", place(), AT);
        recorder.record_failure(
            "app::Error",
            None,
            "user 3 missing",
            Place::Job { name: "Sync".into() },
            AT,
        );
        recorder.record_failure(
            "app::Error",
            None,
            "user 4 missing",
            Place::Job { name: "Sync".into() },
            AT,
        );

        let issues = recorder.snapshot().issues;
        let mut counts: Vec<u64> = issues.values().map(|issue| issue.count).collect();
        counts.sort_unstable();
        assert_eq!(counts, [1, 2, 2]);
        assert!(issues.values().all(|issue| issue.message == "user ? missing"));
    }

    #[test]
    fn a_full_window_counts_the_rest_as_overflow() {
        let recorder = recorder();
        for index in 0..=MAX_ISSUES {
            recorder.record_failure(
                &format!("app::Error{index}"),
                None,
                "",
                Place::Task { name: "nightly".into() },
                AT,
            );
        }

        let window = recorder.snapshot();
        assert_eq!(window.issues.len(), MAX_ISSUES);
        assert_eq!(window.overflow, 1);
    }

    #[test]
    fn forgetting_keeps_what_came_after_the_snapshot_and_the_newest_bucket() {
        let recorder = recorder();
        recorder.record_failure("app::Error", None, "x", Place::Task { name: "nightly".into() }, AT);
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), AT);
        let written = recorder.snapshot();
        recorder.record_failure("app::Error", None, "x", Place::Task { name: "nightly".into() }, AT);

        recorder.forget(&written);

        let window = recorder.snapshot();
        assert_eq!(window.issues.values().map(|issue| issue.count).sum::<u64>(), 1);
        assert_eq!(window.buckets.len(), 1);
    }

    /// What a hook costs, in a release build: `cargo test --release --features laravel-rust/database-postgres --
    /// --ignored --nocapture cost`.
    #[test]
    #[ignore = "a measurement, not a check"]
    #[expect(clippy::print_stdout, reason = "a measurement reports what it measured")]
    fn cost_of_a_hook() {
        const CALLS: u32 = 1_000_000;
        let error = laravel::Error::from(std::io::Error::other("customer 42 has no invoice"));
        let place = || Place::Request {
            method: "GET".into(),
            route: "/fail".into(),
        };

        let measure = |name: &str, threads: u32, recorder: &Recorder, call: &(dyn Fn(&Recorder, u32) + Sync)| {
            let started = std::time::Instant::now();
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| (0..CALLS).for_each(|index| call(recorder, index)));
                }
            });
            let elapsed = started.elapsed();
            let (latency, throughput) = (elapsed / CALLS, elapsed / (CALLS * threads));
            println!("{name:<22} {threads} thread(s): {latency:?} a call, {throughput:?} a call over all threads");
        };
        let request: &(dyn Fn(&Recorder, u32) + Sync) = &|recorder, index| {
            let route = ["/users/{user}", "/posts/{post}", "/", "/settings"][index as usize % 4];
            recorder.record_request(
                &Method::GET,
                route,
                200,
                Duration::from_micros(u64::from(index % 5000)),
                AT,
            );
        };
        let failure: &(dyn Fn(&Recorder, u32) + Sync) = &|recorder, _| recorder.record_error(&error, place(), AT);

        let off = Recorder::new(Settings::default());
        for threads in [1, 8] {
            measure("request, monitor off", threads, &off, request);
            measure("request", threads, &recorder(), request);
            measure("server error", threads, &recorder(), failure);
        }
    }
}
