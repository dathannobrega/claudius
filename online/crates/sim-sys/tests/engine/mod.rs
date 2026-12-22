use claudius_sim_sys::Sim;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce(&mut Sim) + Send>;

/// The engine has one city per process and stays in one thread: the tests take turns.
pub fn with_engine(test: impl FnOnce(&mut Sim) + Send + 'static) {
    static ENGINE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let engine = ENGINE.get_or_init(|| {
        let (sender, jobs) = channel::<Job>();
        std::thread::spawn(move || {
            let dir = std::env::temp_dir().join(format!("claudius-engine-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("temporary folder");
            let mut sim = Sim::init(&dir).expect("engine");
            jobs.into_iter().for_each(|job| job(&mut sim));
        });
        Mutex::new(sender)
    });
    let (sender, result) = channel();
    let job: Job = Box::new(move |sim| {
        let _ = sender.send(catch_unwind(AssertUnwindSafe(|| test(sim))));
    });
    engine.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send(job).expect("engine");
    if let Err(panic) = result.recv().expect("engine") {
        resume_unwind(panic);
    }
}
