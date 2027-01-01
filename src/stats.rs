//! Process-wide counters exposed by the `/stats` endpoint.

use std::sync::atomic::AtomicU64;

pub static REQUESTS: AtomicU64 = AtomicU64::new(0);
pub static SEARCHES: AtomicU64 = AtomicU64::new(0);
pub static CACHE_HITS: AtomicU64 = AtomicU64::new(0);
/// Hits served from the persistent disk cache (survives restarts).
pub static DISK_HITS: AtomicU64 = AtomicU64::new(0);
/// Concurrent duplicate queries served by a single in-flight provider run.
pub static FLIGHT_COALESCED: AtomicU64 = AtomicU64::new(0);
