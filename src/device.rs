//! Device health peek — feeds the YELLOW class (rule code 6001).
//!
//! Reads available memory from /proc/meminfo (Linux/Termux). Honest by
//! design: when meminfo is missing or unreadable (containers, weird
//! kernels) it returns `None` and the caller says NOTHING instead of
//! guessing. The parser is a pure function over meminfo text so tests
//! need no /proc.

/// Pure: parse MemAvailable + MemTotal (kB) out of meminfo text.
/// Returns (available_pct, Some(available_kb)) when computable.
pub fn meminfo_available_pct(text: &str) -> Option<(u64, u64)> {
    let mut avail: Option<u64> = None;
    let mut total: Option<u64> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail = rest.trim().trim_end_matches(" kB").trim().parse().ok();
        } else if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.trim().trim_end_matches(" kB").trim().parse().ok();
        }
        if avail.is_some() && total.is_some() {
            break;
        }
    }
    let (a, t) = (avail?, total?);
    if t == 0 {
        return None;
    }
    Some(((a.saturating_mul(100)) / t, a))
}

/// Read the real /proc/meminfo; None when unreadable (honest, never guessed).
pub fn mem_available_pct() -> Option<(u64, u64)> {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| meminfo_available_pct(&t))
}

/// Is the device low on memory? Default threshold: available < 10%.
/// (`NEEL_LOW_MEM_PCT` overrides; invalid values fall back to the default.)
pub fn low_memory(threshold_pct: Option<u64>) -> Option<bool> {
    let thr = threshold_pct.unwrap_or_else(|| {
        std::env::var("NEEL_LOW_MEM_PCT")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(10)
    });
    mem_available_pct().map(|(pct, _)| pct < thr)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "MemTotal:        8000000 kB\nMemFree:         1000000 kB\nMemAvailable:    2400000 kB\nBuffers:          200000 kB\n";

    #[test]
    fn parses_available_percent() {
        let (pct, avail) = meminfo_available_pct(SAMPLE).unwrap();
        assert_eq!(avail, 2_400_000);
        assert_eq!(pct, 30, "2.4M/8M = 30%");
    }

    #[test]
    fn low_threshold_flips() {
        let (pct, _) = meminfo_available_pct(SAMPLE).unwrap();
        assert!(!some_low(pct, 10));
        assert!(some_low(pct, 40));
    }

    fn some_low(pct: u64, thr: u64) -> bool {
        pct < thr
    }

    #[test]
    fn missing_or_broken_meminfo_is_none_never_guessed() {
        assert!(meminfo_available_pct("").is_none());
        assert!(meminfo_available_pct("garbage\nno meminfo here\n").is_none());
        assert!(
            meminfo_available_pct("MemTotal: 0 kB\nMemAvailable: 0 kB\n").is_none(),
            "div-by-zero guard"
        );
        assert!(
            meminfo_available_pct("MemTotal: 100 kB\n").is_none(),
            "partial is none"
        );
    }
}
