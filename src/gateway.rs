//! Gateway startup sequence — Discord-bot-style boot logs, honestly measured.
//!
//! The classic Discord-bot boot prints "Connecting to gateway... / We have
//! identified a shard... / Connected to gateway... / ------ running ------".
//! NeelSearchEngine does the same, but every line is a REAL measurement:
//! each provider gets a tiny one-shot probe at boot (cheap, no search cost)
//! and we print its honest status + latency. Nothing here fabricates a
//! "connected" — a failed probe prints FAILED and the provider is simply
//! re-tried on the first real search.
//!
//! Probes can be skipped entirely with `NEEL_GATEWAY_PROBE=0` (slow
//! devices / offline boots): the sequence then says so instead of guessing.

use std::time::{Duration, Instant};

/// One provider's boot-probe result (real measurement or honest skip).
#[derive(Debug, Clone)]
pub struct ProviderProbe {
    pub name: &'static str,
    pub ok: bool,
    pub latency_ms: u64,
    pub detail: String,
}

/// Cheap probe targets: each provider's real entry point with the SMALLEST
/// honest request (no search queries — just "is the gateway there").
fn probe_url(name: &str) -> Option<&'static str> {
    match name {
        "duckduckgo-lite" => Some("https://lite.duckduckgo.com/"),
        "bing-rss" => Some("https://www.bing.com/"),
        "wikipedia" => {
            Some("https://en.wikipedia.org/w/api.php?action=query&meta=siteinfo&format=json")
        }
        _ => None,
    }
}

/// Are boot probes enabled? `NEEL_GATEWAY_PROBE=0` disables (default on).
/// Pure over the env value so tests need no env mutation.
pub fn probe_enabled_from(v: Option<String>) -> bool {
    match v {
        Some(s) => s.trim() != "0",
        None => true,
    }
}

pub fn probe_enabled() -> bool {
    probe_enabled_from(std::env::var("NEEL_GATEWAY_PROBE").ok())
}

/// Probe ONE provider with a short-timeout agent (probes must never stall
/// the boot for the full 25s request timeout). 3s cap, honest result.
pub fn probe_provider(name: &'static str) -> ProviderProbe {
    let Some(url) = probe_url(name) else {
        return ProviderProbe {
            name,
            ok: false,
            latency_ms: 0,
            detail: "no probe target (unknown provider)".into(),
        };
    };
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(3))
        .timeout_connect(Duration::from_secs(3))
        .redirects(3)
        .user_agent(crate::search::USER_AGENT)
        .build();
    let t0 = Instant::now();
    match agent.get(url).call() {
        Ok(resp) => {
            let ms = t0.elapsed().as_millis() as u64;
            let code = resp.status();
            // Drain a little so the connection actually completes.
            let _ = resp.into_string();
            ProviderProbe {
                name,
                ok: code < 400,
                latency_ms: ms,
                detail: format!("HTTP {code}"),
            }
        }
        Err(e) => ProviderProbe {
            name,
            ok: false,
            latency_ms: t0.elapsed().as_millis() as u64,
            detail: format!("{e}"),
        },
    }
}

/// Hard cap on how long boot waits for probes (seconds). DNS resolution
/// hangs are NOT covered by ureq's request timeout, so the wait is bounded
/// here instead: past the cap, unreported probes get an honest
/// "timed out (not measured)" line and boot proceeds. Detached probe
/// threads finish (or die) on their own; `process::exit` never waits.
pub const PROBE_WAIT_CAP_SECS: u64 = 4;

/// Probe all known providers IN PARALLEL with a BOUNDED wait — boot can
/// never stall, however sick the network is.
pub fn probe_all() -> Vec<ProviderProbe> {
    let names: Vec<&'static str> = crate::breaker::PROVIDERS.to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    for name in names.clone() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let p = probe_provider(name);
            let _ = tx.send(p);
        });
    }
    drop(tx); // only the probe threads hold senders now
    let deadline = Instant::now() + Duration::from_secs(PROBE_WAIT_CAP_SECS);
    let mut got: Vec<ProviderProbe> = Vec::with_capacity(names.len());
    for _ in 0..names.len() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(p) => got.push(p),
            Err(_) => break, // cap reached — the rest get honest timeouts
        }
    }
    // Stable order + honest fill for anything that didn't report in time.
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        match got.iter().find(|p| p.name == name) {
            Some(p) => out.push(p.clone()),
            None => out.push(ProviderProbe {
                name,
                ok: false,
                latency_ms: 0,
                detail: format!(
                    "timed out ({}s boot cap — network/DNS slow; NOT measured)",
                    PROBE_WAIT_CAP_SECS
                ),
            }),
        }
    }
    out
}

/// Pure: pad a provider name into the aligned log column (`duckduckgo-lite ....`).
fn pad_name(name: &str) -> String {
    let mut s = name.to_string();
    while s.len() < 18 {
        s.push('.');
    }
    s.push(' ');
    s
}

/// The full boot sequence as (line, color) pairs — colours per the terminal
/// contract (BLUE fine / YELLOW caution / RED error), NO emoji symbols.
/// `colored` wraps each line in ANSI when true (term.rs controls on/off).
pub fn boot_lines_colored(
    version: &str,
    probes: &[ProviderProbe],
    cache_note: &str,
    breaker_note: &str,
    addr: &str,
    colored: bool,
) -> Vec<String> {
    let paint = |color: &str, text: String| crate::term::paint(colored, color, &text);
    let blue = crate::term::BLUE;
    let yellow = crate::term::YELLOW;
    let red = crate::term::RED;
    let mut lines = vec![
        paint(
            blue,
            "[Net Gateway] ─────────────────────────────────────────────".into(),
        ),
        paint(
            blue,
            format!("[Net Gateway] NeelSearchEngine Gateway v{version} starting..."),
        ),
        paint(
            blue,
            "[Net Gateway] Connecting to search providers...".into(),
        ),
    ];
    if probes.is_empty() {
        lines.push(paint(
            yellow,
            "[Net Gateway] Provider probes skipped (NEEL_GATEWAY_PROBE=0) — \
             providers will be tried on the first real search"
                .into(),
        ));
    }
    for p in probes {
        if p.ok {
            lines.push(paint(
                blue,
                format!(
                    "[Net Gateway]   {} connected ({}ms) — {}",
                    pad_name(p.name),
                    p.latency_ms,
                    p.detail
                ),
            ));
        } else {
            lines.push(paint(
                red,
                format!(
                    "[Net Gateway]   {} FAILED ({}ms) — {} (retried on first search)",
                    pad_name(p.name),
                    p.latency_ms,
                    p.detail
                ),
            ));
        }
    }
    lines.push(paint(
        blue,
        "[Net Gateway] Shard routes ready: /{shard_id}/search/v1?q=... and /{shard_id}".into(),
    ));
    lines.push(paint(blue, format!("[Net Gateway] Cache: {cache_note}")));
    lines.push(paint(
        blue,
        format!("[Net Gateway] Breakers: {breaker_note}"),
    ));
    lines.push(paint(
        blue,
        format!("[Net Gateway] Listening on http://{addr}"),
    ));
    lines.push(paint(
        blue,
        "[Net Gateway] ------ Gateway is ready ------".into(),
    ));
    lines
}

/// Pure text form (colored=false) — the same lines without ANSI codes.
pub fn boot_lines(
    version: &str,
    probes: &[ProviderProbe],
    cache_note: &str,
    breaker_note: &str,
    addr: &str,
) -> Vec<String> {
    boot_lines_colored(version, probes, cache_note, breaker_note, addr, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(name: &'static str, ok: bool, ms: u64) -> ProviderProbe {
        ProviderProbe {
            name,
            ok,
            latency_ms: ms,
            detail: if ok {
                "HTTP 200".into()
            } else {
                "timed out".into()
            },
        }
    }

    #[test]
    fn boot_sequence_is_complete_and_honest() {
        let probes = vec![
            probe("duckduckgo-lite", true, 412),
            probe("bing-rss", true, 189),
            probe("wikipedia", false, 3000),
        ];
        let lines = boot_lines("0.4.0", &probes, "memory+disk", "3/30s", "127.0.0.1:8080");
        let joined = lines.join("\n");
        assert!(joined.contains("Gateway v0.4.0 starting"), "version line");
        assert!(
            joined.contains("Connecting to search providers"),
            "connect line"
        );
        assert!(
            joined.contains("duckduckgo-lite .... connected (412ms)"),
            "ddg line: {joined}"
        );
        assert!(joined.contains("FAILED (3000ms)"), "failed probe is honest");
        assert!(
            joined.contains("retried on first search"),
            "retry path stated"
        );
        assert!(joined.contains("Shard routes ready"), "shard routes line");
        assert!(
            joined.contains("Listening on http://127.0.0.1:8080"),
            "addr line"
        );
        assert!(
            joined.ends_with("------ Gateway is ready ------\n")
                || joined.ends_with("------ Gateway is ready ------"),
            "closing line"
        );
    }

    #[test]
    fn empty_probes_says_skipped_not_fake_connected() {
        let lines = boot_lines("0.4.0", &[], "c", "b", "addr");
        let joined = lines.join("\n");
        assert!(joined.contains("probes skipped"), "must admit skipping");
        assert!(!joined.contains("connected ("), "no fabricated connects");
    }

    #[test]
    fn colored_mode_uses_ansi_not_emoji() {
        let probes = vec![
            probe("bing-rss", true, 100),
            probe("wikipedia", false, 3000),
        ];
        let colored = boot_lines_colored("0.4.0", &probes, "c", "b", "addr", true);
        let joined = colored.join("\n");
        assert!(joined.contains("\x1b[1;34m"), "blue ANSI present");
        assert!(
            joined.contains("\x1b[1;31m"),
            "red ANSI for the FAILED probe"
        );
        assert!(
            !joined.contains('🟦') && !joined.contains('🔴') && !joined.contains('🟡'),
            "no emoji symbols"
        );
        // Plain mode is the same text without ANSI.
        let plain = boot_lines("0.4.0", &probes, "c", "b", "addr");
        for (c, p) in colored.iter().zip(plain.iter()) {
            assert_eq!(
                c.replace("\x1b[1;34m", "")
                    .replace("\x1b[1;31m", "")
                    .replace("\x1b[1;33m", "")
                    .replace("\x1b[0m", ""),
                *p
            );
        }
    }

    #[test]
    fn probe_enabled_default_on_zero_off() {
        assert!(probe_enabled_from(None));
        assert!(probe_enabled_from(Some("1".into())));
        assert!(probe_enabled_from(Some("always".into())));
        assert!(!probe_enabled_from(Some("0".into())));
        assert!(!probe_enabled_from(Some(" 0 ".into())), "trimmed");
    }

    #[test]
    fn pad_name_is_stable() {
        assert_eq!(pad_name("bing-rss"), "bing-rss........... ");
        assert!(pad_name("a-very-long-provider-name-xyz").starts_with("a-very-long"));
    }

    #[test]
    fn probe_targets_cover_all_providers() {
        for p in crate::breaker::PROVIDERS {
            assert!(probe_url(p).is_some(), "missing probe target for {p}");
        }
        assert!(probe_url("nope").is_none());
    }
}
