//! The TypeScript of the types the pages show, as an application's `wayfinder:generate` writes it.
#![cfg(feature = "typescript")]

use std::fs;
use std::path::Path;

use laravel_rust_monitor::heartbeat::{Heartbeat, HeartbeatKind};
use laravel_rust_monitor::issue::{Issue, IssueDetail, IssueHour, IssueKind, IssueState, IssueStatus};
use laravel_rust_monitor::report::{Direction, JobsReport, Overview, Period, QuerySummary, TimingSort, TimingSummary};
use ts_rs::{Config, TS};

/// Compares with `tests/typescript/monitor.ts`; `MONITOR_BLESS=1` writes it anew after an intended change.
#[test]
fn the_types_read_in_typescript_as_the_pages_expect() {
    // As laravel-rust-wayfinder writes them: JSON carries every integer as a number.
    let config = Config::new().with_large_int("number");
    let declarations = [
        Period::decl(&config),
        TimingSort::decl(&config),
        Direction::decl(&config),
        TimingSummary::decl(&config),
        QuerySummary::decl(&config),
        Overview::decl(&config),
        JobsReport::decl(&config),
        IssueKind::decl(&config),
        IssueStatus::decl(&config),
        IssueState::decl(&config),
        Issue::decl(&config),
        IssueHour::decl(&config),
        IssueDetail::decl(&config),
        HeartbeatKind::decl(&config),
        Heartbeat::decl(&config),
    ];
    let written = declarations.join("\n") + "\n";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/typescript/monitor.ts");

    if std::env::var_os("MONITOR_BLESS").is_some() {
        fs::create_dir_all(fixture.parent().unwrap()).unwrap();
        fs::write(&fixture, &written).unwrap();
    }
    assert_eq!(fs::read_to_string(&fixture).unwrap(), written);
}
