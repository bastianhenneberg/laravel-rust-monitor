// The user of `user.rs`, looking at the monitor.
include!("user.rs");

impl laravel_rust_monitor::MonitorViewer for User {
    async fn may_monitor(&self) -> laravel::Result<bool> { Ok(self.is_super_admin) }
    async fn monitor_recipients() -> laravel::Result<Vec<Self>> { Ok(Vec::new()) }
    fn mail_address(&self) -> laravel::mail::Address { laravel::mail::Address::new(&self.email) }
}
