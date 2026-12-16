# The README's examples, compiled

The README shows each example as you would write it. Here each one, under the README's section it stands in, has
what it needs around it to compile, in lines starting with `#` that rustdoc hides: `cargo test --doc --all-features`
compiles them, and `tests/readme.rs` checks that both READMEs show the same code as these, the German one with its
comments translated.

## Example 1 – the introduction

```rust,no_run
# mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/viewer.rs")); }
# use user::User;
# use laravel::prelude::*;
# laravel::Application::configure().with_providers(|providers| {
use laravel_rust_monitor::MonitorServiceProvider;

providers.add(MonitorServiceProvider::<User>::new().slow_route_after("/exports/*", 30.seconds()));
# }).with_routing(|routing, _| {
routing.web(|route| route.prefix("/admin").group(laravel_rust_monitor::routes::<User>));
# });
```

## Example 2 – Register the provider

```rust,no_run
# mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/viewer.rs")); }
# use user::User;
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

## Example 3 – Connect users

```rust,no_run
# mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/user.rs")); }
# use user::User;
# use laravel::prelude::*;
# impl laravel_rust_localization::PrefersLocale for User {
#     fn preferred_locale(&self) -> Option<laravel_rust_localization::Locale> { None }
# }
# impl From<&User> for laravel::mail::Address {
#     fn from(user: &User) -> Self { Self::new(&user.email) }
# }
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
# fn main() {}
```

## Example 4 – What only your application knows

```rust,no_run
# mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/viewer.rs")); }
# use user::User;
# laravel::Application::configure().with_routing(|routing, _| {
routing.web(|route| {
    route.prefix("/admin").group(laravel_rust_monitor::routes::<User>);
});
# });
```

## Example 5 – Pages

```rust,no_run
#[test]
fn the_pages_of_the_packages_are_current() {
    laravel_rust_monitor::assert_ui_current("resources/js");
}
# fn main() {}
```

## Example 6 – MCP

```rust,no_run
# mod user { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/doctests/viewer.rs")); }
# use user::User;
# #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Area { Admin }
# impl laravel_rust_mcp_access::McpArea for Area {
#     const ALL: &'static [Self] = &[Area::Admin];
#     fn ability(self) -> laravel_rust_api_tokens::Ability {
#         laravel_rust_api_tokens::Ability::new("admin", "Administration")
#     }
# }
# impl laravel_rust_api_tokens::HasApiTokens for User {
#     type Key = i64;
#     async fn find_token_holder(_: &str, _: i64) -> laravel::Result<Option<Self>> { Ok(None) }
#     fn token_holder_id(&self) -> i64 { self.id }
#     async fn may_use_tokens(&self) -> laravel::Result<bool> { Ok(true) }
#     async fn may_grant(&self, _: &laravel_rust_api_tokens::Ability) -> laravel::Result<bool> { Ok(true) }
# }
# impl laravel_rust_mcp_access::McpHolder for User {
#     type Area = Area;
#     fn holder_name(&self) -> String { self.email.clone() }
#     async fn may_use_mcp(&self) -> laravel::Result<bool> { Ok(true) }
#     async fn may_reach(&self, _: Area, _: laravel_rust_mcp_access::Reach<'_>) -> laravel::Result<bool> { Ok(true) }
# }
# fn my_tools() -> Vec<std::sync::Arc<dyn laravel_rust_mcp_access::Tool<User>>> { Vec::new() }
use laravel_rust_monitor::mcp::MonitorHolder;

impl MonitorHolder for User {
    type Viewer = User;

    fn monitor_viewer(&self) -> Option<&User> {
        Some(self)
    }
}

# fn main() {
let mut tools = my_tools();
tools.extend(laravel_rust_monitor::mcp::tools::<User>(Area::Admin));
# }
```

## Example 7 – Checks from outside

```rust,no_run
# laravel::Application::configure().with_routing(|routing, _| {
routing.api(|route| {
    route.get("/health", laravel_rust_monitor::http::health);
});
// MonitorServiceProvider::<User>::new().ignore_route("/api/health")
# });
```
