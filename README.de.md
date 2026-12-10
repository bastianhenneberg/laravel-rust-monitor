# Laravel Rust Monitor

Beobachtet eine Anwendung mit [Laravel for Rust](https://laravel.com/rust/docs) im Betrieb, aus der Anwendung selbst heraus: Fehler echter Nutzer, gruppiert nach der Stelle, an der sie entstehen, langsame Seiten mit ihren Perzentilen, langsame Abfragen und fehlgeschlagene Jobs, gespeichert in der eigenen Datenbank der Anwendung, mit einer Mail, wenn ein Fehler auftaucht.

Das ist ein Community-Paket. Laravel stellt es nicht her, pflegt es nicht und empfiehlt es nicht. English: [README.md](https://github.com/bastianhenneberg/laravel-rust-monitor/blob/main/README.md).

**Frühe Version.** Dieses Paket ist jung, seine API kann sich bis 1.0 noch ändern. Die Versionen folgen semver: Eine Änderung, die bestehenden Code bricht, kommt mit einer neuen Minor-Version (0.x) und einem Eintrag in CHANGELOG.md. Es ist bereits in einer echten Anwendung im Einsatz. Sicherheitslücken bitte vertraulich melden, wie in [SECURITY.md](https://github.com/bastianhenneberg/laravel-rust-monitor/blob/main/SECURITY.md) beschrieben.

```rust,ignore
use laravel_rust_monitor::MonitorServiceProvider;

providers.add(MonitorServiceProvider::<User>::new().slow_route_after("/exports/*", 30.seconds()));
routing.web(|route| route.prefix("/admin").group(laravel_rust_monitor::routes::<User>));
```

- **Fehler nach Stelle gruppiert.** Ein Serverfehler einer Anfrage, ein fehlgeschlagener Job und eine fehlgeschlagene geplante Aufgabe zählen je unter der Stelle im Code, von der sie kommen, mit Anzahl und seit wann; eine erledigte Gruppe, die wieder fehlschlägt, ist wieder offen.
- **Lebenszeichen.** Der Scheduler, ein Worker für jede beobachtete Warteschlange und jede geplante Aufgabe zu ihrer Zeit: Was zu spät ist, wird als Fehlergruppe gemeldet und gemailt, ohne eine Zeile Einrichtung, denn der Zeitplan selbst sagt, wann jede Aufgabe fällig ist.
- **Langsame Seiten, Abfragen und Jobs.** Seiten nach Methode und Routenmuster mit p50, p95 und p99, Jobs nach Name, Abfragen nach ihrer Form und der Stelle, an der die Anwendung sie gebaut hat.
- **Keine Werte, nur Formen.** Routenmuster statt Pfade, Abfragen mit Platzhaltern, Meldungen mit maskierten Werten. Die Mail nennt Typ und Stelle des Fehlers, nie seine Meldung.
- **Billig in der Anfrage.** Gezählt wird im Speicher des Prozesses; ein Tick schreibt alle zehn Sekunden, außerhalb jeder Anfrage. Ausgeschaltet kehrt jeder Haken nach dem Lesen eines atomaren Werts zurück.
- **Deine Benutzer, deine Regeln.** Der Monitor kennt keine Rollen: Dein Benutzertyp sagt, wer hineinsehen darf und wer die Mail bekommt. Allen anderen antworten Seiten und Werkzeuge mit `404`, bevor sie eine Eingabe lesen.
- **Seiten, JSON, Konsole und MCP.** Dieselben Funktionen hinter den Inertia-Seiten, den JSON-Antworten, den `monitor:*`-Befehlen und, mit `mcp`, den Werkzeugen für MCP-Clients.

## Voraussetzungen

- Rust 1.99 oder neuer
- `laravel-rust` 0.3 mit einem Datenbanktreiber und der Tabelle `features` (`laravel::feature::table!()`), in der der Schalter liegt
- PostgreSQL, MySQL 8 oder SQLite; die Tests laufen auf allen dreien
- Für die Queue-Zahlen der [Momentaufnahme](#momentaufnahme) die Tabellen `jobs` und `failed_jobs` des Frameworks; ohne sie fehlen diese Zahlen

| Feature | Standard | Was es tut |
| --- | --- | --- |
| `ui` | nein | Die Seiten, mit Inertia gerendert, und `laravel monitor:ui`. Ohne es antworten dieselben Routen mit JSON. |
| `typescript` | nein | `ts_rs::TS` für die Typen, die die Seiten zeigen, mit dem Präfix `Monitor` (`MonitorIssue`, `MonitorOverview`, …). |
| `mcp` | nein | Die Werkzeuge des Monitors für MCP-Clients, auf [`laravel-rust-mcp-access`](https://crates.io/crates/laravel-rust-mcp-access) 0.3. |

## 1. Installieren

```sh
cargo add laravel-rust-monitor                              # Zählen, Mail, JSON-Routen, Konsole
cargo add laravel-rust-monitor --features ui,typescript     # mit den Seiten
cargo add laravel-rust-monitor --features ui,typescript,mcp # und den Werkzeugen für MCP-Clients
```

Mit `ui` führst du danach `laravel monitor:ui` aus: Es schreibt die Seiten nach `resources/js` (siehe [Seiten](#seiten)). Sie bauen auf den [shadcn/ui](https://ui.shadcn.com)-Komponenten `badge` und `button` deiner Anwendung auf; fehlt eine, schreibt der Befehl nichts und nennt die, die du hinzufügen musst:

```sh
npx shadcn@latest add badge button
```

## 2. Provider registrieren

```rust,ignore
use laravel::prelude::*;
use laravel_rust_monitor::MonitorServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(
        MonitorServiceProvider::<User>::new()
            .slow_requests_after(1.seconds())
            .slow_route_after("/exports/*", 30.seconds())
            .slow_queries_after(100.milliseconds()),
    );
});
```

Ohne Einstellungen ist eine Seite ab 1 s langsam, eine Abfrage ab 100 ms und ein Job ab 5 s; `/up` und die Tabellen des Frameworks (`jobs`, `sessions`, `cache`, `cache_locks`) bleiben außen vor; Messungen bleiben 14 Tage, der Verlauf der Fehler 30.

| Einstellung | Was sie tut |
| --- | --- |
| `slow_requests_after(dauer)` | Ab dieser Dauer ist eine Seite langsam. |
| `slow_route_after(route, dauer)` | Die Seiten von `route`, einem Muster, wie der Router es schreibt (`/exports/{export}`), oder einem Präfix mit `*` am Ende, sind erst ab dieser Dauer langsam; das erste passende gewinnt. |
| `slow_queries_after(dauer)` | Ab dieser Dauer wird eine Abfrage festgehalten; schnellere gar nicht. |
| `slow_jobs_after(dauer)` | Ab dieser Dauer ist ein Job langsam. |
| `ignore_route(route)` | Lässt die Seiten einer Route aus den Zeiten heraus; ihre Fehler zählen weiter. |
| `ignore_table(tabelle)` | Lässt langsame Abfragen auf einer Tabelle heraus. |
| `keep_measurements_for(dauer)` | Wie lange Zeiten und langsame Abfragen bleiben. |
| `keep_issue_history_for(dauer)` | Wie lange die stündlichen Fehlerzahlen und erledigte Gruppen, die nicht wiederkamen, bleiben. Offene Gruppen bleiben, bis jemand sie erledigt. |
| `without_mail()` | Schickt keine Mail; Fehler werden weiter festgehalten und gezeigt. |
| `late_after(dauer)` | Die Gnadenfrist der [Lebenszeichen](#lebenszeichen): Scheduler, Warteschlange oder Aufgabe gelten als nicht laufend, wenn sie so viel zu spät sind; ohne Angabe 5 Minuten. |
| `watch_queue(queue)` | Beobachtet zusätzlich, dass ein Worker die Jobs von `queue` abholt; die Standard-Warteschlange wird immer beobachtet. |

Der Provider plant `monitor:prune` täglich um 03:17 UTC, oder zur Zeit, die `prune_daily_at("HH:MM")` setzt, und `monitor:compact` stündlich, jeweils auf einem Runner, und `monitor:heartbeat` jede Minute auf jedem Runner; lass deinen Scheduler also wie gewohnt laufen.

## 3. Migrieren

```sh
laravel migrate
```

Das legt `monitor_issues`, `monitor_issue_counts`, `monitor_timings`, `monitor_queries` und `monitor_heartbeats` an.

## 4. Sagen, wer hineinsehen darf

Implementiere `MonitorViewer` für deinen Benutzertyp. Der Monitor fragt ihn zuerst, auf jeder Seite, in jeder Funktion und jedem Werkzeug, damit ein entzogenes Recht sofort wirkt:

```rust,ignore
use laravel::mail::Address;
use laravel_rust_localization::{in_locale_of, trans_choice, trans_with};
use laravel_rust_monitor::{MonitorText, MonitorViewer};

impl MonitorViewer for User {
    async fn may_monitor(&self) -> laravel::Result<bool> {
        Ok(self.is_super_admin)
    }

    async fn monitor_recipients() -> laravel::Result<Vec<Self>> {
        User::query().filter(User::is_super_admin.eq(true)).get().await
    }

    fn mail_address(&self) -> Address {
        Address::from(self)
    }

    async fn with_locale<T>(&self, work: impl Future<Output = T> + Send) -> T {
        in_locale_of(self, work).await
    }

    fn translate(&self, text: MonitorText) -> String {
        match text.count() {
            Some(count) => trans_choice(text.key(), count, text.replacements()),
            None => trans_with(text.key(), text.replacements()),
        }
    }
}
```

`with_locale` baut eine Mail in der Sprache des Empfängers, und `translate` gibt einen Text des Monitors in seiner Sprache, hier mit [`laravel-rust-localization`](https://crates.io/crates/laravel-rust-localization). Ohne sie sind Mails und Werkzeugbeschreibungen englisch. Die Schlüssel stehen in `MonitorText::KEYS`; ein Test in deiner Anwendung, der sie in beide Richtungen mit deinen Übersetzungsdateien vergleicht, hält beide beisammen.

## 5. Seiten einhängen

```rust,ignore
routing.web(|route| {
    route.prefix("/admin").group(laravel_rust_monitor::routes::<User>);
});
```

Unter dem Präfix, das du wählst, liegen `/monitor` (die Übersicht), `/monitor/issues` und `/monitor/issues/{issue}`, `POST` und `DELETE /monitor/issues/{issue}/resolution` (erledigen und wieder öffnen), `/monitor/routes`, `/monitor/queries` und `/monitor/jobs`. Gäste schicken sie über `Authenticate` des Frameworks zur Anmeldung, und allen, die `may_monitor` ablehnt, antworten sie mit `404`. Ein Client, der JSON verlangt, bekommt JSON, mit oder ohne `ui`. Die Mails verlinken auf diese Seiten, wo sie eingehängt sind.

## 6. Einschalten

Der Monitor zählt nichts, bis er eingeschaltet ist. Der Schalter ist das Feature-Flag `monitor`, für die ganze Installation:

```sh
laravel monitor:enable
laravel monitor:disable
```

Aus deinem eigenen Code tun `laravel_rust_monitor::activate()`, `deactivate()` und `is_active()` dasselbe, etwa hinter einem Schalter auf einer Administrationsseite. Der aufrufende Prozess folgt sofort, jeder andere Serverprozess und Queue-Worker mit seinem nächsten Schreiben, binnen Sekunden. Aus ist der Monitor weg: Seine Seiten antworten `404`, `menu()` liefert nichts, und seine Werkzeuge fehlen. Was festgehalten wurde, bleibt und ist wieder da, sobald er an ist.

`laravel_rust_monitor::menu::<User>().await?` liefert die Seite des Monitors für dein Menü, mit Textschlüssel, Link und Flag; zeige sie dem, dem `may_monitor` ja sagt.

## Seiten

Mit dem Feature `ui` kommen die Seiten mit dem Crate. Führe `laravel monitor:ui` nach der Installation und nach jedem Update aus: Es schreibt sie nach `resources/js/pages/vendor/monitor` und `resources/js/vendor/monitor`, ersetzt, was eine frühere Version dort schrieb, und Vite baut sie mit deinen eigenen Seiten. Checke die Dateien ein.

Der Befehl ersetzt und entfernt nur Dateien, die mit seiner Zeile `// Generated by laravel-rust-monitor …` beginnen. Eine eigene Datei dort, wo eine Seite hingehört, oder ein symbolischer Link auf dem Weg hält ihn an, bevor er etwas schreibt, mit einer Meldung, die den Pfad nennt.

Damit kein Update unbemerkt bleibt, füge einen Test hinzu:

```rust,ignore
#[test]
fn the_pages_of_the_packages_are_current() {
    laravel_rust_monitor::assert_ui_current("resources/js");
}
```

Ihre Listen zeichnet die Tabelle deiner Anwendung, damit sie wie alle deine Listen aussehen: Rendere die Seiten des Monitors in `MonitorUi` und gib ihm deine Tabelle.

```tsx
import { MonitorUi } from '@/vendor/monitor/ui';

<MonitorUi DataTable={DataTable}>{page}</MonitorUi>
```

`DataTable` nimmt `MonitorTableProps` aus derselben Datei: Spalten, Zeilen, eine Beschriftung, den Text für keine Zeilen, und mit `query` und `pages` sortiert, filtert und blättert der Server die Liste; ihre `filters` kommen als Daten, `MonitorTableFilter`. Die Seiten brauchen außerdem `react` 19 und `@inertiajs/react` 3. Der stündliche Verlauf eines Fehlers ist ein schlichtes SVG, ohne Chart-Bibliothek.

Nach dem Erledigen oder Wiederöffnen einer Gruppe zeigt das Paket einen Toast, `flash.toast`, dessen `message` ein Schlüssel wie `monitor.issue.resolved` ist. Allein der Wortlaut der Toasts liegt in `@/vendor/monitor/toasts`, klein genug, um ihn mit jeder Seite zu laden; der Rest kommt mit den Seiten, auf Deutsch und Englisch (`vendor/monitor/i18n`). Jeden Text kannst du unter demselben Schlüssel in den Übersetzungen überschreiben, die deine Seiten teilen.

Wer welche Gruppe erledigt oder wieder geöffnet hat, ist etwas für dein Audit-Log: Das Paket schickt `events::IssueResolved` (mit `by`, `None` auf der Konsole) und `events::IssueReopened` in der Transaktion, die die Änderung macht, von der Seite, dem MCP-Werkzeug und der Konsole gleichermaßen. Hör mit `#[listener(at_dispatch)]` darauf, um den Eintrag in dieser Transaktion zu schreiben. Eine Gruppe, die der Tick wieder öffnet, weil sie erneut fehlschlug, schickt nichts.

## Mail

Taucht eine Fehlergruppe zum ersten Mal auf oder kommt sie zurück, nachdem sie erledigt war, bekommt jeder, den `monitor_recipients` nennt, eine Mail in seiner Sprache. Sie geht vom Tick aus, nie aus einer Anfrage, einmal je Gruppe, wie viele Prozesse sie auch sahen, höchstens fünf in der Stunde; was darüber geht, kommt als eine Mail nach der Stunde. Die Mail ist reiner Text mit `Auto-Submitted: auto-generated` (RFC 3834) und nennt Typ des Fehlers, wo er geschah und die Stelle im Code, nie seine Meldung, in der Daten eines Nutzers stehen könnten.

## Lebenszeichen

Ein Monitor in der Anwendung sieht Fehler nur von Arbeit, die läuft. Ob sie überhaupt läuft, beobachtet er über Lebenszeichen, wie Healthchecks.io, Cronitor oder Oh Dear von außen, mit einer erwarteten Zeit und einer Gnadenfrist:

- **Der Scheduler.** Das Paket plant `monitor:heartbeat` jede Minute; jeder Lauf ist das Lebenszeichen des Schedulers. Ein Scheduler, der nie lief, wird ab der ersten Prüfung erwartet.
- **Jede beobachtete Warteschlange.** Jede Minute schickt `monitor:heartbeat` der Standard-Warteschlange und jeder aus `watch_queue` einen kleinen Job; der Worker, der ihn abholt, antwortet. Solange ein Job noch wartet, kommt bis zum Ende der Gnadenfrist kein zweiter, ein stehender Worker findet also einen Job, nicht einen je Minute.
- **Jede geplante Aufgabe.** Niemand sagt dem Monitor, was er erwarten soll: Jedes Mal, wenn der Scheduler eine Aufgabe startet oder überspringt, kommt ihr Cron-Ausdruck mit dem Ereignis, so wie der Scheduler ihn aus `daily_at`, `hourly` und den übrigen gebaut hat, und der Monitor rechnet aus, wann sie wieder fällig ist. Eine Aufgabe lernt er bei ihrem ersten Lauf. Eine übersprungene Aufgabe, durch ihr `when`, einen anderen Runner oder ihre Überlappungssperre, zählt als gesehen: Der Scheduler hatte sie in der Hand.

Jede Minute sucht jeder Server-Prozess und Queue-Worker, und `monitor:heartbeat` selbst, mit einer Abfrage über einen Index, was später ist als seine Zeit plus Gnadenfrist. Was zu spät ist, wird einmal gemeldet, als Fehlergruppe seiner Art (`monitor::SchedulerStopped`, `monitor::QueueStalled`, `monitor::TaskMissed`), und erreicht so die [Mail](#mail) und ihre Grenzen wie jeder Fehler, nur dass seine Mail sofort aus dem Tick hinausgeht statt über die Warteschlange, die ja die stehende sein kann; wieder gemeldet wird es, wenn es zurückkam und wieder zu spät ist. Solange der Scheduler zu spät ist, werden die Aufgaben, die er nicht gestartet hat, nicht einzeln gemeldet. Ein Scheduler, der zurückkommt, ohne dass jemand geprüft hat, etwa wo er der einzige Prozess ist, meldet bei seiner Rückkehr, dass er stand.

Die Seite `/monitor/heartbeats` listet sie, mit Takt, letztem Lebenszeichen, letztem Lauf und der Zeit, bis zu der jedes fällig ist; die Übersicht zählt, was zu spät ist, ebenso `HealthSnapshot::heartbeats`. Eine Aufgabe, die aus dem Zeitplan genommen wurde, wird einmal als nicht gelaufen gemeldet, mit Absicht: Das Framework macht den Zeitplan nicht öffentlich, also kann der Monitor eine entfernte Aufgabe nicht von einer unterscheiden, die nicht mehr startet, etwa weil ein Deploy oder ein Feature-Schalter sie verloren hat, und Schweigen würde genau Letzteres verbergen. Wer sie entfernt hat, überwacht sie auf dieser Seite oder mit dem MCP-Werkzeug nicht mehr, dann kommt nichts weiter; sonst vergisst `monitor:prune` sie nach der Zeit der Fehlerhistorie. Ab ihrem nächsten Lauf wird sie wieder überwacht.

Der Scheduler liest alle Zeiten in UTC, auch `daily_at`, und der Monitor rechnet den nächsten Lauf ebenfalls in UTC aus; eine Zeitumstellung verschiebt also keinen von beiden und löst weder Fehlalarm noch verschluckten Lauf aus. Prüfen mehrere Server-Prozesse und Worker gleichzeitig, wird ein verspätetes Lebenszeichen einmal gemeldet: Jeder markiert es nur als verspätet, wenn es noch niemand getan hat. Nicht mehr überwachen löst `events::HeartbeatForgotten` aus, für dein Audit-Log. Nach einer Pause wieder eingeschaltet, erwartet der Monitor alles neu: den Scheduler innerhalb der Gnadenfrist, jede Aufgabe ab ihrem nächsten Lauf.

## MCP

Mit `mcp` gibt `laravel_rust_monitor::mcp::tools(area)` die Werkzeuge des Monitors für einen Bereich deiner Einrichtung von [`laravel-rust-mcp-access`](https://crates.io/crates/laravel-rust-mcp-access): `monitor_overview`, `monitor_issues_list`, `monitor_issue_show`, `monitor_issue_resolve`, `monitor_issue_reopen`, `monitor_slow_routes`, `monitor_slow_queries`, `monitor_jobs`, `monitor_heartbeats` und `monitor_heartbeat_forget`. Leg sie in einen Bereich, den nur erreicht, wer in den Monitor sehen darf, damit niemand sonst sie gelistet sieht.

Dein Token-Inhaber nennt über `MonitorHolder` die Person hinter einem Token. Ein Inhaber, der keine Person ist, etwa ein Dienstkonto, findet nichts, weil beim Erledigen einer Gruppe festgehalten wird, wer es war:

```rust,ignore
use laravel_rust_monitor::mcp::MonitorHolder;

impl MonitorHolder for User {
    type Viewer = User;

    fn monitor_viewer(&self) -> Option<&User> {
        Some(self)
    }
}

let mut tools = my_tools();
tools.extend(laravel_rust_monitor::mcp::tools::<User>(Area::Admin));
```

Jedes Werkzeug fragt `may_monitor`, bevor es seine Argumente liest, und antwortet allen, die nicht hineinsehen dürfen, mit „nicht gefunden“. Die Werkzeuge antworten, was das JSON der Seiten antwortet; Listen kommen unter einem Namen, etwa `{ "routes": [...] }`, die Fehlergruppen seitenweise mit `current_page`, `last_page`, `per_page` und `total`, die nächste Seite über das Argument `page`. Erledigen, Wiederöffnen und das Vergessen eines Lebenszeichens protokolliert `laravel-rust-mcp-access`, Lesen nicht. Die Beschreibungen der Werkzeuge sind `MonitorText`e, übersetzt wie die Mails.

## Momentaufnahme

`laravel_rust_monitor::snapshot(since)` gibt eine typisierte `HealthSnapshot` zurück: ob die Datenbank antwortet und wie schnell, die wartenden Jobs und wie lange der älteste wartet, die gespeicherten fehlgeschlagenen Jobs, die Laufzeit des Prozesses, den freien und gesamten Platz der Platte unter `storage` (unter Unix; anderswo keinen), die [Lebenszeichen](#lebenszeichen) sowie die Fehlergruppen und langsamen Abfragen seit `since`. Sie fragt niemanden um Erlaubnis und ist darum für deinen eigenen Code gedacht, etwa einen Job, der den Zustand der Anwendung alle paar Minuten an einen Überwachungsdienst meldet. Schieb `since` erst weiter, wenn die Meldung angekommen ist, dann geht nichts verloren, wenn eine scheitert.

## Konsole

| Befehl | Was er tut |
| --- | --- |
| `monitor:enable`, `monitor:disable` | Schaltet den Monitor für die ganze Installation ein oder aus. |
| `monitor:issues` | Listet die offenen Fehlergruppen. |
| `monitor:resolve {id}` | Erledigt eine Fehlergruppe, ohne Person. |
| `monitor:prune` | Löscht, was über seine Aufbewahrung hinaus ist, in Portionen. Das Paket plant ihn täglich ein. |
| `monitor:compact` | Macht aus den Zehn-Minuten-Eimern einer Stunde aller Prozesse eine Zeile je Route und Job. Stündlich geplant. |
| `monitor:ui` | Schreibt die Seiten nach `resources/js` (mit `ui`). |

## Aktualisieren

Führe nach `cargo update` mit `ui` `laravel monitor:ui` aus, damit die Seiten in `resources/js` zur neuen Version passen; `assert_ui_current` schlägt fehl, bis du es tust.

## Grenzen

- **Nur Fehler mit einem Ort zum Zählen.** Fehler in einer Anfrage, einem Job oder einer geplanten Aufgabe zählen. Fehler in einem Konsolenbefehl oder einem Tick nicht, ebenso wenig die von Anfragen außerhalb der Middleware-Gruppen `web` und `api` oder in globaler Middleware, die noch keine Route haben.
- **Geplante Aufgaben werden nach ihrem Lauf geschrieben.** Der Scheduler führt keine Ticks aus: Der Monitor liest den Schalter vor jeder Aufgabe und schreibt danach, so kommen ihr Fehlschlag und ihre langsamen Abfragen direkt nach der Aufgabe an.
- **Lebenszeichen brauchen einen Prozess, der prüft.** Steht die ganze Anwendung, Server, Worker und Scheduler, bleibt niemand, der es meldet: Das deckt eine Prüfung der Momentaufnahme von außen ab. Eine Aufgabe wird erst ab ihrem ersten Lauf beobachtet, und eine Aufgabe, deren Überlappungssperre hängt, zählt als übersprungen, nicht als verpasst; die Seite zeigt ihren letzten Lauf getrennt vom letzten Lebenszeichen.
- **Höchstens eine Mail je Gruppe.** Scheitert das Einreihen der Mail einer Gruppe, bleibt die Gruppe ohne Mail, statt zwei zu bekommen.
- **Begrenzter Speicher.** Über 500 Routen oder Jobs in zehn Minuten zählt der Rest unter `(others)`; über 500 langsame Abfragen oder 200 neue Fehlergruppen in einem Schreiben landet der Rest als Warnung im Log.
- **Weiter zurück ganze Stunden.** Jenseits der letzten zwei Stunden beginnt der Zeitraum eines Berichts zur vollen Stunde, weil die Stunden verdichtet werden.

## Entwickeln

```sh
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --all-features --locked             # braucht eine Datenbank unter DATABASE_URL
cargo test --no-default-features --locked      # der Kern allein
cargo deny check
scripts/rust-like-ci.sh                        # die Rust-Jobs des CI mit dessen Rust-Versionen, in Docker, mit eigenem PostgreSQL
npm ci && npm run types:check && npm run check && npm test   # die Seiten, gegen Platzhalter für shadcn/ui
```

## Lizenz

MIT. Siehe `LICENSE`.
