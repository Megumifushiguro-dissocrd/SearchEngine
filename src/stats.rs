//! Process-wide counters exposed by the `/stats` endpoint.

use std::sync::atomic::AtomicU64;

pub static REQUESTS: AtomicU64 = AtomicU64::new(0);
pub static SEARCHES: AtomicU64 = AtomicU64::new(0);
pub static CACHE_HITS: AtomicU64 = AtomicU64::new(0);
