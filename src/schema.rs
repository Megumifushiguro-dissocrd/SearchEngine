//! `neel-search schema` — JSON Schemas (draft-07 style) for every response
//! type the engine produces. AI-generated integrations can validate their
//! outputs against these instead of guessing field names (download.md R2).

use serde_json::{json, Value};

pub const NAMES: [&str; 10] = [
    "search-response",
    "page",
    "turbo-report",
    "research-digest",
    "shard-plan",
    "shard-merge",
    "watch-report",
    "stats",
    "error",
    "rules",
];

fn draft(title: &str, props: Value, required: &[&str]) -> Value {
    // Every operational response carries a rule_code (NEELRC — 1299 =
    // working); advertise it so validators never flag it as unexpected.
    let mut props = props;
    if let Some(map) = props.as_object_mut() {
        map.entry("rule_code".to_string()).or_insert(json!({
            "type": "integer",
            "description": "NEELRC rule code — 1299 = working; full table: rulecode.md",
        }));
    }
    json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "title": title,
        "type": "object",
        "required": required,
        "properties": props,
    })
}

const RESULT_ITEM: &str = r#"{"type":"object","required":["title","url","snippet","engine"],"properties":{"title":{"type":"string"},"url":{"type":"string"},"snippet":{"type":"string"},"engine":{"type":"string"}}}"#;
const PROVIDERS_OBJ: &str = r#"{"type":"object","additionalProperties":{"type":"object","required":["status"],"properties":{"status":{"enum":["ok","empty","error"]},"count":{"type":"integer"},"error":{"type":["string","null"]}}}}"#;

/// One schema by name; `None` for unknown names.
pub fn schema(name: &str) -> Option<Value> {
    let v = match name {
        "search-response" => draft(
            "NeelSearchEngine search response",
            json!({
                "query": {"type": "string"},
                "count": {"type": "integer"},
                "results": {"type": "array", "items": serde_json::from_str::<Value>(RESULT_ITEM).unwrap()},
                "providers": serde_json::from_str::<Value>(PROVIDERS_OBJ).unwrap(),
                "answer": {"type": ["object", "null"], "properties": {"text": {"type": "string"}, "provider": {"type": "string"}}},
                "instant": {"type": ["object", "null"]},
                "elapsed_s": {"type": "number"},
                "shard": {"type": "string"},
            }),
            &["query", "count", "results", "providers"],
        ),
        "page" => draft(
            "NeelSearchEngine page content",
            json!({
                "url": {"type": "string", "description": "final URL after redirects"},
                "title": {"type": "string"},
                "text": {"type": "string"},
                "truncated": {"type": "boolean"},
            }),
            &["url", "title", "text", "truncated"],
        ),
        "turbo-report" => draft(
            "neel-turbo/v1 report",
            json!({
                "schema": {"const": "neel-turbo/v1"},
                "mode": {"const": "turbo"},
                "queries_requested": {"type": "integer"},
                "queries_run": {"type": "integer"},
                "skipped_empty": {"type": "integer"},
                "threads": {"type": "integer"},
                "limit_per_query": {"type": "integer"},
                "wall_seconds": {"type": "number"},
                "throughput_qps": {"type": ["number", "null"]},
                "queries_ok": {"type": "integer"},
                "queries_empty": {"type": "integer"},
                "queries_error": {"type": "integer"},
                "results_total": {"type": "integer"},
                "unique_results": {"type": "integer"},
                "latency_s": {"type": "object"},
                "providers": {"type": "object"},
                "ranked_top": {"type": "array", "items": {"type": "object", "required": ["url", "hits"], "properties": {"url": {"type": "string"}, "title": {"type": "string"}, "hits": {"type": "integer"}, "engines": {"type": "array"}, "queries": {"type": "array"}, "snippet": {"type": "string"}}}},
                "per_query": {"type": "array"},
            }),
            &[
                "schema",
                "queries_run",
                "wall_seconds",
                "ranked_top",
                "per_query",
            ],
        ),
        "research-digest" => draft(
            "neel-research/v1 digest",
            json!({
                "schema": {"const": "neel-research/v1"},
                "topic": {"type": "string"},
                "pages": {"type": "integer"},
                "chars": {"type": "integer"},
                "count": {"type": "integer"},
                "sources": {"type": "array", "items": {"type": "object", "required": ["n", "title", "url", "engine", "snippet"], "properties": {"n": {"type": "integer"}, "title": {"type": "string"}, "url": {"type": "string"}, "engine": {"type": "string"}, "snippet": {"type": "string"}, "page": {"type": ["object", "null"]}}}},
                "stats": {"type": "object", "required": ["wall_seconds", "pages_ok", "pages_failed"]},
            }),
            &["schema", "topic", "count", "sources", "stats"],
        ),
        "shard-plan" => draft(
            "MultiShard plan preview",
            json!({
                "op": {"const": "plan"},
                "queries_run": {"type": "integer"},
                "skipped_empty": {"type": "integer"},
                "sharding": {},
                "shard_pool": {"type": "array", "items": {"type": "string"}},
                "capacity_per_shard": {"type": "integer"},
                "wave_limit": {"type": "integer"},
                "waves": {"type": "array", "items": {"type": "object", "required": ["wave", "count", "assignments"], "properties": {"wave": {"type": "integer"}, "count": {"type": "integer"}, "assignments": {"type": "array", "items": {"type": "object", "required": ["index", "query", "shard"], "properties": {"index": {"type": "integer"}, "query": {"type": "string"}, "shard": {"type": "string"}, "shard_id": {"type": "integer"}}}}}}},
                "note": {"type": "string"},
            }),
            &["queries_run", "shard_pool", "waves"],
        ),
        "shard-merge" => draft(
            "MultiShard search_many(merge=True) report",
            json!({
                "queries": {"type": "array", "items": {"type": "string"}},
                "count": {"type": "integer"},
                "results": {"type": "array", "items": {"type": "object", "required": ["url"], "properties": {"url": {"type": "string"}, "title": {"type": "string"}, "shard": {"type": "string"}, "engine": {"type": "string"}, "snippet": {"type": "string"}}}},
                "search_count": {"type": "integer"},
                "shard_counts": {"type": "object", "additionalProperties": {"type": "integer"}},
                "shards_used": {"type": "array", "items": {"type": "string"}},
                "errors": {"type": "array", "items": {"type": "string"}},
                "providers": {"type": "object"},
            }),
            &["count", "results", "search_count", "shard_counts", "errors"],
        ),
        "watch-report" => draft(
            "neel-watch/v1 report",
            json!({
                "schema": {"const": "neel-watch/v1"},
                "query": {"type": "string"},
                "interval_s": {"type": "integer"},
                "polls_requested": {"type": "integer"},
                "polls_run": {"type": "integer"},
                "first_count": {"type": "integer"},
                "latest_count": {"type": "integer"},
                "total_added": {"type": "integer"},
                "total_removed": {"type": "integer"},
                "per_poll": {"type": "array", "items": {"type": "object", "required": ["poll", "ts", "count", "ok"], "properties": {"poll": {"type": "integer"}, "ts": {"type": "integer"}, "count": {"type": "integer"}, "added": {"type": "integer"}, "removed": {"type": "integer"}, "ok": {"type": "boolean"}, "error": {"type": ["string", "null"]}}}},
                "providers_last": {"type": "object"},
            }),
            &["schema", "query", "polls_run", "per_poll"],
        ),
        "stats" => draft(
            "/stats endpoint",
            json!({
                "ai_enabled": {"type": "boolean"},
                "requests": {"type": "integer"},
                "searches": {"type": "integer"},
                "cache_hits": {"type": "integer"},
                "disk_hits": {"type": "integer"},
                "flight_coalesced": {"type": "integer"},
                "uptime_seconds": {"type": "integer"},
                "version": {"type": "string"},
                "providers": {"type": "object"},
                "breakers": {"type": "object"},
            }),
            &["requests", "searches", "cache_hits", "version"],
        ),
        "error" => draft(
            "error envelope (CLI stderr / JSON APIs)",
            json!({
                "error": {"type": "string", "description": "honest failure text; never fabricated success"},
                "detail": {"type": "string", "description": "optional underlying error detail"},
            }),
            &["error"],
        ),
        "rules" => draft(
            "GET /rules + `neel-search rules` (NEELRC table)",
            json!({
                "rule_codes": {"type": "array", "items": {"type": "object", "required": ["code", "meaning", "http", "color"], "properties": {"code": {"type": "integer"}, "meaning": {"type": "string"}, "http": {"type": "integer"}, "color": {"enum": ["blue", "yellow", "red"]}}}},
            }),
            &["rule_codes"],
        ),
        _ => return None,
    };
    Some(v)
}

/// `{name: schema}` for every known schema.
pub fn all() -> Value {
    let mut map = serde_json::Map::new();
    for n in NAMES {
        if let Some(s) = schema(n) {
            map.insert((*n).to_string(), s);
        }
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_has_a_wellformed_schema() {
        for n in NAMES {
            let s = schema(n).unwrap_or_else(|| panic!("missing schema {n}"));
            assert_eq!(s["type"], json!("object"), "{n}");
            assert!(s["$schema"].as_str().unwrap().contains("draft-07"), "{n}");
            assert!(s["title"].is_string(), "{n}");
            assert!(s["properties"].is_object(), "{n}");
            assert!(s["required"].is_array(), "{n}");
        }
    }

    #[test]
    fn unknown_names_are_none() {
        assert!(schema("nope").is_none());
        assert!(schema("").is_none());
    }

    #[test]
    fn all_contains_every_name() {
        let a = all();
        for n in NAMES {
            assert!(a[n].is_object(), "all() missing {n}");
        }
        assert_eq!(a.as_object().unwrap().len(), NAMES.len());
    }
}
