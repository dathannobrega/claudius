//! A city with and without its governor.
//!
//! For a short time after he leaves nothing changes. Then the simulation is told, so that nothing gets worse in the city, and
//! its time goes slower for some hours. Then it sleeps. The simulation and the row of the city always hear it together.

use super::Stage;
use claudius_protocol::StreamKey;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Presence {
    /// `None` while he is there, and if he did not come since the stage started.
    left_at: Option<Instant>,
    /// What the simulation was told last, if anything, since the stage started.
    told: Option<bool>,
    /// Without him, the city does not sleep until then.
    rests_until: Option<Instant>,
}

impl Presence {
    /// For a stage that starts, see `Journal::governor`.
    pub fn new(was_there: bool, away: Option<f64>, absence_time: Duration, now: Instant) -> Presence {
        // the server stopped, or the city was besieged, while he was there
        let left_at = was_there.then_some(now);
        let left = absence_time.as_secs_f64() - away.unwrap_or(f64::INFINITY);
        let rests_until = (!was_there && left > 0.0).then(|| now + Duration::from_secs_f64(left));
        Presence { left_at, told: None, rests_until }
    }

    /// To be called when a watcher came or left.
    pub fn update(&mut self, is_here: bool, now: Instant) {
        self.left_at = if is_here { None } else { self.left_at.or(Some(now)) };
    }

    fn is_there(&self, is_here: bool, grace: Duration, now: Instant) -> bool {
        is_here || self.left_at.is_some_and(|left_at| now - left_at < grace)
    }

    /// Whether the simulation knows how things are now.
    fn news(&self, is_here: bool, grace: Duration, now: Instant) -> Option<bool> {
        let is_there = self.is_there(is_here, grace, now);
        (self.told != Some(is_there)).then_some(is_there)
    }

    /// The simulation and the database know it.
    pub fn on_told(&mut self, is_there: bool, absence_time: Duration, now: Instant) {
        if is_there {
            self.rests_until = None;
        } else if self.told == Some(true) {
            self.rests_until = Some(now + absence_time);
        }
        self.told = Some(is_there);
    }

    fn is_resting(&self, now: Instant) -> bool {
        self.told == Some(false) && self.rests_until.is_some_and(|until| now < until)
    }
}

impl Stage {
    fn is_watched(&self) -> bool {
        !self.watchers.is_empty() || !self.joining.is_empty()
    }

    /// Something to tell to the city about its governor.
    pub(super) fn news_of_governor(&self, now: Instant) -> Option<bool> {
        match self.id.key {
            StreamKey::City(_) => {
                self.presence.news(self.is_watched(), self.world.config.simulation.idle_grace, now)
            }
            StreamKey::Battle(_) => None,
        }
    }

    /// The city goes on without its governor.
    pub(super) fn is_resting(&self) -> bool {
        !self.is_watched() && self.presence.is_resting(Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRACE: Duration = Duration::from_secs(60);
    const DAY: Duration = Duration::from_secs(86_400);

    #[test]
    fn a_short_absence_is_none() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut presence = Presence::new(false, None, DAY, start);
        // for an errand
        assert_eq!(presence.news(false, GRACE, start), Some(false));
        presence.on_told(false, DAY, start);
        assert_eq!(presence.news(false, GRACE, at(1)), None);
        assert!(!presence.is_resting(at(1)));

        presence.update(true, at(2));
        assert_eq!(presence.news(true, GRACE, at(2)), Some(true));
        presence.on_told(true, DAY, at(2));
        presence.update(false, at(1000));
        presence.update(false, at(1030));
        assert_eq!(presence.news(false, GRACE, at(1059)), None);
        presence.update(true, at(1059));
        presence.update(false, at(2000));
        assert_eq!(presence.news(false, GRACE, at(2061)), Some(false));
        assert!(!presence.is_resting(at(2061)));
        presence.on_told(false, DAY, at(2061));
        assert_eq!(presence.news(false, GRACE, at(2062)), None);
        assert!(presence.is_resting(at(2061 + 86_399)));
        assert!(!presence.is_resting(at(2061 + 86_400)));
    }

    #[test]
    fn goes_on_after_the_server_stopped() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        // he was there: this is when he left
        let mut presence = Presence::new(true, Some(1e6), DAY, start);
        assert_eq!(presence.news(false, GRACE, start), Some(true));
        presence.on_told(true, DAY, start);
        assert_eq!(presence.news(false, GRACE, at(60)), Some(false));
        presence.on_told(false, DAY, at(60));
        assert!(presence.is_resting(at(86_000)));
        // he had left long before
        for (away, rests) in [(80_000.0, true), (86_390.0, false), (1e9, false)] {
            let mut presence = Presence::new(false, Some(away), DAY, start);
            presence.on_told(false, DAY, start);
            assert_eq!(presence.is_resting(at(10)), rests, "{away}");
        }
    }
}
