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

    pub(crate) fn merge(&mut self, other: &Histogram) {
        for (bucket, count) in &other.buckets {
            *self.buckets.entry(*bucket).or_default() += count;
        }
    }

    pub(crate) fn count(&self) -> u64 {
        self.buckets.values().sum()
    }

    /// The duration below which `quantile` (0.0 to 1.0) of the values fall, as the geometric middle of its bucket.
    pub(crate) fn percentile(&self, quantile: f64) -> Option<Duration> {
        let count = self.count();
        if count == 0 {
            return None;
        }
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a rank among at most 2^53 values, clamped to 1..=count"
        )]
        let rank = ((quantile.clamp(0.0, 1.0) * count as f64).ceil() as u64).clamp(1, count);
        let mut seen = 0;
        self.buckets.iter().find_map(|(bucket, bucket_count)| {
            seen += bucket_count;
            (seen >= rank).then(|| middle_of(*bucket))
        })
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

    /// Reads [`encode`](Self::encode)'s form; pairs that don't parse are left out.
    pub(crate) fn decode(text: &str) -> Self {
        let buckets = text
            .split(',')
            .filter_map(|pair| {
                let (bucket, count) = pair.split_once(':')?;
                Some((bucket.parse().ok()?, count.parse().ok()?))
            })
            .collect();
        Self { buckets }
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

fn middle_of(bucket: i32) -> Duration {
    let exponent = (f64::from(bucket) + 0.5) / SCALE_FACTOR;
    Duration::from_secs_f64(exponent.exp2() / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(millis: &[u64]) -> Histogram {
        let mut histogram = Histogram::default();
        for value in millis {
            histogram.record(Duration::from_millis(*value));
        }
        histogram
    }

    fn assert_close(actual: Option<Duration>, expected_millis: f64) {
        let actual = actual.unwrap().as_secs_f64() * 1000.0;
        let error = (actual - expected_millis).abs() / expected_millis;
        assert!(error < 0.045, "{actual} ms is {error:.3} off {expected_millis} ms");
    }

    #[test]
    fn percentiles_stay_within_the_bucket_error() {
        let values: Vec<u64> = (1..=1000).collect();
        let histogram = of(&values);

        assert_eq!(histogram.count(), 1000);
        assert_close(histogram.percentile(0.5), 500.0);
        assert_close(histogram.percentile(0.95), 950.0);
        assert_close(histogram.percentile(0.99), 990.0);
        assert_close(histogram.percentile(1.0), 1000.0);
    }

    #[test]
    fn histograms_merge_bucket_by_bucket() {
        let mut first = of(&[10, 20, 30]);
        first.merge(&of(&[20, 4000]));

        assert_eq!(first, of(&[10, 20, 20, 30, 4000]));
    }

    #[test]
    fn the_stored_form_reads_back() {
        let histogram = of(&[0, 1, 7, 7, 250, 90_000, 500_000]);

        assert_eq!(Histogram::decode(&histogram.encode()), histogram);
        assert_eq!(Histogram::decode(""), Histogram::default());
        assert_eq!(Histogram::decode("x:1,3:y,5:2"), Histogram::decode("5:2"));
    }

    #[test]
    fn an_empty_histogram_has_no_percentile() {
        assert_eq!(Histogram::default().percentile(0.5), None);
    }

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
