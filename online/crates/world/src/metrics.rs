//! Numbers about the running server, in the text format of Prometheus.

use std::fmt::Write;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

#[derive(Default)]
pub struct Counter(AtomicU64);

impl Counter {
    pub fn inc(&self) {
        self.add(1);
    }

    pub fn add(&self, amount: u64) {
        self.0.fetch_add(amount, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct Gauge(AtomicI64);

impl Gauge {
    pub fn add(&self, amount: i64) {
        self.0.fetch_add(amount, Ordering::Relaxed);
    }

    pub fn set(&self, value: i64) {
        self.0.store(value, Ordering::Relaxed);
    }

    pub fn get(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Upper bounds of the buckets, in microseconds. One more bucket holds the rest.
const BOUNDS: [u64; 24] = [
    100, 250, 500, 1_000, 2_000, 3_000, 5_000, 7_500, 10_000, 15_000, 20_000, 30_000, 50_000, 75_000, 100_000, 150_000,
    200_000, 300_000, 500_000, 750_000, 1_000_000, 2_000_000, 5_000_000, 10_000_000,
];

/// Durations.
#[derive(Default)]
pub struct Histogram {
    buckets: [AtomicU64; BOUNDS.len() + 1],
    sum: AtomicU64,
}

impl Histogram {
    pub fn observe(&self, duration: Duration) {
        let micros = duration.as_micros() as u64;
        let bucket = BOUNDS.partition_point(|&bound| bound < micros);
        self.buckets[bucket].fetch_add(1, Ordering::Relaxed);
        self.sum.fetch_add(micros, Ordering::Relaxed);
    }

    pub fn count(&self) -> u64 {
        self.buckets.iter().map(|bucket| bucket.load(Ordering::Relaxed)).sum()
    }

    /// Upper bound of the bucket where the quantile falls. `None` without observations.
    pub fn quantile(&self, q: f64) -> Option<Duration> {
        let total = self.count();
        let wanted = (total as f64 * q).ceil() as u64;
        let mut seen = 0;
        for (bucket, bound) in self.buckets.iter().zip(BOUNDS.iter().chain([&u64::MAX])) {
            seen += bucket.load(Ordering::Relaxed);
            if total > 0 && seen >= wanted {
                return Some(Duration::from_micros(*bound));
            }
        }
        None
    }

    /// Forgets everything, to measure a period.
    #[cfg(any(test, feature = "testing"))]
    pub fn clear(&self) {
        self.buckets.iter().chain([&self.sum]).for_each(|count| count.store(0, Ordering::Relaxed));
    }

    fn write(&self, out: &mut String, name: &str) {
        let mut total = 0;
        for (bucket, bound) in self.buckets.iter().zip(BOUNDS) {
            total += bucket.load(Ordering::Relaxed);
            let _ = writeln!(out, "{name}_bucket{{le=\"{}\"}} {total}", bound as f64 / 1e6);
        }
        total += self.buckets[BOUNDS.len()].load(Ordering::Relaxed);
        let _ = writeln!(out, "{name}_bucket{{le=\"+Inf\"}} {total}");
        let _ = writeln!(out, "{name}_sum {}", self.sum.load(Ordering::Relaxed) as f64 / 1e6);
        let _ = writeln!(out, "{name}_count {total}");
    }
}

trait Metric {
    const KIND: &'static str;
    fn write_to(&self, out: &mut String, name: &str);
}

impl Metric for Counter {
    const KIND: &'static str = "counter";
    fn write_to(&self, out: &mut String, name: &str) {
        let _ = writeln!(out, "{name} {}", self.get());
    }
}

impl Metric for Gauge {
    const KIND: &'static str = "gauge";
    fn write_to(&self, out: &mut String, name: &str) {
        let _ = writeln!(out, "{name} {}", self.get());
    }
}

impl Metric for Histogram {
    const KIND: &'static str = "histogram";
    fn write_to(&self, out: &mut String, name: &str) {
        self.write(out, name);
    }
}

macro_rules! metrics {
    ($($field:ident: $kind:ident, $help:literal;)*) => {
        #[derive(Default)]
        pub struct Metrics {
            $(#[doc = $help] pub $field: $kind,)*
        }

        impl Metrics {
            pub fn render(&self) -> String {
                let mut out = String::new();
                $(
                    let name = concat!("claudius_", stringify!($field));
                    let _ = writeln!(out, "# HELP {name} {}\n# TYPE {name} {}", $help, <$kind as Metric>::KIND);
                    self.$field.write_to(&mut out, name);
                )*
                out
            }
        }
    };
}

metrics! {
    players_online: Gauge, "Players connected and logged in";
    connections: Gauge, "Open connections, logged in or not";
    logins_total: Counter, "Successful logins";
    logins_refused_total: Counter, "Connections that ended before Welcome";
    peers_too_slow_total: Counter, "Connections closed because the peer did not read";
    peers_misbehaving_total: Counter, "Connections closed because of what the peer sent";
    rate_limited_total: Counter, "Messages refused by a rate limit";

    cities_active: Gauge, "Cities with a worker";
    cities_resting: Gauge, "Those that go on slowly without their governor";
    battles_active: Gauge, "Battles with a worker";
    stages_waiting: Gauge, "Cities that wait for room to wake up";
    stages_failed_total: Counter, "Stages given up after repeated failures";
    worker_starts_total: Counter, "Worker processes started";
    worker_deaths_total: Counter, "Workers that crashed, hung or were killed";
    inputs_quarantined_total: Counter, "Inputs skipped because they crash the simulation";
    inputs_refused_by_simulation_total: Counter, "System inputs that the simulation refused";
    desyncs_total: Counter, "Hashes reported by clients that differ from the server's";
    hashes_matched_total: Counter, "Hashes reported by clients that match the server's";

    ticks_total: Counter, "Ticks simulated";
    ticks_dropped_total: Counter, "Ticks of real time given up after a stall";
    tick_lag_seconds: Histogram, "Delay between the moment a tick is due and the moment its result is known";
    journal_seconds: Histogram, "Time to commit the inputs of a turn";
    snapshot_seconds: Histogram, "Time from asking for a snapshot to having it compressed";
    snapshot_bytes_total: Counter, "Compressed bytes of the snapshots";
    join_seconds: Histogram, "Time from the request of a player to its snapshot being sent";
    recovery_seconds: Histogram, "Time to start a worker and bring it up to date";

    unit_seconds: Histogram, "Duration of the units of the empire that were committed";
    events_total: Counter, "Events of the simulations that had their effects";
    events_failed_total: Counter, "Events given up because their rules always fail";
    effects_waiting: Gauge, "Results of simulations that wait for their effects";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_and_text() {
        let metrics = Metrics::default();
        assert_eq!(metrics.tick_lag_seconds.quantile(0.99), None);
        for i in 1..=100 {
            metrics.tick_lag_seconds.observe(Duration::from_millis(i));
        }
        metrics.tick_lag_seconds.observe(Duration::from_secs(60));
        assert_eq!(metrics.tick_lag_seconds.quantile(0.5), Some(Duration::from_millis(75)));
        assert_eq!(metrics.tick_lag_seconds.quantile(0.9), Some(Duration::from_millis(100)));
        metrics.players_online.add(3);
        let text = metrics.render();
        assert!(text.contains("# TYPE claudius_players_online gauge\nclaudius_players_online 3\n"));
        assert!(text.contains("claudius_tick_lag_seconds_bucket{le=\"0.1\"} 100\n"));
        assert!(text.contains("claudius_tick_lag_seconds_bucket{le=\"+Inf\"} 101\n"));
        assert!(text.contains("claudius_tick_lag_seconds_count 101\n"));
    }
}
