//! Filter list refreshes and app updates.
use super::{post_bg, sys, Bg};
use sha2::{Digest, Sha256};
use slipway_core::blocker::LISTS;
use std::{fs, io::Read, path::PathBuf, time::Duration};

pub const REPO: &str = "kirby2xx/slipway";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .timeout_global(Some(Duration::from_secs(300)))
        .https_only(true)
        .user_agent(format!("Slipway/{VERSION}"))
        .build()
        .into()
}
fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).call().map_err(|e| e.to_string())?;
    let mut v = vec![];
    r.body_mut().as_reader().take(max + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
    if v.len() as u64 > max { return Err("too big".into()) }
    Ok(v)
}

pub fn lists_dir() -> PathBuf { sys::data_dir().join("lists") }

pub fn refresh_lists() {
    std::thread::spawn(|| {
        let dir = lists_dir();
        let _ = fs::create_dir_all(&dir);
        let mut ok = 0;
        for (name, url, _) in LISTS {
            match get(url, 30_000_000) {
                // A truncated or error page must never replace a working list.
                Ok(b) if b.len() > 5_000 && std::str::from_utf8(&b).is_ok() && !b.trim_ascii_start().starts_with(b"<") => {
                    let tmp = dir.join(format!("{name}.tmp"));
                    if fs::write(&tmp, &b).is_ok() && fs::rename(&tmp, dir.join(name)).is_ok() { ok += 1 }
                }
                Ok(_) => sys::log(&format!("list {name}: unexpected content")),
                Err(e) => sys::log(&format!("list {name}: {e}")),
            }
        }
        if ok > 0 { post_bg(Bg::ListsFresh) }
    });
}

fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| s.trim_start_matches('v').split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    p(a) > p(b)
}

/// Checks GitHub for a newer release, downloads it and verifies it.
pub fn check_update(asked: Option<(super::Src, i64)>) {
    std::thread::spawn(move || {
        let run = || -> Result<Option<(String, PathBuf)>, String> {
            let j: serde_json::Value = serde_json::from_slice(&get(&format!("https://api.github.com/repos/{REPO}/releases/latest"), 2_000_000)?).map_err(|e| e.to_string())?;
            let tag = j["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
            if !newer(&tag, VERSION) || !tag.bytes().all(|b| b.is_ascii_digit() || b == b'.') { return Ok(None) }
            let a = j["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"] == "Slipway-Setup.exe")).ok_or("that release has no installer")?;
            let want = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or("that release has no checksum")?.to_lowercase();
            let url = a["browser_download_url"].as_str().filter(|u| u.starts_with(&format!("https://github.com/{REPO}/"))).ok_or("unexpected download address")?;
            let bytes = get(url, 200_000_000)?;
            let have: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            if have != want { return Err("the download didn't match its checksum".into()) }
            let dir = sys::data_dir().join("update");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let p = dir.join(format!("Slipway-Setup-{tag}.exe"));
            fs::write(&p, bytes).map_err(|e| e.to_string())?;
            Ok(Some((tag, p)))
        };
        let r = run();
        if let Err(e) = &r { sys::log(&format!("update: {e}")) }
        post_bg(Bg::Update(r, asked));
    });
}
