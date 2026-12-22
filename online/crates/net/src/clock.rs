//! What time it is for the server.

use claudius_protocol::Millis;
use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SAMPLES: usize = 8;
/// The clock stands still rather than going back, unless it was wrong by more than this.
const MAX_WAIT: Millis = 3000;

/// Estimates the offset with the answers to our pings. The fastest of the last ones is the most precise.
#[derive(Default)]
pub struct Estimator {
    samples: VecDeque<(Duration, Millis)>,
}

/// Server time minus time since `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offset(Millis);

pub struct Clock {
    start: Instant,
    offset: Offset,
    last: Millis,
}

fn millis(duration: Duration) -> Millis {
    Millis::try_from(duration.as_millis()).unwrap_or(Millis::MAX)
}

impl Estimator {
    pub fn add(&mut self, start: Instant, sent: Instant, received: Instant, server_time: Millis) -> Offset {
        let round_trip = received - sent;
        let middle = (sent - start) + round_trip / 2;
        if self.samples.len() == SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((round_trip, server_time.saturating_sub(millis(middle))));
        let best = self.samples.iter().min_by_key(|(round_trip, _)| *round_trip);
        Offset(best.map_or(0, |&(_, offset)| offset))
    }
}

impl Clock {
    /// Until the server says otherwise, our own time.
    pub fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, millis);
        Clock { start: Instant::now(), offset: Offset(now), last: 0 }
    }

    pub fn start(&self) -> Instant {
        self.start
    }

    pub fn set(&mut self, offset: Offset) {
        self.offset = offset;
    }

    pub fn now(&mut self) -> Millis {
        self.at(Instant::now())
    }

    fn at(&mut self, now: Instant) -> Millis {
        let time = self.offset.0.saturating_add(millis(now - self.start));
        if time >= self.last || self.last.saturating_sub(time) > MAX_WAIT {
            self.last = time;
        }
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusts_the_fastest_answer() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut estimator = Estimator::default();
        // the server is at 1_000_000 when we start. The answer was slow in one direction only: 100 ms of error
        let slow = estimator.add(start, start + ms(1000), start + ms(1220), 1_001_210);
        assert_eq!(slow, Offset(1_000_100));
        let fast = estimator.add(start, start + ms(2000), start + ms(2020), 1_002_010);
        assert_eq!(fast, Offset(1_000_000));
        let slow_again = estimator.add(start, start + ms(3000), start + ms(3500), 1_003_010);
        assert_eq!(slow_again, Offset(1_000_000));
        let absurd = estimator.add(start, start + ms(4000), start + ms(4001), Millis::MIN);
        assert_eq!(absurd, Offset(Millis::MIN));
    }

    #[test]
    fn does_not_go_back_a_little() {
        let mut clock = Clock::new();
        let start = clock.start();
        clock.set(Offset(5000));
        assert_eq!(clock.at(start + Duration::from_millis(100)), 5100);
        clock.set(Offset(4900));
        assert_eq!(clock.at(start + Duration::from_millis(150)), 5100);
        assert_eq!(clock.at(start + Duration::from_millis(300)), 5200);
        clock.set(Offset(0));
        assert_eq!(clock.at(start + Duration::from_millis(300)), 300);
        clock.set(Offset(Millis::MAX));
        assert_eq!(clock.at(start + Duration::from_millis(300)), Millis::MAX);
    }
}
