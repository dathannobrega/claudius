use crate::config::SimulationConfig;
use std::time::{Duration, Instant};

/// Which tick should be running now. Follows real time without drift; after a stall it catches up at a limited speed, and
/// what is too much to catch up is given up.
pub struct Clock {
    rate: f64,
    origin: Instant,
    origin_tick: u32,
    max_per_turn: u32,
    max_debt: u32,
}

/// What a turn covers.
#[derive(Debug, PartialEq, Eq)]
pub struct Advance {
    pub until: u32,
    /// Ticks of real time that will never be simulated.
    pub dropped: u32,
}

impl Clock {
    /// At the normal speed `pace` is 1.
    pub fn new(config: &SimulationConfig, pace: f64, tick: u32, now: Instant) -> Clock {
        let rate = config.ticks_per_second * pace;
        Clock {
            rate,
            origin: now,
            origin_tick: tick,
            max_per_turn: (rate * config.turn.as_secs_f64() * config.catch_up_speed).ceil().max(1.0) as u32,
            max_debt: (rate * config.catch_up_limit.as_secs_f64()).ceil() as u32,
        }
    }

    /// `None` if no tick is due since `last`.
    pub fn advance(&mut self, last: u32, now: Instant) -> Option<Advance> {
        let elapsed = now.saturating_duration_since(self.origin).as_secs_f64() * self.rate;
        let target = self.origin_tick + elapsed as u32;
        let debt = target.checked_sub(last).filter(|&debt| debt > 0)?;
        let until = last + debt.min(self.max_per_turn);
        let dropped = (target - until).saturating_sub(self.max_debt);
        // only the origin moves, so the fraction of a tick is not lost
        self.origin += Duration::from_secs_f64(f64::from(dropped) / self.rate);
        Some(Advance { until, dropped })
    }

    /// The moment in which a tick should have been simulated.
    pub fn due(&self, tick: u32) -> Instant {
        self.origin + Duration::from_secs_f64(f64::from(tick.saturating_sub(self.origin_tick)) / self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(now: Instant) -> Clock {
        Clock::new(&SimulationConfig::default(), 1.0, 1000, now)
    }

    #[test]
    fn goes_slowly_when_nobody_is_there() {
        let start = Instant::now();
        let mut clock = Clock::new(&SimulationConfig::default(), 0.1, 1000, start);
        assert_eq!(clock.advance(1000, start + Duration::from_millis(499)), None);
        assert_eq!(clock.advance(1000, start + Duration::from_millis(501)), Some(Advance { until: 1001, dropped: 0 }));
        assert_eq!(clock.advance(1001, start + Duration::from_millis(999)), None);
        assert_eq!(clock.due(1020), start + Duration::from_secs(10));
    }

    #[test]
    fn follows_real_time_without_drift() {
        let start = Instant::now();
        let mut clock = clock(start);
        let mut last = 1000;
        // turns are never on time
        for turn in 1..=6000u64 {
            let now = start + Duration::from_millis(turn * 100 + turn * 7919 % 60);
            if let Some(advance) = clock.advance(last, now) {
                assert!(advance.until > last && advance.until - last <= 6 && advance.dropped == 0);
                last = advance.until;
            }
        }
        assert!((13_000..=13_001).contains(&last), "{last}");
        assert_eq!(clock.due(1020), start + Duration::from_secs(1));
    }

    #[test]
    fn catches_up_little_by_little() {
        let start = Instant::now();
        let mut clock = clock(start);
        // five seconds without turns
        let (mut now, mut last, mut turns) = (start + Duration::from_secs(5), 1000, 0);
        loop {
            let advance = clock.advance(last, now).unwrap();
            assert!(advance.until - last <= 6);
            assert_eq!(advance.dropped, 0);
            last = advance.until;
            turns += 1;
            if last == 1000 + (now - start).as_millis() as u32 / 50 {
                break;
            }
            assert!(turns < 100, "never catches up");
            now += Duration::from_millis(100);
        }
        assert!((25..=26).contains(&turns), "{turns}");
    }

    #[test]
    fn gives_up_a_long_stall() {
        let start = Instant::now();
        let mut clock = clock(start);
        let now = start + Duration::from_secs(3600);
        assert_eq!(clock.advance(1000, now), Some(Advance { until: 1006, dropped: 72_000 - 6 - 200 }));
        // still ten seconds behind
        assert_eq!(clock.advance(1006, now), Some(Advance { until: 1012, dropped: 0 }));
        assert_eq!(clock.advance(1206, now), None);
    }
}
