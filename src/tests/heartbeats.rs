//! Signs of life. The scheduler runs here with `schedule:run` at a fixed time, as cron would start it.

use super::capture::Log;
use super::*;

async fn heartbeat(name: &str) -> crate::heartbeat::HeartbeatRecord {
    crate::heartbeat::HeartbeatRecord::query()
        .filter(crate::heartbeat::HeartbeatRecord::name.eq(name))
        .first()
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("no sign of life of {name}"))
}

/// The error groups of signs of life that didn't come: type, where, how often.
async fn lapses() -> Vec<(String, String, i64)> {
    db::table("monitor_issues")
        .select(["exception_type", "origin", "occurrences"])
        .filter(col("exception_type").like("monitor::%"))
        .order_by(col("origin"))
        .get()
        .await
        .unwrap()
}

/// The origins of the error groups of signs of life that didn't come and aren't resolved.
async fn open_lapses() -> Vec<String> {
    db::table("monitor_issues")
        .filter(col("exception_type").like("monitor::%") & col("resolved_at").is_null())
        .order_by(col("origin"))
        .pluck("origin")
        .await
        .unwrap()
}

#[laravel::test(app = create_watching)]
async fn the_scheduler_and_each_task_are_expected_by_their_next_run_and_the_grace_period(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));

    app.command("schedule:run").await;

    let scheduler = heartbeat("schedule:run").await;
    assert_eq!(scheduler.kind, crate::heartbeat::HeartbeatKind::Scheduler);
    assert_eq!(scheduler.last_seen_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(scheduler.due_at, Some(at("2026-12-10T10:06:00Z")));
    let hourly = heartbeat("hourly-report").await;
    assert_eq!(hourly.expression.as_deref(), Some("0 * * * *"));
    assert_eq!(hourly.last_ran_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(hourly.due_at, Some(at("2026-12-10T11:05:00Z")));
    // A failing task started all the same.
    assert_eq!(
        heartbeat("nightly-import").await.due_at,
        Some(at("2026-12-10T10:06:00Z"))
    );
    // A task its predicate skips is seen, but didn't run.
    let skipped = heartbeat("never-today").await;
    assert_eq!(skipped.last_seen_at, Some(at("2026-12-10T10:00:00Z")));
    assert_eq!(skipped.last_ran_at, None);
}

#[laravel::test(app = create_watching)]
async fn a_task_that_doesnt_start_by_its_time_is_reported_once_and_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    // The hourly task didn't run at 11:00, and is 5 minutes late at 11:05.
    app.travel_to(at("2026-12-10T11:06:00Z"));

    app.tick("monitor").await.unwrap();
    app.travel(1.minute());
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Die geplante Aufgabe hourly-report ist nicht gelaufen"
    });
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com")
            && mail.subject() == "The scheduled task hourly-report didn't run"
            && mail
                .text()
                .is_some_and(|text| text.contains("/super-admin/monitor/issues/"))
    });
}

#[laravel::test(app = create_watching)]
async fn a_task_that_runs_again_is_reported_again_the_next_time_it_doesnt(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    app.tick("monitor").await.unwrap();

    all_but_seen_at("hourly-report", at("2026-12-10T11:59:00Z")).await;
    app.travel_to(at("2026-12-10T12:00:00Z"));
    app.command("schedule:run").await;
    assert_eq!(heartbeat("hourly-report").await.missed_at, None);
    all_but_seen_at("hourly-report", at("2026-12-10T13:06:00Z")).await;
    app.travel_to(at("2026-12-10T13:06:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 2)]
    );
}

#[laravel::test(app = create_watching)]
async fn a_stopped_scheduler_is_reported_once_without_the_tasks_it_didnt_start(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;

    app.travel_to(at("2026-12-10T11:30:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });

    // Back, it is on time again, and what it didn't start meanwhile isn't reported either.
    app.travel(1.minute());
    app.command("schedule:run").await;
    app.tick("monitor").await.unwrap();
    assert_eq!(heartbeat("schedule:run").await.missed_at, None);
    assert_eq!(lapses().await.len(), 1, "{:?}", lapses().await);
}

#[laravel::test(app = create_watching)]
async fn a_scheduler_that_comes_back_reports_that_it_stopped_when_nobody_checked(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    app.resolve::<Monitor>().await.recorder.switch(false);

    app.travel_to(at("2026-12-10T12:00:00Z"));
    app.command("schedule:run").await;

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-10T12:06:00Z")));
    assert_eq!(
        heartbeat("hourly-report").await.due_at,
        Some(at("2026-12-10T13:05:00Z"))
    );
    // Back already, so its report is settled, and mailed all the same.
    assert_eq!(open_lapses().await, Vec::<String>::new());
    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });
}

#[laravel::test(app = create_watching)]
async fn a_scheduler_that_never_ran_is_expected_from_the_first_check(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-10T10:05:00Z")));

    app.travel(6.minutes());
    app.tick("monitor").await.unwrap();

    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 1)]
    );
}

#[laravel::test(app = create_watching)]
async fn a_daily_task_is_expected_in_utc_as_the_scheduler_runs_it_over_the_clock_changes(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    // 01:30 UTC is 02:30 in Berlin in winter and 03:30 in summer; the clocks there change at 01:00 UTC on 28 March and
    // 31 October 2027. The scheduler reads its times in UTC, and so does the monitor: neither moves the task.
    for (ran, due) in [
        ("2027-03-27T01:30:00Z", "2027-03-28T01:35:00Z"),
        ("2027-03-28T01:30:00Z", "2027-03-29T01:35:00Z"),
        ("2027-10-30T01:30:00Z", "2027-10-31T01:35:00Z"),
        ("2027-10-31T01:30:00Z", "2027-11-01T01:35:00Z"),
    ] {
        // The nights between pass with everything on time, as do the months between the two changes.
        let night = at(ran).checked_sub(1.minute()).unwrap();
        db::table("monitor_heartbeats")
            .update(db::values! { last_seen_at: night, due_at: night.checked_add(6.minutes()).unwrap() })
            .await
            .unwrap();
        app.travel_to(at(ran));
        app.command("schedule:run").await;
        assert_eq!(
            heartbeat("nightly-backup").await.due_at,
            Some(at(due)),
            "after the run at {ran}"
        );
        // The night before the next run passes without a report.
        all_but_seen_at("nightly-backup", at(due)).await;
        app.travel_to(at(due).checked_sub(1.minute()).unwrap());
        app.tick("monitor").await.unwrap();
        assert_eq!(lapses().await, [], "before {due}");
    }

    // Over the change of 28 March, a run that doesn't come is reported all the same.
    app.travel_to(at("2027-03-29T01:36:00Z"));
    all_but_seen_at("nightly-backup", at("2027-03-29T01:36:00Z")).await;
    db::table("monitor_heartbeats")
        .filter(col("name").eq("nightly-backup"))
        .update(db::values! { due_at: at("2027-03-29T01:35:00Z") })
        .await
        .unwrap();
    app.tick("monitor").await.unwrap();
    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "nightly-backup".to_owned(), 1)]
    );
}

#[laravel::test(app = create_watching)]
async fn of_several_processes_that_find_a_task_late_one_reports_it(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    let here = app.resolve::<Monitor>().await;
    let process = || {
        let recorder = crate::recorder::Recorder::new(here.recorder.settings().clone());
        recorder.switch(true);
        Monitor {
            recorder: Arc::new(recorder),
            instance: laravel::str::uuid7(),
            started: Instant::now(),
            writing: Arc::default(),
            digest_checked: Arc::default(),
            pace: Arc::default(),
        }
    };
    let processes = [process(), process(), process()];

    let [first, second, third] = &processes;
    let checked = tokio::join!(
        crate::heartbeat::check(first),
        crate::heartbeat::check(second),
        crate::heartbeat::check(third),
    );
    checked.0.unwrap();
    checked.1.unwrap();
    checked.2.unwrap();
    for process in &processes {
        crate::writer::write(process).await.unwrap();
    }
    app.travel(1.minute());
    for process in &processes {
        crate::heartbeat::check(process).await.unwrap();
        crate::writer::write(process).await.unwrap();
    }

    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );
}

/// The schedule isn't public, so the monitor can't tell a task taken out of it from one that no longer starts, such as
/// one a deploy lost: it reports either once, and someone who knows stops watching it.
#[laravel::test(app = create_watching)]
async fn a_task_taken_out_of_the_schedule_is_reported_once_and_stays_quiet_once_forgotten(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    for hour in ["11:06", "12:06", "15:06"] {
        let now = at(&format!("2026-12-10T{hour}:00Z"));
        all_but_seen_at("hourly-report", now).await;
        app.travel_to(now);
        app.tick("monitor").await.unwrap();
    }
    assert_eq!(
        lapses().await,
        [("monitor::TaskMissed".to_owned(), "hourly-report".to_owned(), 1)]
    );

    let admin = Admin {
        email: "anna@example.com",
        german: true,
    };
    crate::heartbeat::forget(&admin, heartbeat("hourly-report").await.id)
        .await
        .unwrap();
    all_but_seen_at("hourly-report", at("2026-12-10T18:06:00Z")).await;
    app.travel_to(at("2026-12-10T18:06:00Z"));
    app.tick("monitor").await.unwrap();

    let names: Vec<String> = db::table("monitor_heartbeats").pluck("name").await.unwrap();
    assert!(!names.contains(&"hourly-report".to_owned()), "{names:?}");
    assert_eq!(lapses().await.len(), 1);
    // Forgetting it settles its report, by whoever forgot it.
    let resolved_by: Option<i64> = db::table("monitor_issues")
        .filter(col("origin").eq("hourly-report"))
        .value("resolved_by")
        .await
        .unwrap()
        .flatten();
    assert_eq!(resolved_by, Some(admin.auth_id()));
}

#[laravel::test]
async fn a_worker_answers_the_job_the_monitor_sends_its_queue() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()).watch_queue("mails"))
        .with_envs([("QUEUE_CONNECTION", "database")])
        .create();
    app.scope(async || {
        let mails = mail::fake();
        crate::activate().await.unwrap();
        app.travel_to(at("2026-12-10T10:00:00Z"));
        app.command("schedule:run").await;
        app.travel(1.minute());
        app.command("schedule:run").await;

        // One job for each queue, not one each minute while it waits.
        let queues: Vec<String> = db::table("jobs").order_by(col("queue")).pluck("queue").await.unwrap();
        assert_eq!(queues, ["default", "mails"]);
        assert_eq!(heartbeat("default").await.due_at, Some(at("2026-12-10T10:05:00Z")));

        app.travel(5.minutes());
        app.tick("monitor").await.unwrap();
        assert_eq!(
            lapses().await,
            [
                ("monitor::QueueStalled".to_owned(), "default".to_owned(), 1),
                ("monitor::QueueStalled".to_owned(), "mails".to_owned(), 1),
            ]
        );
        // Its mail goes out at once, not through a queue nobody takes jobs from.
        mails.assert_sent_where::<IssueMail>(|mail| {
            mail.has_to("ben@example.com") && mail.subject() == "No worker takes the jobs of the queue default"
        });
        assert!(
            mails
                .queued::<IssueMail>()
                .iter()
                .all(|mail| mail.subject().contains("nightly-import"))
        );

        app.command("queue:work --queue=default,mails --stop-when-empty").await;
        let default = heartbeat("default").await;
        assert_eq!(default.last_seen_at, Some(at("2026-12-10T10:06:00Z")));
        assert_eq!((default.sent_at, default.due_at, default.missed_at), (None, None, None));
        // Both queues answered, and so their reports are settled.
        assert_eq!(open_lapses().await, Vec::<String>::new());
        // The monitor's own job isn't one of the application's.
        let window = recorded(&app).await;
        assert!(
            window.buckets.values().all(|bucket| bucket.jobs.is_empty()),
            "{:?}",
            window.buckets
        );
    })
    .await;
}

fn create_queueing() -> Application {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_envs([("QUEUE_CONNECTION", "database")])
        .create()
}

#[laravel::test(app = create_queueing)]
async fn a_queue_whose_job_still_waits_gets_another_only_after_the_grace_period(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    let sent = || async {
        db::table("monitor_heartbeats")
            .filter(col("kind").eq("queue"))
            .value::<Option<Timestamp>>("sent_at")
            .await
            .unwrap()
            .flatten()
    };
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "queue",
            fingerprint: crate::recorder::Fingerprint::of(&["queue", "default"]).to_hex(),
            name: "default",
            sent_at: at("2026-12-10T09:58:00Z"),
            due_at: at("2026-12-10T10:03:00Z"),
        })
        .await
        .unwrap();

    crate::heartbeat::beat().await.unwrap();
    assert_eq!(sent().await, Some(at("2026-12-10T09:58:00Z")));

    app.travel_to(at("2026-12-10T10:03:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(sent().await, Some(at("2026-12-10T10:03:00Z")));
    // It stays due by when the first was.
    assert_eq!(heartbeat("default").await.due_at, Some(at("2026-12-10T10:03:00Z")));
}

#[laravel::test(app = create_watching)]
async fn switched_off_nothing_is_written_and_switched_on_nothing_old_is_reported(app: Application) {
    let _mails = mail::fake();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    assert_eq!(db::table("monitor_heartbeats").count().await.unwrap(), 0);

    crate::activate().await.unwrap();
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-12T10:00:00Z"));
    crate::activate().await.unwrap();
    app.tick("monitor").await.unwrap();

    assert_eq!(lapses().await, []);
    assert_eq!(heartbeat("hourly-report").await.due_at, None);
    assert_eq!(heartbeat("schedule:run").await.due_at, Some(at("2026-12-12T10:05:00Z")));
}

#[laravel::test(app = create)]
async fn pruning_forgets_tasks_the_schedule_no_longer_has(app: Application) {
    let now = laravel::now().timestamp();
    let task = |name: &str, seen: Timestamp| {
        db::values! {
            kind: "task", fingerprint: crate::recorder::Fingerprint::of(&[name]).to_hex(), name: name,
            last_seen_at: seen,
        }
    };
    db::table("monitor_heartbeats")
        .insert([
            task(
                "gone",
                now.checked_sub(laravel::time::SignedDuration::from_hours(31 * 24))
                    .unwrap(),
            ),
            task("kept", now),
        ])
        .await
        .unwrap();

    app.command("monitor:prune").await.assert_successful();

    let names: Vec<String> = db::table("monitor_heartbeats").pluck("name").await.unwrap();
    assert_eq!(names, ["kept"]);
}

#[laravel::test(app = create_watching)]
async fn a_sign_of_life_that_came_back_is_settled_and_mailed_again_when_it_stops_again(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let stopped = || {
        mails
            .sent::<IssueMail>()
            .iter()
            .filter(|mail| mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht")
            .count()
    };
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-10T11:30:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(stopped(), 1);

    app.travel(1.minute());
    app.command("schedule:run").await;
    let settled: Vec<(Option<Timestamp>, Option<i64>)> = db::table("monitor_issues")
        .select(["resolved_at", "resolved_by"])
        .filter(col("exception_type").eq("monitor::SchedulerStopped"))
        .get()
        .await
        .unwrap();
    assert_eq!(settled, [(Some(at("2026-12-10T11:31:00Z")), None)]);

    app.travel_to(at("2026-12-11T12:00:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(stopped(), 2);
    assert_eq!(
        lapses().await,
        [("monitor::SchedulerStopped".to_owned(), "schedule:run".to_owned(), 2)]
    );
    assert_eq!(open_lapses().await, ["schedule:run"]);
}

#[laravel::test(app = create_watching)]
async fn a_missed_sign_of_life_is_mailed_at_once_past_the_hours_limit_on_errors(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    // Seven errors: five mails, two held for the mail after the hour.
    app.travel_to(at("2026-12-10T10:05:58Z"));
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:01Z"));
    app.tick("monitor").await.unwrap();

    mails.assert_sent_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Der Scheduler läuft nicht"
    });
    assert!(
        mails
            .queued::<IssueMail>()
            .iter()
            .all(|mail| !mail.subject().contains("Scheduler"))
    );
}

#[laravel::test(app = create_watching)]
async fn a_failing_check_keeps_the_errors_written(app: Application) {
    // MySQL commits the test's own transaction on a schema change; PostgreSQL and SQLite show it.
    if db::transaction(async |tx| Ok(tx.driver())).await.unwrap() == db::Driver::MySql {
        return;
    }
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    // As before `laravel migrate` created the table, with the package already updated.
    db::query!("drop table monitor_heartbeats").statement().await.unwrap();
    app.get("/broken-1").await.assert_server_error();

    app.tick("monitor").await.unwrap();

    assert_eq!(db::table("monitor_issues").count().await.unwrap(), 1);
}

/// A mail server that turns away mail to Anna while `REFUSING`, and keeps how often she was tried and who got what.
struct FlakyMailServer;

static REFUSING: AtomicBool = AtomicBool::new(true);
static TRIED_ANNA: AtomicUsize = AtomicUsize::new(0);
static DELIVERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl laravel::mail::Transport for FlakyMailServer {
    fn send(
        &self,
        email: &laravel::mail::Email,
    ) -> impl Future<Output = laravel::Result<laravel::mail::SentMessage>> + Send {
        let to = email.to()[0].email().to_owned();
        if to == "anna@example.com" {
            TRIED_ANNA.fetch_add(1, Ordering::Relaxed);
        }
        std::future::ready(if to == "anna@example.com" && REFUSING.load(Ordering::Relaxed) {
            Err(std::io::Error::other("the mail server is down").into())
        } else {
            DELIVERED.lock().unwrap().push(to);
            Ok(laravel::mail::SentMessage::new("flaky"))
        })
    }
}

/// A mail server that never takes mail to Anna, such as for a colleague who left, and keeps how often she was tried.
struct RefusingMailServer;

static TRIED_GONE_ANNA: AtomicUsize = AtomicUsize::new(0);
static DELIVERED_PAST_HER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl laravel::mail::Transport for RefusingMailServer {
    fn send(
        &self,
        email: &laravel::mail::Email,
    ) -> impl Future<Output = laravel::Result<laravel::mail::SentMessage>> + Send {
        let to = email.to()[0].email().to_owned();
        std::future::ready(if to == "anna@example.com" {
            TRIED_GONE_ANNA.fetch_add(1, Ordering::Relaxed);
            Err(std::io::Error::other("550 mailbox unavailable").into())
        } else {
            DELIVERED_PAST_HER.lock().unwrap().push(to);
            Ok(laravel::mail::SentMessage::new("refusing"))
        })
    }
}

fn mailing_through(mailer: &'static str) -> ApplicationBuilder {
    configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_config(move |config, _| {
            config.mail.default = mailer.to_owned();
            config
                .mail
                .add_mailer(mailer, laravel::config::mail::MailerConfig::custom(mailer));
        })
        .with_services(|app| {
            app.mail().extend("flaky", async |_, _| Ok(FlakyMailServer));
            app.mail().extend("refusing", async |_, _| Ok(RefusingMailServer));
        })
}

fn create_mailing_through_a_flaky_server() -> Application {
    mailing_through("flaky").create()
}

fn create_mailing_through_a_refusing_server() -> Application {
    mailing_through("refusing").create()
}

async fn unreached() -> Vec<String> {
    db::table("monitor_lapse_mails").pluck("address").await.unwrap()
}

#[laravel::test(app = create_mailing_through_a_flaky_server)]
async fn a_missed_sign_of_life_whose_mail_didnt_reach_someone_is_tried_again_for_them_alone(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(*DELIVERED.lock().unwrap(), ["ben@example.com"]);
    assert_eq!(unreached().await, ["anna@example.com"]);

    // A minute later, three processes look at once: one of them tries Anna once more.
    app.travel(1.minute());
    let (first, second, third) = (second_process(), second_process(), second_process());
    let nothing = HashMap::new();
    let looked = tokio::join!(
        crate::alert::announce::<Admin>(&first, &nothing),
        crate::alert::announce::<Admin>(&second, &nothing),
        crate::alert::announce::<Admin>(&third, &nothing),
    );
    for result in [looked.0, looked.1, looked.2] {
        result.unwrap();
    }
    assert_eq!(TRIED_ANNA.load(Ordering::Relaxed), 2);

    // The next try waits five minutes.
    for _ in 0..4 {
        app.travel(1.minute());
        app.tick("monitor").await.unwrap();
    }
    assert_eq!(TRIED_ANNA.load(Ordering::Relaxed), 2);
    REFUSING.store(false, Ordering::Relaxed);
    app.travel(1.minute());
    app.tick("monitor").await.unwrap();

    assert_eq!(*DELIVERED.lock().unwrap(), ["ben@example.com", "anna@example.com"]);
    assert_eq!(unreached().await, Vec::<String>::new());
}

#[laravel::test(app = create_mailing_through_a_refusing_server)]
async fn a_recipient_that_is_never_reached_is_given_up_after_four_more_tries(app: Application) {
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.tick("monitor").await.unwrap();

    app.travel_to(at("2026-12-10T10:06:00Z"));
    for _ in 0..120 {
        app.tick("monitor").await.unwrap();
        app.travel(1.minute());
    }

    // After 1, 5, 15 and 60 minutes, then never again; Ben got it once.
    assert_eq!(TRIED_GONE_ANNA.load(Ordering::Relaxed), 5);
    assert_eq!(*DELIVERED_PAST_HER.lock().unwrap(), ["ben@example.com"]);
    assert_eq!(unreached().await, Vec::<String>::new());
}

#[laravel::test(app = create_queueing)]
async fn a_stalled_queue_gets_one_more_job_an_hour_not_one_each_grace_period(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "queue",
            fingerprint: crate::recorder::Fingerprint::of(&["queue", "default"]).to_hex(),
            name: "default",
            sent_at: at("2026-12-10T09:58:00Z"),
            due_at: at("2026-12-10T10:03:00Z"),
            missed_at: at("2026-12-10T10:04:00Z"),
        })
        .await
        .unwrap();

    app.travel_to(at("2026-12-10T10:10:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(db::table("jobs").count().await.unwrap(), 0);

    app.travel_to(at("2026-12-10T10:58:00Z"));
    crate::heartbeat::beat().await.unwrap();
    assert_eq!(db::table("jobs").count().await.unwrap(), 1);
}

/// Each hour and each of the first fifteen days of the month, written out: longer than a short column holds.
const MANY_HOURS: &str =
    "0 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15 * *";

#[laravel::test]
async fn a_task_with_a_long_cron_expression_is_watched() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_schedule(|schedule, _| {
            schedule.call(async || {}).cron(MANY_HOURS).name("many-hours");
        })
        .create();
    app.scope(async || {
        let _mails = mail::fake();
        crate::activate().await.unwrap();
        app.travel_to(at("2026-12-10T10:00:00Z"));

        app.command("schedule:run").await;

        let task = heartbeat("many-hours").await;
        assert_eq!(task.expression.as_deref(), Some(MANY_HOURS));
        assert_eq!(task.due_at, Some(at("2026-12-10T11:05:00Z")));
    })
    .await;
}

/// A deploy that gives a task a new frequency changes the task, it doesn't take one out and add another.
#[laravel::test(app = create_watching)]
async fn a_task_given_a_new_frequency_keeps_its_row_and_reports_nothing(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    db::table("monitor_heartbeats")
        .insert(db::values! {
            kind: "task",
            fingerprint: crate::recorder::Fingerprint::of(&["task", "hourly-report"]).to_hex(),
            name: "hourly-report",
            expression: "*/5 * * * *",
            // Its frequency changed this morning already: a second change is no second task.
            previous_expression: "*/10 * * * *",
            expression_changed_at: at("2026-12-10T08:00:00Z"),
            last_seen_at: at("2026-12-10T09:55:00Z"),
            due_at: at("2026-12-10T10:05:00Z"),
        })
        .await
        .unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;

    all_but_seen_at("hourly-report", at("2026-12-10T10:20:00Z")).await;
    app.travel_to(at("2026-12-10T10:20:00Z"));
    app.tick("monitor").await.unwrap();

    let rows: Vec<(String, Option<String>)> = db::table("monitor_heartbeats")
        .select(["name", "expression"])
        .filter(col("name").eq("hourly-report"))
        .get()
        .await
        .unwrap();
    assert_eq!(rows, [("hourly-report".to_owned(), Some("0 * * * *".to_owned()))]);
    assert_eq!(lapses().await, []);
    assert!(!heartbeat_named("hourly-report").await.shares_name);
}

async fn heartbeat_named(name: &str) -> crate::heartbeat::Heartbeat {
    crate::heartbeat::all()
        .await
        .unwrap()
        .into_iter()
        .find(|heartbeat| heartbeat.name == name)
        .unwrap_or_else(|| panic!("no sign of life of {name}"))
}

#[laravel::test(app = create_watching)]
async fn a_sign_of_life_that_flaps_is_mailed_three_times_an_hour_the_third_saying_until_when(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_ben = || {
        mails
            .sent::<IssueMail>()
            .into_iter()
            .filter(|mail| mail.has_to("ben@example.com"))
            .map(|mail| mail.text().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    // The scheduler runs, then stands for seven minutes, eight times over.
    let mut now = at("2026-12-10T10:00:00Z");
    for _ in 0..8 {
        app.travel_to(now);
        app.command("schedule:run").await;
        now = now.checked_add(7.minutes()).unwrap();
        app.travel_to(now);
        app.tick("monitor").await.unwrap();
        now = now.checked_add(1.minute()).unwrap();
    }

    let mailed = to_ben();
    assert_eq!(mailed.len(), 3);
    let until = "until 2026-12-10 11:07 UTC, its outages go without a mail";
    assert!(!mailed[1].contains(until) && mailed[2].contains(until), "{mailed:?}");
    assert_eq!(
        heartbeat_named("schedule:run").await.mails_paused_until,
        Some(at("2026-12-10T11:07:00Z"))
    );

    // From then on, its outages are mailed again.
    app.travel_to(at("2026-12-10T11:08:00Z"));
    app.command("schedule:run").await;
    app.travel_to(at("2026-12-10T11:15:00Z"));
    app.tick("monitor").await.unwrap();
    assert_eq!(to_ben().len(), 4);
    assert_eq!(heartbeat_named("schedule:run").await.mails_paused_until, None);
}

#[laravel::test]
async fn two_tasks_of_one_name_are_warned_about_once() {
    let app = configure_with(|monitor| monitor.late_after(5.minutes()))
        .with_schedule(|schedule, _| {
            schedule.call(async || {}).cron("0 1 * * *").name("reports-send");
            schedule.call(async || {}).cron("0 13 * * *").name("reports-send");
        })
        .create();
    app.scope(async || {
        let _mails = mail::fake();
        crate::activate().await.unwrap();
        let shared_at = async || heartbeat("reports-send").await.shared_name_at;
        app.travel_to(at("2026-12-10T01:00:00Z"));
        app.command("schedule:run").await;
        app.travel_to(at("2026-12-10T13:00:00Z"));
        app.command("schedule:run").await;
        // One change is a new frequency.
        assert_eq!(shared_at().await, None);
        assert!(!heartbeat_named("reports-send").await.shares_name);

        // Back to the one before within a day: two tasks.
        app.travel_to(at("2026-12-11T01:00:00Z"));
        app.command("schedule:run").await;
        assert_eq!(shared_at().await, Some(at("2026-12-11T01:00:00Z")));
        app.travel_to(at("2026-12-11T13:00:00Z"));
        app.command("schedule:run").await;
        assert_eq!(shared_at().await, Some(at("2026-12-11T01:00:00Z")));
        assert!(heartbeat_named("reports-send").await.shares_name);

        // Once they have names of their own, the warning goes after a day.
        db::table("monitor_heartbeats")
            .filter(col("name").eq("reports-send"))
            .update(db::values! { expression_changed_at: at("2026-12-10T13:00:00Z") })
            .await
            .unwrap();
        assert!(!heartbeat_named("reports-send").await.shares_name);
    })
    .await;
}

#[laravel::test(app = create_watching)]
async fn a_check_that_read_a_task_as_late_doesnt_mark_it_once_it_came(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:59:00Z")).await;
    app.travel_to(at("2026-12-10T12:00:00Z"));
    // What a check read just before the task started: late since 11:05, not yet marked.
    let read = heartbeat("hourly-report").await;
    assert!(read.missed_at.is_none() && read.due_at < Some(at("2026-12-10T12:00:00Z")));

    app.command("schedule:run").await;
    let marked = crate::heartbeat::mark_missed(read.id, at("2026-12-10T12:00:00Z"))
        .await
        .unwrap();

    assert!(!marked);
    assert_eq!(heartbeat("hourly-report").await.missed_at, None);
}

#[laravel::test(app = create_watching)]
async fn a_write_that_cant_look_whether_a_sign_of_life_came_back_logs_it_and_keeps_what_it_wrote(app: Application) {
    // MySQL commits the test's own transaction on a schema change; PostgreSQL and SQLite show it.
    if db::transaction(async |tx| Ok(tx.driver())).await.unwrap() == db::Driver::MySql {
        return;
    }
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    let monitor = app.resolve::<Monitor>().await;
    crate::heartbeat::check(&monitor).await.unwrap();
    db::query!("drop table monitor_heartbeats").statement().await.unwrap();
    let log = Log::default();
    let capturing = log.capture();

    let written = crate::writer::write(&monitor).await;

    drop(capturing);
    written.unwrap();
    assert_eq!(open_lapses().await, ["hourly-report"]);
    assert!(log.text().contains("The monitor couldn't write what it counted."));
}

#[laravel::test(app = create_watching)]
async fn a_report_written_after_its_task_came_back_is_resolved_so_the_next_outage_is_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_ben = || {
        mails
            .sent::<IssueMail>()
            .into_iter()
            .filter(|mail| mail.has_to("ben@example.com"))
            .count()
    };
    app.travel_to(at("2026-12-10T10:00:00Z"));
    app.command("schedule:run").await;
    all_but_seen_at("hourly-report", at("2026-12-10T11:06:00Z")).await;
    app.travel_to(at("2026-12-10T11:06:00Z"));
    // A check marks the task late; its report waits in the process for the next write.
    let monitor = app.resolve::<Monitor>().await;
    crate::heartbeat::check(&monitor).await.unwrap();
    // The task starts before that write, and finds no report to resolve yet.
    db::table("monitor_heartbeats")
        .filter(col("name").eq("hourly-report"))
        .update(db::values! {
            last_seen_at: at("2026-12-10T11:06:00Z"),
            due_at: at("2026-12-10T12:05:00Z"),
            missed_at: None::<Timestamp>,
        })
        .await
        .unwrap();
    app.tick("monitor").await.unwrap();
    assert_eq!(open_lapses().await, Vec::<String>::new());
    assert_eq!(to_ben(), 1);

    all_but_seen_at("hourly-report", at("2026-12-10T12:06:00Z")).await;
    app.travel_to(at("2026-12-10T12:06:00Z"));
    app.tick("monitor").await.unwrap();

    assert_eq!(open_lapses().await, ["hourly-report"]);
    assert_eq!(to_ben(), 2);
}
