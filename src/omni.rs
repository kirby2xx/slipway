//! Turns what someone types in the address bar into a URL.
pub const INTERNAL: &str = "https://slipway.localhost/";

pub const ENGINES: &[(&str, &str, &str)] = &[
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("brave", "Brave Search", "https://search.brave.com/search?q=%s"),
    ("google", "Google", "https://www.google.com/search?q=%s"),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query=%s"),
    ("bing", "Bing", "https://www.bing.com/search?q=%s"),
];

pub fn search_url(engine: &str, q: &str) -> String {
    let t = ENGINES.iter().find(|e| e.0 == engine).unwrap_or(&ENGINES[0]).2;
    let enc: String = url::form_urlencoded::byte_serialize(q.trim().as_bytes()).collect();
    t.replace("%s", &enc)
}
pub fn engine_name(engine: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == engine).unwrap_or(&ENGINES[0]).1
}

pub struct Target {
    pub url: String,
    /// We guessed https; if the site can't be reached that way, http may be tried.
    pub guessed_https: bool,
}

pub fn resolve(input: &str, engine: &str) -> Target {
    let s = input.trim();
    let t = |url: String, g| Target { url, guessed_https: g };
    if let Some(p) = s.strip_prefix("slipway://") {
        return t(format!("{INTERNAL}{}", p.trim_matches('/')), false);
    }
    let lower = s.to_ascii_lowercase();
    for ok in ["http://", "https://", "file://", "about:", "view-source:", "chrome-extension://", "edge://"] {
        if lower.starts_with(ok) {
            return t(s.to_string(), false);
        }
    }
    if s.len() > 3 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/') {
        return t(format!("file:///{}", s.replace('\\', "/")), false);
    }
    if !s.contains(char::is_whitespace) && !s.is_empty() {
        if let Ok(u) = url::Url::parse(&format!("https://{s}")) {
            // "user@host" and "define:word" are searches, not addresses.
            let plain = u.username().is_empty() && u.password().is_none();
            match u.host() {
                Some(url::Host::Domain(h)) if plain => {
                    if h == "localhost" || h.ends_with(".localhost") {
                        return t(format!("http://{s}"), false);
                    }
                    let known = psl::suffix(h.as_bytes()).map(|x| x.is_known()).unwrap_or(false);
                    let local = h.ends_with(".local") || h.ends_with(".lan") || h.ends_with(".test");
                    if h.contains('.') && (known || local) && psl::domain(h.as_bytes()).is_some() {
                        return t(format!("https://{s}"), true);
                    }
                }
                Some(url::Host::Ipv4(_)) if plain && s.split([':', '/']).next().unwrap_or("").matches('.').count() == 3 => {
                    return t(format!("http://{s}"), false)
                }
                Some(url::Host::Ipv6(_)) if plain => return t(format!("http://{s}"), false),
                _ => {}
            }
        }
    }
    t(search_url(engine, s), false)
}

/// Only these may be opened from the command line or another program.
pub fn safe_external(arg: &str) -> Option<String> {
    let l = arg.to_ascii_lowercase();
    if l.starts_with("http://") || l.starts_with("https://") {
        return url::Url::parse(arg).ok().map(|u| u.to_string()).filter(|u| !is_internal(u));
    }
    let page = [".html", ".htm", ".pdf", ".svg", ".xhtml"].iter().any(|e| l.ends_with(e));
    if page && l.starts_with("file:///") {
        return Some(arg.to_string());
    }
    if page && arg.len() > 3 && arg.as_bytes()[1] == b':' {
        return Some(format!("file:///{}", arg.replace('\\', "/").replace('%', "%25").replace('#', "%23").replace('?', "%3F")));
    }
    None
}

pub fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default()
}

pub fn is_internal(u: &str) -> bool {
    u.starts_with(INTERNAL)
}

/// The https version of a plain http address, unless it's something at home that rarely has one.
pub fn upgrade(u: &str) -> Option<String> {
    let p = url::Url::parse(u).ok().filter(|p| p.scheme() == "http" && p.port().is_none())?;
    let url::Host::Domain(h) = p.host()? else { return None };
    let local = !h.contains('.') || [".localhost", ".local", ".lan", ".test", ".home", ".internal", ".home.arpa"].iter().any(|e| h.ends_with(e));
    (!local).then(|| u.replacen(&u[..7], "https://", 1))
}

/// Turns the engine's third-party cookie blocking on or off in its settings file. None if nothing needs changing.
pub fn cookie_prefs(current: Option<&str>, block: bool) -> Option<String> {
    let mut v: serde_json::Value = match current { Some(s) => serde_json::from_str(s).ok()?, None => serde_json::json!({}) };
    let p = v.as_object_mut()?.entry("profile").or_insert_with(|| serde_json::json!({})).as_object_mut()?;
    let mode = serde_json::json!(block as i32);
    if p.get("block_third_party_cookies") == Some(&block.into()) && p.get("cookie_controls_mode") == Some(&mode) { return None }
    p.insert("block_third_party_cookies".into(), block.into());
    p.insert("cookie_controls_mode".into(), mode);
    Some(v.to_string())
}

/// What the address bar shows.
pub fn display(u: &str) -> String {
    if let Some(p) = u.strip_prefix(INTERNAL) {
        return if p.starts_with("newtab") { String::new() } else { format!("slipway://{p}") };
    }
    if u == "about:blank" { String::new() } else { u.to_string() }
}

pub fn host(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.to_string())).unwrap_or_default()
}

/// Registrable domain: accounts.example.co.uk -> example.co.uk
pub fn site(h: &str) -> String {
    psl::domain(h.as_bytes()).and_then(|d| std::str::from_utf8(d.as_bytes()).ok()).unwrap_or(h).to_string()
}

const JUNK: &[&str] = &[
    "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "twclid", "ttclid", "yclid", "igshid", "mc_eid", "mc_cid",
    "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp", "hsctatracking", "mkt_tok", "oly_anon_id", "oly_enc_id", "vero_id", "srsltid",
];

/// Removes known tracking tags. None if there was nothing to remove.
pub fn strip_tracking(u: &str) -> Option<String> {
    let q = u.find('?')?;
    let frag = u[q..].find('#').map(|i| q + i).unwrap_or(u.len());
    let query = &u[q + 1..frag];
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| {
            let k = p.split('=').next().unwrap_or("").to_ascii_lowercase();
            !(k.starts_with("utm_") || JUNK.contains(&k.as_str()))
        })
        .collect();
    if kept.len() == query.split('&').count() {
        return None;
    }
    let mut out = u[..q].to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    out.push_str(&u[frag..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(s: &str) -> String { resolve(s, "duckduckgo").url }
    #[test]
    fn addresses() {
        assert_eq!(r("github.com"), "https://github.com");
        assert_eq!(r("bbc.co.uk/news?a=1"), "https://bbc.co.uk/news?a=1");
        assert_eq!(r("localhost:3000/x"), "http://localhost:3000/x");
        assert_eq!(r("192.168.0.1"), "http://192.168.0.1");
        assert_eq!(r("http://a.com"), "http://a.com");
        assert_eq!(r("slipway://settings"), "https://slipway.localhost/settings");
        assert_eq!(r(r"C:\a\b.html"), "file:///C:/a/b.html");
    }
    #[test]
    fn searches() {
        for s in ["how tall is everest", "node.js", "1.5", "3", "javascript:alert(1)", "me@site.com", "co.uk", "what?", "file.exe"] {
            assert!(r(s).starts_with("https://duckduckgo.com/?q="), "{s} -> {}", r(s));
        }
        assert_eq!(r("a&b c"), "https://duckduckgo.com/?q=a%26b+c");
    }
    #[test]
    fn cookies() {
        let a = cookie_prefs(None, true).unwrap();
        assert!(cookie_prefs(Some(&a), true).is_none());
        let b: serde_json::Value = serde_json::from_str(&cookie_prefs(Some(r#"{"x":[1],"profile":{"name":"n","block_third_party_cookies":true}}"#), false).unwrap()).unwrap();
        assert_eq!(b, serde_json::json!({"x":[1],"profile":{"name":"n","block_third_party_cookies":false,"cookie_controls_mode":0}}));
        assert!(cookie_prefs(Some("broken"), true).is_none(), "never overwrite a file we can't read");
    }
    #[test]
    fn https() {
        assert_eq!(upgrade("http://a.com/x?y=http://b").unwrap(), "https://a.com/x?y=http://b");
        for u in ["https://a.com/", "http://192.168.0.1/", "http://router/", "http://nas.local/", "http://a.com:8080/", "ftp://a.com/"] { assert!(upgrade(u).is_none(), "{u}") }
    }
    #[test]
    fn external() {
        assert!(safe_external("javascript:alert(1)").is_none());
        assert!(safe_external("https://slipway.localhost/settings").is_none());
        assert!(safe_external("--flag").is_none());
        assert_eq!(safe_external("https://a.com/x").unwrap(), "https://a.com/x");
        assert_eq!(safe_external(r"C:\my docs\a.pdf").unwrap(), "file:///C:/my docs/a.pdf");
    }
    #[test]
    fn tracking() {
        assert_eq!(strip_tracking("https://a.com/?utm_source=x&id=3&fbclid=9#k").unwrap(), "https://a.com/?id=3#k");
        assert_eq!(strip_tracking("https://a.com/?utm_source=x").unwrap(), "https://a.com/");
        assert!(strip_tracking("https://a.com/?id=3").is_none());
    }
    #[test]
    fn sites() {
        assert_eq!(site("accounts.google.co.uk"), "google.co.uk");
        assert_eq!(site("alice.github.io"), "alice.github.io");
    }
}
