use laravel::db::{AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("monitor_issues", |table| {
            table.id();
            table.enumeration("kind", ["request", "job", "task"]);
            table.char("fingerprint").length(64).unique();
            table.string("exception_type");
            table.string("code_location").nullable();
            table.string("message").length(250);
            table.string("method").length(10).nullable();
            table.string("origin");
            table.big_integer("occurrences");
            table.timestamp("first_seen_at");
            table.timestamp("last_seen_at");
            table.timestamp("resolved_at").nullable();
            table.foreign_id("resolved_by").nullable();
            table.timestamp("notified_at").nullable();
            table.timestamp("returned_at").nullable();
            // The list: open ones, the latest first.
            table.index(["resolved_at", "last_seen_at"]);
            table.check(
                "monitor_issues_resolved_by_check",
                col("resolved_by").is_null() | col("resolved_at").is_not_null(),
            );
        })
        .await?;

    tx.schema()
        .create("monitor_issue_counts", |table| {
            table.foreign_id("issue_id").references("monitor_issues").cascade_on_delete();
            table.timestamp("hour");
            table.big_integer("count");
            table.primary(["issue_id", "hour"]);
            table.index("hour");
        })
        .await?;

    tx.schema()
        .create("monitor_timings", |table| {
            table.enumeration("kind", ["request", "job"]);
            table.string("name");
            table.timestamp("bucket");
            table.uuid("instance");
            table.big_integer("count");
            table.big_integer("failures");
            table.big_integer("slow");
            table.big_integer("total_us");
            table.big_integer("max_us");
            table.text("histogram");
            table.primary(["kind", "name", "bucket", "instance"]);
            table.index("bucket");
        })
        .await?;

    tx.schema()
        .create("monitor_queries", |table| {
            table.char("fingerprint").length(64);
            table.timestamp("bucket");
            table.uuid("instance");
            table.string("connection");
            table.text("sql");
            table.string("code_location");
            table.big_integer("count");
            table.big_integer("total_us");
            table.big_integer("max_us");
            table.primary(["fingerprint", "bucket", "instance"]);
            table.index("bucket");
        })
        .await
}
