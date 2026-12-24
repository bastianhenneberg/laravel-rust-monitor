//! An outage is reported and mailed although the database's reply was lost. laravel-rust 0.5 runs a statement once more
//! on a new connection when the old one drops: an update that claims something for one process then finds the row
//! claimed, by its own first run, and the claim would seem another process's.
//!
//! A proxy between the application and PostgreSQL passes everything through until a test arms it. Armed, it lets the
//! statement the test names reach the database, waits for the database to finish it, and cuts the connection instead of
//! passing the reply on. PostgreSQL only: the proxy reads its wire protocol.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::thread;

use laravel::db::{AssertSqlSafe, Driver, values};

use super::heartbeats::{heartbeat, lapses};
use super::*;

/// The statement that marks an outage as reported.
const MARKS: &[u8] = br#"SET "missed_at""#;
/// The statement that claims a group's mails.
const CLAIMS: &[u8] = br#"SET "notified_at""#;
/// The statement that claims a queue's job.
const SENDS: &[u8] = br#""sent_at" ="#;
const COMMIT: &[u8] = b"COMMIT";

/// The address a test's application connects to, and what it cuts.
struct Proxy {
    url: String,
    cut: Arc<Cut>,
}

/// What to wait for, one after the other, before the connection that sent the last of it is cut; and how many were.
#[derive(Default)]
struct Cut {
    awaited: Mutex<Vec<&'static [u8]>>,
    done: AtomicUsize,
}

impl Cut {
    /// Whether `sent` holds the last of what is awaited.
    fn seen_in(&self, sent: &[u8]) -> bool {
        let mut awaited = self.awaited.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(next) = awaited.first() else { return false };
        if !sent.windows(next.len()).any(|words| words.eq_ignore_ascii_case(next)) {
            return false;
        }
        awaited.remove(0);
        awaited.is_empty()
    }
}

impl Proxy {
    /// Listens on a port of its own and forwards each connection to the database of `url`.
    fn in_front_of(url: &str) -> Self {
        let (scheme, rest) = url.split_once("://").expect("a database URL");
        let (credentials, rest) = rest.rsplit_once('@').expect("a URL with credentials");
        let (server, path) = rest.split_once('/').expect("a URL with a database");
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("the proxy's address").port();
        let cut = Arc::<Cut>::default();

        let server = server.to_owned();
        let cutting = Arc::clone(&cut);
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let database = TcpStream::connect(&server).expect("the database");
                relay(client, database, Arc::clone(&cutting));
            }
        });

        Self {
            url: format!("{scheme}://{credentials}@127.0.0.1:{port}/{path}"),
            cut,
        }
    }

    /// Cuts the connection that sends the last of `statements`, seen in that order, once the database finished it.
    fn cut_after(&self, statements: &[&'static [u8]]) {
        *self.cut.awaited.lock().unwrap() = statements.to_vec();
    }

    fn cuts(&self) -> usize {
        self.cut.done.load(Ordering::SeqCst)
    }
}

/// Passes bytes both ways. The client's side notices the awaited statement. From then on the database's side passes on
/// its reply message by message, also those preparing the statement, until the database says the statement is done
/// (`CommandComplete`); at the end of that reply (`ReadyForQuery`) it closes both sockets instead.
fn relay(client: TcpStream, database: TcpStream, cut: Arc<Cut>) {
    let cutting = Arc::new(AtomicBool::new(false));

    let (mut from_client, mut to_database) = (
        client.try_clone().expect("a socket"),
        database.try_clone().expect("a socket"),
    );
    let (noticed, awaiting) = (Arc::clone(&cutting), Arc::clone(&cut));
    thread::spawn(move || {
        let mut buffer = [0; 16 * 1024];
        while let Ok(read @ 1..) = from_client.read(&mut buffer) {
            let sent = &buffer[..read];
            if awaiting.seen_in(sent) {
                noticed.store(true, Ordering::SeqCst);
            }
            if to_database.write_all(sent).is_err() {
                break;
            }
        }
    });

    let (mut from_database, mut to_client) = (database, client);
    thread::spawn(move || {
        let mut held = Vec::new();
        let mut completed = false;
        let mut buffer = [0; 16 * 1024];
        while let Ok(read @ 1..) = from_database.read(&mut buffer) {
            if !cutting.load(Ordering::SeqCst) {
                if to_client.write_all(&buffer[..read]).is_err() {
                    break;
                }
                continue;
            }
            held.extend_from_slice(&buffer[..read]);
            while let Some(length) = whole_message(&held) {
                let message: Vec<u8> = held.drain(..length).collect();
                completed |= message[0] == b'C';
                if message[0] == b'Z' && completed {
                    cut.done.fetch_add(1, Ordering::SeqCst);
                    let _ = to_client.shutdown(Shutdown::Both);
                    let _ = from_database.shutdown(Shutdown::Both);
                    return;
                }
                if to_client.write_all(&message).is_err() {
                    return;
                }
            }
        }
    });
}

/// The length of the database's message at the start of `bytes`, once it is there whole: its kind, then its length
/// with itself counted.
fn whole_message(bytes: &[u8]) -> Option<usize> {
    let [_, a, b, c, d, ..] = bytes else { return None };
    let length = 1 + u32::from_be_bytes([*a, *b, *c, *d]) as usize;
    (bytes.len() >= length).then_some(length)
}

/// The application at `DATABASE_URL`, which only makes and drops a test's database.
fn beside_the_test_database() -> Application {
    committing(|monitor| monitor).create()
}

/// Runs `test` with the monitor on in an application behind a proxy, on a database of its own: the other tests run in
/// a transaction that never commits, where a statement is never run again.
async fn behind_a_proxy(name: &str, test: impl AsyncFnOnce(&Application, &Proxy)) {
    if db::default_connection().unwrap().driver() != Driver::Postgres {
        // Past the harness's capture, so that a run on another database doesn't pass without anyone seeing it.
        writeln!(std::io::stderr(), "skipped {name}: it runs on PostgreSQL only").unwrap();
        return;
    }
    let url = std::env::var("DATABASE_URL").unwrap();
    let database = format!("monitor_lost_reply_{name}_{}", std::process::id());
    run(&format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)")).await;
    run(&format!("CREATE DATABASE {database}")).await;
    let proxy = Proxy::in_front_of(&database_url_named(&url, &database));
    let app = committing(|monitor| monitor.late_after(5.minutes()))
        .with_env("DATABASE_URL", &proxy.url)
        .create();

    Box::pin(app.scope(async || {
        app.command("migrate --force").await.assert_successful();
        crate::activate().await.unwrap();
        test(&app, &proxy).await;
    }))
    .await;
    drop(app);
    run(&format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)")).await;
}

/// A task that was due at 09:00, looked at from 10:00 on, when the scheduler is expected for the first time.
async fn a_late_task() {
    db::table("monitor_heartbeats")
        .insert(values! {
            kind: "task",
            fingerprint: crate::recorder::Fingerprint::of(&["task", "report"]).to_hex(),
            name: "report",
            expression: "0 * * * *",
            due_at: at("2026-12-10T09:00:00Z"),
        })
        .await
        .unwrap();
}

/// The outage of a late task when the reply to the last of `statements` was lost, looked at each minute after: it is
/// reported once, and mailed to each recipient once.
async fn reported_and_mailed_although_lost(name: &str, statements: &[&'static [u8]]) {
    behind_a_proxy(name, async |app, proxy| {
        let mails = mail::fake();
        app.travel_to(at("2026-12-10T10:00:00Z"));
        a_late_task().await;

        proxy.cut_after(statements);
        // The tick that loses the reply may fail; the next ones make up for it.
        let _ = app.tick("monitor").await;
        assert_eq!(proxy.cuts(), 1, "the reply was lost");
        for _ in 0..3 {
            app.travel(1.minute());
            app.tick("monitor").await.unwrap();
        }

        assert_eq!(
            lapses().await,
            [("monitor::TaskMissed".to_owned(), "report".to_owned(), 1)]
        );
        let mut mailed: Vec<String> = mails
            .sent::<IssueMail>()
            .iter()
            .flat_map(|mail| ["anna@example.com", "ben@example.com"].map(|to| (mail.has_to(to), to)))
            .filter(|(sent, _)| *sent)
            .map(|(_, to)| to.to_owned())
            .collect();
        mailed.sort();
        assert_eq!(mailed, ["anna@example.com", "ben@example.com"]);
        assert_eq!(db::table("monitor_lapse_mails").count().await.unwrap(), 0);
    })
    .await;
}

#[laravel::test(app = beside_the_test_database)]
async fn an_outage_is_reported_although_the_reply_to_its_mark_was_lost(_app: Application) {
    reported_and_mailed_although_lost("mark", &[MARKS]).await;
}

#[laravel::test(app = beside_the_test_database)]
async fn an_outage_is_reported_although_the_reply_to_its_commit_was_lost(_app: Application) {
    reported_and_mailed_although_lost("mark_commit", &[MARKS, COMMIT]).await;
}

#[laravel::test(app = beside_the_test_database)]
async fn an_outage_is_mailed_although_the_reply_to_its_claim_was_lost(_app: Application) {
    reported_and_mailed_although_lost("claim", &[CLAIMS]).await;
}

#[laravel::test(app = beside_the_test_database)]
async fn an_outage_is_mailed_although_the_reply_to_its_claims_commit_was_lost(_app: Application) {
    reported_and_mailed_although_lost("claim_commit", &[CLAIMS, COMMIT]).await;
}

#[laravel::test(app = beside_the_test_database)]
async fn an_error_whose_claim_was_lost_is_mailed_when_it_fails_again(_app: Application) {
    behind_a_proxy("error", async |app, proxy| {
        let mails = mail::fake();
        app.get("/fail").await.assert_server_error();

        proxy.cut_after(&[CLAIMS]);
        let _ = app.tick("monitor").await;
        assert_eq!(proxy.cuts(), 1, "the reply was lost");
        app.get("/fail").await.assert_server_error();
        app.tick("monitor").await.unwrap();

        mails.assert_queued_times::<IssueMail>(2);
    })
    .await;
}

#[laravel::test(app = beside_the_test_database)]
async fn a_queue_gets_its_job_although_the_reply_to_its_claim_was_lost(_app: Application) {
    behind_a_proxy("queue", async |app, proxy| {
        app.travel_to(at("2026-12-10T10:00:00Z"));
        // The default connection runs a job at once, which answers for the queue.
        crate::heartbeat::beat().await.unwrap();
        assert!(heartbeat("default").await.last_seen_at.is_some());

        app.travel_to(at("2026-12-10T10:01:00Z"));
        // A new connection prepares the statement again, so its text passes the proxy.
        db::default_connection().unwrap().disconnect();
        proxy.cut_after(&[SENDS]);
        let _ = crate::heartbeat::beat().await;
        assert_eq!(proxy.cuts(), 1, "the reply was lost");
        app.travel_to(at("2026-12-10T10:02:00Z"));
        crate::heartbeat::beat().await.unwrap();

        let queue = heartbeat("default").await;
        assert_eq!(queue.last_seen_at, Some(at("2026-12-10T10:02:00Z")));
        assert_eq!(queue.due_at, None, "nothing it is reported late by");
    })
    .await;
}

/// `url` with the database `name` in place of its own; what follows the path stays.
fn database_url_named(url: &str, name: &str) -> String {
    let (address, parameters) = url.split_at(url.find('?').unwrap_or(url.len()));
    let server = address.rsplit_once('/').map_or(address, |(server, _)| server);

    format!("{server}/{name}{parameters}")
}

/// Runs `sql`, a statement on a database's name, which no query can bind.
async fn run(sql: &str) {
    db::default_connection()
        .unwrap()
        .query(AssertSqlSafe(sql.to_owned()))
        .statement()
        .await
        .unwrap();
}
