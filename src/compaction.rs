//! Once an hour is well over, its ten-minute time buckets of every process become one row for each route and job,
//! with their histograms merged: a week's report then reads an hour's row instead of six buckets of each process.
//! The last full hour and the current one stay at ten minutes.

use std::collections::BTreeMap;

use laravel::db::{self, FromRow, col, values};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::histogram::Histogram;

/// The `instance` of a compacted hour, which belongs to no single process.
const COMPACTED: Uuid = Uuid::nil();
const HOUR: i64 = 3600;

/// One stored time bucket, as compacting reads it.
#[derive(Debug, FromRow)]
struct Bucket {
    kind: String,
    name: String,
    count: i64,
    failures: i64,
    slow: i64,
    total_us: i64,
    max_us: i64,
    histogram: String,
}

/// Compacts every hour that ended more than an hour ago and still has buckets of single processes, the oldest first,
/// each in a transaction of its own. Returns how many buckets went into compacted rows.
pub(crate) async fn compact_closed_hours() -> laravel::Result<u64> {
    let until = Timestamp::from_second(start_of_hour(laravel::now().timestamp()) - HOUR)?;
    let mut compacted = 0;
    while let Some(oldest) = db::table("monitor_timings")
        .filter(col("instance").ne(COMPACTED) & col("bucket").lt(until))
        .min::<Timestamp>("bucket")
        .await?
    {
        compacted += compact_hour(start_of_hour(oldest)).await?;
    }
    Ok(compacted)
}

/// Replaces the hour's rows, those of single processes and a compacted row from before, by one row for each route
/// and job.
async fn compact_hour(hour: i64) -> laravel::Result<u64> {
    let (start, end) = (Timestamp::from_second(hour)?, Timestamp::from_second(hour + HOUR)?);
    db::transaction(async |_| {
        let in_hour = || db::table("monitor_timings").filter(col("bucket").ge(start) & col("bucket").lt(end));
        let buckets: Vec<Bucket> = in_hour()
            .select([
                "kind",
                "name",
                "count",
                "failures",
                "slow",
                "total_us",
                "max_us",
                "histogram",
            ])
            .lock_for_update()
            .get()
            .await?;
        in_hour().delete().await?;

        let mut hour_of: BTreeMap<(String, String), Totals> = BTreeMap::new();
        for bucket in &buckets {
            hour_of
                .entry((bucket.kind.clone(), bucket.name.clone()))
                .or_default()
                .add(bucket);
        }
        let rows: Vec<db::Values> = hour_of
            .into_iter()
            .map(|((kind, name), totals)| {
                values! {
                    kind: kind,
                    name: name,
                    bucket: start,
                    instance: COMPACTED,
                    count: totals.count,
                    failures: totals.failures,
                    slow: totals.slow,
                    total_us: totals.total_us,
                    max_us: totals.max_us,
                    histogram: totals.histogram.encode(),
                }
            })
            .collect();
        for chunk in rows.chunks(500) {
            db::table("monitor_timings").insert(chunk.to_vec()).await?;
        }
        Ok(u64::try_from(buckets.len()).unwrap_or_default())
    })
    .await
}

/// A route's or job's buckets in one hour, added up.
#[derive(Default)]
struct Totals {
    count: i64,
    failures: i64,
    slow: i64,
    total_us: i64,
    max_us: i64,
    histogram: Histogram,
}

impl Totals {
    fn add(&mut self, bucket: &Bucket) {
        self.count += bucket.count;
        self.failures += bucket.failures;
        self.slow += bucket.slow;
        self.total_us += bucket.total_us;
        self.max_us = self.max_us.max(bucket.max_us);
        self.histogram.merge(&Histogram::decode(&bucket.histogram));
    }
}

fn start_of_hour(at: Timestamp) -> i64 {
    at.as_second().div_euclid(HOUR) * HOUR
}
