//! Skips "bounce" links that send you through a tracker on the way to the real page. Uses Brave's open list.
use regex::Regex;
use serde_json::Value;
use std::path::Path;

struct Rule { include: Vec<(String, Regex)>, exclude: Vec<Regex>, action: String, param: String, https: bool }
#[derive(Default)]
pub struct Debounce { rules: Vec<Rule> }

/// `*://*.site.com/path?*` to a regex, plus the plain host for a quick first check.
fn pattern(p: &str) -> Option<(String, Regex)> {
    let (scheme, rest) = p.split_once("://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, "*"));
    let (bare, sub) = match host.strip_prefix("*.") { Some(h) => (h, r"([^/?#]+\.)?"), None => (host, "") };
    let scheme = if scheme == "*" { "https?".into() } else { regex::escape(scheme) };
    let path = path.split('*').map(regex::escape).collect::<Vec<_>>().join(".*");
    Some((bare.to_string(), Regex::new(&format!("^{scheme}://{sub}{}(:\\d+)?/{path}$", regex::escape(bare))).ok()?))
}

impl Debounce {
    pub fn load(file: &Path) -> Debounce {
        let v: Value = std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(|p| pattern(p.as_str()?)).collect::<Vec<_>>();
        let rules = v.as_array().into_iter().flatten()
            .filter(|r| matches!(r["action"].as_str(), Some("redirect" | "base64,redirect" | "regex-path")) && r["pref"].is_null())
            .map(|r| Rule { include: list(&r["include"]), exclude: list(&r["exclude"]).into_iter().map(|x| x.1).collect(), action: r["action"].as_str().unwrap_or("").into(), param: r["param"].as_str().unwrap_or("").into(), https: r["prepend_scheme"] == "https" })
            .collect();
        Debounce { rules }
    }
    /// The real destination, if `u` is a known bounce link. Only ever another website's http(s) address.
    pub fn target(&self, u: &str) -> Option<String> {
        let url = url::Url::parse(u).ok()?;
        let host = url.host_str()?.to_string();
        let r = self.rules.iter().find(|r| r.include.iter().any(|(h, p)| (h == "*" || host == *h || host.ends_with(&format!(".{h}"))) && p.is_match(u)) && !r.exclude.iter().any(|p| p.is_match(u)))?;
        let mut out = if r.action == "regex-path" {
            let raw = Regex::new(&r.param).ok()?.captures(url.path())?.get(1)?.as_str().replace('+', "%2B");
            crate::omni::percent_decode(&raw.replace('&', "%26"))
        } else {
            let v = url.query_pairs().find(|(k, _)| *k == r.param)?.1.to_string();
            if r.action.starts_with("base64") { String::from_utf8(crate::blocker::b64(&v.replace('-', "+").replace('_', "/"))).ok()? } else { v }
        };
        if r.https && !out.contains("://") { out = format!("https://{out}") }
        let t = url::Url::parse(&out).ok().filter(|t| matches!(t.scheme(), "http" | "https") && t.host_str().is_some())?;
        let th = t.host_str()?;
        // Same-site hops aren't tracking bounces, and could loop.
        (crate::omni::site(th) != crate::omni::site(&host) && !crate::omni::is_internal(t.as_str()) && (th.contains('.') && th.parse::<std::net::IpAddr>().is_err())).then(|| t.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounces() {
        let d = Debounce::load(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/lists/debounce.json")));
        assert!(d.rules.len() > 30, "{}", d.rules.len());
        assert_eq!(d.target("https://go.skimresources.com/?id=1&url=https%3A%2F%2Fshop.com%2Fa%3Fb%3D1").as_deref(), Some("https://shop.com/a?b=1"));
        assert_eq!(d.target("https://click.redditmail.com/CL0/https:%2F%2Fwww.reddit.com%2Fr%2Fx/1/abc").as_deref(), Some("https://www.reddit.com/r/x"));
        assert!(d.target("https://go.skimresources.com/?url=javascript%3Aalert(1)").is_none());
        assert!(d.target("https://go.skimresources.com/?url=http%3A%2F%2F192.168.0.1%2F").is_none());
        assert!(d.target("https://github.com/login?return_to=https%3A%2F%2Fa.com").is_none());
        assert!(d.target("https://evil.com/?u=go.skimresources.com/&url=https%3A%2F%2Fa.com").is_none());
    }
}
