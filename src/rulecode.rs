//! NeelSearchEngine Rule Codes (NEELRC) — one number per outcome.
//!
//! Every working response carries `"rule_code": 1299`. Every failure
//! carries its own code so humans, logs and AI agents can tell AT A GLANCE
//! what happened without reading prose:
//!
//! - **1299 WORKING** — the operation completed; the results are real.
//! - **4xxx** — not working, input/routing problem (HTTP 400/404 class).
//! - **5xxx** — not working, upstream/engine problem (HTTP 500/502 class).
//! - **6xxx** — working, but the DEVICE needs attention (yellow class).
//!
//! Full table + philosophy: `rulecode.md` (also `neel-search rules` and
//! `GET /rules`).

/// Working — operation completed successfully (HTTP 200 class).
pub const WORKING: u32 = 1299;
/// Not working — missing or invalid request parameter (HTTP 400).
pub const BAD_REQUEST: u32 = 4000;
/// Not working — empty query/topic (HTTP 400).
pub const EMPTY_QUERY: u32 = 4001;
/// Not working — target website is gone: DNS failure or connection
/// refused. Human message: "The server might be transferred or the server
/// might be stopped" (HTTP 404).
pub const TARGET_GONE: u32 = 4004;
/// Not working — unknown route or schema name (HTTP 404).
pub const NOT_FOUND: u32 = 4040;
/// Not working — all search providers failed (HTTP 502).
pub const PROVIDERS_FAILED: u32 = 5020;
/// Not working — page fetch failed for a non-terminal reason
/// (timeout, TLS, content type...) (HTTP 502).
pub const FETCH_FAILED: u32 = 5001;
/// Not working — LLM call failed (KittenBridge) (HTTP 200 with ok:false).
pub const LLM_FAILED: u32 = 5002;
/// Not working — internal engine error (HTTP 500).
pub const INTERNAL: u32 = 5000;
/// Working, but the device needs attention (e.g. low available memory) —
/// HTTP 200 class; shown in YELLOW in the terminal.
pub const DEVICE_LOW_MEMORY: u32 = 6001;

/// Every code in declaration order with (meaning, HTTP class, terminal
/// color class). Powers `neel-search rules`, `GET /rules` and the schemas.
pub fn table() -> Vec<(u32, &'static str, u16, &'static str)> {
    vec![
        (WORKING, "working — operation completed; results are real", 200, "blue"),
        (BAD_REQUEST, "not working — missing or invalid request parameter", 400, "red"),
        (EMPTY_QUERY, "not working — empty query/topic", 400, "red"),
        (TARGET_GONE, "not working — target website gone (DNS/refused): the server might be transferred or the server might be stopped", 404, "red"),
        (NOT_FOUND, "not working — unknown route or schema name", 404, "red"),
        (FETCH_FAILED, "not working — page fetch failed (timeout/TLS/content)", 502, "red"),
        (INTERNAL, "not working — internal engine error", 500, "red"),
        (LLM_FAILED, "not working — LLM call failed (KittenBridge)", 200, "red"),
        (PROVIDERS_FAILED, "not working — all search providers failed", 502, "red"),
        (DEVICE_LOW_MEMORY, "working, but the device needs attention (low available memory)", 200, "yellow"),
    ]
}

/// serde default helper: old disk-cache entries predate `rule_code` —
/// they deserialize as WORKING (they were successful when cached).
pub fn default_working() -> u32 {
    WORKING
}

/// Short description of one code; unknown codes get an honest note.
pub fn describe(code: u32) -> String {
    table()
        .into_iter()
        .find(|(c, ..)| *c == code)
        .map(|(_, m, _, _)| m.to_string())
        .unwrap_or_else(|| format!("unknown rule code {code}"))
}

/// The terminal color class for a code (blue/yellow/red — see term.rs).
pub fn color_class(code: u32) -> &'static str {
    table()
        .into_iter()
        .find(|(c, ..)| *c == code)
        .map(|(_, _, _, cls)| cls)
        .unwrap_or("red")
}

/// Is this code a failure (anything that is not WORKING)?
pub fn is_failure(code: u32) -> bool {
    code != WORKING
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_is_1299() {
        assert_eq!(
            WORKING, 1299,
            "the user-facing contract: working prints 1299"
        );
        assert!(!is_failure(WORKING));
    }

    #[test]
    fn every_code_is_unique_and_classified() {
        let t = table();
        let mut seen: Vec<u32> = t.iter().map(|(c, ..)| *c).collect();
        let n = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), n, "codes must be unique");
        for (code, meaning, http, cls) in &t {
            assert!(!meaning.is_empty());
            assert!(matches!(http, 200 | 400 | 404 | 500 | 502), "http {http}");
            assert!(matches!(*cls, "blue" | "yellow" | "red"));
            assert_eq!(is_failure(*code), *code != WORKING);
        }
    }

    #[test]
    fn describe_known_and_unknown() {
        assert!(describe(WORKING).contains("working"));
        assert!(describe(TARGET_GONE).to_lowercase().contains("transferred"));
        assert!(describe(999_999).contains("unknown rule code"));
    }

    #[test]
    fn color_classes_match_the_terminal_contract() {
        assert_eq!(color_class(WORKING), "blue");
        assert_eq!(color_class(DEVICE_LOW_MEMORY), "yellow");
        assert_eq!(color_class(BAD_REQUEST), "red");
        assert_eq!(color_class(TARGET_GONE), "red");
        assert_eq!(color_class(PROVIDERS_FAILED), "red");
    }
}
