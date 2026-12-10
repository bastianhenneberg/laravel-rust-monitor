use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("monitor_heartbeats", |table| {
            table.id();
            table.enumeration("kind", ["scheduler", "queue", "task"]);
            table.char("fingerprint").length(64).unique();
            table.string("name");
            table.string("expression").length(100).nullable();
            table.timestamp("last_seen_at").nullable();
            table.timestamp("last_ran_at").nullable();
            table.timestamp("sent_at").nullable();
            table.timestamp("due_at").nullable();
            table.timestamp("missed_at").nullable();
            // The check every minute: what is due and not yet reported.
            table.index(["missed_at", "due_at"]);
        })
        .await
}
