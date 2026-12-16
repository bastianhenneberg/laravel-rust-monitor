//! When something counts as slow, and what the monitor leaves out.

use std::time::Duration;

const DAY: u64 = 24 * 60 * 60;

/// The thresholds and exclusions the provider was built with.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) slow_request: Duration,
    pub(crate) slow_routes: Vec<(String, Duration)>,
    pub(crate) slow_query: Duration,
    pub(crate) slow_job: Duration,
    pub(crate) ignored_routes: Vec<String>,
    pub(crate) ignored_tables: Vec<String>,
    pub(crate) keep_measurements: Duration,
    pub(crate) keep_history: Duration,
    pub(crate) mail: bool,
    pub(crate) keep_messages: bool,
    pub(crate) prune_at: String,
    pub(crate) late_after: Duration,
    pub(crate) watched_queues: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            slow_request: Duration::from_secs(1),
            slow_routes: Vec::new(),
            slow_query: Duration::from_millis(100),
            slow_job: Duration::from_secs(5),
            // The routes of laravel-rust-devtools, which it serves at `/_devtools` from `/_devtools-routes`: the
            // toolbar's own requests aren't the application's pages.
            ignored_routes: ["/up", "/_devtools-routes", "/_devtools-routes/*"]
                .map(str::to_owned)
                .to_vec(),
            // The framework's own bookkeeping: polling the queue and reading the session are slow when the
            // database is busy, which the application's own queries show better.
            ignored_tables: ["jobs", "sessions", "cache", "cache_locks"].map(str::to_owned).to_vec(),
            keep_measurements: Duration::from_secs(14 * DAY),
            keep_history: Duration::from_secs(30 * DAY),
            mail: true,
            keep_messages: false,
            prune_at: "03:17".to_owned(),
            late_after: Duration::from_mins(5),
            watched_queues: vec![crate::heartbeat::DEFAULT_QUEUE.to_owned()],
        }
    }
}

impl Settings {
    pub(crate) fn slow_request_threshold(&self, route: &str) -> Duration {
        self.slow_routes
            .iter()
            .find(|(pattern, _)| matches(pattern, route))
            .map_or(self.slow_request, |(_, threshold)| *threshold)
    }

    pub(crate) fn ignores_route(&self, route: &str) -> bool {
        self.ignored_routes.iter().any(|pattern| matches(pattern, route))
    }

    /// Whether the query reads or writes one of the ignored tables, judged by its normalized text.
    pub(crate) fn ignores_query(&self, sql: &str) -> bool {
        let lowercase = sql.to_ascii_lowercase();
        self.ignored_tables.iter().any(|table| {
            ["from", "into", "update", "join"].iter().any(|keyword| {
                lowercase.contains(&format!("{keyword} {table} "))
                    || lowercase.ends_with(&format!("{keyword} {table}"))
                    || lowercase.contains(&format!("{keyword} \"{table}\""))
                    || lowercase.contains(&format!("{keyword} `{table}`"))
            })
        })
    }
}

/// A route pattern as the router names it (`/users/{user}`), or a prefix of one ending in `*` (`/exports/*`).
fn matches(pattern: &str, route: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => route.starts_with(prefix),
        None => pattern == route,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_takes_the_first_matching_threshold() {
        let settings = Settings {
            slow_routes: vec![("/exports/*".into(), Duration::from_secs(30))],
            ..Settings::default()
        };

        assert_eq!(
            settings.slow_request_threshold("/exports/{export}"),
            Duration::from_secs(30)
        );
        assert_eq!(settings.slow_request_threshold("/users"), Duration::from_secs(1));
        assert!(settings.ignores_route("/up"));
        assert!(!settings.ignores_route("/upload"));
    }

    #[test]
    fn the_developer_tools_requests_are_left_out() {
        let settings = Settings::default();

        assert!(settings.ignores_route("/_devtools-routes"));
        assert!(settings.ignores_route("/_devtools-routes/api/traces/{id}/summary"));
        assert!(!settings.ignores_route("/devtools"));
        assert!(!settings.ignores_route("/_devtoolsx"));
        assert!(!settings.ignores_route("/_devtools_reports/{report}"));
    }

    #[test]
    fn queries_on_the_framework_tables_are_left_out() {
        let settings = Settings::default();

        assert!(settings.ignores_query("select * from jobs where queue = ? for update skip locked"));
        assert!(settings.ignores_query("delete from \"sessions\" where id = ?"));
        assert!(settings.ignores_query("insert into cache (key) values (?…)"));
        assert!(settings.ignores_query("update `cache_locks` set owner = ?"));
        assert!(!settings.ignores_query("select * from jobsites where id = ?"));
        assert!(!settings.ignores_query("select * from users"));
    }
}
