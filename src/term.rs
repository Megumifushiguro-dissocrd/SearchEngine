//! Terminal colors for the NeelSearchEngine CLI — visible, not decorative.
//!
//! The contract (from the user):
//! - **BLUE**  — the code is fine / working (rule code 1299 class)
//! - **YELLOW** — there is something wrong with the DEVICE (rule 6001 class)
//! - **RED**   — the code or the engine got an error
//!
//! When colors are on/off (`color_enabled`):
//! - `NEEL_COLOR=always` / `NEEL_COLOR=never` wins over everything;
//! - `NO_COLOR` (any non-empty value) disables — the no-color.org standard;
//! - auto mode (default): colorize when `TERM` is set and not `dumb`
//!   (Termux and normal terminals: yes; bare CI pipes: no — keeps CI logs
//!   clean with zero config).
//!
//! Pure functions take their environment as a closure so tests need no
//! env mutation.

pub const RESET: &str = "\x1b[0m";
pub const BLUE: &str = "\x1b[1;34m";
pub const YELLOW: &str = "\x1b[1;33m";
pub const RED: &str = "\x1b[1;31m";
pub const GREEN: &str = "\x1b[1;32m";
pub const DIM: &str = "\x1b[2m";

/// Decide whether to colorize, from three env inputs (pure, testable).
pub fn enabled_from(
    neel_color: Option<String>,
    no_color: Option<String>,
    term: Option<String>,
) -> bool {
    match neel_color.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("always") => return true,
        Some("never") => return false,
        _ => {}
    }
    if no_color.map(|v| !v.trim().is_empty()).unwrap_or(false) {
        return false;
    }
    match term.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None => false,
        Some("") | Some("dumb") => false,
        Some(_) => true,
    }
}

/// Current process's color decision (reads the real environment once).
pub fn color_enabled() -> bool {
    enabled_from(
        std::env::var("NEEL_COLOR").ok(),
        std::env::var("NO_COLOR").ok(),
        std::env::var("TERM").ok(),
    )
}

/// Wrap `text` in an ANSI color when colors are enabled; identity else.
pub fn paint(enabled: bool, color: &str, text: &str) -> String {
    if enabled {
        format!("{color}{text}{RESET}")
    } else {
        text.to_string()
    }
}

/// Blue: fine / working.
pub fn ok(text: &str) -> String {
    paint(color_enabled(), BLUE, text)
}

/// Yellow: device problem.
pub fn warn(text: &str) -> String {
    paint(color_enabled(), YELLOW, text)
}

/// Red: error.
pub fn err(text: &str) -> String {
    paint(color_enabled(), RED, text)
}

/// Dim: secondary/hint text.
pub fn dim(text: &str) -> String {
    paint(color_enabled(), DIM, text)
}

/// Paint a rule code with its class color (blue/yellow/red).
pub fn rule_code(code: u32) -> String {
    let cls = crate::rulecode::color_class(code);
    let color = match cls {
        "blue" => BLUE,
        "yellow" => YELLOW,
        _ => RED,
    };
    paint(color_enabled(), color, &format!("rule_code {code}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_modes_win() {
        assert!(enabled_from(Some("always".into()), Some("1".into()), None));
        assert!(!enabled_from(
            Some("never".into()),
            None,
            Some("xterm".into())
        ));
        assert!(
            enabled_from(Some("ALWAYS".into()), None, None),
            "case-insensitive"
        );
    }

    #[test]
    fn no_color_disables_in_auto() {
        assert!(!enabled_from(
            None,
            Some("1".into()),
            Some("xterm-256color".into())
        ));
        assert!(
            enabled_from(None, Some("  ".into()), Some("xterm".into())),
            "blank NO_COLOR ignored"
        );
        assert!(enabled_from(None, None, Some("xterm".into())));
    }

    #[test]
    fn auto_follows_term() {
        assert!(
            enabled_from(None, None, Some("xterm-256color".into())),
            "Termux-like"
        );
        assert!(!enabled_from(None, None, None), "bare CI pipe: no TERM");
        assert!(!enabled_from(None, None, Some("dumb".into())));
        assert!(!enabled_from(None, None, Some("".into())));
    }

    #[test]
    fn paint_is_identity_when_disabled() {
        assert_eq!(paint(false, BLUE, "hi"), "hi");
        assert_eq!(paint(true, BLUE, "hi"), format!("{BLUE}hi{RESET}"));
    }

    #[test]
    fn rule_code_painting_uses_class() {
        // With colors off (no env guarantee in tests) it must at least
        // contain the code; with the pure paint fn the class mapping is
        // covered by rulecode tests.
        let s = rule_code(1299);
        assert!(s.contains("1299"));
        let s2 = rule_code(6001);
        assert!(s2.contains("6001"));
    }
}
