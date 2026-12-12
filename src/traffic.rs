//! One admission point for nested Canvas requests, including retries.
use super::*;
use std::sync::{Arc, Condvar};

#[derive(Default)]
struct State {
    active: usize,
    pause: Option<Instant>,
    last: Option<Instant>,
    cost: f64,
}

pub(crate) struct Budget {
    state: Mutex<State>,
    ready: Condvar,
    limit: usize,
    spacing: Du,
}

impl Budget {
    pub fn new(limit: usize, spacing: Du) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::default(),
            ready: Condvar::new(),
            limit: limit.clamp(1, 16),
            spacing,
        })
    }
    pub fn enter(&self, local_limit: usize) -> R<Permit<'_>> {
        let mut s = self.state.lock().unwrap();
        let end = Instant::now() + Du::from_secs(12);
        loop {
            let now = Instant::now();
            if now >= end {
                return Err(e(K::Rl, "School request budget is busy. Try again later."));
            }
            if s.pause.is_some_and(|p| p > now) {
                return Err(e(K::Rl, "School request budget paused."));
            }
            let wait = s
                .last
                .map(|p| self.spacing.saturating_sub(now - p))
                .unwrap_or_default();
            if s.active < self.limit.min(local_limit) && wait.is_zero() {
                s.active += 1;
                s.last = Some(now);
                return Ok(Permit(self));
            }
            s = self
                .ready
                .wait_timeout(
                    s,
                    if wait.is_zero() {
                        end - now
                    } else {
                        wait.min(end - now)
                    },
                )
                .unwrap()
                .0;
        }
    }
    pub fn account(&self, cost: f64, retry: Option<u64>) {
        let mut s = self.state.lock().unwrap();
        if cost.is_finite() {
            s.cost += cost.max(0.0)
        }
        if let Some(seconds) = retry {
            s.pause = s.pause.max(Some(
                Instant::now() + Du::from_secs(seconds.clamp(1, 86400)),
            ));
            self.ready.notify_all();
        }
    }
}
pub(crate) struct Permit<'a>(&'a Budget);
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().active -= 1;
        self.0.ready.notify_all();
    }
}
