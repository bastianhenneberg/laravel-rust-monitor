# The README's examples, compiled

The README shows its example as you would write it. Here it has what it needs around it to compile, in lines starting
with `#` that rustdoc hides: `cargo test --doc --all-features` compiles it, and `tests/readme.rs` checks that both
READMEs show the same code, the German one with its comments translated. The guide's examples, in `docs/guide.md`,
are compiled as part of the crate's documentation.

## Example 1 – Quick start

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
