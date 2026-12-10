use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("monitor_heartbeats", |table| {
            table.id();
            table.enumeration("kind", ["scheduler", "queue", "task"]);
            table.char("fingerprint").length(64).unique();
            table.string("name");
            table.text("expression").nullable();
            // The expression before the last change and when it changed: two tasks of one name change it by turns.
            table.text("previous_expression").nullable();
            table.timestamp("expression_changed_at").nullable();
            table.timestamp("shared_name_at").nullable();
            table.timestamp("last_seen_at").nullable();
            table.timestamp("last_ran_at").nullable();
            table.timestamp("sent_at").nullable();
            table.timestamp("due_at").nullable();
            table.timestamp("missed_at").nullable();
            // The mails on its outages within the hour from the first: one that flaps gets no more than a few.
            table.integer("lapse_mails").default(0);
            table.timestamp("lapse_mails_since").nullable();
            // The check every minute: what is due and not yet reported.
            table.index(["missed_at", "due_at"]);
        })
        .await?;
    // The recipients a mail on an outage didn't reach, each tried again later on its own.
    tx.schema()
        .create("monitor_lapse_mails", |table| {
            table.id();
            table.foreign_id("issue_id").references("monitor_issues").cascade_on_delete();
            table.string("address");
            table.integer("retries");
            table.timestamp("retry_at");
            table.unique(["issue_id", "address"]);
            table.index("retry_at");
        })
        .await?;
    // Each minute, each process looks for reports of a sign of life that didn't come that nobody announced yet.
    tx.schema()
        .alter("monitor_issues", |table| {
            table.index(["notified_at", "exception_type"]);
        })
        .await
}
