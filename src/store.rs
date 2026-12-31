//! Settings, history, bookmarks, saved logins. One SQLite file.
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde_json::{json, Map, Value};
use std::{path::Path, time::{SystemTime, UNIX_EPOCH}};

pub const BAR: i64 = 1;
pub const OTHER: i64 = 2;

pub struct Store {
    pub db: Connection,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn defaults() -> Value {
    json!({
        "theme": "dusk", "accent": "", "radius": 10, "density": "cozy", "bookmarksBar": true, "wallpaper": "",
        "clock": true, "engine": "duckduckgo", "restore": true, "shields": true, "stripTracking": true, "gpc": true,
        "blockCookies": true, "fingerprint": true, "hideBanners": true, "httpsUpgrade": true, "debounce": true,
        "customRules": "", "sleepMins": 20, "ramCapMb": 0, "gameMode": true, "autoPip": false,
        "savePasswords": true, "vaultLock": true, "welcomed": false, "extHidden": [],
        "panels": [
            {"name": "Discord", "url": "https://discord.com/app"},
            {"name": "Twitch", "url": "https://m.twitch.tv"},
            {"name": "YouTube Music", "url": "https://music.youtube.com"}
        ]
    })
}

pub struct Cred {
    pub id: i64,
    pub origin: String,
    pub host: String,
    pub user: String,
    pub secret: Vec<u8>,
}

impl Store {
    pub fn open(p: &Path) -> Result<Store> {
        Self::init(Connection::open(p)?)
    }
    pub fn memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(db: Connection) -> Result<Store> {
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let _: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        db.execute_batch(
            "PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS history(url TEXT PRIMARY KEY, title TEXT NOT NULL, visits INTEGER NOT NULL, last INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS history_last ON history(last DESC);
            CREATE TABLE IF NOT EXISTS bookmarks(id INTEGER PRIMARY KEY, parent INTEGER NOT NULL, pos INTEGER NOT NULL, title TEXT NOT NULL, url TEXT);
            CREATE INDEX IF NOT EXISTS bm_parent ON bookmarks(parent, pos);
            INSERT OR IGNORE INTO bookmarks VALUES(1,0,0,'Bookmarks bar',NULL),(2,0,1,'Other bookmarks',NULL);
            CREATE TABLE IF NOT EXISTS icons(host TEXT PRIMARY KEY, png BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS creds(id INTEGER PRIMARY KEY, origin TEXT NOT NULL, host TEXT NOT NULL, user TEXT NOT NULL, secret BLOB NOT NULL, note BLOB, used INTEGER NOT NULL DEFAULT 0, UNIQUE(origin, user));
            CREATE INDEX IF NOT EXISTS creds_host ON creds(host);
            CREATE TABLE IF NOT EXISTS never_save(host TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS shields_off(host TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS downloads(id INTEGER PRIMARY KEY, path TEXT NOT NULL, url TEXT NOT NULL, state TEXT NOT NULL, at INTEGER NOT NULL);",
        )?;
        Ok(Store { db })
    }

    // ---- key/value and settings
    pub fn get(&self, k: &str) -> Option<String> {
        self.db.query_row("SELECT v FROM kv WHERE k=?", [k], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn put(&self, k: &str, v: &str) {
        let _ = self.db.execute("INSERT INTO kv VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", [k, v]);
    }
    pub fn settings(&self) -> Value {
        let mut d = defaults();
        let saved: Map<String, Value> = self.get("settings").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        for (k, v) in saved {
            // Ignore anything unknown or of the wrong type.
            if let Some(cur) = d.get_mut(&k) {
                if std::mem::discriminant(cur) == std::mem::discriminant(&v) {
                    *cur = v;
                }
            }
        }
        d
    }
    pub fn set_setting(&self, k: &str, v: Value) {
        let mut s = self.settings();
        if s.get(k).is_some_and(|cur| std::mem::discriminant(cur) == std::mem::discriminant(&v)) {
            s[k] = v;
            self.put("settings", &s.to_string());
        }
    }

    // ---- history
    pub fn visit(&self, url: &str, title: &str) {
        let _ = self.db.execute(
            "INSERT INTO history VALUES(?1,?2,1,?3) ON CONFLICT(url) DO UPDATE SET visits=visits+1, last=?3, title=CASE WHEN ?2='' THEN title ELSE ?2 END",
            params![url, title, now()],
        );
    }
    pub fn retitle(&self, url: &str, title: &str) {
        let _ = self.db.execute("UPDATE history SET title=? WHERE url=?", [title, url]);
    }
    fn like(q: &str) -> String {
        format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
    }
    pub fn history(&self, q: &str, limit: i64, before: i64) -> Vec<Value> {
        self.rows(
            "SELECT url,title,last FROM history WHERE last<?3 AND (url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\') ORDER BY last DESC LIMIT ?2",
            params![Self::like(q), limit, before],
            |r| Ok(json!({"url": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "last": r.get::<_, i64>(2)?})),
        )
    }
    pub fn forget(&self, url: &str) {
        let _ = self.db.execute("DELETE FROM history WHERE url=?", [url]);
    }
    pub fn clear_history(&self) {
        let _ = self.db.execute("DELETE FROM history", []);
        let _ = self.db.execute("DELETE FROM icons WHERE host NOT IN (SELECT host FROM creds)", []);
    }
    fn rows<P: rusqlite::Params, F: FnMut(&rusqlite::Row) -> Result<Value>>(&self, sql: &str, p: P, f: F) -> Vec<Value> {
        let Ok(mut st) = self.db.prepare_cached(sql) else { return vec![] };
        let Ok(it) = st.query_map(p, f) else { return vec![] };
        it.flatten().collect()
    }
    /// Address bar suggestions: bookmarks and history, best first. Every word must match.
    pub fn suggest(&self, q: &str, limit: usize) -> Vec<Value> {
        let words: Vec<String> = q.split_whitespace().take(5).map(|w| w.to_lowercase()).collect();
        let Some(first) = words.first() else { return vec![] };
        let mut all = self.rows(
            "SELECT url,title,0 v,0 l,1 b FROM bookmarks WHERE url IS NOT NULL AND (url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\')
             UNION ALL SELECT * FROM (SELECT url,title,visits v,last l,0 b FROM history WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\' ORDER BY visits DESC, last DESC LIMIT 400)",
            [Self::like(first)],
            |r| Ok(json!({"url": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "v": r.get::<_, i64>(2)?, "l": r.get::<_, i64>(3)?, "b": r.get::<_, i64>(4)? == 1})),
        );
        let n = now();
        let score = |x: &Value| -> f64 {
            let url = x["url"].as_str().unwrap_or("").to_lowercase();
            let title = x["title"].as_str().unwrap_or("").to_lowercase();
            if !words.iter().all(|w| url.contains(w.as_str()) || title.contains(w.as_str())) {
                return -1.0;
            }
            let bare = url.split_once("://").map(|p| p.1).unwrap_or(&url);
            let bare = bare.strip_prefix("www.").unwrap_or(bare);
            let mut s = (1.0 + x["v"].as_f64().unwrap_or(0.0)).ln() * 2.0;
            let days = (n - x["l"].as_i64().unwrap_or(0)) as f64 / 86400.0;
            s += 3.0 / (1.0 + days / 7.0);
            if x["b"] == true { s += 3.0 }
            if bare.starts_with(first.as_str()) { s += 8.0 }
            if title.starts_with(first.as_str()) { s += 2.0 }
            s - (url.len() as f64 / 200.0).min(2.0)
        };
        all.sort_by(|a, b| score(b).total_cmp(&score(a)));
        let mut seen = std::collections::HashSet::new();
        all.retain(|x| score(x) >= 0.0 && seen.insert(x["url"].as_str().unwrap_or("").trim_end_matches('/').to_string()));
        all.truncate(limit);
        all
    }
    pub fn top_sites(&self, limit: usize) -> Vec<Value> {
        let mut seen = std::collections::HashSet::new();
        self.rows(
            "SELECT url,title FROM history WHERE url LIKE 'https://%' ORDER BY visits DESC, last DESC LIMIT 200", [],
            |r| Ok(json!({"url": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?})),
        )
        .into_iter()
        .filter(|x| {
            let h = crate::omni::host(x["url"].as_str().unwrap_or(""));
            !crate::omni::is_internal(x["url"].as_str().unwrap_or("")) && seen.insert(h)
        })
        .take(limit)
        .collect()
    }

    // ---- bookmarks
    pub fn tree(&self, parent: i64) -> Vec<Value> {
        self.tree_at(parent, 0)
    }
    fn tree_at(&self, parent: i64, depth: u32) -> Vec<Value> {
        let mut v = self.rows("SELECT id,title,url FROM bookmarks WHERE parent=? ORDER BY pos,id", [parent], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "url": r.get::<_, Option<String>>(2)?}))
        });
        if depth < 30 {
            for n in v.iter_mut().filter(|n| n["url"].is_null()) {
                n["kids"] = self.tree_at(n["id"].as_i64().unwrap_or(-1), depth + 1).into();
            }
        }
        v
    }
    pub fn add_bookmark(&self, parent: i64, title: &str, url: Option<&str>) -> i64 {
        let _ = self.db.execute(
            "INSERT INTO bookmarks(parent,pos,title,url) VALUES(?1,(SELECT COALESCE(MAX(pos),-1)+1 FROM bookmarks WHERE parent=?1),?2,?3)",
            params![parent, title, url],
        );
        self.db.last_insert_rowid()
    }
    pub fn bookmark_for(&self, url: &str) -> Option<i64> {
        self.db.query_row("SELECT id FROM bookmarks WHERE url=? LIMIT 1", [url], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn edit_bookmark(&self, id: i64, title: &str, url: Option<&str>) {
        let _ = self.db.execute("UPDATE bookmarks SET title=?, url=CASE WHEN url IS NULL THEN NULL ELSE COALESCE(?,url) END WHERE id=? AND id>2", params![title, url, id]);
    }
    pub fn delete_bookmark(&self, id: i64) {
        if id > 2 {
            let _ = self.db.execute(
                "WITH RECURSIVE t(i) AS (SELECT ?1 UNION SELECT b.id FROM bookmarks b JOIN t ON b.parent=t.i) DELETE FROM bookmarks WHERE id IN t",
                [id],
            );
        }
    }

    // ---- icons
    pub fn icon(&self, host: &str) -> Option<Vec<u8>> {
        self.db.query_row("SELECT png FROM icons WHERE host=?", [host], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn set_icon(&self, host: &str, png: &[u8]) {
        let _ = self.db.execute("INSERT OR REPLACE INTO icons VALUES(?,?)", params![host, png]);
    }

    // ---- logins. `secret` is already encrypted by the caller.
    /// Returns true if this is a new login rather than an updated one.
    pub fn save_cred(&self, origin: &str, user: &str, secret: &[u8], note: Option<&[u8]>) -> Result<bool> {
        let had: Option<i64> = self.db.query_row("SELECT id FROM creds WHERE origin=? AND user=?", [origin, user], |r| r.get(0)).optional()?;
        self.db.execute(
            "INSERT INTO creds(origin,host,user,secret,note,used) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(origin,user) DO UPDATE SET secret=excluded.secret, note=COALESCE(excluded.note,note)",
            params![origin, crate::omni::host(origin), user, secret, note, now()],
        )?;
        Ok(had.is_none())
    }
    /// Logins usable on `url`: same site only, exact host first. Never offers an https login to an http page.
    pub fn creds_for(&self, url: &str) -> Vec<Cred> {
        let host = crate::omni::host(url);
        if host.is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
            return vec![];
        }
        let (site, secure) = (crate::omni::site(&host), url.starts_with("https://"));
        let mut v: Vec<(Cred, i64)> = self
            .db
            .prepare("SELECT id,origin,host,user,secret,used FROM creds WHERE host=?1 OR host=?2 OR host LIKE ?3 ESCAPE '\\'")
            .and_then(|mut st| {
                let r = st.query_map([&host, &site, &format!("%.{}", site.replace('_', "\\_"))], |r| {
                    Ok((Cred { id: r.get(0)?, origin: r.get(1)?, host: r.get(2)?, user: r.get(3)?, secret: r.get(4)? }, r.get::<_, i64>(5)?))
                })?;
                Ok(r.flatten().collect())
            })
            .unwrap_or_default();
        v.retain(|(c, _)| crate::omni::site(&c.host) == site && (secure || c.origin.starts_with("http://")));
        // An IP address or a bare name only ever matches itself.
        if host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
            v.retain(|(c, _)| c.host == host);
        }
        v.sort_by_key(|(c, used)| (c.host != host, -used));
        let mut seen = std::collections::HashSet::new();
        v.into_iter().map(|x| x.0).filter(|c| seen.insert((c.user.clone(), c.secret.clone()))).collect()
    }
    pub fn cred(&self, id: i64) -> Option<Cred> {
        self.db
            .query_row("SELECT id,origin,host,user,secret FROM creds WHERE id=?", [id], |r| {
                Ok(Cred { id: r.get(0)?, origin: r.get(1)?, host: r.get(2)?, user: r.get(3)?, secret: r.get(4)? })
            })
            .optional().ok().flatten()
    }
    pub fn list_creds(&self) -> Vec<Value> {
        self.rows("SELECT id,origin,host,user FROM creds ORDER BY host,user", [], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "origin": r.get::<_, String>(1)?, "host": r.get::<_, String>(2)?, "user": r.get::<_, String>(3)?}))
        })
    }
    pub fn used_cred(&self, id: i64) {
        let _ = self.db.execute("UPDATE creds SET used=? WHERE id=?", [now(), id]);
    }
    pub fn delete_cred(&self, id: i64) {
        let _ = self.db.execute("DELETE FROM creds WHERE id=?", [id]);
    }

    // ---- small host lists
    pub fn flag(&self, table: Flag, host: &str) -> bool {
        self.db.query_row(&format!("SELECT 1 FROM {} WHERE host=?", table.name()), [host], |_| Ok(())).optional().ok().flatten().is_some()
    }
    pub fn set_flag(&self, table: Flag, host: &str, on: bool) {
        let sql = if on { format!("INSERT OR IGNORE INTO {} VALUES(?)", table.name()) } else { format!("DELETE FROM {} WHERE host=?", table.name()) };
        let _ = self.db.execute(&sql, [host]);
    }

    // ---- downloads
    pub fn add_download(&self, path: &str, url: &str) -> i64 {
        let _ = self.db.execute("INSERT INTO downloads(path,url,state,at) VALUES(?,?,'active',?)", params![path, url, now()]);
        self.db.last_insert_rowid()
    }
    pub fn set_download(&self, id: i64, path: &str, state: &str) {
        let _ = self.db.execute("UPDATE downloads SET path=?, state=? WHERE id=?", params![path, state, id]);
    }
    pub fn downloads(&self) -> Vec<Value> {
        self.rows("SELECT id,path,url,state,at FROM downloads ORDER BY id DESC LIMIT 300", [], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "path": r.get::<_, String>(1)?, "url": r.get::<_, String>(2)?, "state": r.get::<_, String>(3)?, "at": r.get::<_, i64>(4)?}))
        })
    }
    pub fn download_path(&self, id: i64) -> Option<String> {
        self.db.query_row("SELECT path FROM downloads WHERE id=? AND state='done'", [id], |r| r.get(0)).optional().ok().flatten()
    }
}

#[derive(Clone, Copy)]
pub enum Flag {
    NeverSave,
    ShieldsOff,
}
impl Flag {
    fn name(self) -> &'static str {
        match self { Flag::NeverSave => "never_save", Flag::ShieldsOff => "shields_off" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_merge() {
        let s = Store::memory().unwrap();
        s.set_setting("theme", json!("fog"));
        s.set_setting("radius", json!("not a number"));
        s.set_setting("nonsense", json!(1));
        let v = s.settings();
        assert_eq!((v["theme"].as_str(), v["radius"].as_i64(), v.get("nonsense")), (Some("fog"), Some(10), None));
    }
    #[test]
    fn suggestions() {
        let s = Store::memory().unwrap();
        for _ in 0..5 { s.visit("https://github.com/", "GitHub") }
        s.visit("https://news.com/github-story", "A github story");
        s.add_bookmark(BAR, "100%_done", Some("https://x.com/a"));
        assert_eq!(s.suggest("git", 5)[0]["url"], "https://github.com/");
        assert_eq!(s.suggest("github story", 5).len(), 1);
        assert_eq!(s.suggest("0%_d", 5).len(), 1);
        assert!(s.suggest("%", 5).len() == 1);
    }
    #[test]
    fn bookmarks_nest_and_delete() {
        let s = Store::memory().unwrap();
        let f = s.add_bookmark(BAR, "F", None);
        s.add_bookmark(f, "A", Some("https://a.com"));
        assert_eq!(s.tree(BAR)[0]["kids"][0]["title"], "A");
        s.delete_bookmark(BAR);
        s.delete_bookmark(f);
        assert!(s.tree(BAR).is_empty() && s.bookmark_for("https://a.com").is_none() && s.tree(0).len() == 2);
    }
    #[test]
    fn logins_never_cross_sites() {
        let s = Store::memory().unwrap();
        s.save_cred("https://accounts.bank.com", "me", b"1", None).unwrap();
        s.save_cred("https://evilbank.com", "me", b"2", None).unwrap();
        s.save_cred("https://alice.github.io", "al", b"3", None).unwrap();
        s.save_cred("http://192.168.0.1", "admin", b"4", None).unwrap();
        let n = |u| s.creds_for(u).len();
        assert_eq!(n("https://www.bank.com/login"), 1);
        assert_eq!(n("https://bank.com.evil.net/"), 0);
        assert_eq!(n("http://accounts.bank.com/"), 0, "https login offered to http page");
        assert_eq!(n("https://bob.github.io/"), 0, "shared hosting must not share logins");
        assert_eq!(n("http://192.168.0.1/"), 1);
        assert_eq!(n("http://10.168.0.1/"), 0);
        assert_eq!(n("file:///c:/x.html"), 0);
        assert!(!s.save_cred("https://accounts.bank.com", "me", b"9", None).unwrap());
        assert_eq!(s.creds_for("https://accounts.bank.com/")[0].secret, b"9");
    }
}
