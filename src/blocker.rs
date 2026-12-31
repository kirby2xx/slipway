//! Ad and tracker blocking, on Brave's open-source adblock engine.
use adblock::{
    cosmetic_filter_cache::ProceduralOrActionFilter,
    lists::{FilterSet, ParseOptions},
    request::Request,
    resources::{PermissionMask, Resource},
    Engine,
};
use std::{collections::HashSet, fs, path::Path};

/// (file name, URL, trusted). Trusted lists may use uBlock Origin's more powerful scriptlets.
pub const LISTS: &[(&str, &str, bool)] = &[
    ("easylist.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/thirdparties/easylist.txt", false),
    ("easyprivacy.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/thirdparties/easyprivacy.txt", false),
    ("ubo-filters.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/filters.min.txt", true),
    ("ubo-privacy.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/privacy.min.txt", true),
    ("ubo-badware.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/badware.min.txt", true),
    ("ubo-quickfixes.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/quick-fixes.min.txt", true),
    ("ubo-unbreak.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/unbreak.min.txt", true),
    ("brave-unbreak.txt", "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-unbreak.txt", false),
    ("easylist-cookies.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/thirdparties/easylist-cookies.txt", false),
    ("ubo-cookies.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssetsCDN/main/filters/annoyances-cookies.txt", true),
];
/// Only loaded while "hide cookie banners" is on.
pub const BANNERS: &[&str] = &["easylist-cookies.txt", "ubo-cookies.txt"];
/// Built by tools/make-resources.mjs and shipped with the app.
pub const RESOURCES: &str = "resources.json";

pub struct Blocker {
    engine: Engine,
}

pub enum Verdict {
    Allow,
    Block,
    /// Serve this harmless stand-in instead (mime, body).
    Replace(String, Vec<u8>),
}

pub(crate) fn b64(s: &str) -> Vec<u8> {
    let v = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 64,
    } as u32;
    let (mut out, mut acc, mut n) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for d in s.bytes().map(v).filter(|d| *d < 64) {
        acc = acc << 6 | d;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

impl Blocker {
    /// `fresh` (downloaded) lists win over `bundled` ones.
    pub fn load(fresh: &Path, bundled: &Path, custom: &str, banners: bool) -> Blocker {
        let read = |name: &str| fs::read_to_string(fresh.join(name)).or_else(|_| fs::read_to_string(bundled.join(name))).unwrap_or_default();
        let mut set = FilterSet::new(false);
        for (name, _, trusted) in LISTS.iter().filter(|l| banners || !BANNERS.contains(&l.0)) {
            let permissions = if *trusted { PermissionMask::from_bits(1) } else { PermissionMask::default() };
            set.add_filter_list(read(name), ParseOptions { permissions, ..Default::default() });
        }
        set.add_filter_list(custom.to_string(), ParseOptions::default());
        let mut engine = Engine::new_with_filter_set(set);
        if let Ok(r) = serde_json::from_str::<Vec<Resource>>(&fs::read_to_string(bundled.join(RESOURCES)).unwrap_or_default()) {
            engine.use_resources(r);
        }
        Blocker { engine }
    }

    pub fn check(&self, url: &str, top: &str, kind: &str) -> Verdict {
        let Ok(req) = Request::new(url, top, kind, "GET") else { return Verdict::Allow };
        let r = self.engine.check_network_request(&req);
        if !r.should_block() {
            return Verdict::Allow;
        }
        if let Some((mime, body)) = r.redirect.as_deref().and_then(|d| d.strip_prefix("data:")).and_then(|d| d.split_once(";base64,")) {
            return Verdict::Replace(mime.to_string(), b64(body));
        }
        Verdict::Block
    }

    /// Script that runs before the page's own code: scriptlets plus element hiding.
    pub fn page_script(&self, url: &str) -> Option<String> {
        let c = self.engine.url_cosmetic_resources(url);
        let mut rules: Vec<String> = c.hide_selectors.iter().map(|s| format!("{s}{{display:none!important}}")).collect();
        for p in &c.procedural_actions {
            if let Some((sel, style)) = serde_json::from_str::<ProceduralOrActionFilter>(p).ok().and_then(|f| f.as_css()) {
                rules.push(format!("{sel}{{{style}}}"));
            }
        }
        if rules.is_empty() && c.injected_script.is_empty() {
            return None;
        }
        let host = serde_json::to_string(&crate::omni::host(url)).ok()?;
        let css = serde_json::to_string(&rules).ok()?;
        Some(format!(
            "(()=>{{if(window!==window.top||location.hostname!=={host})return;\n\
             try{{const s=new CSSStyleSheet();for(const r of {css})try{{s.insertRule(r)}}catch(e){{}}\
             const on=()=>{{if(!document.adoptedStyleSheets.includes(s))document.adoptedStyleSheets=[...document.adoptedStyleSheets,s]}};\
             on();document.addEventListener('DOMContentLoaded',on);setTimeout(on,1500)}}catch(e){{}}\n\
             try{{const scriptletGlobals={{}};\n{}\n}}catch(e){{}}\n}})()",
            c.injected_script
        ))
    }

    /// Hiding rules for the class names and ids actually found on the page.
    pub fn generic_css(&self, url: &str, classes: &[String], ids: &[String]) -> Vec<String> {
        let c = self.engine.url_cosmetic_resources(url);
        if c.generichide {
            return vec![];
        }
        let ex: HashSet<String> = c.exceptions;
        self.engine.hidden_class_id_selectors(classes, ids, &ex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b() -> Blocker {
        let l = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/lists"));
        Blocker::load(Path::new("/nonexistent"), l, "||my-custom-rule.example^\n", true)
    }
    #[test]
    fn blocks_the_right_things() {
        let t = std::time::Instant::now();
        let b = b();
        eprintln!("load {:?}", t.elapsed());
        let blocked = |u, top, k| !matches!(b.check(u, top, k), Verdict::Allow);
        assert!(blocked("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "https://news.com/", "script"));
        assert!(blocked("https://www.google-analytics.com/analytics.js", "https://news.com/", "script"));
        assert!(blocked("https://connect.facebook.net/en_US/fbevents.js", "https://shop.com/", "script"));
        assert!(blocked("https://my-custom-rule.example/a.js", "https://a.com/", "script"));
        assert!(!blocked("https://github.com/logo.png", "https://github.com/", "image"));
        assert!(!blocked("https://cdn.jsdelivr.net/npm/vue", "https://a.com/", "script"));
        assert!(!blocked("https://www.commbank.com.au/x.js", "https://www.commbank.com.au/", "script"));
        assert!(matches!(b.check("https://www.google-analytics.com/analytics.js", "https://news.com/", "script"), Verdict::Replace(..)));
        let t = std::time::Instant::now();
        for i in 0..2000 { b.check(&format!("https://static.site{i}.com/a/b/c{i}.js?x=1"), "https://news.com/", "script"); }
        eprintln!("per check {:?}", t.elapsed() / 2000);
        let yt = b.page_script("https://www.youtube.com/watch?v=abc").unwrap();
        assert!(yt.len() > 2000, "youtube scriptlets missing: {}", yt.len());
        fs::write(std::env::temp_dir().join("yt.js"), yt).unwrap();
        // Cookie banners go only when the setting is on.
        let off = Blocker::load(Path::new("/nonexistent"), Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/lists")), "", false);
        let banner = |b: &Blocker| b.generic_css("https://news.com/", &["cookie-banner".into(), "cookie-consent".into()], &["onetrust-consent-sdk".into(), "onetrust-banner-sdk".into(), "cookie-banner".into()]).len();
        assert!(banner(&b) > 0 && banner(&off) == 0, "{} {}", banner(&b), banner(&off));
        let g = b.generic_css("https://news.com/", &["ad-banner".into(), "article".into()], &["div-gpt-ad-1".into()]);
        eprintln!("{g:?}");
    }
    #[test]
    fn base64() { assert_eq!(b64("aGVsbG8="), b"hello"); }
}
