const EXACT: u64 = 128;
const SUB_BUCKETS: u64 = 64;
const MAX_VALUE: u64 = 4_294_967_295;
const BUCKETS: usize = 1728;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    counts: Vec<u64>,
    total: u64,
    sum: u64,
    min: u64,
    max: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; BUCKETS],
            total: 0,
            sum: 0,
            min: u64::MAX,
            max: 0,
        }
    }
}

fn index(value: u64) -> usize {
    let value = value.min(MAX_VALUE);
    let slot = if value < EXACT {
        value
    } else {
        let shift = u64::from(63 - value.leading_zeros()) - 6;
        EXACT + (shift - 1) * SUB_BUCKETS + ((value >> shift) - SUB_BUCKETS)
    };
    usize::try_from(slot)
        .unwrap_or(BUCKETS - 1)
        .min(BUCKETS - 1)
}

fn representative(slot: usize) -> u64 {
    let slot = u64::try_from(slot).unwrap_or(0);
    if slot < EXACT {
        return slot;
    }
    let offset = slot - EXACT;
    let shift = offset / SUB_BUCKETS + 1;
    let top = SUB_BUCKETS + offset % SUB_BUCKETS;
    (top << shift) + (1 << shift) / 2
}

impl Histogram {
    pub fn record(&mut self, value: u64) {
        let value = value.min(MAX_VALUE);
        let slot = index(value);
        self.counts[slot] += 1;
        self.total += 1;
        self.sum = self.sum.saturating_add(value);
        self.min = self.min.min(value);
        self.max = self.max.max(value);
    }

    pub fn merge(&mut self, other: &Self) {
        for (mine, theirs) in self.counts.iter_mut().zip(&other.counts) {
            *mine += theirs;
        }
        self.total += other.total;
        self.sum = self.sum.saturating_add(other.sum);
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    pub fn count(&self) -> u64 {
        self.total
    }

    pub fn min(&self) -> u64 {
        if self.total == 0 { 0 } else { self.min }
    }

    pub fn max(&self) -> u64 {
        self.max
    }

    pub fn mean(&self) -> u64 {
        self.sum.checked_div(self.total).unwrap_or(0)
    }

    pub fn quantile_permille(&self, permille: u32) -> u64 {
        if self.total == 0 {
            return 0;
        }
        let rank = (self.total * u64::from(permille.min(1000)))
            .div_ceil(1000)
            .max(1);
        let mut seen = 0;
        for (slot, count) in self.counts.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return representative(slot).clamp(self.min, self.max);
            }
        }
        self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: u64, expected: u64) {
        let slack = expected / 100 + 1;
        assert!(
            actual.abs_diff(expected) <= slack,
            "{actual} is not within 1 % of {expected}"
        );
    }

    #[test]
    fn percentiles_of_a_uniform_distribution_are_within_one_percent() {
        let mut histogram = Histogram::default();
        for value in 1..=100_000 {
            histogram.record(value);
        }
        close(histogram.quantile_permille(500), 50_000);
        close(histogram.quantile_permille(900), 90_000);
        close(histogram.quantile_permille(950), 95_000);
        close(histogram.quantile_permille(990), 99_000);
        assert_eq!((histogram.min(), histogram.max()), (1, 100_000));
        close(histogram.mean(), 50_000);
    }

    #[test]
    fn percentiles_of_a_skewed_distribution_are_within_one_percent() {
        let mut histogram = Histogram::default();
        for _ in 0..990 {
            histogram.record(10_000);
        }
        for _ in 0..10 {
            histogram.record(2_000_000);
        }
        close(histogram.quantile_permille(500), 10_000);
        close(histogram.quantile_permille(990), 10_000);
        close(histogram.quantile_permille(995), 2_000_000);
    }

    #[test]
    fn small_values_are_exact_and_huge_ones_do_not_panic() {
        let mut histogram = Histogram::default();
        histogram.record(0);
        histogram.record(127);
        histogram.record(u64::MAX);
        assert_eq!(histogram.quantile_permille(0), 0);
        assert_eq!(histogram.max(), MAX_VALUE);
        close(histogram.quantile_permille(1000), MAX_VALUE);
        assert_eq!(histogram.count(), 3);
    }

    #[test]
    fn an_empty_histogram_reports_zero_and_merging_adds_up() {
        let mut a = Histogram::default();
        assert_eq!((a.quantile_permille(990), a.min(), a.mean()), (0, 0, 0));
        let mut b = Histogram::default();
        a.record(10);
        b.record(30);
        a.merge(&b);
        assert_eq!((a.count(), a.min(), a.max(), a.mean()), (2, 10, 30, 20));
    }

    #[test]
    fn every_value_lands_in_a_bucket_that_keeps_order() {
        let mut last = 0;
        for value in (0..5_000_000_u64).step_by(7) {
            let slot = index(value);
            assert!(slot >= last && slot < BUCKETS);
            last = slot;
        }
        assert!(index(u64::MAX) < BUCKETS);
    }
}
