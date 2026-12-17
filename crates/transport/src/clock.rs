//! NTP-style clock offset estimation from Ping/Pong round trips.
//!
//! Keeps the sample with the smallest RTT in a sliding window: the smallest
//! RTT has the least queueing asymmetry, so its offset is the most accurate.

use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub rtt_us: i64,
    /// remote_clock - local_clock
    pub offset_us: i64,
}

#[derive(Debug, Clone)]
pub struct ClockSync {
    window: VecDeque<Sample>,
    cap: usize,
    srtt_us: Option<f64>,
}

impl Default for ClockSync {
    fn default() -> Self {
        Self::new(16)
    }
}

impl ClockSync {
    pub fn new(cap: usize) -> Self {
        Self { window: VecDeque::with_capacity(cap), cap: cap.max(1), srtt_us: None }
    }

    /// `t0` local send, `t1` remote receive/send, `t2` local receive (all us).
    pub fn add(&mut self, t0: u64, t1: u64, t2: u64) -> Option<Sample> {
        if t2 < t0 {
            return None;
        }
        let rtt = (t2 - t0) as i64;
        let offset = t1 as i64 - (t0 as i64 + rtt / 2);
        let s = Sample { rtt_us: rtt, offset_us: offset };
        if self.window.len() == self.cap {
            self.window.pop_front();
        }
        self.window.push_back(s);
        self.srtt_us = Some(match self.srtt_us {
            None => rtt as f64,
            Some(p) => p * 0.875 + rtt as f64 * 0.125,
        });
        Some(s)
    }

    pub fn best(&self) -> Option<Sample> {
        self.window.iter().min_by_key(|s| s.rtt_us).copied()
    }

    /// Smoothed RTT.
    pub fn srtt_us(&self) -> Option<f64> {
        self.srtt_us
    }

    /// Convert a remote timestamp to the local clock.
    pub fn remote_to_local(&self, remote_us: u64) -> Option<u64> {
        self.best().map(|s| (remote_us as i64 - s.offset_us).max(0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_min_rtt_offset() {
        let mut c = ClockSync::new(4);
        // True offset +1000us. Symmetric 10us each way.
        c.add(0, 1010, 20);
        // Asymmetric queueing: 500us up, 10us down.
        c.add(100, 1600, 610);
        let b = c.best().unwrap();
        assert_eq!(b.rtt_us, 20);
        assert_eq!(b.offset_us, 1000);
        assert_eq!(c.remote_to_local(5000), Some(4000));
        assert!(c.add(10, 0, 5).is_none());
    }
}
