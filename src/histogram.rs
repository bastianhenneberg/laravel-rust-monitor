//! Durations as an exponential histogram, the OpenTelemetry metrics data model's `ExponentialHistogram` at scale 3:
//! bucket `i` holds the values in `(base^i, base^(i+1)]` microseconds with `base = 2^(2^-3)`, about 1.09. A
//! percentile read from it is off by at most half a bucket, under 4.5 %, however many values went in, and two
//! histograms add up bucket by bucket, so processes and time buckets merge without keeping single values.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

const SCALE_FACTOR: f64 = 8.0;
/// Bucket 216 ends at 2^27 µs, about 134 s; anything longer counts there.
const LAST_BUCKET: i32 = 216;

/// Counts of durations by bucket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Histogram {
    buckets: BTreeMap<i32, u64>,
}

impl Histogram {
    pub(crate) fn record(&mut self, duration: Duration) {
        *self.buckets.entry(bucket_of(duration)).or_default() += 1;
    }

    /// The compact text form stored in the database: `bucket:count` pairs, comma-separated.
    pub(crate) fn encode(&self) -> String {
        let mut text = String::new();
        for (bucket, count) in &self.buckets {
            if !text.is_empty() {
                text.push(',');
            }
            let _ = write!(text, "{bucket}:{count}");
        }
        text
    }
}

fn bucket_of(duration: Duration) -> i32 {
    #[expect(clippy::cast_precision_loss, reason = "microseconds of a request fit an f64 exactly")]
    let micros = duration.as_micros() as f64;
    if micros <= 1.0 {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "log2 of a u128 times 8 is far below i32::MAX"
    )]
    let bucket = (micros.log2() * SCALE_FACTOR).ceil() as i32 - 1;
    bucket.clamp(0, LAST_BUCKET)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_fall_into_exponential_buckets() {
        let mut histogram = Histogram::default();
        for millis in [0, 1, 1, 250, 90_000, 500_000] {
            histogram.record(Duration::from_millis(millis));
        }

        // 1 ms = 1000 µs lies in (2^(79/8), 2^(80/8)] µs, 250 ms in bucket 143, 90 s in 211; anything past 2^27 µs
        // counts in the last bucket.
        assert_eq!(histogram.encode(), "0:1,79:2,143:1,211:1,216:1");
    }
}
