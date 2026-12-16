//! A small application with the monitor, its pages under `/admin`, and accounts of which administrators may look.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::auth::{Authenticatable, RememberToken};
use laravel::db::{self, values};
use laravel::foundation::ApplicationBuilder;
use laravel::hash::PasswordHash;
#[cfg(feature = "ui")]
use laravel::inertia;
use laravel::mail::Address;
use laravel::model::{self, create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
#[cfg(feature = "ui")]
use laravel::view::Html;

use laravel_rust_monitor::{MonitorServiceProvider, MonitorText, MonitorViewer};

laravel::db::migrations!(fn migrations = "tests/migrations");

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    #[default]
    pub is_admin: bool,
}

impl MonitorViewer for User {
    fn may_monitor(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
        std::future::ready(Ok(self.is_admin))
    }

    async fn monitor_recipients() -> laravel::Result<Vec<Self>> {
        User::query().filter(User::is_admin.eq(true)).get().await
    }

    fn mail_address(&self) -> Address {
        Address::new(&self.email)
    }

    fn translate(&self, text: MonitorText) -> String {
        text.english()
    }
}

/// Switches the monitor on, off until then, so its pages and tools are there.
pub async fn switched_on() -> laravel::Result<()> {
    laravel_rust_monitor::activate().await
}

impl User {
    /// The administrator, in an installation whose monitor is [switched on](switched_on).
    pub async fn admin() -> laravel::Result<Self> {
        switched_on().await?;
        create!(User {
            name: "Ada",
            email: "ada@example.com",
            password: "secret",
            is_admin: true
        })
        .await
    }

    /// A member who may not look, in an installation whose monitor is [switched on](switched_on).
    pub async fn member() -> laravel::Result<Self> {
        switched_on().await?;
        create!(User {
            name: "Bob",
            email: "bob@example.com",
            password: "secret"
        })
        .await
    }
}

pub fn configure() -> ApplicationBuilder {
    configure_with(MonitorServiceProvider::<User>::new)
}

/// The test application with the monitor registered as `provider` makes it.
pub fn configure_with(provider: fn() -> MonitorServiceProvider<User>) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_providers(move |providers| {
            providers.add(provider());
            #[cfg(feature = "ui")]
            providers.add(laravel_rust_wayfinder::WayfinderServiceProvider::new());
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.prefix("/admin").group(laravel_rust_monitor::routes::<User>);
            });
        })
        .with_middleware(|middleware, _| {
            #[cfg(feature = "ui")]
            middleware.web(|web| {
                web.append(inertia::middleware(Pages));
            });
            #[cfg(not(feature = "ui"))]
            let _ = middleware;
        })
        .with_envs([
            ("CACHE_STORE", "database"),
            ("MAIL_MAILER", "log"),
            ("SESSION_DRIVER", "memory"),
        ])
        .refresh_database()
}

/// The page around the monitor's pages, as small as Inertia lets it be.
#[cfg(feature = "ui")]
pub struct Pages;

#[cfg(feature = "ui")]
impl inertia::Middleware for Pages {
    fn root_view(&self, page: &inertia::RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(format!(
            "<html><head>{}</head><body>{}</body></html>",
            page.head(),
            page.body()
        )))
    }
}

pub fn create() -> Application {
    configure().create()
}

/// An error group as the tick writes it, `hours_ago` since it failed last.
pub async fn issue(origin: &str, hours_ago: i64) -> laravel::Result<i64> {
    let at = laravel::now().minus(hours_ago.hours()).timestamp();
    db::table("monitor_issues")
        .insert_get_id(
            values! {
                kind: "request",
                fingerprint: laravel::str::random(64),
                exception_type: "std::io::Error",
                code_location: "src/orders.rs:12",
                message: "order ? not found",
                method: "GET",
                origin: origin,
                occurrences: 3,
                first_seen_at: at,
                last_seen_at: at,
            },
            "id",
        )
        .await
}

/// A sign of life as the monitor writes it, due `due_in_minutes` from now: late when negative.
pub async fn heartbeat(kind: &str, name: &str, due_in_minutes: i64) -> laravel::Result<i64> {
    let now = laravel::now();
    db::table("monitor_heartbeats")
        .insert_get_id(
            values! {
                kind: kind,
                fingerprint: laravel::str::random(64),
                name: name,
                expression: (kind == "task").then_some("0 * * * *"),
                last_seen_at: now.minus(1.hour()).timestamp(),
                due_at: now.plus(due_in_minutes.minutes()).timestamp(),
            },
            "id",
        )
        .await
}

/// One process's time bucket of `name`, `minutes_ago` ago, whose requests took `millis` each.
pub async fn timing(kind: &str, name: &str, minutes_ago: i64, millis: &[i64], failures: i64) -> laravel::Result<()> {
    let bucket =
        Timestamp::from_second(laravel::now().minus(minutes_ago.minutes()).timestamp().as_second() / 600 * 600)?;
    let histogram = histogram(millis);
    let total: i64 = millis.iter().sum::<i64>() * 1000;
    let max = millis.iter().max().copied().unwrap_or_default() * 1000;
    db::table("monitor_timings")
        .insert(values! {
            kind: kind,
            name: name,
            bucket: bucket,
            instance: laravel::str::uuid7(),
            count: i64::try_from(millis.len()).unwrap_or_default(),
            failures: failures,
            slow: 0,
            total_us: total,
            max_us: max,
            histogram: histogram,
        })
        .await?;
    Ok(())
}

/// The stored form of durations in milliseconds: bucket `ceil(log2(µs) × 8) − 1`, as the monitor counts them.
fn histogram(millis: &[i64]) -> String {
    let mut buckets = std::collections::BTreeMap::<i64, i64>::new();
    for value in millis {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "small test durations"
        )]
        let bucket = (((value * 1000) as f64).log2() * 8.0).ceil() as i64 - 1;
        *buckets.entry(bucket).or_default() += 1;
    }
    buckets
        .iter()
        .map(|(bucket, count)| format!("{bucket}:{count}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Counts the queries from now on.
pub fn counting_queries() -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    count
}

/// The application with the monitor's tools for MCP clients, in an area every token holder reaches, so that the
/// tools alone keep out whoever may not look.
#[cfg(feature = "mcp")]
pub mod mcp {
    use laravel::foundation::ApplicationBuilder;
    use laravel::testing::TestResponse;
    use laravel::testing::prelude::*;
    use laravel_rust_api_tokens::{Abilities, Ability, ApiTokensServiceProvider, HasApiTokens, USER};
    use laravel_rust_mcp_access::{
        Access, McpAccessServiceProvider, McpArea, McpHolder, NewToken, Notice, Reach, issue,
    };
    use laravel_rust_monitor::mcp::MonitorHolder;
    use serde_json::Value;

    use super::{User, configure};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Monitor;

    impl McpArea for Monitor {
        const ALL: &'static [Self] = &[Monitor];

        fn ability(self) -> Ability {
            const MONITOR: Ability = Ability::new("monitor", "Monitor").preselected();
            MONITOR
        }
    }

    impl HasApiTokens for User {
        type Key = i64;

        async fn find_token_holder(kind: &str, id: i64) -> laravel::Result<Option<Self>> {
            if kind != USER {
                return Ok(None);
            }
            User::query().find(id).await
        }

        fn token_holder_id(&self) -> i64 {
            self.id
        }

        fn may_use_tokens(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
            std::future::ready(Ok(true))
        }

        fn may_grant(&self, _: &Ability) -> impl Future<Output = laravel::Result<bool>> + Send {
            std::future::ready(Ok(true))
        }
    }

    impl McpHolder for User {
        type Area = Monitor;

        fn holder_name(&self) -> String {
            self.name.clone()
        }

        fn may_use_mcp(&self) -> impl Future<Output = laravel::Result<bool>> + Send {
            std::future::ready(Ok(true))
        }

        fn may_reach(&self, _: Monitor, _: Reach<'_>) -> impl Future<Output = laravel::Result<bool>> + Send {
            std::future::ready(Ok(true))
        }

        fn translate(&self, notice: Notice) -> String {
            format!("[{}] {}", notice.key(), notice.english())
        }
    }

    /// Robot stands for a holder who is no person, such as a service account.
    impl MonitorHolder for User {
        type Viewer = User;

        fn monitor_viewer(&self) -> Option<&User> {
            (self.name != "Robot").then_some(self)
        }
    }

    pub fn configure_mcp() -> ApplicationBuilder {
        configure()
            .with_providers(|providers| {
                providers.add(
                    ApiTokensServiceProvider::new::<User>()
                        .prefix("mon")
                        .abilities(Abilities::new(laravel_rust_mcp_access::abilities::<Monitor>())),
                );
                providers.add(McpAccessServiceProvider::new(laravel_rust_monitor::mcp::tools::<User>(
                    Monitor,
                )));
            })
            .with_routing(|routing, _| {
                routing.api(laravel_rust_mcp_access::routes::<User>).api_prefix("");
            })
    }

    pub fn create_mcp() -> Application {
        configure_mcp().create()
    }

    /// A token of `user` that may change things.
    pub async fn token(user: &User) -> laravel::Result<String> {
        let new = NewToken {
            name: "Laptop".to_owned(),
            access: Access::ReadWrite,
            areas: vec![Monitor],
            expires_in_days: None,
        };
        Ok(issue(user, new).await?.plain_text_token.expose().to_owned())
    }

    /// A JSON-RPC request as an MCP client sends it.
    pub async fn rpc(app: &Application, token: &str, method: &str, params: Value) -> TestResponse {
        app.post("/mcp")
            .header("authorization", format!("Bearer {token}"))
            .header("mcp-protocol-version", "2025-11-25")
            .json(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .await
    }

    /// The result of calling `tool` with `arguments`.
    pub async fn call(app: &Application, token: &str, tool: &str, arguments: Value) -> Value {
        let response = rpc(
            app,
            token,
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
        .await;
        response.assert_ok();
        response.json()["result"].take()
    }
}
