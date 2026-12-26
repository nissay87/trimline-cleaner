//! Run slow work (folder scans, removals) on a background thread so the window stays responsive.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub struct Job<T: Send + 'static> {
    rx: Option<Receiver<T>>,
    pub result: Option<T>,
    /// True when the worker thread died without sending a result.
    pub crashed: bool,
}

impl<T: Send + 'static> Default for Job<T> {
    fn default() -> Self {
        Job { rx: None, result: None, crashed: false }
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Start `f` on its own thread. Ignored while a previous run is still going.
    pub fn start(&mut self, f: impl FnOnce() -> T + Send + 'static) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.result = None;
        self.crashed = false;
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }

    /// Call once per frame. Returns true when the job just finished.
    pub fn pump(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Ok(v) => {
                self.result = Some(v);
                self.rx = None;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.crashed = true;
                true
            }
        }
    }

    pub fn clear(&mut self) {
        self.result = None;
        self.crashed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait<T: Send + 'static>(j: &mut Job<T>) {
        let end = Instant::now() + Duration::from_secs(5);
        while !j.pump() {
            assert!(Instant::now() < end, "job never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn delivers_a_result() {
        let mut j: Job<u32> = Job::default();
        assert!(!j.busy());
        j.start(|| 7);
        assert!(j.busy());
        wait(&mut j);
        assert_eq!(j.result, Some(7));
        assert!(!j.busy() && !j.crashed);
    }

    #[test]
    fn a_panicking_worker_is_reported_not_fatal() {
        let mut j: Job<u32> = Job::default();
        j.start(|| panic!("boom"));
        wait(&mut j);
        assert!(j.crashed && j.result.is_none());
    }

    #[test]
    fn starting_while_busy_is_ignored_and_a_new_run_clears_the_old_result() {
        let mut j: Job<u32> = Job::default();
        j.start(|| {
            std::thread::sleep(Duration::from_millis(50));
            1
        });
        j.start(|| 2);
        wait(&mut j);
        assert_eq!(j.result, Some(1));
        j.start(|| 3);
        assert!(j.result.is_none());
        wait(&mut j);
        assert_eq!(j.result, Some(3));
    }
}
