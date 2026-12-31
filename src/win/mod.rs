//! The browser window: tabs, toolbar, popups and everything they ask for.
mod net;
mod sys;
mod view;

use serde_json::{json, Value};
use slipway_core::{blocker::Blocker, debounce::Debounce, import, omni, store::{Flag, Store, BAR}};
use std::{cell::{Cell, RefCell}, collections::{HashMap, VecDeque}, path::{Path, PathBuf}, rc::Rc, sync::{atomic::{AtomicIsize, Ordering}, Mutex}, time::{Duration, Instant}};
use view::{create, getb, gets, Kind, Shared, View};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::System::{Com::*, DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW};
use windows::Win32::UI::{Controls::MARGINS, HiDpi::*, WindowsAndMessaging::*};

pub enum Ev {
    Created(Kind, i64, Result<View>),
    NavStart(Kind, i64, String),
    Nav(Kind, i64),
    NavDone(Kind, i64, bool, bool),
    Title(Kind, i64),
    Audio(Kind, i64),
    Icon(String, Vec<u8>),
    NewWindow(i64, ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral, String),
    CloseSelf(Kind, i64),
    PageFull(i64, bool),
    Msg(Kind, i64, String, String),
    Key(&'static str),
    Go(Kind, i64, String, bool),
    OpenBehind(i64, String),
    Download(ICoreWebView2DownloadOperation, String),
    Slept(i64, bool),
    Reply(Src, i64, Value),
    EngineDied,
    PopupLost(isize),
    Exts(Vec<Value>),
    ExtsStale,
    ExtSize(i64, String),
    Moving,
    Layout,
    Tick,
    External(String),
    Dirty,
}

/// Which of our own pages asked for something.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Src { Chrome, Popup, Page(i64) }

/// Results from background threads.
pub enum Bg {
    Hello(bool),
    Picked(sys::Pick, Src, i64, Option<PathBuf>),
    Blocker(Box<Blocker>),
    ListsFresh,
    Update(std::result::Result<Option<(String, PathBuf)>, String>, Option<(Src, i64)>),
    Reply(Src, i64, Value),
    Imported(Src, i64, Value),
    AddExt(Src, i64, PathBuf),
}

const WM_PUMP: u32 = WM_APP + 1;
static MAIN: AtomicIsize = AtomicIsize::new(0);
static BGQ: Mutex<VecDeque<Bg>> = Mutex::new(VecDeque::new());
thread_local! {
    pub static BOUNCE: RefCell<Debounce> = Default::default();
    /// Changes every start, so fingerprint noise can't be matched up over time.
    pub static SEED: u32 = { use std::hash::{BuildHasher, Hasher}; std::collections::hash_map::RandomState::new().build_hasher().finish() as u32 };
    static Q: RefCell<VecDeque<Ev>> = Default::default();
    static APP: RefCell<Option<App>> = Default::default();
    static STORE: RefCell<Option<Store>> = Default::default();
    static BLOCKER: RefCell<Option<Box<Blocker>>> = Default::default();
    pub static ENV: RefCell<Option<ICoreWebView2Environment>> = Default::default();
    pub static CFG: RefCell<Value> = RefCell::new(Value::Null);
    pub static TALLY: Cell<i64> = const { Cell::new(0) };
    /// Icons seen in private windows live only in memory.
    static MEM_ICONS: RefCell<HashMap<String, Vec<u8>>> = Default::default();
    static FRAME: Cell<(u32, bool)> = const { Cell::new((0x33241b, true)) };
    static FULL: Cell<bool> = const { Cell::new(false) };
}
fn poke() {
    let h = MAIN.load(Ordering::Relaxed);
    if h != 0 { unsafe { let _ = PostMessageW(Some(HWND(h as _)), WM_PUMP, WPARAM(0), LPARAM(0)); } }
}
/// Engine events never touch the app directly; they queue here and run one at a time.
pub fn push(e: Ev) { Q.with(|q| q.borrow_mut().push_back(e)); poke(); }
pub fn post_bg(b: Bg) { if let Ok(mut q) = BGQ.lock() { q.push_back(b) } poke(); }
pub fn with_store<R>(f: impl FnOnce(&Store) -> R) -> R { STORE.with(|s| f(s.borrow().as_ref().expect("store is opened first"))) }
pub fn with_blocker<R>(f: impl FnOnce(&Blocker) -> R) -> Option<R> { BLOCKER.with(|b| b.borrow().as_ref().map(|b| f(b))) }
pub fn icon(host: &str) -> Option<Vec<u8>> {
    let get = |h: &str| MEM_ICONS.with(|m| m.borrow().get(h).cloned()).or_else(|| with_store(|s| s.icon(h)));
    get(host).or_else(|| get(&format!("www.{host}"))).or_else(|| host.strip_prefix("www.").and_then(get))
}

struct Tab {
    id: i64,
    url: String,
    title: String,
    view: Option<View>,
    shared: Rc<Shared>,
    creating: bool,
    loading: bool,
    audio: bool,
    muted: bool,
    asleep: bool,
    back: bool,
    forward: bool,
    used: Instant,
    /// Host we guessed https for; falls back to http if it can't be reached.
    guessed: Option<String>,
    popup_of: Option<(ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>,
    last_user: String,
    logins: usize,
    marked: bool,
}
struct Offer { tab: i64, origin: String, user: String, pw: String, at: Instant, shown: bool }

struct App {
    hwnd: HWND,
    pop: HWND,
    private: bool,
    primary: bool,
    chrome: Option<View>,
    popup: Option<View>,
    popup_ready: bool,
    pop_state: Option<PopState>,
    pop_closed: (String, Instant),
    panel: Option<Tab>,
    tabs: Vec<Tab>,
    active: i64,
    next: i64,
    closed: Vec<(String, String)>,
    dirty: bool,
    save_session: bool,
    ticks: u64,
    gaming: bool,
    game_manual: bool,
    last_ram: u64,
    offer: Option<Offer>,
    unlocked: Option<Instant>,
    waiting: Option<(Src, i64, i64, bool)>,
    copied: Option<(u32, Instant)>,
    csv: Option<PathBuf>,
    update: Option<(String, PathBuf)>,
    checking: bool,
    update_msg: String,
    downloads: Vec<ICoreWebView2DownloadOperation>,
    placement: Option<WINDOWPLACEMENT>,
    page_full: bool,
    chrome_ready: bool,
    xpop: HWND,
    exts: Vec<Value>,
    ext_win: Option<ExtWin>,
    ext_closed: (String, Instant),
    test: Option<Vec<&'static str>>,
}
/// An extension's open window.
struct ExtWin { id: i64, ext: String, url: String, x: i32, y: i32, view: Option<View> }
struct PopState { kind: String, x: i32, y: i32, right: bool, activate: bool }

impl App {
    // ---------------------------------------------------------------- helpers
    fn scale(&self) -> f64 { unsafe { GetDpiForWindow(self.hwnd) as f64 / 96.0 } }
    fn cfg(&self, k: &str) -> Value { CFG.with(|c| c.borrow()[k].clone()) }
    fn on(&self, k: &str) -> bool { self.cfg(k) == true }
    fn tab(&mut self, id: i64) -> Option<&mut Tab> { self.tabs.iter_mut().find(|t| t.id == id) }
    fn slot(&mut self, kind: Kind, id: i64) -> Option<&mut Tab> { if kind == Kind::Panel { self.panel.as_mut().filter(|p| p.id == id) } else { self.tab(id) } }
    fn cur(&mut self) -> Option<&mut Tab> { let a = self.active; self.tab(a) }
    fn tell(&self, src: Src, v: &Value) {
        match src {
            Src::Chrome => { if let Some(c) = &self.chrome { c.post(v) } }
            Src::Popup => { if let Some(c) = &self.popup { c.post(v) } }
            Src::Page(id) => {
                // The page may have moved on to a website since it asked.
                if let Some(v2) = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.view.as_ref()).filter(|v| omni::is_internal(&v.source())) { v2.post(v) }
            }
        }
    }
    fn reply(&self, src: Src, id: i64, data: Value) { self.tell(src, &json!({"re": id, "data": data})) }

    // ---------------------------------------------------------------- tabs
    fn blank(&mut self, kind: Kind, url: &str) -> Tab {
        self.next += 1;
        let shared = Shared::new(self.next, kind);
        *shared.doc.borrow_mut() = String::new();
        Tab { id: self.next, url: url.into(), title: String::new(), view: None, shared, creating: false, loading: false, audio: false, muted: false, asleep: false, back: false, forward: false, used: Instant::now(), guessed: None, popup_of: None, last_user: String::new(), logins: 0, marked: false }
    }
    fn open(&mut self, url: &str, front: bool, after: Option<i64>) -> i64 {
        let t = self.blank(Kind::Tab, url);
        let id = t.id;
        let at = after.and_then(|a| self.tabs.iter().position(|t| t.id == a)).map(|i| i + 1).unwrap_or(self.tabs.len());
        self.tabs.insert(at, t);
        if front { self.activate(id) } else { self.wake(id) }
        self.changed();
        id
    }
    fn new_tab(&mut self) {
        self.open(&format!("{}newtab", omni::INTERNAL), true, None);
        self.focus_address(true);
    }
    fn focus_address(&mut self, clear: bool) {
        if FULL.get() { self.fullscreen(false) }
        if let Some(c) = &self.chrome { c.focus(); c.post(&json!({"t": "focus", "clear": clear})) }
    }
    /// Makes sure a tab has a live view.
    fn wake(&mut self, id: i64) {
        let (hwnd, private) = (self.hwnd, self.private);
        let Some(t) = self.tab(id) else { return };
        t.asleep = false;
        if let Some(v) = &t.view {
            unsafe {
                if let Ok(w3) = v.wv.cast::<ICoreWebView2_3>() { if getb(|p| w3.IsSuspended(p)) { let _ = w3.Resume(); } }
                if let Ok(w19) = v.wv.cast::<ICoreWebView2_19>() { let _ = w19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL); }
            }
        } else if !t.creating && ENV.with(|e| e.borrow().is_some()) {
            t.creating = true;
            t.loading = true;
            create(t.shared.clone(), private, hwnd);
        }
    }
    fn activate(&mut self, id: i64) {
        if self.tab(id).is_none() { return }
        let old = self.active;
        if old != id && self.on("autoPip") { if let Some(v) = self.tab(old).and_then(|t| t.view.as_ref()) { v.eval_as_user(PIP_AUTO) } }
        self.hide_popup();
        self.active = id;
        self.wake(id);
        if let Some(t) = self.tab(id) { t.used = Instant::now() }
        if let Some(t) = self.tab(old) { t.used = Instant::now() }
        self.refresh(Kind::Tab, id);
        self.layout();
        if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) { v.focus() }
        self.changed();
    }
    fn close(&mut self, id: i64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        if !self.private && !omni::is_internal(&t.url) { self.closed.push((t.url.clone(), t.title.clone())); if self.closed.len() > 30 { self.closed.remove(0); } }
        if self.offer.as_ref().is_some_and(|o| o.tab == id) { self.offer = None }
        if FULL.get() && self.page_full && id == self.active { self.fullscreen(false) }
        if self.tabs.is_empty() {
            // Closing the last tab closes the window. Next start opens a fresh one.
            if self.primary { with_store(|s| s.put("session", "[]")); self.primary = false; }
            unsafe { let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            return;
        }
        if self.active == id { let n = self.tabs[i.min(self.tabs.len() - 1)].id; self.activate(n) }
        drop(t);
        self.changed();
    }
    fn go(&mut self, id: i64, text: &str) {
        let engine = self.cfg("engine").as_str().unwrap_or("").to_string();
        let t = omni::resolve(text, &engine);
        let Some(tab) = self.tab(id) else { return };
        tab.guessed = t.guessed_https.then(|| omni::host(&t.url));
        Self::load(tab, &t.url);
        self.wake(id);
        self.changed();
    }
    fn load(tab: &mut Tab, url: &str) {
        tab.url = url.to_string();
        tab.loading = true;
        if let Some(v) = &tab.view {
            tab.shared.allow_internal.set(omni::is_internal(url));
            tab.loading = v.go(url);
        }
    }
    fn open_page(&mut self, page: &str) {
        let url = format!("{}{page}", omni::INTERNAL);
        let base = url.split('#').next().unwrap_or("").to_string();
        if let Some(id) = self.tabs.iter().find(|t| t.url.split('#').next() == Some(&base)).map(|t| t.id) {
            self.activate(id);
            if url.contains('#') { if let Some(t) = self.tab(id) { Self::load(t, &url) } }
            return;
        }
        let here = self.active;
        if self.cur().is_some_and(|t| t.url.ends_with("/newtab")) { if let Some(t) = self.cur() { Self::load(t, &url) } self.changed(); return }
        self.open(&url, true, Some(here));
    }
    fn refresh(&mut self, kind: Kind, id: i64) {
        let Some(t) = self.slot(kind, id) else { return };
        if let Some(v) = &t.view {
            let src = v.source();
            if !src.is_empty() && !(t.loading && src == "about:blank") { t.url = src }
            unsafe { t.back = getb(|p| v.wv.CanGoBack(p)); t.forward = getb(|p| v.wv.CanGoForward(p)); }
            let title = gets(|p| unsafe { v.wv.DocumentTitle(p) });
            if !title.is_empty() { t.title = title }
        }
        let url = t.url.clone();
        t.logins = with_store(|s| s.creds_for(&url).len());
        t.marked = with_store(|s| s.bookmark_for(&url).is_some());
    }
    fn changed(&mut self) { self.dirty = true; self.save_session = true; }

    /// Drops a tab's page from memory. It reloads when you come back to it.
    fn unload(&mut self, id: i64) {
        if id == self.active { return }
        if let Some(t) = self.tab(id).filter(|t| t.view.is_some()) {
            t.view = None;
            t.asleep = true;
            t.loading = false;
            let sh = Shared::new(id, Kind::Tab);
            t.shared = sh;
            self.dirty = true;
        }
    }
    /// Pauses a tab but keeps the page exactly as it was.
    fn sleep(&mut self, id: i64) {
        if id == self.active { return }
        let Some(t) = self.tab(id) else { return };
        if t.audio || t.asleep || t.loading { return }
        let Some(v) = &t.view else { return };
        unsafe {
            if let Ok(w19) = v.wv.cast::<ICoreWebView2_19>() { let _ = w19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW); }
            if let Ok(w3) = v.wv.cast::<ICoreWebView2_3>() {
                let _ = w3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(move |r, ok| { push(Ev::Slept(id, r.is_ok() && ok)); Ok(()) })));
            }
        }
    }
    fn others(&self) -> Vec<i64> { self.tabs.iter().filter(|t| t.id != self.active).map(|t| t.id).collect() }

    // ---------------------------------------------------------------- layout
    fn chrome_h(&self) -> f64 {
        let compact = self.cfg("density") == "compact";
        let (a, b, c) = if compact { (34.0, 38.0, 28.0) } else { (40.0, 44.0, 32.0) };
        a + b + if self.on("bookmarksBar") { c } else { 0.0 }
    }
    fn top(&self) -> i32 { unsafe { if IsZoomed(self.hwnd).as_bool() || FULL.get() { 0 } else { (4.0 * self.scale()) as i32 } } }
    fn layout(&mut self) {
        let mut r = RECT::default();
        unsafe { let _ = GetClientRect(self.hwnd, &mut r); }
        if r.right <= 0 || r.bottom <= 0 { return }
        let (s, full) = (self.scale(), FULL.get());
        let top = self.top();
        let ch = if full { 0 } else { top + (self.chrome_h() * s).round() as i32 };
        let pw = if full || self.panel.is_none() { 0 } else { ((400.0 * s) as i32).min(r.right / 2) };
        unsafe {
            if let Some(c) = &self.chrome {
                let _ = c.ctl.SetBounds(RECT { left: 0, top, right: r.right, bottom: ch.max(top) });
                let _ = c.ctl.SetIsVisible(!full);
            }
            if let Some(v) = self.panel.as_ref().and_then(|p| p.view.as_ref()) {
                let _ = v.ctl.SetBounds(RECT { left: r.right - pw + (s as i32).max(1), top: ch, right: r.right, bottom: r.bottom });
                let _ = v.ctl.SetIsVisible(!full);
            }
            let area = RECT { left: 0, top: ch, right: r.right - pw, bottom: r.bottom };
            let a = self.active;
            if let Some(v) = self.tabs.iter().find(|t| t.id == a).and_then(|t| t.view.as_ref()) {
                let _ = v.ctl.SetBounds(area);
                let _ = v.ctl.SetIsVisible(true);
            }
            for t in self.tabs.iter().filter(|t| t.id != a) { if let Some(v) = &t.view { let _ = v.ctl.SetIsVisible(false); let _ = v.ctl.SetBounds(area); } }
        }
    }
    fn fullscreen(&mut self, on: bool) {
        if on == FULL.get() { return }
        self.hide_popup();
        unsafe {
            if on {
                let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(self.hwnd, &mut p);
                self.placement = Some(p);
                FULL.set(true);
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
                let m = mi.rcMonitor;
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_FRAMECHANGED);
            } else {
                FULL.set(false);
                self.page_full = false;
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
                if let Some(p) = self.placement.take() { let _ = SetWindowPlacement(self.hwnd, &p); }
                let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            }
        }
        self.layout();
    }

    // ---------------------------------------------------------------- popups
    fn show_popup(&mut self, kind: &str, data: Value, x: f64, y: f64, right: bool, activate: bool) {
        if !self.popup_ready { return }
        if activate && self.pop_closed.0 == kind && self.pop_closed.1.elapsed() < Duration::from_millis(250) { return }
        let s = self.scale();
        let mut p = POINT { x: (x * s) as i32, y: (y * s) as i32 };
        unsafe { let _ = ClientToScreen(self.hwnd, &mut p); }
        self.pop_state = Some(PopState { kind: kind.into(), x: p.x, y: p.y, right, activate });
        self.tell(Src::Popup, &json!({"t": "popup", "kind": kind, "data": data, "focus": activate}));
    }
    /// The popup has measured itself, so it can be placed and shown.
    fn size_popup(&mut self, w: f64, h: f64) {
        let Some(p) = &self.pop_state else { return };
        let s = self.scale();
        let (w, h) = ((w * s).ceil() as i32, (h * s).ceil() as i32);
        unsafe {
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST), &mut mi);
            let m = mi.rcWork;
            let x = (if p.right { p.x - w } else { p.x }).min(m.right - w).max(m.left);
            let y = p.y.min(m.bottom - h).max(m.top);
            let was = IsWindowVisible(self.pop).as_bool();
            let _ = SetWindowPos(self.pop, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            if let Some(v) = &self.popup {
                let _ = v.ctl.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h });
                if p.activate && !was { let _ = SetForegroundWindow(self.pop); v.focus(); }
            }
        }
    }
    fn hide_popup(&mut self) {
        if let Some(p) = self.pop_state.take() {
            self.pop_closed = (p.kind, Instant::now());
            unsafe { let _ = ShowWindow(self.pop, SW_HIDE); }
        }
    }
    fn popup_is(&self, kind: &str) -> bool { self.pop_state.as_ref().is_some_and(|p| p.kind == kind) }
    fn popup_data(&mut self, kind: &str, d: &Value) -> Option<Value> {
        let private = self.private;
        Some(match kind {
            "menu" => { let z = self.zoom(None); json!({"zoom": z, "private": private}) }
            "shield" => {
                let t = self.cur()?;
                let host = omni::host(&t.url);
                json!({"on": t.shared.shields.get(), "blocked": t.shared.blocked.get(), "insecure": t.url.starts_with("http://"), "host": host})
            }
            "logins" => {
                let url = self.cur()?.url.clone();
                let items: Vec<Value> = with_store(|s| s.creds_for(&url)).iter().map(|c| json!({"id": c.id, "user": c.user, "host": c.host})).collect();
                json!({"items": items, "w": d["w"]})
            }
            "bookmark" => {
                let t = self.cur()?;
                if omni::is_internal(&t.url) { return None }
                let (url, title) = (t.url.clone(), t.title.clone());
                let had = with_store(|s| s.bookmark_for(&url));
                let id = had.unwrap_or_else(|| with_store(|s| s.add_bookmark(BAR, &title, Some(&url))));
                self.marks_changed();
                with_store(|s| {
                    let (parent, name): (i64, String) = s.db.query_row("SELECT parent,title FROM bookmarks WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or((BAR, title));
                    let mut folders = vec![];
                    fn walk(l: &[Value], depth: usize, out: &mut Vec<Value>) {
                        for n in l.iter().filter(|n| n["url"].is_null()) {
                            out.push(json!({"id": n["id"], "title": format!("{}{}", "\u{2003}".repeat(depth), n["title"].as_str().unwrap_or(""))}));
                            walk(n["kids"].as_array().map(|v| v.as_slice()).unwrap_or(&[]), depth + 1, out);
                        }
                    }
                    walk(&s.tree(0), 0, &mut folders);
                    json!({"id": id, "title": name, "parent": parent, "folders": folders})
                })
            }
            "folder" => json!({"kids": with_store(|s| s.tree(d["id"].as_i64().unwrap_or(-1)))}),
            "tabmenu" => { let id = d["id"].as_i64()?; json!({"id": id, "muted": self.tab(id)?.muted}) }
            "markmenu" => d.clone(),
            "panels" => { let open = self.panel.is_some(); let web = self.cur().map(|t| t.url.clone()).filter(|u| u.starts_with("http") && !omni::is_internal(u)); json!({"panels": self.cfg("panels"), "open": open, "web": web}) }
            "update" => { if self.update.is_none() && !self.checking { self.checking = true; net::check_update(None) } self.update_state() }
            "exts" => json!({"items": self.exts, "hidden": self.cfg("extHidden"), "x": d["x"], "y": d["y"]}),
            "perf" => {
                self.last_ram = sys::memory_mb(&self.pids());
                let asleep = self.tabs.iter().filter(|t| t.asleep || t.view.is_none()).count();
                json!({"ram": self.last_ram, "awake": self.tabs.len() - asleep, "asleep": asleep, "cap": self.cfg("ramCapMb"), "auto": self.on("gameMode"), "now": self.gaming})
            }
            _ => return None,
        })
    }
    fn update_state(&self) -> Value { json!({"version": net::VERSION, "ready": self.update.as_ref().map(|u| &u.0), "checking": self.checking, "msg": self.update_msg}) }
    fn pids(&self) -> Vec<u32> {
        let mut v = vec![std::process::id()];
        ENV.with(|e| unsafe {
            let Some(e8) = e.borrow().as_ref().and_then(|e| e.cast::<ICoreWebView2Environment8>().ok()) else { return };
            let Ok(l) = e8.GetProcessInfos() else { return };
            let mut n = 0u32;
            let _ = l.Count(&mut n);
            for i in 0..n { if let Ok(p) = l.GetValueAtIndex(i) { let mut id = 0i32; if p.ProcessId(&mut id).is_ok() { v.push(id as u32) } } }
        });
        v
    }
    fn zoom(&mut self, d: Option<i64>) -> i64 {
        let Some(v) = self.cur().and_then(|t| t.view.as_ref()) else { return 100 };
        let mut z = 1.0;
        unsafe {
            let _ = v.ctl.ZoomFactor(&mut z);
            if let Some(d) = d {
                const STEPS: [f64; 15] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 3.0, 4.0];
                z = match d { 0 => 1.0, 1 => STEPS.iter().copied().find(|s| *s > z + 0.01).unwrap_or(4.0), _ => STEPS.iter().rev().copied().find(|s| *s < z - 0.01).unwrap_or(0.25) };
                let _ = v.ctl.SetZoomFactor(z);
            }
        }
        (z * 100.0).round() as i64
    }

    // ---------------------------------------------------------------- state to the toolbar
    fn push_state(&mut self) {
        self.dirty = false;
        if !self.chrome_ready { return }
        let a = self.active;
        let tabs: Vec<Value> = self.tabs.iter().map(|t| json!({
            "id": t.id, "url": t.url, "display": omni::display(&t.url), "title": if omni::is_internal(&t.url) && t.title.is_empty() { "New tab" } else { &t.title },
            "active": t.id == a, "loading": t.loading, "audio": t.audio, "muted": t.muted, "asleep": t.asleep, "back": t.back, "forward": t.forward,
            "blocked": t.shared.blocked.get(), "shields": t.shared.shields.get(), "insecure": t.url.starts_with("http://") && !t.url.starts_with("http://localhost") && !t.url.starts_with("http://127."),
            "logins": t.logins, "marked": t.marked,
        })).collect();
        let max = unsafe { IsZoomed(self.hwnd).as_bool() };
        self.tell(Src::Chrome, &json!({"t": "state", "tabs": tabs, "max": max, "private": self.private, "gaming": self.gaming, "exts": self.exts, "update": self.update.as_ref().map(|u| &u.0)}));
        if let Some(t) = self.cur() {
            let title = if t.title.is_empty() { "Slipway".to_string() } else { format!("{} - Slipway", t.title) };
            unsafe { let _ = SetWindowTextW(self.hwnd, &HSTRING::from(title)); }
        }
    }
    fn marks_changed(&mut self) {
        let m = with_store(|s| s.tree(BAR));
        let m: Vec<Value> = m.into_iter().take(80).map(|mut b| { if let Some(o) = b.as_object_mut() { o.remove("kids"); } b }).collect();
        self.tell(Src::Chrome, &json!({"t": "marks", "marks": m}));
        let a = self.active;
        self.refresh(Kind::Tab, a);
        self.dirty = true;
    }
    fn settings_changed(&mut self) {
        let s = with_store(|s| s.settings());
        CFG.with(|c| *c.borrow_mut() = s.clone());
        let m = json!({"t": "settings", "settings": s});
        self.tell(Src::Chrome, &m);
        self.tell(Src::Popup, &m);
        let ids: Vec<i64> = self.tabs.iter().filter(|t| omni::is_internal(&t.url)).map(|t| t.id).collect();
        for id in ids { self.tell(Src::Page(id), &m) }
        self.layout();
        self.dirty = true;
    }
    fn save_tabs(&mut self) {
        self.save_session = false;
        if !self.primary || self.private { return }
        let l: Vec<Value> = self.tabs.iter().filter(|t| !t.url.is_empty()).map(|t| json!({"url": t.url, "title": t.title, "active": t.id == self.active})).collect();
        with_store(|s| s.put("session", &Value::from(l).to_string()));
    }

    // ---------------------------------------------------------------- requests from our own pages
    fn command(&mut self, src: Src, m: Value) {
        let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let n = |k: &str| m[k].as_i64().unwrap_or(-1);
        let id = n("id");
        let hwnd = self.hwnd.0 as isize;
        match m["c"].as_str().unwrap_or("") {
            "ready" => {
                let set = json!({"t": "settings", "settings": CFG.with(|c| c.borrow().clone())});
                if src == Src::Popup { self.popup_ready = true }
                if src == Src::Chrome { self.chrome_ready = true; self.push_state(); }
                self.tell(src, &set);
                if src == Src::Chrome { self.load_exts(); self.marks_changed(); if self.cur().is_some_and(|t| t.url.ends_with("/newtab")) { self.focus_address(true) } }
            }
            "frame" => {
                if let Some(c) = u32::from_str_radix(s("color").trim_start_matches('#'), 16).ok() {
                    let bgr = (c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff;
                    let dark = m["dark"] == true;
                    FRAME.set((bgr, dark));
                    unsafe {
                        for w in [self.hwnd, self.pop, self.xpop] { style_window(w) }
                        let _ = InvalidateRect(Some(self.hwnd), None, true);
                        if let Some(p) = self.chrome.as_ref().and_then(|c| c.wv.cast::<ICoreWebView2_13>().ok()).and_then(|w| w.Profile().ok()) {
                            let _ = p.SetPreferredColorScheme(if dark { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK } else { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT });
                        }
                    }
                }
            }
            // window
            "win.min" => unsafe { let _ = ShowWindow(self.hwnd, SW_MINIMIZE); },
            "win.max" => unsafe { let _ = ShowWindow(self.hwnd, if IsZoomed(self.hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); },
            "win.close" => unsafe { let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
            "win.new" => sys::spawn_self(if self.private { "--private" } else { "--new-window" }),
            "win.private" => sys::spawn_self("--private"),
            // tabs and moving about
            "tab.new" => self.new_tab(),
            "tab.activate" => self.activate(id),
            "tab.close" => self.close(id),
            "tab.move" => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) { let t = self.tabs.remove(i); let to = (n("to").max(0) as usize).min(self.tabs.len()); self.tabs.insert(to, t); self.changed(); }
            }
            "tab.mute" => if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) { unsafe { if let Ok(w8) = v.wv.cast::<ICoreWebView2_8>() { let _ = w8.SetIsMuted(!getb(|p| w8.IsMuted(p))); } } },
            "tab.reload" => if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.Reload(); } },
            "tab.dup" => if let Some(u) = self.tab(id).map(|t| t.url.clone()) { self.open(&u, true, Some(id)); },
            "tab.sleep" => { if id == self.active { if let Some(o) = self.others().last().copied() { self.activate(o) } } self.sleep(id) }
            "tab.others" => { self.activate(id); for o in self.others() { self.close(o) } }
            "tab.right" => { let v: Vec<i64> = self.tabs.iter().skip_while(|t| t.id != id).skip(1).map(|t| t.id).collect(); if v.contains(&self.active) { self.activate(id) } for o in v { self.close(o) } }
            "tab.reopen" => if let Some((u, _)) = self.closed.pop() { self.open(&u, true, None); },
            "sleep.all" => for o in self.others() { self.sleep(o) },
            "go" => {
                let here = if let Src::Page(p) = src { p } else { self.active };
                if m["newtab"] == true {
                    let engine = self.cfg("engine").as_str().unwrap_or("").to_string();
                    let u = omni::resolve(&s("text"), &engine).url;
                    self.open(&u, m["background"] != true, Some(here));
                } else { self.go(here, &s("text")) }
                if src == Src::Popup { if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.focus() } }
            }
            "back" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.GoBack(); } },
            "forward" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.GoForward(); } },
            "reload" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.Reload(); } },
            "stop" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.Stop(); } },
            "focus.page" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.focus() },
            "pip" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.eval_as_user(PIP) },
            "print" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { if let Ok(w) = v.wv.cast::<ICoreWebView2_16>() { let _ = w.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER); } } },
            "devtools" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.OpenDevToolsWindow(); } },
            "downloads.show" => if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { if let Ok(w) = v.wv.cast::<ICoreWebView2_9>() { let _ = if getb(|p| w.IsDefaultDownloadDialogOpen(p)) { w.CloseDefaultDownloadDialog() } else { w.OpenDefaultDownloadDialog() }; } } },
            "zoom" => { let z = self.zoom(m["d"].as_i64()); self.tell(Src::Popup, &json!({"t": "zoom", "zoom": z})) }
            "open" => self.open_page(&s("page")),
            // address bar
            "suggest" => {
                let q = s("q");
                let engine = self.cfg("engine").as_str().unwrap_or("").to_string();
                let first = omni::resolve(&q, &engine);
                let searching = first.url == omni::search_url(&engine, &q);
                let mut items = vec![if searching { json!({"search": omni::engine_name(&engine), "title": q}) } else { json!({"url": first.url, "title": q, "display": "Go to address"}) }];
                let ql = q.to_lowercase();
                for t in self.tabs.iter().filter(|t| t.id != self.active && !omni::is_internal(&t.url) && (t.title.to_lowercase().contains(&ql) || t.url.contains(&ql))).take(2) {
                    items.push(json!({"tab": t.id, "url": t.url, "title": t.title, "display": t.url}));
                }
                for mut x in with_store(|s| s.suggest(&q, 7)) {
                    if items.iter().any(|i| i["url"] == x["url"]) { continue }
                    let u = x["url"].as_str().unwrap_or("").to_string();
                    x["display"] = u.trim_start_matches("https://").trim_end_matches('/').into();
                    items.push(x);
                }
                if !searching { items.push(json!({"search": omni::engine_name(&engine), "title": q, "url": omni::search_url(&engine, &q), "display": q})); }
                items.truncate(8);
                self.tell(Src::Chrome, &json!({"t": "sugg", "items": items}));
                let (x, y) = (m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0) + self.top() as f64 / self.scale());
                self.show_popup("suggest", json!({"items": items, "w": m["w"], "sel": -1}), x, y, false, false);
            }
            "popup.sel" => self.tell(Src::Popup, &json!({"t": "sel", "i": m["i"]})),
            // popups
            "popup" => {
                let kind = s("kind");
                let mut d = m["data"].clone();
                if !d.is_object() { d = json!({}) }
                if let Some(data) = self.popup_data(&kind, &d) {
                    let y = m["y"].as_f64().unwrap_or(0.0) + self.top() as f64 / self.scale();
                    self.show_popup(&kind, data, m["x"].as_f64().unwrap_or(0.0), y, m["right"] == true, true);
                }
            }
            "popup.size" => self.size_popup(m["w"].as_f64().unwrap_or(1.0), m["h"].as_f64().unwrap_or(1.0)),
            "popup.hide" => {
                let k = s("kind");
                if k.is_empty() || self.popup_is(&k) {
                    let active = self.pop_state.as_ref().is_some_and(|p| p.activate);
                    self.hide_popup();
                    if active { unsafe { let _ = SetForegroundWindow(self.hwnd); } if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.focus() } }
                }
            }
            "panel.open" => {
                let url = s("url");
                if url.starts_with("http") && !omni::is_internal(&url) {
                    let mut t = self.blank(Kind::Panel, &url);
                    t.creating = true;
                    create(t.shared.clone(), self.private, self.hwnd);
                    self.panel = Some(t);
                    self.layout();
                }
            }
            "panel.close" => { self.panel = None; self.layout() }
            // settings
            "set" => {
                let k = s("k");
                with_store(|st| st.set_setting(&k, m["v"].clone()));
                self.settings_changed();
                if k == "customRules" || k == "hideBanners" { load_blocker() }
                if k == "gameMode" && m["v"] == false && !self.game_manual { self.game(false) }
            }
            "game" => { self.game_manual = m["on"] == true; self.game(self.game_manual) }
            "default" => sys::open_shell("ms-settings:defaultapps?registeredAppUser=Slipway", ""),
            "shield.site" => {
                with_store(|st| st.set_flag(Flag::ShieldsOff, &s("host"), m["on"] != true));
                if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { unsafe { let _ = v.wv.Reload(); } }
            }
            // bookmarks and history
            "bookmark.save" => { with_store(|st| { st.edit_bookmark(id, &s("title"), None); let _ = st.db.execute("UPDATE bookmarks SET parent=?1 WHERE id=?2 AND id>2 AND EXISTS(SELECT 1 FROM bookmarks WHERE id=?1 AND url IS NULL)", [n("parent"), id]); }); self.marks_changed() }
            "bookmark.rename" => { with_store(|st| st.edit_bookmark(id, &s("title"), None)); self.marks_changed() }
            "bookmark.delete" => { with_store(|st| st.delete_bookmark(id)); self.marks_changed() }
            "history.forget" => with_store(|st| st.forget(&s("url"))),
            "download.show" => if let Some(p) = with_store(|st| st.download_path(id)) { sys::reveal(&p) },
            // logins
            "login.fill" => self.fill(id),
            "login.save" => if let Some(o) = self.offer.take() {
                if let Some(x) = sys::seal(o.pw.as_bytes()) { let _ = with_store(|st| st.save_cred(&o.origin, &o.user, &x, None)); }
                let a = self.active; self.refresh(Kind::Tab, a); self.dirty = true;
            },
            "login.never" => if let Some(o) = self.offer.take() { with_store(|st| st.set_flag(Flag::NeverSave, &omni::host(&o.origin), true)) },
            "login.delete" => with_store(|st| st.delete_cred(n("cred"))),
            c @ ("login.reveal" | "login.copy") => {
                let w = (src, id, n("cred"), c == "login.copy");
                if self.on("vaultLock") && !self.unlocked.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
                    if self.waiting.replace(w).is_none() { sys::hello(hwnd) }
                } else { self.reveal(w) }
            }
            // questions
            "q.newtab" => {
                let mut sites = with_store(|st| st.top_sites(8));
                if sites.is_empty() { sites = with_store(|st| st.tree(BAR)).into_iter().filter(|b| b["url"].is_string()).take(8).collect() }
                let total = with_store(|st| st.get("blocked").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)) + TALLY.get();
                self.reply(src, id, json!({"sites": if self.private { vec![] } else { sites }, "blocked": total, "wallpaper": self.cfg("wallpaper")}))
            }
            "q.about" => {
                let engine = ENV.with(|e| e.borrow().as_ref().map(|e| gets(|p| unsafe { e.BrowserVersionString(p) })).unwrap_or_default());
                let engines: Vec<Value> = omni::ENGINES.iter().map(|e| json!([e.0, e.1])).collect();
                let lists = with_store(|st| st.get("lists_at")).and_then(|v| v.parse::<i64>().ok()).map(|t| match (slipway_core::store::now() - t) / 3600 { 0 => "less than an hour ago".into(), 1 => "an hour ago".into(), h @ 2..=47 => format!("{h} hours ago"), h => format!("{} days ago", h / 24) }).unwrap_or_else(|| "when Slipway was installed".into());
                self.reply(src, id, json!({"version": net::VERSION, "engine": engine, "engines": engines, "isDefault": sys::is_default_browser(), "lists": lists}))
            }
            "q.history" => { let v = with_store(|st| st.history(&s("q"), 150, n("before"))); self.reply(src, id, json!({"items": v})) }
            "q.bookmarks" => { let v = with_store(|st| st.tree(0)); self.reply(src, id, json!({"roots": v})) }
            "q.downloads" => { let v = with_store(|st| st.downloads()); self.reply(src, id, json!({"items": v})) }
            "q.passwords" => { let v = with_store(|st| st.list_creds()); self.reply(src, id, json!({"items": v})) }
            "q.import" => { let r = brave(); self.reply(src, id, json!({"profiles": import::profiles(&r)})) }
            "q.braveext" => { let v = import::valid_profile(&brave(), &s("profile")).map(|p| import::extensions(&p)).unwrap_or_default(); self.reply(src, id, json!({"items": v})) }
            "q.extensions" => self.list_extensions(src, id),
            "clear" => self.clear(src, id),
            "update.again" => {
                let d = self.popup_data("update", &json!({})).unwrap_or_default();
                if let Some(p) = &mut self.pop_state { p.kind = "update".into(); }
                self.tell(Src::Popup, &json!({"t": "popup", "kind": "update", "data": d, "focus": true}));
            }
            "update.check" => net::check_update(Some((src, id))),
            "update.install" => if let Some((_, p)) = &self.update {
                sys::open_shell(&p.to_string_lossy(), "/S /RELAUNCH");
                unsafe { let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            },
            "wallpaper.pick" => sys::pick(sys::Pick::Picture, hwnd, src, id),
            // import
            "import.brave" => {
                let Some(p) = import::valid_profile(&brave(), &s("profile")) else { return self.reply(src, id, json!({"lines": ["That Brave profile couldn't be found."]})) };
                let what: Vec<String> = m["what"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
                std::thread::spawn(move || post_bg(Bg::Imported(src, id, json!({"lines": import_brave(&p, &what)}))));
            }
            "import.csv" => sys::pick(sys::Pick::Csv, hwnd, src, id),
            "import.csv.delete" => { let ok = self.csv.take().is_some_and(|p| std::fs::remove_file(p).is_ok()); self.reply(src, id, json!({"ok": ok})) }
            "ext.import" => {
                let ext = s("ext");
                let from = import::valid_profile(&brave(), &s("profile")).and_then(|p| import::extensions(&p).into_iter().find(|e| e["id"] == ext.as_str() && e["ok"] == true)).and_then(|e| e["dir"].as_str().map(PathBuf::from));
                let Some(from) = from else { return self.reply(src, id, json!({"err": "That extension couldn't be found."})) };
                let to = sys::data_dir().join("extensions").join(&ext);
                std::thread::spawn(move || post_bg(match import::copy_extension(&from, &to) { Ok(()) => Bg::AddExt(src, id, to), Err(e) => Bg::Reply(src, id, json!({"err": e.to_string()})) }));
            }
            "ext.load" => sys::pick(sys::Pick::Folder, hwnd, src, id),
            "ext.open" => self.open_extension(&s("ext"), m["x"].as_f64(), m["y"].as_f64()),
            "ext.enable" | "ext.remove" => self.change_extension(s("ext"), (m["c"] == "ext.enable").then_some(m["on"] == true)),
            other => sys::log(&format!("unknown request {other}")),
        }
    }

    // ---------------------------------------------------------------- logins
    fn fill(&mut self, id: i64) {
        self.hide_popup();
        unsafe { let _ = SetForegroundWindow(self.hwnd); }
        let Some(t) = self.cur() else { return };
        let Some(v) = &t.view else { return };
        // Look the login up again for the page that is open right now, never the one it was offered for.
        let src = v.source();
        let Some(c) = with_store(|s| s.creds_for(&src)).into_iter().find(|c| c.id == id) else { return };
        let Some(pw) = sys::unseal(&c.secret) else { return sys::log("a saved password couldn't be decrypted") };
        let host = src.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("").rsplit('@').next().unwrap_or("").to_string();
        v.focus();
        v.eval(&format!("{}({},{},{})", include_str!("../../ui/fill.js").trim(), json!(host), json!(c.user), json!(pw)));
        t.last_user = c.user.clone();
        with_store(|s| s.used_cred(id));
    }
    fn reveal(&mut self, (src, id, cred, copy): (Src, i64, i64, bool)) {
        let pw = with_store(|s| s.cred(cred)).and_then(|c| sys::unseal(&c.secret));
        let r = match (pw, copy) {
            (Some(p), true) => { let m = sys::copy_secret(self.hwnd, &p); self.copied = m.map(|m| (m, Instant::now())); json!({"ok": m.is_some()}) }
            (Some(p), false) => json!({"pw": p}),
            (None, _) => json!({}),
        };
        self.reply(src, id, r);
    }
    fn page_message(&mut self, kind: Kind, id: i64, from: &str, m: Value) {
        // These come from ordinary websites, so nothing in them is trusted beyond its own site.
        let active = kind == Kind::Tab && id == self.active;
        match m["t"].as_str().unwrap_or("") {
            "css" => {
                let list = |k: &str| -> Vec<String> { m[k].as_array().into_iter().flatten().take(3000).filter_map(|v| v.as_str()).filter(|s| s.len() < 200).map(String::from).collect() };
                let Some(t) = self.slot(kind, id) else { return };
                if !t.shared.shields.get() { return }
                let css = with_blocker(|b| b.generic_css(from, &list("c"), &list("i"))).unwrap_or_default();
                if let (false, Some(v)) = (css.is_empty(), &t.view) { v.post(&json!({"css": css})) }
            }
            "field" if active => {
                let (Some(x), Some(y)) = (m["x"].as_f64(), m["y"].as_f64()) else { if self.popup_is("logins") && self.pop_state.as_ref().is_some_and(|p| !p.activate) { self.hide_popup() } return };
                if self.pop_state.as_ref().is_some_and(|p| p.activate) || with_store(|s| s.creds_for(from).is_empty()) { return }
                let z = self.zoom(None) as f64 / 100.0;
                let Some(d) = self.popup_data("logins", &json!({"w": (m["w"].as_f64().unwrap_or(0.0) * z).clamp(0.0, 420.0)})) else { return };
                let y0 = self.chrome_h() + self.top() as f64 / self.scale();
                self.show_popup("logins", d, x * z, y0 + y * z + 4.0, false, false);
            }
            "user" => if let Some(t) = self.tab(id) { t.last_user = m["u"].as_str().unwrap_or("").chars().take(300).collect() },
            "cred" if kind == Kind::Tab && !self.private && self.on("savePasswords") => {
                let (mut user, pw) = (m["u"].as_str().unwrap_or("").to_string(), m["p"].as_str().unwrap_or("").to_string());
                let Ok(u) = url_origin(from) else { return };
                if pw.is_empty() || pw.len() > 500 || user.len() > 300 || with_store(|s| s.flag(Flag::NeverSave, &omni::host(from))) { return }
                if user.is_empty() { user = self.tab(id).map(|t| t.last_user.clone()).unwrap_or_default() }
                let known = with_store(|s| s.creds_for(from));
                if known.iter().any(|c| c.user == user && sys::unseal(&c.secret).as_deref() == Some(&pw)) { return }
                self.offer = Some(Offer { tab: id, origin: u, user, pw, at: Instant::now(), shown: false });
            }
            _ => {}
        }
    }
    fn offer_save(&mut self) {
        let a = self.active;
        let Some(o) = self.offer.as_mut().filter(|o| !o.shown && o.tab == a) else { return };
        o.shown = true;
        let (user, origin) = (o.user.clone(), o.origin.clone());
        let update = with_store(|s| s.creds_for(&origin)).iter().any(|c| c.origin == origin && c.user == user);
        let mut r = RECT::default();
        unsafe { let _ = GetClientRect(self.hwnd, &mut r); }
        let bar = if self.cfg("density") == "compact" { 72.0 } else { 84.0 };
        self.pop_closed.0.clear();
        self.show_popup("save", json!({"user": user, "host": omni::host(&origin), "update": update}), r.right as f64 / self.scale() - 12.0, bar + 4.0, true, true);
    }

    // ---------------------------------------------------------------- extensions and data
    fn profile(&self) -> Option<ICoreWebView2Profile> { unsafe { self.chrome.as_ref()?.wv.cast::<ICoreWebView2_13>().ok()?.Profile().ok() } }
    fn add_extension(&mut self, src: Src, id: i64, dir: PathBuf) {
        let Some(p) = self.profile().and_then(|p| p.cast::<ICoreWebView2Profile7>().ok()) else { return self.reply(src, id, json!({"err": "This version of the engine can't run extensions."})) };
        let d = dir.to_string_lossy().to_string();
        let r = unsafe { p.AddBrowserExtension(&HSTRING::from(d.as_str()), &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |r, x| {
            let v = match (r, x) {
                (Ok(()), Some(x)) => { with_store(|s| s.put(&format!("ext:{}", gets(|p| x.Id(p))), &d)); json!({"ok": true}) }
                (Err(e), _) => { sys::log(&format!("extension: {e}")); json!({"err": format!("The engine wouldn't load it. {}", e.message())}) }
                _ => json!({"err": "The engine wouldn't load it."}),
            };
            push(Ev::Reply(src, id, v));
            push(Ev::ExtsStale);
            Ok(())
        }))) };
        if let Err(e) = r { self.reply(src, id, json!({"err": e.message()})) }
    }
    fn each_extension(&self, f: impl FnOnce(Vec<ICoreWebView2BrowserExtension>) + 'static) {
        let Some(p) = self.profile().and_then(|p| p.cast::<ICoreWebView2Profile7>().ok()) else { return f(vec![]) };
        unsafe {
            let _ = p.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |_, l| {
                let mut v = vec![];
                if let Some(l) = l { let mut n = 0; l.Count(&mut n)?; for i in 0..n { v.push(l.GetValueAtIndex(i)?) } }
                f(v);
                Ok(())
            })));
        }
    }
    /// Refreshes the toolbar's extension buttons.
    fn load_exts(&self) { if !self.private { self.each_extension(|l| push(Ev::Exts(Self::describe(&l)))) } }
    fn list_extensions(&mut self, src: Src, id: i64) { self.each_extension(move |l| push(Ev::Reply(src, id, json!({"items": Self::describe(&l)})))) }
    fn describe(l: &[ICoreWebView2BrowserExtension]) -> Vec<Value> { l.iter().filter_map(|x| unsafe {
                let ext = gets(|p| x.Id(p));
                let dir = with_store(|s| s.get(&format!("ext:{ext}")))?; // Skips the engine's own built-in parts.
                let m: Value = std::fs::read_to_string(Path::new(&dir).join("manifest.json")).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default();
                let page = import::extension_page(&m);
                let small = page.as_ref().is_some_and(|p| p.1);
                let popup = page.map(|p| format!("chrome-extension://{ext}/{}", p.0));
                Some(json!({"id": ext, "name": gets(|p| x.Name(p)), "enabled": getb(|p| x.IsEnabled(p)), "popup": popup, "small": small}))
            }).collect()
    }
    /// Opens an extension's popup under its button. One with only an options page gets a tab instead.
    fn open_extension(&mut self, ext: &str, x: Option<f64>, y: Option<f64>) {
        let Some(e) = self.exts.iter().find(|e| e["id"] == ext && e["enabled"] == true) else { return };
        let Some(url) = e["popup"].as_str().map(String::from) else { return };
        if e["small"] != true { let a = self.active; self.open(&url, true, Some(a)); return }
        // A second click on the same button closes it.
        if self.ext_closed.0 == ext && self.ext_closed.1.elapsed() < Duration::from_millis(250) { return }
        self.close_extension();
        let s = self.scale();
        let mut r = RECT::default();
        unsafe { let _ = GetClientRect(self.hwnd, &mut r); }
        let bar = if self.cfg("density") == "compact" { 74.0 } else { 86.0 };
        let mut p = POINT { x: x.map(|x| (x * s) as i32).unwrap_or(r.right - (60.0 * s) as i32), y: (y.unwrap_or(bar) * s) as i32 + self.top() };
        unsafe { let _ = ClientToScreen(self.hwnd, &mut p); }
        self.next += 1;
        let id = self.next;
        self.ext_win = Some(ExtWin { id, ext: ext.into(), url, x: p.x, y: p.y, view: None });
        create(Shared::new(id, Kind::Ext), false, self.xpop);
    }
    fn close_extension(&mut self) {
        if let Some(w) = self.ext_win.take() {
            self.ext_closed = (w.ext, Instant::now());
            unsafe { let _ = ShowWindow(self.xpop, SW_HIDE); }
        }
    }
    fn size_extension(&self, w: f64, h: f64) {
        let Some(x) = &self.ext_win else { return };
        let s = self.scale();
        let (w, h) = ((w.clamp(120.0, 800.0) * s).ceil() as i32, (h.clamp(40.0, 600.0) * s).ceil() as i32);
        unsafe {
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromPoint(POINT { x: x.x, y: x.y }, MONITOR_DEFAULTTONEAREST), &mut mi);
            let m = mi.rcWork;
            let (l, t) = ((x.x - w).min(m.right - w).max(m.left), x.y.min(m.bottom - h).max(m.top));
            let _ = SetWindowPos(self.xpop, Some(HWND_TOP), l, t, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            if let Some(v) = &x.view { let _ = v.ctl.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }); }
        }
    }
    fn measure_extension(&self) {
        let Some(ExtWin { id, view: Some(v), .. }) = &self.ext_win else { return };
        let id = *id;
        v.ask(include_str!("../../ui/measure.js").trim(), move |r| push(Ev::ExtSize(id, r)));
    }
    fn change_extension(&mut self, ext: String, enable: Option<bool>) {
        self.each_extension(move |l| for x in l { unsafe {
            if gets(|p| x.Id(p)) != ext { continue }
            match enable {
                Some(on) => { let _ = x.Enable(on, &BrowserExtensionEnableCompletedHandler::create(Box::new(|_| { push(Ev::ExtsStale); Ok(()) }))); }
                None => {
                    let _ = x.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(|_| { push(Ev::ExtsStale); Ok(()) })));
                    let key = format!("ext:{ext}");
                    // Only delete copies we made, never a folder of yours.
                    if let Some(d) = with_store(|s| s.get(&key)).map(PathBuf::from).filter(|d| d.starts_with(sys::data_dir().join("extensions"))) { let _ = std::fs::remove_dir_all(d); }
                    with_store(|s| { let _ = s.db.execute("DELETE FROM kv WHERE k=?", [key]); });
                }
            }
        } });
    }
    fn clear(&mut self, src: Src, id: i64) {
        with_store(|s| { s.clear_history(); let _ = s.db.execute("DELETE FROM downloads", []); });
        self.closed.clear();
        MEM_ICONS.with(|m| m.borrow_mut().clear());
        let done = move || { push(Ev::Reply(src, id, json!({"ok": true}))) };
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0);
        match self.profile().and_then(|p| p.cast::<ICoreWebView2Profile2>().ok()) {
            Some(p) => unsafe { let _ = p.ClearBrowsingData(kinds, &ClearBrowsingDataCompletedHandler::create(Box::new(move |_| { done(); Ok(()) }))); },
            None => done(),
        }
    }

    // ---------------------------------------------------------------- gaming and memory
    fn game(&mut self, on: bool) {
        if on == self.gaming { return }
        self.gaming = on;
        let pids = self.pids();
        sys::yield_cpu(&pids, on);
        if on { for o in self.others() { self.sleep(o) } }
        let a = self.active;
        if let Some(w) = self.tab(a).and_then(|t| t.view.as_ref()).and_then(|v| v.wv.cast::<ICoreWebView2_19>().ok()) {
            unsafe { let _ = w.SetMemoryUsageTargetLevel(if on { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL }); }
        }
        self.dirty = true;
    }
    fn tick(&mut self) {
        self.ticks += 1;
        let n = self.ticks;
        if self.test.is_some() { self.selftest() }
        if self.save_session { self.save_tabs() }
        self.measure_extension(); // Extensions often fill in their window after it opens.
        if self.offer.as_ref().is_some_and(|o| !o.shown && o.at.elapsed() > Duration::from_millis(2500)) { self.offer_save() }
        if self.offer.as_ref().is_some_and(|o| o.at.elapsed() > Duration::from_secs(180)) && !self.popup_is("save") { self.offer = None }
        if let Some((m, _)) = self.copied.filter(|c| c.1.elapsed() > Duration::from_secs(45)) { sys::clear_secret(self.hwnd, m); self.copied = None }
        if n % 3 == 0 && !self.game_manual && self.on("gameMode") {
            let ours = unsafe { let f = GetForegroundWindow(); f == self.hwnd || f == self.pop || f == self.xpop };
            self.game(!ours && !FULL.get() && sys::game_running());
        }
        if n % 5 == 0 {
            let cap = self.cfg("ramCapMb").as_u64().unwrap_or(0);
            if cap > 0 {
                self.last_ram = sys::memory_mb(&self.pids());
                if self.last_ram > cap {
                    let old = self.tabs.iter().filter(|t| t.id != self.active && t.view.is_some() && !t.audio && t.used.elapsed() > Duration::from_secs(20)).min_by_key(|t| t.used).map(|t| t.id);
                    if let Some(id) = old { self.unload(id) }
                }
            }
        }
        if n % 30 == 0 {
            let mins = self.cfg("sleepMins").as_u64().unwrap_or(0);
            if mins > 0 {
                let ids: Vec<i64> = self.tabs.iter().filter(|t| t.id != self.active && !t.asleep && t.used.elapsed() > Duration::from_secs(mins * 60)).map(|t| t.id).collect();
                for id in ids { self.sleep(id) }
            }
            let t = TALLY.replace(0);
            if t > 0 && !self.private { with_store(|s| { let had = s.get("blocked").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0); s.put("blocked", &(had + t).to_string()) }) }
        }
        if self.primary && n % 1800 == 25 {
            if self.update.is_none() { net::check_update(None) }
            let at = with_store(|s| s.get("lists_at")).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            if slipway_core::store::now() - at > 86400 { net::refresh_lists() }
        }
    }

    /// `Slipway.exe --selftest` with SLIPWAY_DATA set to an empty folder: opens real pages and writes what worked to slipway.log.
    fn selftest(&mut self) {
        let Some(mut done) = self.test.take() else { return };
        let title = self.cur().map(|t| t.title.clone()).unwrap_or_default();
        let blocked = self.cur().map(|t| t.shared.blocked.get()).unwrap_or(0);
        let has = |d: &Vec<&str>, s: &str| d.contains(&s);
        let pass = |d: &mut Vec<&'static str>, s: &'static str, ok: bool| if ok && !d.contains(&s) { d.push(s); sys::log(&format!("selftest ok: {s}")) };
        pass(&mut done, "toolbar", self.chrome_ready);
        pass(&mut done, "popups", self.popup_ready);
        pass(&mut done, "blocker loaded", with_blocker(|_| ()).is_some());
        pass(&mut done, "own pages", title == "Welcome" || title == "New tab");
        if has(&done, "own pages") && has(&done, "blocker loaded") && !has(&done, "asked") { done.push("asked"); let a = self.active; self.go(a, "example.com?utm_source=x"); }
        pass(&mut done, "web page", title == "Example Domain");
        pass(&mut done, "tracking tag removed", self.cur().is_some_and(|t| t.url == "https://example.com/"));
        if has(&done, "web page") && !has(&done, "probed") {
            done.push("probed");
            if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.eval("fetch('https://www.google-analytics.com/analytics.js',{mode:'no-cors'}).catch(()=>{})") }
            self.command(Src::Chrome, json!({"c": "popup", "kind": "menu", "x": 300, "y": 60}));
        }
        pass(&mut done, "tracker blocked", blocked > 0);
        let shown = has(&done, "probed") && unsafe { IsWindowVisible(self.pop).as_bool() }; pass(&mut done, "menu shown", shown);
        if shown && !has(&done, "ext added") {
            done.push("ext added");
            let d = sys::data_dir().join("testext");
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join("manifest.json"), r#"{"manifest_version":3,"name":"Self-test","version":"1","action":{"default_popup":"p.html"}}"#);
            let _ = std::fs::write(d.join("p.html"), "<!doctype html><body style='margin:0;width:222px;height:111px'>hi");
            self.add_extension(Src::Chrome, 0, d);
        }
        let ext = self.exts.first().and_then(|e| e["id"].as_str()).map(String::from);
        pass(&mut done, "extension button", ext.is_some());
        if let (Some(ext), false) = (ext, has(&done, "ext opened")) { done.push("ext opened"); self.open_extension(&ext, Some(600.0), None); }
        let mut r = RECT::default();
        unsafe { let _ = GetClientRect(self.xpop, &mut r); }
        let fits = unsafe { IsWindowVisible(self.xpop).as_bool() } && (r.right as f64 - 222.0 * self.scale()).abs() < 3.0 && (r.bottom as f64 - 111.0 * self.scale()).abs() < 3.0;
        pass(&mut done, "extension window", fits);
        pass(&mut done, "encryption", sys::seal(b"abc").and_then(|x| sys::unseal(&x)).as_deref() == Some("abc"));
        const ALL: [&str; 11] = ["toolbar", "popups", "blocker loaded", "own pages", "web page", "tracking tag removed", "tracker blocked", "menu shown", "extension button", "extension window", "encryption"];
        let ok = ALL.iter().all(|s| done.contains(s));
        if ok || self.ticks > 90 {
            if !ok { sys::log(&format!("selftest state: title {title:?}, url {:?}, blocked {blocked}, extension window {}x{}", self.cur().map(|t| t.url.clone()), r.right, r.bottom)) }
            for s in ALL.iter().filter(|s| !done.contains(*s)) { sys::log(&format!("selftest FAILED: {s}")) }
            sys::log(if ok { "selftest passed" } else { "selftest failed" });
            std::process::exit(!ok as i32)
        }
        self.test = Some(done);
    }

    // ---------------------------------------------------------------- events
    fn handle(&mut self, e: Ev) {
        match e {
            Ev::Created(kind, id, Err(e)) => {
                sys::log(&format!("{kind:?} {id}: {e}"));
                if let Some(t) = self.slot(kind, id) { t.creating = false; t.loading = false; if let Some((_, d)) = t.popup_of.take() { unsafe { let _ = d.Complete(); } } }
            }
            Ev::Created(Kind::Chrome, _, Ok(v)) => { v.go(&format!("{}chrome", omni::INTERNAL)); self.chrome = Some(v); self.layout() }
            Ev::Created(Kind::Popup, _, Ok(v)) => { unsafe { let _ = v.ctl.SetIsVisible(true); } v.go(&format!("{}popup", omni::INTERNAL)); self.popup = Some(v) }
            Ev::Created(Kind::Ext, id, Ok(v)) => {
                let Some(w) = self.ext_win.as_mut().filter(|w| w.id == id) else { return };
                v.go(&w.url);
                w.view = Some(v);
                self.size_extension(360.0, 420.0);
                unsafe { let _ = SetForegroundWindow(self.xpop); }
                if let Some(v) = self.ext_win.as_ref().and_then(|w| w.view.as_ref()) { v.focus() }
            }
            Ev::Created(kind, id, Ok(v)) => {
                let (color, _) = FRAME.get();
                let active = self.active == id || kind == Kind::Panel;
                let Some(t) = self.slot(kind, id) else { return }; // Closed while it was starting: dropping the view closes it.
                t.creating = false;
                unsafe {
                    if let Ok(c2) = v.ctl.cast::<ICoreWebView2Controller2>() {
                        let i = omni::is_internal(&t.url);
                        let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: if i { color as u8 } else { 255 }, G: if i { (color >> 8) as u8 } else { 255 }, B: if i { (color >> 16) as u8 } else { 255 } });
                    }
                    if let Some((a, d)) = t.popup_of.take() {
                        let _ = a.SetNewWindow(&v.wv);
                        let _ = d.Complete();
                        t.view = Some(v);
                    } else {
                        t.view = Some(v);
                        let u = t.url.clone();
                        Self::load(t, &u);
                    }
                }
                self.layout();
                if active && kind == Kind::Tab && !self.tab(id).is_some_and(|t| t.url.ends_with("/newtab")) { if let Some(v) = self.cur().and_then(|t| t.view.as_ref()) { v.focus() } }
                self.dirty = true;
            }
            Ev::NavStart(Kind::Ext, ..) => {}
            Ev::NavStart(kind, id, url) => {
                if kind == Kind::Tab && id == self.active && self.popup_is("logins") { self.hide_popup() }
                if let Some(t) = self.slot(kind, id) { t.loading = true; if t.guessed.as_deref().is_some_and(|h| h != omni::host(&url)) { t.guessed = None } }
                self.dirty = true;
            }
            Ev::NavDone(Kind::Ext, ..) => self.measure_extension(),
            Ev::Nav(Kind::Ext, _) | Ev::Title(Kind::Ext, _) | Ev::Audio(Kind::Ext, _) => {}
            Ev::Nav(kind, id) => { self.refresh(kind, id); self.changed() }
            Ev::Title(kind, id) => {
                self.refresh(kind, id);
                if let Some((u, t)) = self.slot(kind, id).map(|t| (t.url.clone(), t.title.clone())).filter(|_| !self.private) { with_store(|s| s.retitle(&u, &t)) }
                self.changed();
            }
            Ev::NavDone(kind, id, ok, unreachable) => {
                self.refresh(kind, id);
                let private = self.private;
                let Some(t) = self.slot(kind, id) else { return };
                t.loading = false;
                if !ok && unreachable {
                    // We guessed https. Some old sites and home devices only speak http.
                    if let (Some(h), true) = (t.guessed.take(), t.url.starts_with("https://")) {
                        if omni::host(&t.url) == h { let u = t.url.replacen("https://", "http://", 1); t.shared.http_ok.borrow_mut().insert(h); Self::load(t, &u); }
                    }
                } else if ok {
                    t.guessed = None;
                    if !private && kind == Kind::Tab && t.url.starts_with("http") && !omni::is_internal(&t.url) { with_store(|s| s.visit(&t.url, &t.title)) }
                    if self.offer.as_ref().is_some_and(|o| o.tab == id) { self.offer_save() }
                }
                self.changed();
            }
            Ev::Audio(kind, id) => {
                if let Some(t) = self.slot(kind, id) { if let Some(w8) = t.view.as_ref().and_then(|v| v.wv.cast::<ICoreWebView2_8>().ok()) { unsafe { t.audio = getb(|p| w8.IsDocumentPlayingAudio(p)); t.muted = getb(|p| w8.IsMuted(p)); } } }
                self.dirty = true;
            }
            Ev::Icon(host, png) => {
                if png.len() < 200_000 && png.starts_with(b"\x89PNG") {
                    if self.private { MEM_ICONS.with(|m| { m.borrow_mut().insert(host, png); }) } else { with_store(|s| if s.icon(&host).as_deref() != Some(&png) { s.set_icon(&host, &png) }) }
                    self.dirty = true;
                }
            }
            Ev::NewWindow(id, args, def, url) => {
                let mut t = self.blank(Kind::Tab, &url);
                t.popup_of = Some((args, def));
                let new = t.id;
                let at = self.tabs.iter().position(|t| t.id == id).map(|i| i + 1).unwrap_or(self.tabs.len());
                self.tabs.insert(at, t);
                self.activate(new);
            }
            Ev::CloseSelf(Kind::Ext, id) => if self.ext_win.as_ref().is_some_and(|w| w.id == id) { self.close_extension(); unsafe { let _ = SetForegroundWindow(self.hwnd); } },
            Ev::CloseSelf(Kind::Panel, _) => { self.panel = None; self.layout() }
            Ev::CloseSelf(_, id) => self.close(id),
            Ev::PageFull(id, on) => if id == self.active { if on { self.page_full = true; self.fullscreen(true) } else if self.page_full { self.fullscreen(false) } },
            Ev::Msg(kind, id, from, body) => {
                let Ok(m) = serde_json::from_str::<Value>(&body) else { return };
                let src = match kind { Kind::Chrome => Src::Chrome, Kind::Popup => Src::Popup, _ => Src::Page(id) };
                if omni::is_internal(&from) && kind != Kind::Panel { self.command(src, m) } else if matches!(kind, Kind::Tab | Kind::Panel) { self.page_message(kind, id, &from, m) }
            }
            Ev::Go(kind, id, url, upgraded) => if let Some(t) = self.slot(kind, id) { if upgraded { t.guessed = Some(omni::host(&url)) } Self::load(t, &url) },
            Ev::OpenBehind(id, url) => { self.open(&url, false, Some(id)); }
            Ev::Download(op, path) => self.download(op, path),
            Ev::Slept(id, ok) => { if let Some(t) = self.tab(id) { t.asleep = ok } self.dirty = true }
            Ev::Reply(src, id, v) => self.reply(src, id, v),
            Ev::EngineDied => { self.save_tabs(); sys::spawn_self("--after-crash"); std::process::exit(1) }
            Ev::Exts(l) => { self.exts = l; self.dirty = true }
            Ev::ExtsStale => self.load_exts(),
            Ev::ExtSize(id, r) => if self.ext_win.as_ref().is_some_and(|w| w.id == id) {
                if let Ok(v) = serde_json::from_str::<Vec<f64>>(&r) { if let [w, h] = v[..] { self.size_extension(w, h) } }
            },
            Ev::PopupLost(h) if h == self.xpop.0 as isize => self.close_extension(),
            Ev::PopupLost(_) => if self.pop_state.as_ref().is_some_and(|p| p.activate) { self.hide_popup() },
            Ev::Moving => { self.hide_popup(); self.close_extension() },
            Ev::Layout => { self.layout(); self.dirty = true }
            Ev::Tick => self.tick(),
            Ev::External(u) => { self.open(&u, true, None); unsafe { if IsIconic(self.hwnd).as_bool() { let _ = ShowWindow(self.hwnd, SW_RESTORE); } let _ = SetForegroundWindow(self.hwnd); } }
            Ev::Dirty => self.dirty = true,
            Ev::Key(k) => self.key(k),
        }
    }
    fn key(&mut self, k: &str) {
        let i = self.tabs.iter().position(|t| t.id == self.active).unwrap_or(0);
        let n = self.tabs.len().max(1);
        let nth = |s: &Self, i: usize| s.tabs.get(i).map(|t| t.id);
        let c = |c: &str| json!({"c": c});
        match k {
            "new" => self.new_tab(),
            "close" => { let a = self.active; self.close(a) }
            "next" => if let Some(id) = nth(self, (i + 1) % n) { self.activate(id) },
            "prev" => if let Some(id) = nth(self, (i + n - 1) % n) { self.activate(id) },
            "last" => if let Some(id) = nth(self, n - 1) { self.activate(id) },
            "reopen" => self.command(Src::Chrome, c("tab.reopen")),
            "address" => self.focus_address(false),
            "window" => self.command(Src::Chrome, c("win.new")),
            "private" => self.command(Src::Chrome, c("win.private")),
            "history" | "bookmarks" | "settings" => self.open_page(k),
            "downloads" => self.command(Src::Chrome, c("downloads.show")),
            "pip" => self.command(Src::Chrome, c("pip")),
            "fullscreen" => { self.page_full = false; self.fullscreen(!FULL.get()) }
            "bar" => { let on = !self.on("bookmarksBar"); with_store(|s| s.set_setting("bookmarksBar", on.into())); self.settings_changed() }
            "bookmark" => if let Some(d) = self.popup_data("bookmark", &json!({})) {
                let mut r = RECT::default();
                unsafe { let _ = GetClientRect(self.hwnd, &mut r); }
                let y = if self.cfg("density") == "compact" { 74.0 } else { 86.0 };
                self.show_popup("bookmark", d, r.right as f64 / self.scale() - 150.0, y, true, true)
            },
            t => if let Some(id) = t[1..].parse::<usize>().ok().and_then(|x| nth(self, x - 1)) { self.activate(id) },
        }
    }
    fn download(&mut self, op: ICoreWebView2DownloadOperation, path: String) {
        self.downloads.retain(|o| { let mut s = COREWEBVIEW2_DOWNLOAD_STATE(0); unsafe { o.State(&mut s).is_ok() && s == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS } });
        if !self.private {
            let id = with_store(|s| s.add_download(&path, &gets(|p| unsafe { op.Uri(p) })));
            let mut t = 0i64;
            unsafe {
                let _ = op.add_StateChanged(&StateChangedEventHandler::create(Box::new(move |o, _| {
                    let Some(o) = o else { return Ok(()) };
                    let mut s = COREWEBVIEW2_DOWNLOAD_STATE(0);
                    o.State(&mut s)?;
                    let word = if s == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED { "done" } else if s == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED { "failed" } else { "active" };
                    with_store(|st| st.set_download(id, &gets(|p| o.ResultFilePath(p)), word));
                    Ok(())
                })), &mut t);
                // Tiny files can finish before we start listening.
                let mut st = COREWEBVIEW2_DOWNLOAD_STATE(0);
                if op.State(&mut st).is_ok() && st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED { with_store(|s| s.set_download(id, &gets(|p| op.ResultFilePath(p)), "done")) }
            }
        }
        self.downloads.push(op);
    }
    fn background(&mut self, b: Bg) {
        match b {
            Bg::Hello(ok) => if let Some(w) = self.waiting.take() { if ok { self.unlocked = Some(Instant::now()); self.reveal(w) } else { self.reply(w.0, w.1, json!({})) } },
            Bg::Blocker(b) => BLOCKER.with(|x| *x.borrow_mut() = Some(b)),
            Bg::ListsFresh => { with_store(|s| s.put("lists_at", &slipway_core::store::now().to_string())); load_blocker() }
            Bg::Update(r, asked) => {
                let msg = match r { Ok(Some(u)) => { let m = format!("Version {} is ready", u.0); self.update = Some(u); m } Ok(None) => "You have the latest version".into(), Err(e) if e.contains("404") => "No updates published yet".into(), Err(_) => "Couldn't reach GitHub just now. Try again in a bit.".into() };
                self.checking = false;
                self.update_msg = msg.clone();
                if self.popup_is("update") { let d = self.update_state(); self.tell(Src::Popup, &json!({"t": "popup", "kind": "update", "data": d, "focus": true})) }
                if let Some((src, id)) = asked { self.reply(src, id, json!({"msg": msg})) }
                self.dirty = true;
            }
            Bg::Reply(src, id, v) => self.reply(src, id, v),
            Bg::Imported(src, id, v) => { self.marks_changed(); self.reply(src, id, v) }
            Bg::AddExt(src, id, dir) => self.add_extension(src, id, dir),
            Bg::Picked(what, src, id, None) => self.reply(src, id, if matches!(what, sys::Pick::Csv) { json!({"none": true}) } else { json!({}) }),
            Bg::Picked(sys::Pick::Folder, src, id, Some(p)) => self.add_extension(src, id, p),
            Bg::Picked(sys::Pick::Picture, src, id, Some(p)) => {
                let ok = std::fs::copy(&p, sys::data_dir().join("wallpaper")).is_ok();
                let name = format!("{}-{}", slipway_core::store::now(), p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                if ok { with_store(|s| s.set_setting("wallpaper", name.clone().into())); self.settings_changed() }
                self.reply(src, id, json!({"ok": ok, "name": name}));
            }
            Bg::Picked(sys::Pick::Csv, src, id, Some(p)) => {
                let r = std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| if b.len() > 50_000_000 { Err("That file is too big to be a password export.".into()) } else { with_store(|s| import::passwords(s, &b, &sys::seal)) });
                let v = match r { Ok(r) => { self.csv = Some(p); json!({"added": r.added, "updated": r.updated, "skipped": r.skipped}) } Err(e) => json!({"err": e}) };
                self.reply(src, id, v);
                let a = self.active; self.refresh(Kind::Tab, a); self.dirty = true;
            }
        }
    }
}

const PIP: &str = "(()=>{if(document.pictureInPictureElement)return document.exitPictureInPicture();const all=[];const walk=d=>{all.push(...d.querySelectorAll('video'));for(const f of d.querySelectorAll('iframe'))try{walk(f.contentDocument)}catch(e){}};walk(document);const v=all.filter(v=>v.readyState>0).sort((a,b)=>(!b.paused-!a.paused)||(b.clientWidth*b.clientHeight-a.clientWidth*a.clientHeight))[0];if(v){v.disablePictureInPicture=false;v.requestPictureInPicture()}})()";
const PIP_AUTO: &str = "(()=>{if(document.pictureInPictureElement)return;const v=[...document.querySelectorAll('video')].filter(v=>!v.paused&&!v.muted&&v.clientWidth>200).sort((a,b)=>b.clientWidth-a.clientWidth)[0];if(v)v.requestPictureInPicture()})()";

fn url_origin(u: &str) -> std::result::Result<String, ()> {
    url::Url::parse(u).ok().filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| u.origin().ascii_serialization()).ok_or(())
}
fn brave() -> PathBuf { import::brave_root(sys::data_dir().parent().unwrap_or(Path::new("."))) }
fn import_brave(p: &Path, what: &[String]) -> Vec<String> {
    let Ok(st) = Store::open(&sys::data_dir().join("slipway.db")) else { return vec!["Slipway's own data file is busy. Try again.".into()] };
    let tmp = sys::data_dir().join("import.tmp");
    let mut out = vec![];
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    if what.iter().any(|w| w == "bookmarks") {
        out.push(match import::bookmarks(&st, p) { Ok(n) => format!("{} added", plural(n, "bookmark", "bookmarks")), Err(e) => { sys::log(&format!("bookmarks: {e}")); "Bookmarks couldn't be read.".into() } });
        if let Err(e) = import::icons(&st, p, &tmp) { sys::log(&format!("icons: {e}")) }
    }
    if what.iter().any(|w| w == "history") {
        out.push(match import::history(&st, p, &tmp) { Ok(n) => format!("{} added to history", plural(n, "page", "pages")), Err(e) => { sys::log(&format!("history: {e}")); "History couldn't be read. Close Brave completely and try again.".into() } });
    }
    out
}
fn load_blocker() {
    let (custom, banners) = CFG.with(|c| { let c = c.borrow(); (c["customRules"].as_str().unwrap_or("").to_string(), c["hideBanners"] == true) });
    std::thread::spawn(move || post_bg(Bg::Blocker(Box::new(Blocker::load(&net::lists_dir(), &sys::app_dir().join("lists"), &custom, banners)))));
}

fn pump() {
    loop {
        let Some(ev) = Q.with(|q| q.borrow_mut().pop_front()) else { break };
        let busy = APP.with(|a| match a.try_borrow_mut() { Ok(mut a) => { if let Some(a) = a.as_mut() { a.handle(ev) } None } Err(_) => Some(ev) });
        if let Some(ev) = busy { Q.with(|q| q.borrow_mut().push_front(ev)); return }
    }
    loop {
        let Some(b) = BGQ.lock().ok().and_then(|mut q| q.pop_front()) else { break };
        let busy = APP.with(|a| match a.try_borrow_mut() { Ok(mut a) => { if let Some(a) = a.as_mut() { a.background(b) } None } Err(_) => Some(b) });
        if let Some(b) = busy { if let Ok(mut q) = BGQ.lock() { q.push_front(b) } return }
    }
    APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut().filter(|a| a.dirty) { a.push_state() } });
    // Anything queued while the app was busy still needs a turn.
    if Q.with(|q| !q.borrow().is_empty()) { poke() }
}

unsafe fn style_window(w: HWND) {
    let (color, dark) = FRAME.get();
    let on = BOOL::from(dark);
    let _ = DwmSetWindowAttribute(w, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
    let _ = DwmSetWindowAttribute(w, DWMWA_BORDER_COLOR, &color as *const _ as _, 4);
    let round = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PUMP => { pump(); LRESULT(0) }
        WM_TIMER => { push(Ev::Tick); LRESULT(0) }
        WM_NCCALCSIZE if wp.0 != 0 => {
            if FULL.get() { return LRESULT(0) }
            // Keep the normal resize borders but give the title bar's space to the tabs.
            let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
            let top = p.rgrc[0].top;
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            if r.0 != 0 { return r }
            let dpi = GetDpiForWindow(hwnd);
            p.rgrc[0].top = top + if IsZoomed(hwnd).as_bool() { GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) } else { 0 };
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            if r.0 as u32 == HTCLIENT && !IsZoomed(hwnd).as_bool() && !FULL.get() {
                let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut p);
                if p.y < (5 * GetDpiForWindow(hwnd) / 96) as i32 { return LRESULT(HTTOP as isize) }
            }
            r
        }
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED { return LRESULT(0) }
            let done = APP.with(|a| a.try_borrow_mut().is_ok_and(|mut a| { if let Some(a) = a.as_mut() { a.layout() } true }));
            if !done { push(Ev::Layout) } else { push(Ev::Dirty) }
            LRESULT(0)
        }
        WM_MOVE | WM_MOVING => {
            APP.with(|a| if let Ok(a) = a.try_borrow() { if let Some(a) = a.as_ref() {
                for v in a.chrome.iter().chain(a.panel.iter().filter_map(|p| p.view.as_ref())).chain(a.tabs.iter().filter(|t| t.id == a.active).filter_map(|t| t.view.as_ref())) { let _ = v.ctl.NotifyParentWindowPositionChanged(); }
            } });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ENTERSIZEMOVE => { push(Ev::Moving); DefWindowProcW(hwnd, msg, wp, lp) }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            push(Ev::Layout);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let d = GetDpiForWindow(hwnd).max(96) as i32;
            m.ptMinTrackSize = POINT { x: 520 * d / 96, y: 360 * d / 96 };
            LRESULT(0)
        }
        WM_SETFOCUS => {
            APP.with(|a| if let Ok(a) = a.try_borrow() { if let Some(v) = a.as_ref().and_then(|a| a.tabs.iter().find(|t| t.id == a.active)).and_then(|t| t.view.as_ref()) { v.focus() } });
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let b = CreateSolidBrush(COLORREF(FRAME.get().0));
            FillRect(HDC(wp.0 as _), &r, b);
            let _ = DeleteObject(b.into());
            LRESULT(1)
        }
        WM_COPYDATA => {
            let c = &*(lp.0 as *const COPYDATASTRUCT);
            if c.dwData == 0x51 && c.cbData < 70_000 && !c.lpData.is_null() {
                let b = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let t = String::from_utf8_lossy(b).to_string();
                // Another program can send this too, so it gets the same check as the command line.
                push(Ev::External(omni::safe_external(&t).unwrap_or_else(|| format!("{}newtab", omni::INTERNAL))));
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut() {
                a.save_tabs();
                if let Some((m, _)) = a.copied { sys::clear_secret(hwnd, m) }
                let n = TALLY.replace(0);
                if n > 0 && !a.private { with_store(|s| { let had = s.get("blocked").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0); s.put("blocked", &(had + n).to_string()) }) }
                if !FULL.get() && !a.private {
                    let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    let _ = GetWindowPlacement(hwnd, &mut p);
                    let r = p.rcNormalPosition;
                    with_store(|s| s.put("window", &json!([r.left, r.top, r.right, r.bottom, IsZoomed(hwnd).as_bool()]).to_string()));
                }
            } });
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => { MAIN.store(0, Ordering::Relaxed); PostQuitMessage(0); LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
unsafe extern "system" fn pop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => { push(Ev::PopupLost(hwnd.0 as isize)); LRESULT(0) }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => { push(Ev::PopupLost(hwnd.0 as isize)); LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn fail(text: &str) -> ! {
    sys::log(text);
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Slipway"), MB_OK | MB_ICONWARNING); }
    std::process::exit(1)
}

pub fn run() {
    let _ = std::fs::create_dir_all(sys::data_dir());
    std::panic::set_hook(Box::new(|i| sys::log(&format!("crash: {i}"))));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let private = args.iter().any(|a| a == "--private");
    let url = args.iter().find_map(|a| omni::safe_external(a));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // After a crash or an update the old copy may still be closing.
        if args.iter().any(|a| a == "--after-crash" || a == "--updated") { std::thread::sleep(Duration::from_millis(1500)) }
        let mut primary = false;
        if !private {
            let m = CreateMutexW(None, false, w!("Local\\SlipwayPrimary"));
            primary = m.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS;
            std::mem::forget(m);
            if !primary && !args.iter().any(|a| a == "--new-window") {
                if let Ok(h) = FindWindowW(w!("SlipwayMain"), PCWSTR::null()) {
                    let t = url.clone().unwrap_or_default();
                    let c = COPYDATASTRUCT { dwData: 0x51, cbData: t.len() as u32, lpData: t.as_ptr() as _ };
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    let _ = AllowSetForegroundWindow(pid);
                    SendMessageW(h, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&c as *const _ as isize)));
                    return;
                }
            }
        }
        let store = Store::open(&sys::data_dir().join("slipway.db")).unwrap_or_else(|e| fail(&format!("Slipway couldn't open its data file.\n\n{e}")));
        CFG.with(|c| *c.borrow_mut() = store.settings());
        let place: Option<Value> = store.get("window").and_then(|s| serde_json::from_str(&s).ok());
        let session: Vec<Value> = store.get("session").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        STORE.with(|s| *s.borrow_mut() = Some(store));
        load_blocker();
        BOUNCE.with(|b| *b.borrow_mut() = Debounce::load(&sys::app_dir().join("lists").join("debounce.json")));

        let inst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
        let ic = LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default();
        // Private windows use another name so links from other apps never land in them.
        let cls = if private { w!("SlipwayPrivate") } else { w!("SlipwayMain") };
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(main_proc), hInstance: inst, hIcon: ic, hIconSm: ic, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: cls, ..Default::default() };
        RegisterClassExW(&wc);
        RegisterClassExW(&WNDCLASSEXW { lpfnWndProc: Some(pop_proc), lpszClassName: w!("SlipwayPopup"), style: CS_DROPSHADOW, ..wc });
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), cls, w!("Slipway"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, 1360, 860, None, None, Some(inst), None).unwrap_or_else(|e| fail(&format!("Slipway couldn't open a window.\n\n{e}")));
        let pop = CreateWindowExW(WS_EX_TOOLWINDOW, w!("SlipwayPopup"), w!(""), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, Some(hwnd), None, Some(inst), None).unwrap_or_else(|e| fail(&format!("Slipway couldn't open a window.\n\n{e}")));
        let xpop = CreateWindowExW(WS_EX_TOOLWINDOW, w!("SlipwayPopup"), w!(""), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, Some(hwnd), None, Some(inst), None).unwrap_or_else(|e| fail(&format!("Slipway couldn't open a window.\n\n{e}")));
        MAIN.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut show = SW_SHOWNORMAL;
        if let Some(p) = place.filter(|_| primary) {
            let g = |i: usize| p[i].as_i64().unwrap_or(0) as i32;
            let r = RECT { left: g(0), top: g(1), right: g(2), bottom: g(3) };
            // Ignore a saved spot on a monitor that's no longer there.
            if r.right - r.left > 300 && r.bottom - r.top > 200 && !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() {
                let wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, showCmd: SW_HIDE.0 as u32, rcNormalPosition: r, ..Default::default() };
                let _ = SetWindowPlacement(hwnd, &wp);
            }
            if p[4] == true { show = SW_SHOWMAXIMIZED }
        }
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 });
        style_window(hwnd);
        style_window(pop);
        style_window(xpop);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        let _ = ShowWindow(hwnd, show);

        let mut app = App {
            hwnd, pop, private, primary, chrome: None, popup: None, popup_ready: false, pop_state: None, pop_closed: (String::new(), Instant::now()), panel: None, tabs: vec![], active: 0, next: 0, closed: vec![],
            dirty: false, save_session: false, ticks: 0, gaming: false, game_manual: false, last_ram: 0, offer: None, unlocked: None, waiting: None, copied: None, csv: None, update: None, checking: false, update_msg: String::new(), downloads: vec![], placement: None, page_full: false, chrome_ready: false,
            xpop, exts: vec![], ext_win: None, ext_closed: (String::new(), Instant::now()),
            test: args.iter().any(|a| a == "--selftest").then(Vec::new),
        };
        if primary && app.on("restore") {
            for s in &session {
                let u = s["url"].as_str().unwrap_or("");
                if u.is_empty() { continue }
                let mut t = app.blank(Kind::Tab, u);
                t.title = s["title"].as_str().unwrap_or("").into();
                t.asleep = true;
                if s["active"] == true { app.active = t.id }
                app.tabs.push(t);
            }
        }
        let welcome = !private && !app.on("welcomed");
        if let Some(u) = url { let t = app.blank(Kind::Tab, &u); app.active = t.id; app.tabs.push(t); }
        if app.tabs.is_empty() { let t = app.blank(Kind::Tab, &format!("{}{}", omni::INTERNAL, if welcome { "welcome" } else { "newtab" })); app.active = t.id; app.tabs.push(t); }
        if !app.tabs.iter().any(|t| t.id == app.active) { app.active = app.tabs[0].id }
        APP.with(|a| *a.borrow_mut() = Some(app));

        // The engine reads this once, as it starts.
        if primary {
            let dir = sys::data_dir().join("engine").join("EBWebView").join("Default");
            let (f, tmp) = (dir.join("Preferences"), dir.join("Preferences.slipway"));
            let _ = std::fs::create_dir_all(&dir);
            let now = std::fs::read_to_string(&f);
            let missing = now.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
            if missing || now.is_ok() {
                if let Some(new) = omni::cookie_prefs(now.ok().as_deref(), CFG.with(|c| c.borrow()["blockCookies"] == true)) {
                    if std::fs::write(&tmp, new).and_then(|_| std::fs::rename(&tmp, &f)).is_err() { sys::log("couldn't update the cookie setting") }
                }
            }
        }

        // The engine is part of Windows 11 and updates itself.
        let opts = CoreWebView2EnvironmentOptions::default();
        opts.set_are_browser_extensions_enabled(true);
        opts.set_additional_browser_arguments("--force-webrtc-ip-handling-policy=default_public_interface_only --enable-features=SplitCacheByNetworkIsolationKey,PartitionConnectionsByNetworkIsolationKey,ThirdPartyStoragePartitioning".into());
        let opts: ICoreWebView2EnvironmentOptions = opts.into();
        let folder = HSTRING::from(sys::data_dir().join("engine").as_os_str());
        let made = CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &opts, &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, env| {
            let env = match (r, env) { (Ok(()), Some(e)) => e, (r, _) => fail(&format!("The browser engine didn't start.\n\n{}", r.err().map(|e| e.message()).unwrap_or_default())) };
            ENV.with(|e| *e.borrow_mut() = Some(env));
            create(Shared::new(0, Kind::Chrome), private, HWND(MAIN.load(Ordering::Relaxed) as _));
            create(Shared::new(0, Kind::Popup), private, pop);
            APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut() { let id = a.active; a.wake(id) } });
            Ok(())
        })));
        if let Err(e) = made {
            sys::log(&format!("environment: {e}"));
            fail("Slipway needs the Microsoft Edge WebView2 Runtime, which is normally part of Windows 11.\n\nInstall it from https://developer.microsoft.com/microsoft-edge/webview2 and open Slipway again.")
        }
        SetTimer(Some(hwnd), 1, 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { *a = None });
        ENV.with(|e| *e.borrow_mut() = None);
    }
}
