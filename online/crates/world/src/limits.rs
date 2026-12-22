use crate::config::Rate;
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Instant;

/// Token bucket.
#[derive(Clone, Debug)]
pub struct Bucket {
    rate: Rate,
    tokens: f64,
    updated: Instant,
}

impl Bucket {
    pub fn new(rate: Rate, now: Instant) -> Bucket {
        Bucket { rate, tokens: rate.burst, updated: now }
    }

    /// `false` if it is too soon.
    pub fn take(&mut self, now: Instant) -> bool {
        self.refill(now);
        let enough = self.tokens >= 1.0;
        if enough {
            self.tokens -= 1.0;
        }
        enough
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate.per_second).min(self.rate.burst);
        self.updated = now;
    }

    fn is_full(&mut self, now: Instant) -> bool {
        self.refill(now);
        self.tokens >= self.rate.burst
    }
}

/// One bucket per address. Those that are full again say nothing and are forgotten.
pub struct AddressLimits {
    rate: Rate,
    buckets: HashMap<IpAddr, Bucket>,
    clean_at: usize,
}

impl AddressLimits {
    pub fn new(rate: Rate) -> AddressLimits {
        AddressLimits { rate, buckets: HashMap::new(), clean_at: 1024 }
    }

    pub fn take(&mut self, address: IpAddr, now: Instant) -> bool {
        if self.buckets.len() >= self.clean_at {
            self.buckets.retain(|_, bucket| !bucket.is_full(now));
            self.clean_at = (self.buckets.len() * 2).max(1024);
        }
        self.buckets.entry(network(address)).or_insert_with(|| Bucket::new(self.rate, now)).take(now)
    }
}

/// Whoever has an IPv6 address has a whole /64 of them.
fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => {
            let mut octets = v6.octets();
            octets[8..].fill(0);
            IpAddr::from(octets)
        }
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn bucket_allows_bursts_and_then_the_rate() {
        let start = Instant::now();
        let mut bucket = Bucket::new(Rate { per_second: 2.0, burst: 5.0 }, start);
        assert_eq!((0..10).filter(|_| bucket.take(start)).count(), 5);
        let later = start + Duration::from_secs(1);
        assert_eq!((0..10).filter(|_| bucket.take(later)).count(), 2);
        let much_later = start + Duration::from_secs(100);
        assert_eq!((0..10).filter(|_| bucket.take(much_later)).count(), 5);
    }

    #[test]
    fn addresses_are_separate_and_forgotten() {
        let start = Instant::now();
        let mut limits = AddressLimits::new(Rate { per_second: 1.0, burst: 1.0 });
        let v6 = |low: u16| IpAddr::from([0x2001, 0xdb8, 0, 1, 0, 0, 0, low]);
        assert!(limits.take(v6(1), start));
        assert!(!limits.take(v6(2), start), "same /64");
        assert!(limits.take(IpAddr::from([10, 0, 0, 1]), start));
        assert!(!limits.take("::ffff:10.0.0.1".parse().unwrap(), start), "the same address, mapped");
        for i in 0..5000u32 {
            limits.take(IpAddr::from(i.to_be_bytes()), start + Duration::from_secs(u64::from(i)));
        }
        assert!(limits.buckets.len() <= 1024);
    }
}
