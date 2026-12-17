//! A capture of what a test logs on its own thread.

use super::*;

#[derive(Clone, Default)]
pub(super) struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

impl Log {
    pub(super) fn capture(&self) -> tracing::subscriber::DefaultGuard {
        capture_on_this_thread(
            tracing_subscriber::fmt()
                .with_writer(self.clone())
                .with_ansi(false)
                .finish(),
        )
    }

    pub(super) fn capture_every_level_and_span(&self) -> tracing::subscriber::DefaultGuard {
        capture_on_this_thread(
            tracing_subscriber::fmt()
                .with_writer(self.clone())
                .with_ansi(false)
                .with_max_level(tracing::Level::TRACE)
                .with_span_events(tracing_subscriber::fmt::format::FmtSpan::NEW)
                .finish(),
        )
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl std::io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// While at most one subscriber is set, tracing asks the thread that first reaches a span or event whether anyone wants
/// it, and keeps the answer for every thread: a test on another thread that logs nothing would leave this capture blind
/// to it.
/// A global subscriber that wants nothing yet asks to be asked again keeps tracing asking each thread its own.
fn capture_on_this_thread(subscriber: impl tracing::Subscriber + Send + Sync) -> tracing::subscriber::DefaultGuard {
    static ASK_EACH_THREAD: std::sync::Once = std::sync::Once::new();
    ASK_EACH_THREAD.call_once(|| tracing::subscriber::set_global_default(AskEachThread).unwrap());
    tracing::subscriber::set_default(subscriber)
}

struct AskEachThread;

impl tracing::Subscriber for AskEachThread {
    fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }

    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        false
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, _: &tracing::Event<'_>) {}

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn a_capture_sees_what_another_thread_logged_first() {
    let log = Log::default();
    let capturing = log.capture();
    let log_a_line = || tracing::info!("seen by the capture");

    std::thread::spawn(log_a_line).join().unwrap();
    log_a_line();

    drop(capturing);
    assert!(log.text().contains("seen by the capture"), "{}", log.text());
}
