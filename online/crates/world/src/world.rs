use crate::config::Config;
use crate::empire::Empire;
use crate::metrics::Metrics;
use crate::rules::Rules;
use deadpool_postgres::Pool;
use tokio::sync::Semaphore;

/// What every part of the server needs.
pub struct World {
    pub config: Config,
    pub empire: Empire,
    pub pool: Pool,
    pub rules: Box<dyn Rules>,
    /// Identity of the simulation of our workers. The clients must have the same one.
    pub sim_build: String,
    /// Starting a worker and bringing it up to date is heavy: only some at a time.
    pub starts: Semaphore,
}

impl World {
    pub fn metrics(&self) -> &Metrics {
        self.empire.metrics()
    }
}
