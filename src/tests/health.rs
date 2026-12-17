//! The health endpoint and its ping.

use super::capture::Log;
use super::*;

const HEALTH_TOKEN: &str = "a-long-random-health-key-of-the-tests";
/// The key as an `.env` file may hold it, with a line break: the endpoint answers the key without it.
const HEALTH_TOKEN_AS_WRITTEN: &str = concat!(" ", "a-long-random-health-key-of-the-tests", "\n");
const PING_URL: &str = "https://hc-ping.example/5f1c2a4e-health";

fn create_checked() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_envs([
            ("MONITOR_HEALTH_TOKEN", HEALTH_TOKEN_AS_WRITTEN),
            ("MONITOR_PING_URL", PING_URL),
        ])
        .create()
}

#[laravel::test(app = create)]
async fn the_health_endpoint_is_closed_without_a_key(app: Application) {
    app.get("/api/health").await.assert_not_found();
    app.get("/api/health").token(HEALTH_TOKEN).await.assert_not_found();
}

#[laravel::test(app = create_checked)]
async fn the_health_endpoint_answers_only_its_key(app: Application) {
    app.get("/api/health").await.assert_not_found();
    app.get("/api/health")
        .token("a-long-random-health-key-of-the-test")
        .await
        .assert_not_found();
    app.get("/api/health").token("").await.assert_not_found();

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_ok()
        .assert_header("content-type", "application/health+json")
        .assert_header("cache-control", "no-store")
        // Not the whole status: it measures the real disk, and warns on a machine whose disk is nearly full. The unit
        // tests in `health` give it a disk of their own.
        .assert_json_path("checks.database:responseTime.0.status", "pass")
        .assert_json_path("checks.database:responseTime.0.observedUnit", "ms")
        .assert_json_path("checks.jobs:failed.0.observedValue", 0);
}

#[laravel::test(app = create_checked)]
async fn wrong_health_keys_are_answered_with_429_past_ten_a_minute(app: Application) {
    for _ in 0..10 {
        app.get("/api/health").token("a-guess").await.assert_not_found();
    }

    app.get("/api/health")
        .token("a-guess")
        .await
        .assert_status(429)
        .assert_header_present("retry-after");
    app.travel(1.minutes());
    app.get("/api/health").token("a-guess").await.assert_not_found();
}

#[laravel::test(app = create_checked)]
async fn the_right_health_key_gets_through_while_wrong_ones_are_held_back(app: Application) {
    for _ in 0..11 {
        app.get("/api/health").token("a-guess").await;
    }

    app.get("/api/health").token(HEALTH_TOKEN).await.assert_ok();
}

fn create_with_a_short_health_key() -> Application {
    configure()
        .with_envs([("MONITOR_HEALTH_TOKEN", "0123456789abcdef0123456789abcde")]) // gitleaks:allow
        .create()
}

#[laravel::test(app = create_with_a_short_health_key)]
#[should_panic(expected = "MONITOR_HEALTH_TOKEN must be at least 32 characters long")]
fn an_application_with_a_short_health_key_doesnt_boot(_app: Application) {}

fn create_with_a_health_key_of_32_characters() -> Application {
    configure()
        .with_envs([("MONITOR_HEALTH_TOKEN", "0123456789abcdef0123456789abcdef")]) // gitleaks:allow
        .create()
}

#[laravel::test(app = create_with_a_health_key_of_32_characters)]
async fn a_health_key_of_32_characters_is_long_enough(app: Application) {
    app.get("/api/health")
        .token("0123456789abcdef0123456789abcdef") // gitleaks:allow
        .await
        .assert_ok();
}

#[laravel::test(app = create_checked)]
async fn the_health_endpoint_fails_while_the_scheduler_is_late_and_warns_for_a_late_task(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    let _http = client::fake();
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_ok()
        .assert_json_path("status", "warn")
        .assert_json_path("checks.scheduler:lastSeen.0.status", "pass")
        .assert_json_path("checks.scheduler:lastSeen.0.componentId", "schedule:run")
        .assert_json_path("checks.task:lastSeen.0.componentId", "hourly-report")
        .assert_json_path("checks.task:lastSeen.0.status", "warn");

    app.travel_to(at("2026-12-10T11:13:00Z"));

    app.get("/api/health")
        .token(HEALTH_TOKEN)
        .await
        .assert_status(503)
        .assert_header("content-type", "application/health+json")
        .assert_json_path("status", "fail")
        .assert_json_path("checks.scheduler:lastSeen.0.status", "fail");
}

#[laravel::test(app = create_checked)]
async fn each_beat_that_went_through_pings_the_dead_man_s_switch(_app: Application) {
    let http = client::fake();
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();
    crate::heartbeat::beat().await.unwrap();

    http.assert_sent_count(2);
    http.assert_sent(|request| request.method() == Method::GET && request.url() == PING_URL);
}

#[laravel::test(app = create_checked)]
async fn a_beat_that_fails_or_a_monitor_switched_off_sends_no_ping(_app: Application) {
    let http = client::fake();

    crate::heartbeat::beat().await.unwrap();
    crate::activate().await.unwrap();
    db::query!("DROP TABLE monitor_heartbeats").statement().await.unwrap();
    assert!(crate::heartbeat::beat().await.is_err());

    http.assert_nothing_sent();
}

#[laravel::test(app = create_checked)]
async fn a_refused_ping_leaves_the_beat_as_it_went(_app: Application) {
    let http = client::fake().with("hc-ping.example/*", 500);
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();

    http.assert_sent_count(1);
}

#[laravel::test(app = create_watching)]
async fn without_a_ping_url_nothing_is_pinged(_app: Application) {
    let http = client::fake();
    crate::activate().await.unwrap();

    crate::heartbeat::beat().await.unwrap();

    http.assert_nothing_sent();
}

#[laravel::test(app = create_checked)]
async fn the_ping_url_stays_out_of_every_log_line(_app: Application) {
    let _http = client::fake();
    crate::activate().await.unwrap();
    let log = Log::default();
    let capturing = log.capture_every_level_and_span();

    crate::heartbeat::beat().await.unwrap();

    drop(capturing);
    let text = log.text();
    assert!(text.contains("hc-ping.example"), "{text}");
    assert!(!text.contains("5f1c2a4e-health"), "{text}");
}
