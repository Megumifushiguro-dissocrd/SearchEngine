//! Single-flight: identical concurrent queries share ONE provider run.
//!
//! While a search for the same normalized query is in flight, duplicate
//! callers wait for its result instead of hitting the providers again —
//! bursty agents (or sharded batches with repeated queries, like 20×
//! "Who is Neel Madanlal") stop burning redundant provider calls and
//! upstream rate limits. The first caller runs the work; the result (or
//! error) is cloned to every waiter; the flight is then removed so later
//! queries start fresh. A panicking compute becomes an honest error —
//! waiters never hang.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

struct SlotState<T: Clone + Send> {
    done: bool,
    result: Option<Result<T, String>>,
}

struct Slot<T: Clone + Send> {
    m: Mutex<SlotState<T>>,
    cv: Condvar,
}

/// Coalescing table keyed by normalized query.
pub struct SingleFlight<T: Clone + Send + 'static> {
    table: Mutex<HashMap<String, Arc<Slot<T>>>>,
}

impl<T: Clone + Send + 'static> Default for SingleFlight<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + Send + 'static> SingleFlight<T> {
    pub fn new() -> Self {
        Self {
            table: Mutex::new(HashMap::new()),
        }
    }

    /// Run `compute` for `key`, coalescing concurrent duplicates. The
    /// compute closure runs at most once per flight; waiters clone its
    /// result. Increments `stats::FLIGHT_COALESCED` per waiter served.
    pub fn run(&self, key: &str, compute: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let owner: Arc<Slot<T>> = {
            let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = table.get(key).cloned() {
                crate::stats::FLIGHT_COALESCED.fetch_add(1, Ordering::Relaxed);
                // Waiter path: block until the owner finishes.
                let mut state = existing.m.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if state.done {
                        let result = state.result.clone().unwrap_or_else(|| {
                            Err("flight vanished before completing".to_string())
                        });
                        return result;
                    }
                    state = existing.cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            } else {
                let slot = Arc::new(Slot {
                    m: Mutex::new(SlotState {
                        done: false,
                        result: None,
                    }),
                    cv: Condvar::new(),
                });
                table.insert(key.to_string(), slot.clone());
                slot
            }
        };

        // Owner path: compute with a panic guard so waiters never hang.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(compute))
            .unwrap_or_else(|_| Err("provider thread panicked".to_string()));

        {
            let mut state = owner.m.lock().unwrap_or_else(|e| e.into_inner());
            state.done = true;
            state.result = Some(outcome.clone());
        }
        owner.cv.notify_all();
        // Remove the flight so later queries start fresh (waiters holding
        // the Arc are unaffected).
        {
            let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
            table.retain(|_, v| !Arc::ptr_eq(v, &owner));
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    fn duplicates_coalesce_to_a_single_compute() {
        let sf = Arc::new(SingleFlight::<u32>::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let sf = Arc::clone(&sf);
            let calls = Arc::clone(&calls);
            handles.push(std::thread::spawn(move || {
                sf.run("shared-key", || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    // 600ms: the flight window must comfortably outlast
                    // thread-spawn skew on loaded CI runners, or a late
                    // starter would open a SECOND (legitimate) flight.
                    std::thread::sleep(Duration::from_millis(600));
                    Ok(42)
                })
            }));
        }
        for h in handles {
            assert_eq!(h.join().unwrap(), Ok(42));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "compute must run once");
    }

    #[test]
    fn distinct_keys_run_separately() {
        let sf = SingleFlight::<u32>::new();
        let a = sf.run("a", || Ok(1));
        let b = sf.run("b", || Ok(2));
        assert_eq!((a, b), (Ok(1), Ok(2)));
    }

    #[test]
    fn errors_propagate_to_waiters() {
        let sf = Arc::new(SingleFlight::<String>::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let sf = Arc::clone(&sf);
            let calls = Arc::clone(&calls);
            handles.push(std::thread::spawn(move || {
                sf.run("k", || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    // 600ms: outlast thread-spawn skew (see the test above).
                    std::thread::sleep(Duration::from_millis(600));
                    Err("providers all failed".to_string())
                })
            }));
        }
        for h in handles {
            let r = h.join().unwrap();
            assert!(r.is_err());
            assert!(r.unwrap_err().contains("providers all failed"));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn panic_becomes_an_error_and_never_hangs() {
        let sf = SingleFlight::<u32>::new();
        let r = sf.run("boom", || panic!("test panic"));
        assert!(r.is_err());
        assert!(r.unwrap_err().contains("panicked"));
        // A later query on the same key works (flight was removed).
        assert_eq!(sf.run("boom", || Ok(7)), Ok(7));
    }

    #[test]
    fn completed_flights_do_not_stick() {
        let sf = SingleFlight::<u32>::new();
        assert_eq!(sf.run("k", || Ok(1)), Ok(1));
        let calls = Arc::new(AtomicUsize::new(0));
        assert_eq!(
            sf.run("k", || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(2)
            }),
            Ok(2)
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "second run is a NEW flight"
        );
    }

    #[test]
    fn coalesced_waiters_are_counted() {
        let before = crate::stats::FLIGHT_COALESCED.load(Ordering::Relaxed);
        let sf = Arc::new(SingleFlight::<u32>::new());
        let mut handles = Vec::new();
        for _ in 0..4 {
            let sf = Arc::clone(&sf);
            handles.push(std::thread::spawn(move || {
                sf.run("counted", || {
                    std::thread::sleep(Duration::from_millis(150));
                    Ok(1)
                })
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        let after = crate::stats::FLIGHT_COALESCED.load(Ordering::Relaxed);
        assert!(after > before, "waiters must increment the counter");
    }
}
