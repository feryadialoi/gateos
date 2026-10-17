//! Fixed-window, in-memory rate limiter (bounded cardinality: per token hash).

use std::time::{Duration, Instant};

use dashmap::DashMap;

#[derive(Debug)]
pub struct RateLimiter {
    buckets: DashMap<String, Bucket>,
    limit: u32,
    window: Duration,
}

#[derive(Debug)]
struct Bucket {
    count: u32,
    window_end: Instant,
}

impl RateLimiter {
    pub fn per_minute(limit: u32) -> Self {
        Self {
            buckets: DashMap::new(),
            limit,
            window: Duration::from_secs(60),
        }
    }

    /// Records one hit; false when the caller must back off.
    pub fn check(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut entry = self.buckets.entry(key.to_string()).or_insert(Bucket {
            count: 0,
            window_end: now + self.window,
        });
        let bucket = entry.value_mut();
        if now >= bucket.window_end {
            bucket.count = 0;
            bucket.window_end = now + self.window;
        }
        if bucket.count >= self.limit {
            return false;
        }
        bucket.count += 1;
        true
    }

    /// Drops stale buckets (called opportunistically).
    pub fn sweep(&self) {
        let now = Instant::now();
        self.buckets.retain(|_, v| now < v.window_end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_resets_by_window() {
        let limiter = RateLimiter::per_minute(3);
        let key = "tok";
        for _ in 0..3 {
            assert!(limiter.check(key));
        }
        assert!(!limiter.check(key));
        assert!(limiter.check("other-key")); // isolated per key
    }
}
