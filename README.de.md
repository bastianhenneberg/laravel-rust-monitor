# Laravel Rust Monitor

Überwachung im Betrieb, aus einer Anwendung mit [Laravel for Rust](https://github.com/laravel/rust-framework) selbst
heraus: gruppierte Fehler, langsame Seiten, Abfragen und Jobs und Lebenszeichen von Scheduler und Warteschlangen, in
der eigenen Datenbank.

Das ist ein Community-Paket. Laravel stellt es nicht her, pflegt es nicht und befürwortet es nicht.

[![crates.io](https://img.shields.io/crates/v/laravel-rust-monitor.svg)](https://crates.io/crates/laravel-rust-monitor)
[![docs.rs](https://img.shields.io/docsrs/laravel-rust-monitor)](https://docs.rs/laravel-rust-monitor)
[![CI](https://github.com/bastianhenneberg/laravel-rust-monitor/actions/workflows/ci.yml/badge.svg)](https://github.com/bastianhenneberg/laravel-rust-monitor/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/crates/l/laravel-rust-monitor.svg)](LICENSE)

[English](README.md)

![Die Übersicht des Monitors: offene Fehler, Anfragen, Antwortzeit und die langsamsten Seiten](https://raw.githubusercontent.com/bastianhenneberg/laravel-rust-monitor/main/docs/images/overview.png)

- **Fehler nach Stelle gruppiert.** Eine fehlgeschlagene Anfrage, ein Job oder eine geplante Aufgabe zählt unter der
  Stelle im Code, von der sie kommt; eine erledigte Gruppe, die wieder fehlschlägt, ist wieder offen.
- **Lebenszeichen.** Der Scheduler, ein Worker für jede beobachtete Warteschlange und jede geplante Aufgabe zu ihrer
  Zeit. Was zu spät ist, wird zur Fehlergruppe, ohne Einrichtung: Der Zeitplan sagt, wann jede Aufgabe fällig ist.
- **Langsame Seiten, Abfragen und Jobs**, Seiten nach Routenmuster mit p50, p95 und p99, Abfragen nach ihrer Form.
- **Formen, keine Werte.** Routenmuster statt Pfade, Abfragen mit Platzhaltern, von einem Fehler Typ und Stelle ohne
  seine Meldung, außer du verlangst die Meldung, mit maskierten Werten.
- **Eine Mail bei einem neuen Fehler**, höchstens fünf in der Stunde, in der Sprache jedes Empfängers: Englisch und
  Deutsch bringt das Paket mit, andere kommen mit deinen Übersetzungen.
- **Geschrieben außerhalb der Anfrage.** Anfragen, Abfragen und Jobs werden im Speicher des Prozesses gezählt, und ein
  Tick schreibt sie etwa alle 10 Sekunden und beim Beenden des Prozesses in die Datenbank. Ein Prozess, der abgeschossen
  wird, etwa vom OOM-Killer, verliert, was er seit seinem letzten Tick gezählt hat.
- **Prüfungen von außen**: ein Ping an einen Totmannschalter und ein Health-Endpunkt.
- **Seiten, JSON, Konsole und MCP**: Inertia-Seiten mit dem Feature `ui`, dieselben Daten als JSON, `monitor:*`-Befehle
  und, mit `mcp`, Werkzeuge für MCP-Clients.

Getestet auf PostgreSQL, MySQL und SQLite.

## Schnellstart

Laravel for Rust 0.5 · Rust 1.99. Du brauchst PostgreSQL, MySQL 8.4 oder SQLite mit seinem Treiber, die Tabelle
`features` des Frameworks (`laravel::feature::table!()`), die eine neue Anwendung nicht hat, und ein User-Model mit
einer `i64`-ID (die einer neuen Anwendung ist `u64`), das `MonitorViewer` implementiert: wer hineinsehen darf und wer
die Mail bekommt. Für die Seiten (`ui`) brauchst du Inertia mit React, `laravel-rust-wayfinder` 0.5 mit seinem
Provider, die shadcn/ui-Komponenten, die `laravel monitor:ui` nennt, und eine eigene `DataTable`-Komponente, die die
Seiten über `<MonitorUi DataTable={…}>` bekommen.

```sh
cargo add laravel-rust-monitor --features ui
```

```rust
use laravel_rust_monitor::MonitorServiceProvider;

providers.add(MonitorServiceProvider::<User>::new().slow_route_after("/exports/*", 30.seconds()));
routing.web(|route| route.prefix("/admin").group(laravel_rust_monitor::routes::<User>));
```

```sh
laravel monitor:ui           # schreibt die Seiten nach resources/js
laravel wayfinder:generate   # schreibt die Prop-Typen der Seiten
laravel migrate
laravel monitor:enable
```

Die [Anleitung auf docs.rs](https://docs.rs/laravel-rust-monitor) richtet alles Schritt für Schritt ein (auf Englisch)
und sagt, was der Monitor beobachtet, was er speichert und was er kostet.

## Warum dieses Paket und nicht Flare, Sentry oder ein Schedule-Monitor

- [`flareapp-laravel`](https://crates.io/crates/flareapp-laravel) schickt Fehler, Logs und Traces an Flare, einen
  gehosteten Dienst. Nimm es, wenn du einen gehosteten Fehler-Tracker mit eigener Oberfläche willst.
- Das Framework exportiert Traces über OpenTelemetry, unter anderem an Sentry oder Grafana. Nimm das für Traces
  einzelner Anfragen über mehrere Dienste.
- [`spatie-laravel-schedule-monitor`](https://crates.io/crates/spatie-laravel-schedule-monitor) zeichnet geplante
  Aufgaben auf, die du bei ihm anmeldest, und kann Oh Dear anpingen. Nimm es, wenn nur geplante Aufgaben beobachtet
  werden sollen.

Dieses Paket hält alles in der eigenen Datenbank der Anwendung und schickt nichts hinaus außer seinen Mails und dem
Ping, den du einrichtest. Es beobachtet Fehler,
langsame Seiten und Abfragen, den Scheduler, die Warteschlangen und jede geplante Aufgabe zusammen, und seine Seiten
liegen in deiner Anwendung, hinter deinen eigenen Rechten.

## Stand

Früh und in Bewegung mit Laravel for Rust (0.x). Eine Minor-Version kann bestehenden Code brechen; jeder Bruch steht im
[CHANGELOG](CHANGELOG.md), mit den Schritten zum Umstieg. Sicherheitskorrekturen gibt es für die neueste Minor-Version:
Sicherheitslücken bitte vertraulich melden, wie in [SECURITY.md](SECURITY.md) beschrieben.

## Lizenz

MIT, siehe [LICENSE](LICENSE).
