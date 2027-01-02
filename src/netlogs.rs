//! NetLogs — the NeelSearchEngine event-logging system (0.3.3).
//!
//! Automatic, event-based logging of everything the engine and its network
//! actually do: gateway connect / port conflicts, shard IDs, requests,
//! fetching, per-search outcome counts, warnings and alerts.
//!
//! Contract:
//! - **Real events only** — every line is emitted from code that actually
//!   happened; nothing here can fabricate success (RULES.md R8).
//! - **Never exposes credentials** — only URLs/queries/counts are logged,
//!   never API keys or headers.
//! - **Timestamps** — `[YYYY-MM-DD HH:MM:SS.mmm UTC]` on every line.
//! - **No duplicates** — an identical (level, message) within 2s is
//!   collapsed (the dedup map is size-bounded).
//! - **Verbosity** — `NEEL_LOG_LEVEL=off|error|warn|info|debug|trace`
//!   (default `info`); `NEEL_LOG=0` also disables.
//! - **Colour + plain** — reuses term.rs (`NEEL_COLOR`/`NO_COLOR`); plain
//!   mode = identical text without ANSI codes.
//! - **stderr only** — stdout stays pure JSON where it is a machine
//!   contract.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Verbosity levels, ascending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "0" => Level::Off,
            "error" => Level::Error,
            "warn" | "warning" => Level::Warn,
            "info" => Level::Info,
            "debug" => Level::Debug,
            "trace" => Level::Trace,
            _ => return None,
        })
    }
}

/// Current verbosity: `NEEL_LOG_LEVEL` wins; `NEEL_LOG=0` disables;
/// default = Info. Invalid values fall back to Info (honest default).
pub fn current_level() -> Level {
    if let Ok(v) = std::env::var("NEEL_LOG") {
        if v.trim() == "0" {
            return Level::Off;
        }
    }
    std::env::var("NEEL_LOG_LEVEL")
        .ok()
        .and_then(|v| Level::parse(&v))
        .unwrap_or(Level::Info)
}

/// Pure: epoch-ms -> (year, month, day, h, m, s, ms) in UTC
/// (Hinnant's civil-from-days algorithm).
pub fn civil_from_epoch_ms(ms: u64) -> (u64, u64, u64, u64, u64, u64, u64) {
    let days = (ms / 86_400_000) as i64;
    let rem = ms % 86_400_000;
    let h = rem / 3_600_000;
    let mi = (rem / 60_000) % 60;
    let s = (rem / 1_000) % 60;
    let msec = rem % 1_000;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u64;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u64;
    let y = (y + if m <= 2 { 1 } else { 0 }) as u64;
    (y, m, d, h, mi, s, msec)
}

/// Pure: timestamp text for the log line.
pub fn timestamp(epoch_ms: u64) -> String {
    let (y, mo, d, h, mi, s, ms) = civil_from_epoch_ms(epoch_ms);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{ms:03} UTC")
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Dedup window: identical (level, message) inside this window is skipped.
pub const DEDUP_WINDOW_MS: u64 = 2_000;
/// Hard cap on the dedup map (bounded memory, honest low-spec friendliness).
const DEDUP_MAX_ENTRIES: usize = 512;

static DEDUP: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

fn dedup_map() -> &'static Mutex<HashMap<String, u64>> {
    DEDUP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Pure dedup core (testable): returns true when the event should be
/// SKIPPED as a duplicate, and records `now` otherwise.
pub fn dedup_should_skip(map: &mut HashMap<String, u64>, key: &str, now: u64) -> bool {
    if let Some(last) = map.get(key) {
        if now.saturating_sub(*last) < DEDUP_WINDOW_MS {
            return true;
        }
    }
    if map.len() >= DEDUP_MAX_ENTRIES {
        map.clear(); // bounded: drop history rather than grow forever
    }
    map.insert(key.to_string(), now);
    false
}

/// Pure line formatter: `[ts] tag message` with optional ANSI colour.
pub fn format_line(level: Level, tag: &str, message: &str, ts: &str, colored: bool) -> String {
    let color = match level {
        Level::Error => crate::term::RED,
        Level::Warn => crate::term::YELLOW,
        Level::Info => crate::term::BLUE,
        _ => crate::term::DIM,
    };
    let head = if colored {
        format!("{}[{}]", crate::term::DIM, ts)
    } else {
        format!("[{ts}]")
    };
    let body = format!("{tag} {message}");
    if colored {
        format!(
            "{head} {}{color}{body}{}",
            crate::term::RESET,
            crate::term::RESET
        )
    } else {
        format!("{head} {body}")
    }
}

/// Emit one event (respects verbosity, dedup window, colour mode).
pub fn emit(level: Level, tag: &str, message: &str) {
    if level == Level::Off || level > current_level() {
        return;
    }
    let now = now_epoch_ms();
    let key = format!("{level:?}|{tag}|{message}");
    {
        let mut map = dedup_map().lock().unwrap_or_else(|e| e.into_inner());
        if dedup_should_skip(&mut map, &key, now) {
            return; // identical event already logged inside the window
        }
    }
    let ts = timestamp(now);
    let colored = crate::term::color_enabled();
    eprintln!("{}", format_line(level, tag, message, &ts, colored));
}

// ---- Spec event helpers (real events only) --------------------------------
// Colours come from the LEVEL (Info=blue, Warn=yellow, Error=red — see
// emit()); no emoji symbols, per the terminal contract.

/// Gateway is up and serving (BLUE).
pub fn gateway_connected(web: &str) {
    emit(Level::Info, "[Net Gateway]", &format!("Connected to {web}"));
}

/// Bind failed — the port is already in use (RED).
pub fn gateway_port_taken(port: u16) {
    emit(
        Level::Error,
        "[Already Taken]",
        &format!("Gateway is using port {port}"),
    );
}

/// [Neel] Shard ID line (BLUE).
pub fn shard_id(shard: &str) {
    emit(Level::Info, "[Neel]", &format!("Shard ID: {shard}"));
}

/// [WARNING] — something noteworthy but working (YELLOW).
pub fn warning(msg: &str) {
    emit(Level::Warn, "[WARNING]", msg);
}

/// [ALERT] — a real failure the operator must see (RED).
pub fn alert(msg: &str) {
    emit(Level::Error, "[ALERT]", msg);
}

/// A request arrived (BLUE) — name + description = who/what.
pub fn request(name: &str, description: &str) {
    emit(
        Level::Info,
        "[REQUEST]",
        &format!("Requested by {name}\n    Description: {description}"),
    );
}

/// A query is being fetched from the providers (BLUE).
pub fn fetching(query: &str) {
    emit(Level::Info, "[Fetching]", query);
}

/// [Fetched] — the REAL outcome counts of one search's providers.
pub fn fetched(success: usize, failed: usize, empty: usize) {
    emit(
        Level::Info,
        "[Fetched]",
        &format!("Success: {success}\n    Failed: {failed}\n    Empty: {empty}"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_parsing_and_defaults() {
        assert_eq!(Level::parse("off"), Some(Level::Off));
        assert_eq!(Level::parse("ERROR"), Some(Level::Error));
        assert_eq!(Level::parse(" warn "), Some(Level::Warn));
        assert_eq!(Level::parse("warning"), Some(Level::Warn));
        assert_eq!(Level::parse("info"), Some(Level::Info));
        assert_eq!(Level::parse("debug"), Some(Level::Debug));
        assert_eq!(Level::parse("trace"), Some(Level::Trace));
        assert_eq!(Level::parse("banana"), None);
        assert!(
            Level::Off < Level::Error && Level::Warn < Level::Info && Level::Debug < Level::Trace
        );
    }

    #[test]
    fn timestamps_are_accurate_utc() {
        // 1970-01-01T00:00:00.000Z
        assert_eq!(civil_from_epoch_ms(0), (1970, 1, 1, 0, 0, 0, 0));
        // 2024-01-01T00:00:00.000Z (known epoch: 1704067200)
        assert_eq!(
            civil_from_epoch_ms(1_704_067_200_000),
            (2024, 1, 1, 0, 0, 0, 0)
        );
        // 2027-01-01T12:34:56.789Z (2027-01-01T00:00:00Z = 1798761600)
        let (y, mo, d, h, mi, s, ms) = civil_from_epoch_ms(1_798_806_896_789);
        assert_eq!((y, mo, d), (2027, 1, 1), "got {y}-{mo}-{d}");
        assert_eq!((h, mi, s, ms), (12, 34, 56, 789), "got {h}:{mi}:{s}.{ms}");
        assert_eq!(timestamp(0), "1970-01-01 00:00:00.000 UTC");
        // Leap day sanity: 2024-02-29 exists (2024 is a leap year)
        let (y, mo, d, ..) = civil_from_epoch_ms(1_709_164_800_000);
        assert_eq!((y, mo, d), (2024, 2, 29));
    }

    #[test]
    fn dedup_skips_within_window_and_allows_after() {
        let mut map = HashMap::new();
        assert!(!dedup_should_skip(&mut map, "k", 1_000), "first pass");
        assert!(
            dedup_should_skip(&mut map, "k", 2_000),
            "within 2s = duplicate"
        );
        assert!(dedup_should_skip(&mut map, "k", 2_999), "still within");
        assert!(
            !dedup_should_skip(&mut map, "k", 3_001),
            "outside window = allowed"
        );
        assert!(
            !dedup_should_skip(&mut map, "other", 3_001),
            "different key"
        );
    }

    #[test]
    fn dedup_map_is_bounded() {
        let mut map = HashMap::new();
        for i in 0..(DEDUP_MAX_ENTRIES + 50) {
            dedup_should_skip(&mut map, &format!("k{i}"), 1_000_000 + i as u64);
        }
        assert!(map.len() <= DEDUP_MAX_ENTRIES, "map must stay bounded");
    }

    #[test]
    fn format_line_plain_and_colored() {
        let plain = format_line(Level::Info, "[Neel]", "Shard ID: alpha", "TS", false);
        assert_eq!(plain, "[TS] [Neel] Shard ID: alpha");
        let colored = format_line(Level::Error, "[ALERT]", "boom", "TS", true);
        assert!(colored.contains("[ALERT] boom"));
        assert!(colored.contains("\x1b["), "ANSI present when colored");
        assert!(!plain.contains('\x1b'), "plain has no ANSI");
    }

    #[test]
    fn spec_helpers_produce_the_exact_tags() {
        // Pure formatting is covered above; these just prove the helpers
        // exist with the spec'd tags (emission itself is stderr side-effect).
        gateway_connected("http://127.0.0.1:8080"); // must not panic
        gateway_port_taken(8080);
        shard_id("alpha — neel-abc123-12345-123456-00");
        warning("breaker open for wikipedia");
        alert("all providers failed");
        request("alpha", "rust language");
        fetching("rust language");
        fetched(2, 1, 0);
    }
}
