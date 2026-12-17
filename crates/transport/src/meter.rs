//! Sliding-window rate meters for live stats (FPS, bitrate, loss).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RateMeter {
    window: Duration,
    events: VecDeque<(Instant, u64)>,
    total: u64,
}

impl RateMeter {
    pub fn new(window: Duration) -> Self {
        Self { window, events: VecDeque::new(), total: 0 }
    }

    pub fn record(&mut self, now: Instant, amount: u64) {
        self.events.push_back((now, amount));
        self.total += amount;
        self.expire(now);
    }

    fn expire(&mut self, now: Instant) {
        while let Some(&(t, a)) = self.events.front() {
            if now.duration_since(t) > self.window {
                self.events.pop_front();
                self.total -= a;
            } else {
                break;
            }
        }
    }

    /// Amount per second over the window.
    pub fn rate(&mut self, now: Instant) -> f64 {
        self.expire(now);
        self.total as f64 / self.window.as_secs_f64()
    }

    /// Event count per second over the window.
    pub fn count_rate(&mut self, now: Instant) -> f64 {
        self.expire(now);
        self.events.len() as f64 / self.window.as_secs_f64()
    }
}

/// Exponential moving average.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ewma {
    value: Option<f64>,
}

impl Ewma {
    pub fn update(&mut self, sample: f64, alpha: f64) -> f64 {
        let v = match self.value {
            None => sample,
            Some(p) => p + alpha * (sample - p),
        };
        self.value = Some(v);
        v
    }
    pub fn get(&self) -> Option<f64> {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_over_window() {
        let t0 = Instant::now();
        let mut m = RateMeter::new(Duration::from_secs(1));
        for i in 0..60 {
            m.record(t0 + Duration::from_millis(i * 1000 / 60), 1000);
        }
        let now = t0 + Duration::from_millis(990);
        assert_eq!(m.count_rate(now), 60.0);
        assert_eq!(m.rate(now), 60_000.0);
        assert_eq!(m.count_rate(t0 + Duration::from_secs(5)), 0.0);
    }
}
