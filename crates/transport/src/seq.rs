//! Wrapping 32-bit wire counters -> monotonic 64-bit counters.

#[derive(Debug, Clone, Default)]
pub struct Unwrapper {
    last: Option<u64>,
}

impl Unwrapper {
    /// Extend `v` to 64 bits choosing the value closest to the last one seen.
    pub fn unwrap(&mut self, v: u32) -> u64 {
        let out = match self.last {
            None => v as u64,
            Some(last) => {
                let delta = v.wrapping_sub(last as u32) as i32 as i64;
                (last as i64 + delta).max(0) as u64
            }
        };
        if self.last.is_none_or(|l| out > l) {
            self.last = Some(out);
        }
        out
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_across_boundary() {
        let mut u = Unwrapper::default();
        assert_eq!(u.unwrap(u32::MAX - 1), (u32::MAX - 1) as u64);
        assert_eq!(u.unwrap(u32::MAX), u32::MAX as u64);
        assert_eq!(u.unwrap(0), 1u64 << 32);
        assert_eq!(u.unwrap(5), (1u64 << 32) + 5);
        // Late packet from before the wrap.
        assert_eq!(u.unwrap(u32::MAX), u32::MAX as u64);
    }
}
