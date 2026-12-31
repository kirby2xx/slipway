//! Bringing things over from Brave. Reads only files Brave leaves readable; passwords come from Brave's own export.
use crate::store::{Store, BAR, OTHER};
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use std::{fs, io, path::{Path, PathBuf}};

pub fn brave_root(local_app_data: &Path) -> PathBuf {
    local_app_data.join("BraveSoftware/Brave-Browser/User Data")
}

pub fn profiles(root: &Path) -> Vec<Value> {
    let state: Value = fs::read_to_string(root.join("Local State")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let mut v: Vec<Value> = fs::read_dir(root).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| (n == "Default" || n.starts_with("Profile ")) && (root.join(n).join("Bookmarks").exists() || root.join(n).join("History").exists()))
        .map(|n| json!({"dir": n, "name": state["profile"]["info_cache"][&n]["name"].as_str().unwrap_or(&n)}))
        .collect();
    v.sort_by_key(|p| p["dir"].as_str().unwrap_or("").to_string());
    v
}

/// Guards against a page-supplied name escaping the Brave folder.
pub fn valid_profile(root: &Path, dir: &str) -> Option<PathBuf> {
    profiles(root).iter().any(|p| p["dir"] == dir).then(|| root.join(dir))
}

pub fn bookmarks(store: &Store, profile: &Path) -> io::Result<usize> {
    let v: Value = serde_json::from_str(&fs::read_to_string(profile.join("Bookmarks"))?).map_err(io::Error::other)?;
    let tx = store.db.unchecked_transaction().map_err(io::Error::other)?;
    let mut n = 0;
    walk(store, &v["roots"]["bookmark_bar"], BAR, &mut n, 0);
    walk(store, &v["roots"]["other"], OTHER, &mut n, 0);
    walk(store, &v["roots"]["synced"], OTHER, &mut n, 0);
    tx.commit().map_err(io::Error::other)?;
    Ok(n)
}

fn walk(s: &Store, node: &Value, parent: i64, n: &mut usize, depth: u32) {
    if depth > 30 { return }
    for c in node["children"].as_array().into_iter().flatten() {
        let title = c["name"].as_str().unwrap_or("");
        if let Some(url) = c["url"].as_str() {
            if url.to_ascii_lowercase().starts_with("javascript:") { continue }
            let have = s.db.query_row("SELECT 1 FROM bookmarks WHERE parent=? AND url=?", params![parent, url], |_| Ok(())).is_ok();
            if !have {
                s.add_bookmark(parent, title, Some(url));
                *n += 1;
            }
        } else if c["type"] == "folder" {
            let id = s.db.query_row("SELECT id FROM bookmarks WHERE parent=? AND title=? AND url IS NULL", params![parent, title], |r| r.get(0))
                .unwrap_or_else(|_| s.add_bookmark(parent, title, None));
            walk(s, c, id, n, depth + 1);
        }
    }
}

/// Copies a database out first, because Brave may have it open.
fn open_copy(src: &Path, tmp: &Path) -> io::Result<Connection> {
    fs::copy(src, tmp)?;
    for ext in ["-journal", "-wal"] {
        let _ = fs::copy(PathBuf::from(format!("{}{ext}", src.display())), PathBuf::from(format!("{}{ext}", tmp.display())));
    }
    Connection::open_with_flags(tmp, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(io::Error::other)
}
fn drop_copy(tmp: &Path) {
    for ext in ["", "-journal", "-wal", "-shm"] {
        let _ = fs::remove_file(PathBuf::from(format!("{}{ext}", tmp.display())));
    }
}

pub fn history(store: &Store, profile: &Path, tmp: &Path) -> io::Result<usize> {
    let r = (|| {
        let src = open_copy(&profile.join("History"), tmp)?;
        let tx = store.db.unchecked_transaction().map_err(io::Error::other)?;
        let mut st = src.prepare("SELECT url,title,visit_count,last_visit_time FROM urls WHERE hidden=0 AND (url LIKE 'http://%' OR url LIKE 'https://%')").map_err(io::Error::other)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))).map_err(io::Error::other)?;
        let mut n = 0;
        for (url, title, visits, t) in rows.flatten() {
            let last = t / 1_000_000 - 11_644_473_600; // Chromium counts from 1601
            n += tx.execute(
                "INSERT INTO history VALUES(?1,?2,?3,?4) ON CONFLICT(url) DO UPDATE SET visits=MAX(visits,excluded.visits), last=MAX(last,excluded.last)",
                params![url, title, visits.max(1), last.max(0)],
            ).map_err(io::Error::other)?;
        }
        tx.commit().map_err(io::Error::other)?;
        Ok(n)
    })();
    drop_copy(tmp);
    r
}

pub fn icons(store: &Store, profile: &Path, tmp: &Path) -> io::Result<usize> {
    let r = (|| {
        let src = open_copy(&profile.join("Favicons"), tmp)?;
        let tx = store.db.unchecked_transaction().map_err(io::Error::other)?;
        let mut st = src.prepare("SELECT m.page_url,b.image_data FROM icon_mapping m JOIN favicon_bitmaps b ON b.icon_id=m.icon_id WHERE b.image_data IS NOT NULL AND b.width BETWEEN 16 AND 64 ORDER BY b.width").map_err(io::Error::other)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))).map_err(io::Error::other)?;
        let mut n = 0;
        for (url, png) in rows.flatten() {
            let h = crate::omni::host(&url);
            if !h.is_empty() && png.starts_with(b"\x89PNG") {
                n += tx.execute("INSERT OR REPLACE INTO icons VALUES(?,?)", params![h, png]).map_err(io::Error::other)?;
            }
        }
        tx.commit().map_err(io::Error::other)?;
        Ok(n)
    })();
    drop_copy(tmp);
    r
}

#[derive(Default, Debug, PartialEq)]
pub struct PwResult { pub added: usize, pub updated: usize, pub skipped: usize }

/// Reads the CSV that Brave (or Chrome, Edge, Firefox) exports. `seal` encrypts a value.
pub fn passwords(store: &Store, csv_bytes: &[u8], seal: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Result<PwResult, String> {
    let bytes = csv_bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(csv_bytes);
    let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let head = r.headers().map_err(|e| e.to_string())?.clone();
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.trim().to_lowercase().as_str()));
    let (Some(cu), Some(cn), Some(cp)) = (col(&["url", "origin", "login_uri"]), col(&["username", "user", "login_username"]), col(&["password", "login_password"])) else {
        return Err("That file doesn't look like a password export. It needs url, username and password columns.".into());
    };
    let note = col(&["note", "notes"]);
    let tx = store.db.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut out = PwResult::default();
    for rec in r.records() {
        let Ok(rec) = rec else { out.skipped += 1; continue };
        let get = |i: usize| rec.get(i).unwrap_or("");
        let origin = url::Url::parse(get(cu)).ok().filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| u.origin().ascii_serialization());
        let (Some(origin), false) = (origin, get(cp).is_empty()) else { out.skipped += 1; continue };
        let secret = seal(get(cp).as_bytes()).ok_or("Windows couldn't encrypt a password, so nothing was imported.")?;
        let n = note.map(get).filter(|n| !n.is_empty()).and_then(|n| seal(n.as_bytes()));
        match store.save_cred(&origin, get(cn), &secret, n.as_deref()) {
            Ok(true) => out.added += 1,
            Ok(false) => out.updated += 1,
            Err(_) => out.skipped += 1,
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Installed Brave extensions: id, name, folder, and whether the current engine can still run them.
pub fn extensions(profile: &Path) -> Vec<Value> {
    let mut out = vec![];
    for e in fs::read_dir(profile.join("Extensions")).into_iter().flatten().flatten() {
        let id = e.file_name().to_string_lossy().to_string();
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_lowercase()) { continue }
        let mut vers: Vec<PathBuf> = fs::read_dir(e.path()).into_iter().flatten().flatten().map(|v| v.path()).filter(|p| p.join("manifest.json").exists()).collect();
        vers.sort_by_key(|p| version_key(&p.file_name().unwrap_or_default().to_string_lossy()));
        let Some(dir) = vers.pop() else { continue };
        let Some(m) = fs::read_to_string(dir.join("manifest.json")).ok().and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok()) else { continue };
        if m.get("theme").is_some() { continue }
        let name = localized(&dir, &m, m["name"].as_str().unwrap_or(&id));
        out.push(json!({"id": id, "name": name, "dir": dir.to_string_lossy(), "ok": m["manifest_version"] == 3}));
    }
    out.sort_by_key(|x| x["name"].as_str().unwrap_or("").to_lowercase());
    out
}
fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '_']).map(|x| x.parse().unwrap_or(0)).collect()
}
fn localized(dir: &Path, m: &Value, name: &str) -> String {
    let Some(key) = name.strip_prefix("__MSG_").and_then(|n| n.strip_suffix("__")) else { return name.to_string() };
    let loc = m["default_locale"].as_str().unwrap_or("en");
    [loc, "en", "en_US"].iter()
        .filter_map(|l| fs::read_to_string(dir.join("_locales").join(l).join("messages.json")).ok())
        .filter_map(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
        .find_map(|v| v.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, x)| x["message"].as_str().map(String::from)))
        .unwrap_or_else(|| key.to_string())
}

/// What clicking the extension should open: its popup, or failing that its options. True means it's a popup.
pub fn extension_page(m: &Value) -> Option<(String, bool)> {
    let get = |v: &Value| v.as_str().map(|p| p.trim_start_matches('/').to_string()).filter(|p| !p.is_empty());
    get(&m["action"]["default_popup"]).map(|p| (p, true))
        .or_else(|| get(&m["options_ui"]["page"]).or_else(|| get(&m["options_page"])).map(|p| (p, false)))
}

/// The extension's icon, closest to 32px. Never reads outside the extension's own folder.
pub fn extension_icon(dir: &Path) -> Option<Vec<u8>> {
    let m: Value = serde_json::from_str(fs::read_to_string(dir.join("manifest.json")).ok()?.trim_start_matches('\u{feff}')).ok()?;
    let best = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.iter().filter_map(|(k, v)| Some((k.parse::<i64>().ok()?, v.as_str()?))).min_by_key(|(k, _)| if *k >= 32 { k - 32 } else { 1000 - k }).map(|x| x.1.to_string()),
        _ => None,
    };
    let rel = best(&m["icons"]).or_else(|| best(&m["action"]["default_icon"]))?;
    let (root, f) = (dir.canonicalize().ok()?, dir.join(rel.trim_start_matches('/')).canonicalize().ok()?);
    if !f.starts_with(&root) || fs::metadata(&f).ok()?.len() > 1_000_000 { return None }
    fs::read(f).ok()
}

/// Copies an extension without the store signature folder, which can't be loaded from disk.
pub fn copy_extension(from: &Path, to: &Path) -> io::Result<()> {
    let _ = fs::remove_dir_all(to);
    copy_dir(from, to)?;
    let _ = fs::remove_dir_all(to.join("_metadata"));
    Ok(())
}
fn copy_dir(a: &Path, b: &Path) -> io::Result<()> {
    fs::create_dir_all(b)?;
    for e in fs::read_dir(a)? {
        let e = e?;
        let (t, to) = (e.file_type()?, b.join(e.file_name()));
        if t.is_dir() { copy_dir(&e.path(), &to)? } else if t.is_file() { fs::copy(e.path(), to)?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("slipway-test-{n}"));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn password_csv() {
        let s = Store::memory().unwrap();
        let seal = |b: &[u8]| Some(b.iter().map(|x| x ^ 0x55).collect::<Vec<u8>>());
        let csv = "\u{feff}name,url,username,password,note\r\n\
            a.com,https://a.com/login?x=1,me,\"p,\"\"w\nx\",hi\r\n\
            app,android://hash@com.x/,u,p,\r\n\
            b,http://b.com:8080/,,pässword,\r\n\
            empty,https://c.com/,u,,\r\n";
        let r = passwords(&s, csv.as_bytes(), &seal).unwrap();
        assert_eq!(r, PwResult { added: 2, updated: 0, skipped: 2 });
        let c = &s.creds_for("https://www.a.com/")[0];
        assert_eq!((c.origin.as_str(), c.user.as_str()), ("https://a.com", "me"));
        assert_eq!(seal(&c.secret).unwrap(), b"p,\"w\nx");
        assert_eq!(s.creds_for("http://b.com:8080/")[0].origin, "http://b.com:8080");
        assert_eq!(passwords(&s, csv.as_bytes(), &seal).unwrap().updated, 2);
        assert!(passwords(&s, b"foo,bar\n1,2\n", &seal).is_err());
    }
    #[test]
    fn extension_buttons() {
        assert_eq!(extension_page(&json!({"action":{"default_popup":"/ui/p.html"},"options_page":"o.html"})), Some(("ui/p.html".into(), true)));
        assert_eq!(extension_page(&json!({"options_ui":{"page":"o.html"}})), Some(("o.html".into(), false)));
        assert_eq!(extension_page(&json!({"action":{}})), None);
        let d = tmp("ext").join("x");
        fs::create_dir_all(&d).unwrap();
        for (n, b) in [("16.png", "a"), ("48.png", "b"), ("128.png", "c"), ("../secret.png", "s")] { fs::write(d.join(n), b).unwrap() }
        let icon = |m: &str| { fs::write(d.join("manifest.json"), m).unwrap(); extension_icon(&d) };
        assert_eq!(icon(r#"{"icons":{"16":"16.png","48":"/48.png","128":"128.png"}}"#).unwrap(), b"b");
        assert_eq!(icon(r#"{"action":{"default_icon":"16.png"}}"#).unwrap(), b"a");
        assert!(icon(r#"{"icons":{"48":"../secret.png"}}"#).is_none());
    }
    #[test]
    fn brave_profile() {
        let root = tmp("brave");
        let p = root.join("Default");
        fs::create_dir_all(&p).unwrap();
        fs::write(root.join("Local State"), r#"{"profile":{"info_cache":{"Default":{"name":"Kirby"}}}}"#).unwrap();
        fs::write(p.join("Bookmarks"), r#"{"roots":{"bookmark_bar":{"children":[{"type":"url","name":"A","url":"https://a.com/"},{"type":"folder","name":"F","children":[{"type":"url","name":"B","url":"https://b.com/"},{"type":"url","name":"bad","url":"javascript:1"}]}]},"other":{"children":[]},"synced":{"children":[]}}}"#).unwrap();
        let db = Connection::open(p.join("History")).unwrap();
        db.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER,typed_count INTEGER,last_visit_time INTEGER,hidden INTEGER);
            INSERT INTO urls VALUES(1,'https://a.com/','A',4,0,13400000000000000,0),(2,'chrome://x','x',1,0,0,0);").unwrap();
        assert_eq!(profiles(&root), vec![json!({"dir":"Default","name":"Kirby"})]);
        assert!(valid_profile(&root, "../..").is_none());
        let s = Store::memory().unwrap();
        assert_eq!(bookmarks(&s, &p).unwrap(), 2);
        assert_eq!(bookmarks(&s, &p).unwrap(), 0, "second import must not duplicate");
        // Brave is still "open" (db handle alive) while we read.
        assert_eq!(history(&s, &p, &root.join("t.db")).unwrap(), 1);
        assert!(!root.join("t.db").exists());
        assert_eq!(s.history("", 5, i64::MAX)[0]["last"], 13400000000i64 - 11644473600);
        let x = p.join("Extensions/abcdefghijklmnopabcdefghijklmnop");
        for v in ["1.9.0_0", "1.10.0_0"] { fs::create_dir_all(x.join(v).join("_metadata")).unwrap(); fs::create_dir_all(x.join(v).join("_locales/en")).unwrap();
            fs::write(x.join(v).join("manifest.json"), r#"{"manifest_version":3,"name":"__MSG_appName__","default_locale":"en"}"#).unwrap();
            fs::write(x.join(v).join("_locales/en/messages.json"), r#"{"appname":{"message":"Dark Reader"}}"#).unwrap(); }
        let e = extensions(&p);
        assert_eq!(e[0]["name"], "Dark Reader");
        assert!(e[0]["dir"].as_str().unwrap().ends_with("1.10.0_0"));
        copy_extension(Path::new(e[0]["dir"].as_str().unwrap()), &root.join("out")).unwrap();
        assert!(root.join("out/manifest.json").exists() && !root.join("out/_metadata").exists());
    }
}
