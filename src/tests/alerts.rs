//! The mails about new error groups: once, to each recipient in their language, and held back past the hour's limit.

use super::*;

#[laravel::test(app = create)]
async fn a_resolved_group_that_comes_back_is_open_and_announced_again(app: Application) {
    let _mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    let resolved = laravel::now().timestamp();
    db::table("monitor_issues")
        .update(db::values! { resolved_at: resolved, resolved_by: 7, notified_at: resolved })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let (occurrences, resolved_at, resolved_by, notified_at): (i64, Option<Timestamp>, Option<i64>, Option<Timestamp>) =
        db::table("monitor_issues")
            .select(["occurrences", "resolved_at", "resolved_by", "notified_at"])
            .first()
            .await
            .unwrap()
            .unwrap();
    assert_eq!((occurrences, resolved_at, resolved_by), (2, None, None));
    assert!(
        notified_at.is_some_and(|announced| announced > resolved),
        "{notified_at:?}"
    );
}

#[laravel::test(app = create)]
async fn an_open_group_that_was_announced_stays_announced(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    let announced = laravel::now().timestamp();
    db::table("monitor_issues")
        .update(db::values! { notified_at: announced })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    let notified_at: Option<Timestamp> = db::table("monitor_issues")
        .value("notified_at")
        .await
        .unwrap()
        .flatten();
    assert!(notified_at.is_some());
}

#[laravel::test(app = create)]
async fn a_new_error_is_mailed_once_to_each_recipient_in_their_language(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "Neuer Fehler in GET /fail"
    });
    mails.assert_queued_where::<IssueMail>(|mail| {
        let text = mail.text().unwrap_or_default();
        mail.has_to("ben@example.com")
            && mail.subject() == "New error in GET /fail"
            && text.contains("io::error::Error")
            && text.contains("Where: GET /fail")
            && text.contains("In the code: src/tests/mod.rs:")
            && text.contains("Open in the monitor: http://localhost/super-admin/monitor/issues/")
            && !text.contains("invoice")
    });
}

#[laravel::test(app = create)]
async fn a_resolved_error_that_comes_back_is_mailed_again(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    db::table("monitor_issues")
        .update(db::values! { resolved_at: laravel::now().timestamp() })
        .await
        .unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(4);
    mails.assert_queued_where::<IssueMail>(|mail| mail.subject() == "Error back in GET /fail");
}

#[laravel::test(app = create)]
async fn only_one_process_announces_a_group(app: Application) {
    crate::activate().await.unwrap();
    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();
    db::table("monitor_issues")
        .update(db::values! { notified_at: None::<Timestamp> })
        .await
        .unwrap();
    let issue: i64 = db::table("monitor_issues").value("id").await.unwrap().unwrap();

    assert!(crate::alert::claim(issue).await.unwrap());
    assert!(!crate::alert::claim(issue).await.unwrap());
}

#[laravel::test(app = create)]
async fn more_than_five_new_errors_an_hour_come_as_one_mail_after_the_hour(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2);

    app.travel(1.hour());
    app.tick("monitor").await.unwrap();
    app.tick("monitor").await.unwrap();

    mails.assert_queued_times::<IssueMail>(5 * 2 + 2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("anna@example.com") && mail.subject() == "2 weitere neue Fehler"
    });
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com")
            && mail.subject() == "2 more new errors"
            && mail
                .text()
                .is_some_and(|text| text.contains("http://localhost/super-admin/monitor/issues"))
    });
}

fn create_without_mail() -> Application {
    configure_with(MonitorServiceProvider::without_mail).create()
}

#[laravel::test(app = create_without_mail)]
async fn without_mail_new_errors_are_recorded_and_not_mailed(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();

    app.get("/fail").await.assert_server_error();
    app.tick("monitor").await.unwrap();

    mails.assert_nothing_sent();
    let issues: u64 = db::table("monitor_issues").count().await.unwrap();
    assert_eq!(issues, 1);
}

/// The application while nobody is there to mail: its only administrator left, say.
#[derive(Clone)]
struct Unattended;

impl Authenticatable for Unattended {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        0
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

impl MonitorViewer for Unattended {
    fn may_monitor(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
        std::future::ready(Ok(true))
    }

    fn mail_address(&self) -> Address {
        Address::new("nobody@example.com")
    }

    fn monitor_recipients() -> impl Future<Output = laravel::Result<Vec<Self>>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

#[laravel::test(app = create)]
async fn a_group_written_while_nobody_is_there_to_mail_is_announced_once_someone_is(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let monitor = app.resolve::<Monitor>().await;
    let error = laravel::Error::from(std::io::Error::other("y"));
    let place = || Place::Task { name: "sync".into() };

    monitor
        .recorder
        .record_error(&error, place(), laravel::now().timestamp());
    let written = crate::writer::write(&monitor).await.unwrap();
    crate::alert::announce::<Unattended>(&monitor, &written.issues)
        .await
        .unwrap();
    mails.assert_nothing_sent();

    monitor
        .recorder
        .record_error(&error, place(), laravel::now().timestamp());
    let written = crate::writer::write(&monitor).await.unwrap();
    crate::alert::announce::<Admin>(&monitor, &written.issues)
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(2);
    mails.assert_queued_where::<IssueMail>(|mail| mail.subject() == "New error in sync");
}

#[laravel::test(app = create)]
async fn held_back_groups_wait_for_someone_to_mail_after_the_hour(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    for page in BROKEN_PAGES {
        app.get(page).await.assert_server_error();
    }
    app.tick("monitor").await.unwrap();
    let monitor = app.resolve::<Monitor>().await;

    app.travel(1.hour());
    crate::alert::announce::<Unattended>(&monitor, &HashMap::new())
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2);

    app.travel(1.hour());
    crate::alert::announce::<Admin>(&monitor, &HashMap::new())
        .await
        .unwrap();
    mails.assert_queued_times::<IssueMail>(5 * 2 + 2);
    mails.assert_queued_where::<IssueMail>(|mail| {
        mail.has_to("ben@example.com") && mail.subject() == "2 more new errors"
    });
}

#[laravel::test(app = create)]
async fn held_back_groups_of_every_hour_reach_the_mail_after_it(app: Application) {
    let mails = mail::fake();
    crate::activate().await.unwrap();
    let to_hour = 3600 - laravel::now().timestamp().as_second().rem_euclid(3600);
    app.travel((to_hour - 600).seconds());
    let monitor = app.resolve::<Monitor>().await;
    let error = laravel::Error::from(std::io::Error::other("z"));
    let fail = |task: i32| {
        let place = Place::Task {
            name: format!("task-{task}"),
        };
        monitor.recorder.record_error(&error, place, laravel::now().timestamp());
    };

    for task in 0..7 {
        fail(task);
    }
    app.tick("monitor").await.unwrap();
    // The next hour, while the limit is still used up.
    app.travel(15.minutes());
    for task in 7..14 {
        fail(task);
    }
    app.tick("monitor").await.unwrap();
    // After a restart, two hours on: another process sends what both hours held.
    app.travel(1.hour());
    crate::alert::announce::<Admin>(&second_process(), &HashMap::new())
        .await
        .unwrap();

    let subjects: Vec<String> = mails
        .queued::<IssueMail>()
        .iter()
        .map(|mail| mail.subject().to_owned())
        .collect();
    let single = subjects
        .iter()
        .filter(|subject| subject.starts_with("New error"))
        .count();
    let held: usize = subjects
        .iter()
        .filter(|subject| subject.contains("more new"))
        .filter_map(|subject| subject.split_whitespace().next()?.parse::<usize>().ok())
        .sum();
    // Counted in the English mails: each of the 14 groups got a mail of its own or is counted in a mail after the hour.
    assert_eq!(single + held, 14, "{subjects:?}");
}
