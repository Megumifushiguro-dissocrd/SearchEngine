//! HTML rendering for the web UI. Everything is escaped; CSS is inlined
//! so the binary has zero static assets.

// The binary crate imports from the library crate `neel_search`.
use neel_search::search::SearchResult;
use neel_search::util::escape_html;

const CSS: &str = r#"
*{box-sizing:border-box;margin:0;padding:0}
body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;background:linear-gradient(180deg,#000000 0%,#02060f 35%,#071230 70%,#0b1d4a 100%);background-attachment:fixed;color:#e8eaf2;min-height:100vh}
.wrap{max-width:760px;margin:0 auto;padding:24px 16px}
.hero{text-align:center;padding-top:16vh}
h1.logo{font-size:32px;background:linear-gradient(90deg,#4f8dff,#8cc6ff);-webkit-background-clip:text;background-clip:text;color:transparent}
.tag{color:#93a0b8;margin:10px 0 28px}
form.search{display:flex;gap:8px}
input[type=text]{flex:1;padding:14px 16px;border-radius:12px;border:1px solid #1e2c4d;background:#0a1226;color:#fff;font-size:16px;outline:none}
input[type=text]:focus{border-color:#3b82f6;box-shadow:0 0 0 3px rgba(59,130,246,.15)}
button{padding:14px 22px;border-radius:12px;border:none;background:linear-gradient(90deg,#1d4ed8,#3b82f6);color:#fff;font-size:16px;font-weight:600;cursor:pointer}
button:hover{background:linear-gradient(90deg,#2563eb,#60a5fa)}
.bar{display:flex;gap:8px;margin-bottom:22px;align-items:center}
.bar input[type=text]{padding:10px 14px;font-size:15px}
.bar button{padding:10px 16px;font-size:15px}
.brand{font-weight:700;color:#60a5fa;text-decoration:none;white-space:nowrap;font-size:15px}
.ai{background:linear-gradient(135deg,rgba(37,99,235,.14),rgba(14,165,233,.08));border:1px solid rgba(59,130,246,.45);border-radius:14px;padding:18px;margin-bottom:26px}
.ai .label{font-size:12px;letter-spacing:.4px;text-transform:uppercase;color:#7db2ff;margin-bottom:8px}
.ai .text{line-height:1.65;color:#dfe6f2}
.err{background:rgba(255,90,90,.08);border:1px solid rgba(255,90,90,.35);color:#ff9d9d;padding:14px 16px;border-radius:12px;margin-bottom:22px}
.meta{color:#64748b;font-size:13px;margin:6px 0 18px}
.result{margin-bottom:22px}
.result .num{color:#4a5875;font-size:13px;margin-right:6px}
.result .title{color:#7cb3ff;font-size:18px;text-decoration:none;font-weight:600}
.result .title:hover{text-decoration:underline}
.result .url{color:#58c98c;font-size:13px;margin:2px 0;word-break:break-all}
.result .eng{color:#4a5875;font-size:11.5px;margin-left:6px}
.result .snippet{color:#a8b2c6;font-size:14.5px;line-height:1.5}
footer{color:#46536e;font-size:12.5px;text-align:center;margin-top:40px}
.badge{display:inline-block;font-size:12px;color:#79e0b0;border:1px solid rgba(121,224,176,.4);padding:3px 10px;border-radius:999px;margin-top:18px}
"#;

fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>{CSS}</style>
</head>
<body>
{body}
</body>
</html>"#
    )
}

pub fn home_page(ai_on: bool) -> String {
    let badge = if ai_on {
        r#"<div class="badge">✨ AI answers enabled</div>"#
    } else {
        ""
    };
    let body = format!(
        r#"
<main class="wrap hero">
  <h1 class="logo">⚡ NeelSearchEngine</h1>
  <p class="tag">Unlimited scraper-powered search for humans and AI agents.</p>
  <form class="search" action="/search" method="get">
    <input name="q" type="text" placeholder="Ask me anything..." autofocus autocomplete="off">
    <button type="submit">Search</button>
  </form>
  {badge}
  <footer>DuckDuckGo Lite + Bing RSS + Wikipedia in parallel &middot; merged &amp; deduped &middot; upstream providers may rate-limit &middot; optional AI summarization</footer>
</main>"#
    );
    page("NeelSearchEngine", &body)
}

pub fn search_page(
    query: &str,
    results: &[SearchResult],
    answer: Option<&(String, String)>,
    error: Option<&str>,
) -> String {
    let q = escape_html(query);
    let mut body = format!(
        r#"
<main class="wrap">
  <form class="bar" action="/search" method="get">
    <a class="brand" href="/">⚡ NeelSearch</a>
    <input name="q" type="text" value="{q}" autofocus autocomplete="off">
    <button type="submit">Search</button>
  </form>
"#
    );

    if let Some(err) = error {
        body.push_str(&format!(
            r#"<div class="err">⚠️ {}</div>"#,
            escape_html(err)
        ));
    }

    if let Some((text, provider)) = answer {
        let text = escape_html(text).replace('\n', "<br>");
        body.push_str(&format!(
            r#"
  <section class="ai">
    <div class="label">✨ AI answer &middot; {}</div>
    <div class="text">{}</div>
  </section>"#,
            escape_html(provider),
            text
        ));
    }

    body.push_str(&format!(
        r#"<div class="meta">{n} results for &ldquo;{q}&rdquo;</div>"#,
        n = results.len()
    ));

    for (i, r) in results.iter().enumerate() {
        let title = if r.title.is_empty() { &r.url } else { &r.title };
        body.push_str(&format!(
            r#"
  <article class="result">
    <div><span class="num">{}.</span><a class="title" href="{url}" target="_blank" rel="noopener">{title}</a></div>
    <div class="url">{url}<span class="eng">via {engine}</span></div>
    <div class="snippet">{snippet}</div>
  </article>"#,
            i + 1,
            url = escape_html(&r.url),
            title = escape_html(title),
            engine = escape_html(&r.engine),
            snippet = escape_html(&r.snippet)
        ));
    }

    body.push_str(
        r#"
  <footer>Scraped live &middot; no cookies, no tracking &middot; upstream providers may rate-limit or block &middot; APIs: /api/search?q=... &amp; /page?url=...</footer>
</main>"#,
    );

    page(&format!("NeelSearchEngine — {}", q), &body)
}

pub fn not_found() -> String {
    let body = r#"
<main class="wrap hero">
  <h1 class="logo">404</h1>
  <p class="tag">This page does not exist.</p>
  <form class="search" action="/search" method="get">
    <input name="q" type="text" placeholder="Ask me anything..." autofocus autocomplete="off">
    <button type="submit">Search</button>
  </form>
</main>"#;
    page("NeelSearchEngine — Not Found", body)
}
