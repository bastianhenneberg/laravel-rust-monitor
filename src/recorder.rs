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
use laravel_rust_support::sha256_hex;

use crate::histogram::Histogram;
use crate::masking;
use crate::settings::Settings;

/// The length of a time bucket, in seconds.
pub(crate) const BUCKET_SECONDS: i64 = 600;
/// How many different routes, jobs and slow queries one bucket keeps, and how many error groups one window keeps.
/// Routes and jobs past it count under [`OTHERS`]; slow queries and error groups past it only as
/// [`Window::overflow`], which the tick logs.
const MAX_ENTRIES: usize = 500;
const MAX_ISSUES: usize = 200;
/// The name the routes and jobs past [`MAX_ENTRIES`] count under, so that totals stay right.
pub(crate) const OTHERS: &str = "(others)";
/// How many characters of a route, job, task, error type or code location are kept: what the columns hold, with
/// room for the method in front of a route.
pub(crate) const NAME_LENGTH: usize = 240;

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
    /// The newest bucket as it was written last, kept while it may still count.
    written: Option<(i64, Bucket)>,
}

/// One time bucket of one process: requests by method and route, jobs by name, slow queries by fingerprint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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

/// The SHA-256 of what makes a group the same group, in hexadecimal: each part followed by a zero byte, so that no two
/// lists of parts give the same input.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Fingerprint(String);

impl Fingerprint {
    pub(crate) fn of(parts: &[&str]) -> Self {
        let input: Vec<u8> = parts.iter().flat_map(|part| part.bytes().chain([0])).collect();
        Self(sha256_hex(input))
    }

    pub(crate) fn to_hex(&self) -> String {
        self.0.clone()
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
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
        let route = masking::bounded(route, NAME_LENGTH);
        let mut window = self.window();
        let bucket = window.buckets.entry(bucket_of(at)).or_default();
        let room = bucket.requests.values().map(HashMap::len).sum::<usize>() < MAX_ENTRIES;
        let routes = bucket.requests.entry(method.clone()).or_default();
        count_within(routes, &route, room, (elapsed, failed, slow));
    }

    pub(crate) fn record_job(&self, name: &str, failed: bool, elapsed: Duration, at: Timestamp) {
        if !self.is_on() {
            return;
        }
        let slow = elapsed >= self.settings.slow_job;
        let name = masking::bounded(name, NAME_LENGTH);
        let mut window = self.window();
        let jobs = &mut window.buckets.entry(bucket_of(at)).or_default().jobs;
        let room = jobs.len() < MAX_ENTRIES;
        count_within(jobs, &name, room, (elapsed, failed, slow));
    }

    pub(crate) fn record_query(&self, query: &QueryInfo, at: Timestamp) {
        if !self.is_on() || *query.elapsed < self.settings.slow_query {
            return;
        }
        let sql = masking::sql(&query.sql);
        if self.settings.ignores_query(&sql) {
            return;
        }
        let location = masking::truncated(&masking::location(query.location), NAME_LENGTH);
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
        let masked = masking::message(message);
        let exception_type = masking::truncated(&masking::type_name(exception_type), NAME_LENGTH);
        let location = location.map(|location| masking::truncated(&location, NAME_LENGTH));
        let place = place.truncated(NAME_LENGTH);
        let (kind, name) = match &place {
            Place::Request { .. } => ("request", ""),
            Place::Job { name } => ("job", name.as_str()),
            Place::Task { name } => ("task", name.as_str()),
        };
        // The place in the code is the group; the type is shown, as its spelling may change with the toolchain.
        let fingerprint = match &location {
            Some(location) => Fingerprint::of(&[kind, name, location]),
            None => Fingerprint::of(&[kind, name, &exception_type, &masked]),
        };
        let message = if self.settings.keep_messages {
            masked
        } else {
            String::new()
        };
        self.count_issue(
            fingerprint,
            Occurrences {
                exception_type,
                location,
                message,
                place,
                count: 1,
                first_at: at,
                last_at: at,
            },
        );
    }

    /// Counts a sign of life that didn't come as an error group of its own, `fingerprint`, with `message` as it is: it
    /// holds no value of a user.
    pub(crate) fn record_lapse(
        &self,
        fingerprint: Fingerprint,
        exception_type: &str,
        message: &str,
        place: Place,
        at: Timestamp,
    ) {
        self.count_issue(
            fingerprint,
            Occurrences {
                exception_type: exception_type.to_owned(),
                location: None,
                message: masking::truncated(message, NAME_LENGTH),
                place: place.truncated(NAME_LENGTH),
                count: 1,
                first_at: at,
                last_at: at,
            },
        );
    }

    fn count_issue(&self, fingerprint: Fingerprint, new: Occurrences) {
        let mut window = self.window();
        let Window { issues, overflow, .. } = &mut *window;
        if let Some(occurrences) = issues.get_mut(&fingerprint) {
            occurrences.count += 1;
            occurrences.last_at = new.last_at;
            occurrences.place = new.place;
        } else if issues.len() < MAX_ISSUES {
            issues.insert(fingerprint, new);
        } else {
            *overflow += 1;
        }
    }

    /// A copy of the window to write, without the bucket kept from the last write while nothing more counted in it;
    /// [`forget`](Self::forget) it once written.
    pub(crate) fn snapshot(&self) -> Window {
        let mut copy = self.window().clone();
        if let Some((at, as_written)) = copy.written.take()
            && copy.buckets.get(&at) == Some(&as_written)
        {
            copy.buckets.remove(&at);
        }
        copy
    }

    /// Drops what `written` held: its error counts, its overflow and its buckets, at `now`.
    ///
    /// The newest bucket stays while it is the current one or the one just before: a bucket's row is overwritten with
    /// its total each time, and a request counted while the window was written may still have gone into it. After
    /// that the row is final, and is not written again: once `monitor:compact` merged it, writing it again would count
    /// it twice.
    pub(crate) fn forget(&self, written: &Window, now: Timestamp) {
        let open_since = bucket_of(now) - BUCKET_SECONDS;
        let mut window = self.window();
        let earlier = window.written.take();
        let earlier_at = earlier.as_ref().map(|(at, _)| *at);
        let newest = written
            .buckets
            .last_key_value()
            .map(|(at, bucket)| (*at, bucket.clone()))
            .or(earlier)
            .filter(|(at, _)| *at >= open_since);
        let newest_at = newest.as_ref().map(|(at, _)| *at);
        window
            .buckets
            .retain(|at, _| Some(*at) == newest_at || !(written.buckets.contains_key(at) || Some(*at) == earlier_at));
        window.written = newest;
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

impl Place {
    fn truncated(self, length: usize) -> Self {
        match self {
            Place::Request { method, route } => Place::Request {
                method,
                route: masking::truncated(&route, length),
            },
            Place::Job { name } => Place::Job {
                name: masking::truncated(&name, length),
            },
            Place::Task { name } => Place::Task {
                name: masking::truncated(&name, length),
            },
        }
    }
}

/// Adds a run to the timing of `name`, or of [`OTHERS`] when `name` isn't counted yet and there is no `room` for it.
fn count_within(
    timings: &mut HashMap<String, Timing>,
    name: &str,
    room: bool,
    (elapsed, failed, slow): (Duration, bool, bool),
) {
    let name = if room || timings.contains_key(name) {
        name
    } else {
        OTHERS
    };
    if let Some(timing) = timings.get_mut(name) {
        timing.add(elapsed, failed, slow);
    } else {
        let mut timing = Timing::default();
        timing.add(elapsed, failed, slow);
        timings.insert(name.to_owned(), timing);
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

    /// A group keeps its row across an update: the fingerprint of the parts is the one stored before.
    #[test]
    fn a_fingerprint_is_the_sha_256_of_its_parts_each_ended_by_a_zero_byte() {
        assert_eq!(
            Fingerprint::of(&["request", "", "src/a.rs:1"]).to_hex(),
            "c05e0ae339b99286033f626256b8aa1ecb0bca2e71186f147d5f7bb5d7746e57"
        );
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

        // One place in the code is one group, whatever type failed there; without a place, type and masked message
        // tell, even where the message isn't kept.
        let issues = recorder.snapshot().issues;
        let mut counts: Vec<u64> = issues.values().map(|issue| issue.count).collect();
        counts.sort_unstable();
        assert_eq!(counts, [2, 3]);
        assert!(issues.values().all(|issue| issue.message.is_empty()));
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
    fn routes_past_the_limit_of_all_methods_count_under_others() {
        let recorder = recorder();
        for method in [Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            for route in 0..MAX_ENTRIES {
                recorder.record_request(&method, &format!("/r{route}"), 200, Duration::from_millis(1), AT);
            }
        }

        let window = recorder.snapshot();
        let bucket = window.buckets.values().next().unwrap();
        let named = bucket
            .requests
            .values()
            .flat_map(HashMap::keys)
            .filter(|route| *route != OTHERS)
            .count();
        let others: u64 = bucket
            .requests
            .values()
            .filter_map(|routes| routes.get(OTHERS))
            .map(|timing| timing.count)
            .sum();
        assert_eq!(named, MAX_ENTRIES);
        assert_eq!(others, 4 * MAX_ENTRIES as u64);
    }

    #[test]
    fn a_long_route_is_cut_to_what_its_column_holds() {
        let recorder = recorder();
        recorder.record_request(
            &Method::GET,
            &format!("/{}", "a".repeat(300)),
            200,
            Duration::from_millis(1),
            AT,
        );

        let window = recorder.snapshot();
        let route = window.buckets.values().next().unwrap().requests[&Method::GET]
            .keys()
            .next()
            .unwrap()
            .clone();
        assert_eq!(route.chars().count(), NAME_LENGTH + 1);
    }

    #[test]
    fn a_new_bucket_while_writing_loses_nothing_of_the_one_written() {
        let recorder = recorder();
        let (first, second) = (
            Timestamp::from_second(600).unwrap(),
            Timestamp::from_second(1200).unwrap(),
        );
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), first);
        let written = recorder.snapshot();
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), first);
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), second);

        recorder.forget(&written, second);

        let window = recorder.snapshot();
        assert_eq!(window.buckets[&600].requests[&Method::GET]["/"].count, 2);
        assert_eq!(window.buckets[&1200].requests[&Method::GET]["/"].count, 1);
    }

    /// An error whose text counts a request, as code of the application may do anything.
    #[derive(Debug)]
    struct Loud(std::sync::Arc<Recorder>);

    impl fmt::Display for Loud {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0
                .record_request(&Method::GET, "/", 200, Duration::from_millis(1), AT);
            f.write_str("loud")
        }
    }

    impl std::error::Error for Loud {}

    #[test]
    fn an_error_is_read_before_the_lock_is_taken() {
        let recorder = std::sync::Arc::new(recorder());
        let error = laravel::Error::from(Loud(std::sync::Arc::clone(&recorder)));
        let (done, finished) = std::sync::mpsc::channel();
        let counting = std::sync::Arc::clone(&recorder);
        std::thread::spawn(move || {
            counting.record_error(&error, Place::Task { name: "t".into() }, AT);
            let _ = done.send(());
        });

        assert!(
            finished.recv_timeout(Duration::from_secs(5)).is_ok(),
            "recording the error waited on itself"
        );
        assert_eq!(recorder.snapshot().issues.len(), 1);
    }

    #[test]
    fn forgetting_keeps_what_came_after_the_snapshot_and_the_newest_bucket() {
        let recorder = recorder();
        recorder.record_failure("app::Error", None, "x", Place::Task { name: "nightly".into() }, AT);
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), AT);
        let written = recorder.snapshot();
        recorder.record_failure("app::Error", None, "x", Place::Task { name: "nightly".into() }, AT);

        recorder.forget(&written, AT);

        let window = recorder.snapshot();
        assert_eq!(window.issues.values().map(|issue| issue.count).sum::<u64>(), 1);
        // The newest bucket is kept, but not written again while nothing more counted in it.
        assert!(window.buckets.is_empty());
        assert_eq!(recorder.window().buckets.len(), 1);
    }

    #[test]
    fn a_kept_bucket_is_written_again_only_when_it_counted_more_and_forgotten_once_closed() {
        let recorder = recorder();
        let at = |second| Timestamp::from_second(second).unwrap();
        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), at(600));
        let written = recorder.snapshot();
        recorder.forget(&written, at(610));

        recorder.record_request(&Method::GET, "/", 200, Duration::from_millis(1), at(620));
        let again = recorder.snapshot();
        assert_eq!(again.buckets[&600].requests[&Method::GET]["/"].count, 2);
        recorder.forget(&again, at(1200));
        assert!(recorder.snapshot().buckets.is_empty());

        // Two buckets on, it is closed: nothing keeps it any longer.
        recorder.forget(&recorder.snapshot(), at(1800));
        assert!(recorder.window().buckets.is_empty());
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
