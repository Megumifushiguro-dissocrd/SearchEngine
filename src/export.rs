//! Export query history + disk cache as JSON / CSV / Markdown.
//!
//! `neel-search export history [--format json|csv|md] [--limit N] [--grep PAT]`
//! `neel-search export cache [--format json|csv|md]`
//!
//! Pure formatters (testable without touching the real stores) + thin IO
//! wrappers. Everything exported is REAL recorded data — nothing invented.

use serde_json::Value;

/// RFC 4180 CSV field quoting: wrap in quotes when the field contains a
/// comma, quote, CR or LF; double embedded quotes.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Pure: history records -> CSV text (header + rows, newest-first as given).
pub fn history_csv(records: &[Value]) -> String {
    let mut out = String::from("ts,kind,query,count,top_count,providers\n");
    for r in records {
        let ts = r["ts"].as_u64().unwrap_or(0);
        let kind = r["kind"].as_str().unwrap_or("");
        let query = r["query"].as_str().unwrap_or("");
        let count = r["count"].as_u64().unwrap_or(0);
        let top = r["top"].as_array().map(|a| a.len()).unwrap_or(0);
        let providers = r["providers"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .unwrap_or_default();
        out.push_str(&format!(
            "{ts},{}, {},{count},{top},{}\n",
            csv_field(kind),
            csv_field(query),
            csv_field(&providers)
        ));
    }
    out
}

/// Pure: history records -> Markdown table.
pub fn history_md(records: &[Value]) -> String {
    let mut out = String::from("| time | kind | query | count | providers |\n");
    out.push_str("|---|---|---|---|---|\n");
    for r in records {
        let ts = r["ts"].as_u64().unwrap_or(0);
        let when = if ts > 0 {
            crate::netlogs::timestamp(ts.saturating_mul(1000))
        } else {
            "-".into()
        };
        let kind = r["kind"].as_str().unwrap_or("-");
        let query = r["query"].as_str().unwrap_or("-").replace('|', "\\|");
        let count = r["count"].as_u64().unwrap_or(0);
        let providers = r["providers"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "-".into());
        out.push_str(&format!(
            "| {when} | {kind} | {query} | {count} | {providers} |\n"
        ));
    }
    out
}

/// Pure: history records -> pretty JSON.
pub fn history_json(records: &[Value]) -> String {
    serde_json::to_string_pretty(&Value::Array(records.to_vec())).unwrap_or_else(|_| "[]".into())
}

/// Parse the disk-cache JSONL text into entry summaries (pure, testable):
/// {key, ts, size_bytes, age_s, summary}. Corrupt lines skipped (the store
/// tolerates them by design).
pub fn cache_entries(text: &str, now: u64) -> Vec<Value> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            let key = v["key"].as_str().unwrap_or("?");
            let ts = v["ts"].as_u64().unwrap_or(0);
            let value = v["value"].clone();
            // SearchResponse-shaped values carry query+count — summarise.
            let summary = match (value.get("query"), value.get("count")) {
                (Some(q), Some(c)) => format!("{}: {} results", q.as_str().unwrap_or("?"), c),
                _ => format!("{} bytes", value.to_string().len()),
            };
            out.push(serde_json::json!({
                "key": key,
                "ts": ts,
                "age_s": now.saturating_sub(ts),
                "size_bytes": line.len(),
                "summary": summary,
            }));
        }
    }
    out
}

/// Pure: cache entries -> CSV.
pub fn cache_csv(entries: &[Value]) -> String {
    let mut out = String::from("key,ts,age_s,size_bytes,summary\n");
    for e in entries {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            csv_field(e["key"].as_str().unwrap_or("")),
            e["ts"].as_u64().unwrap_or(0),
            e["age_s"].as_u64().unwrap_or(0),
            e["size_bytes"].as_u64().unwrap_or(0),
            csv_field(e["summary"].as_str().unwrap_or("")),
        ));
    }
    out
}

/// Pure: cache entries -> Markdown table.
pub fn cache_md(entries: &[Value]) -> String {
    let mut out = String::from("| key | age | size | summary |\n|---|---|---|---|\n");
    for e in entries {
        let key = e["key"].as_str().unwrap_or("-");
        let key = if key.len() > 40 {
            format!("{}…", &key[..39])
        } else {
            key.to_string()
        };
        out.push_str(&format!(
            "| {} | {}s | {} B | {} |\n",
            key.replace('|', "\\|"),
            e["age_s"].as_u64().unwrap_or(0),
            e["size_bytes"].as_u64().unwrap_or(0),
            e["summary"].as_str().unwrap_or("-").replace('|', "\\|"),
        ));
    }
    out
}

/// Format a list of records/entries into the requested format.
pub fn format_records(kind: &str, format: &str, records: &[Value]) -> Result<String, String> {
    match (kind, format) {
        ("history", "json") => Ok(history_json(records)),
        ("history", "csv") => Ok(history_csv(records)),
        ("history", "md") | ("history", "markdown") => Ok(history_md(records)),
        ("cache", "json") => Ok(
            serde_json::to_string_pretty(&Value::Array(records.to_vec()))
                .unwrap_or_else(|_| "[]".into()),
        ),
        ("cache", "csv") => Ok(cache_csv(records)),
        ("cache", "md") | ("cache", "markdown") => Ok(cache_md(records)),
        _ => Err(format!(
            "unknown export kind/format: {kind}/{format} (try history|cache with json|csv|md)"
        )),
    }
}

/// IO wrapper: export the real history store.
pub fn export_history(format: &str, limit: usize, grep: Option<&str>) -> Result<String, String> {
    let records = crate::history::load_at(&crate::history::path(), limit, grep);
    format_records("history", format, &records)
}

/// IO wrapper: export the real disk cache store.
pub fn export_cache(format: &str) -> Result<String, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let text = std::fs::read_to_string(crate::diskcache::path()).unwrap_or_default();
    let entries = cache_entries(&text, now);
    format_records("cache", format, &entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_quoting_is_rfc4180() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("line\nbreak"), "\"line\nbreak\"");
    }

    #[test]
    fn history_csv_and_md_render_records() {
        let recs = vec![json!({
            "ts": 1700000000u64, "kind": "search", "query": "rust, \"lang\"",
            "count": 5, "top": ["u1", "u2"], "providers": ["bing-rss", "wikipedia"],
        })];
        let csv = history_csv(&recs);
        assert!(csv.starts_with("ts,kind,query,count,top_count,providers\n"));
        assert!(
            csv.contains("\"rust, \"\"lang\"\"\""),
            "quoted query: {csv}"
        );
        assert!(csv.contains("bing-rss|wikipedia"));
        let md = history_md(&recs);
        assert!(md.contains("| time | kind | query | count | providers |"));
        assert!(
            md.contains("rust, \\\"lang\\\""),
            "pipe-escaped query: {md}"
        );
    }

    #[test]
    fn cache_entries_parse_summarise_and_skip_corrupt() {
        let text = concat!(
            r#"{"ts":1000,"key":"0|0|rust","value":{"query":"rust","count":7}}"#,
            "\n",
            "corrupt line{{\n",
            r#"{"ts":2000,"key":"x","value":{"blob":"y"}}"#,
            "\n",
        );
        let entries = cache_entries(text, 3000);
        assert_eq!(entries.len(), 2, "corrupt line skipped");
        assert_eq!(entries[0]["summary"], json!("rust: 7 results"));
        assert_eq!(entries[0]["age_s"], json!(2000));
        assert!(entries[1]["summary"].as_str().unwrap().ends_with("bytes"));
        let csv = cache_csv(&entries);
        assert!(csv.starts_with("key,ts,age_s,size_bytes,summary\n"));
        let md = cache_md(&entries);
        assert!(md.contains("| key | age | size | summary |"));
    }

    #[test]
    fn unknown_format_is_honest_error() {
        let e = format_records("history", "xml", &[]).unwrap_err();
        assert!(e.contains("unknown export kind/format"), "{e}");
        assert!(format_records("cache", "csv", &[]).is_ok());
    }
}
