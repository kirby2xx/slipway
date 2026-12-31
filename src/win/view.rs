//! One web view: creating it, wiring its events, blocking its requests.
use super::{push, sys, with_blocker, with_store, Ev, CFG, ENV};
use slipway_core::{blocker::Verdict, omni};
use std::{cell::{Cell, RefCell}, rc::Rc};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, BOOL, HSTRING, PWSTR, Result};
use windows::Win32::Foundation::{E_POINTER, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Chrome, Popup, Tab, Panel,
    /// The little window an extension opens from its toolbar button.
    Ext }

pub struct Shared {
    pub id: i64,
    pub kind: Kind,
    /// Address of the document being shown, or about to be.
    pub doc: RefCell<String>,
    pub blocked: Cell<u32>,
    pub shields: Cell<bool>,
    /// Set just before the app itself opens one of its own pages.
    pub allow_internal: Cell<bool>,
    scripts: RefCell<Vec<String>>,
    gen: Cell<u32>,
    /// Sites that only work without https, remembered until Slipway closes.
    /// The page load in progress. Loads we cancelled never count.
    nav: Cell<u64>,
    pub http_ok: RefCell<std::collections::HashSet<String>>,
}
impl Shared {
    pub fn new(id: i64, kind: Kind) -> Rc<Shared> {
        Rc::new(Shared { id, kind, doc: Default::default(), blocked: Cell::new(0), shields: Cell::new(true), allow_internal: Cell::new(false), scripts: Default::default(), gen: Cell::new(0), nav: Cell::new(0), http_ok: Default::default() })
    }
}

pub struct View { pub ctl: ICoreWebView2Controller, pub wv: ICoreWebView2 }
impl Drop for View {
    fn drop(&mut self) { unsafe { let _ = self.ctl.Close(); } }
}
impl View {
    pub fn go(&self, url: &str) -> bool { unsafe { self.wv.Navigate(&HSTRING::from(url)).map_err(|e| sys::log(&format!("navigate: {e}"))).is_ok() } }
    pub fn post(&self, v: &serde_json::Value) { unsafe { let _ = self.wv.PostWebMessageAsJson(&HSTRING::from(v.to_string())); } }
    pub fn eval(&self, js: &str) { unsafe { let _ = self.wv.ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())))); } }
    pub fn ask(&self, js: &str, f: impl FnOnce(String) + 'static) {
        unsafe { let _ = self.wv.ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(move |_, r| { f(r); Ok(()) }))); }
    }
    /// Runs with the rights of a real click, which pop-out video needs.
    pub fn eval_as_user(&self, js: &str) {
        let p = serde_json::json!({"expression": js, "userGesture": true, "awaitPromise": false}).to_string();
        unsafe { let _ = self.wv.CallDevToolsProtocolMethod(windows::core::w!("Runtime.evaluate"), &HSTRING::from(p), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())))); }
    }
    pub fn focus(&self) { unsafe { let _ = self.ctl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); } }
    pub fn source(&self) -> String { gets(|p| unsafe { self.wv.Source(p) }) }
}

pub fn gets(f: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    match f(&mut p) { Ok(()) => take_pwstr(p), Err(_) => String::new() }
}
pub fn getb(f: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut b = BOOL(0);
    f(&mut b).is_ok() && b.as_bool()
}

pub fn create(shared: Rc<Shared>, private: bool, hwnd: HWND) {
    let r = ENV.with(|e| -> Result<()> {
        let env = e.borrow().clone().ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        let env: ICoreWebView2Environment10 = env.cast()?;
        unsafe {
            let o = env.CreateCoreWebView2ControllerOptions()?;
            o.SetIsInPrivateModeEnabled(private)?;
            let s = shared.clone();
            env.CreateCoreWebView2ControllerWithOptions(hwnd, &o, &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |r, ctl| {
                let made = r.and_then(|_| ctl.ok_or_else(|| E_POINTER.into())).and_then(|ctl| {
                    let wv = ctl.CoreWebView2()?;
                    wire(&ctl, &wv, &s)?;
                    Ok(View { ctl, wv })
                });
                push(Ev::Created(s.kind, s.id, made));
                Ok(())
            })))
        }
    });
    if let Err(e) = r { sys::log(&format!("create view: {e}")) }
}

fn key_command(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<&'static str> {
    let k = VIRTUAL_KEY(vk as u16);
    Some(match (k, ctrl, shift, alt) {
        (VK_T, true, false, false) => "new", (VK_T, true, true, false) => "reopen",
        (VK_W, true, false, false) | (VK_F4, true, false, false) => "close",
        (VK_TAB, true, false, false) | (VK_NEXT, true, false, false) => "next", (VK_TAB, true, true, false) | (VK_PRIOR, true, false, false) => "prev",
        (VK_1, true, false, false) => "t1", (VK_2, true, false, false) => "t2", (VK_3, true, false, false) => "t3", (VK_4, true, false, false) => "t4", (VK_5, true, false, false) => "t5",
        (VK_6, true, false, false) => "t6", (VK_7, true, false, false) => "t7", (VK_8, true, false, false) => "t8", (VK_9, true, false, false) => "last",
        (VK_L, true, false, false) | (VK_D, false, false, true) | (VK_F6, false, false, false) | (VK_K, true, false, false) | (VK_E, true, false, false) => "address",
        (VK_N, true, false, false) => "window", (VK_N, true, true, false) => "private",
        (VK_D, true, false, false) => "bookmark", (VK_B, true, true, false) => "bar", (VK_O, true, true, false) => "bookmarks",
        (VK_H, true, false, false) => "history", (VK_J, true, false, false) => "downloads", (VK_OEM_COMMA, true, false, false) => "settings",
        (VK_F11, false, false, false) => "fullscreen", (VK_P, false, false, true) => "pip",
        _ => return None,
    })
}

unsafe fn wire(ctl: &ICoreWebView2Controller, wv: &ICoreWebView2, s: &Rc<Shared>) -> Result<()> {
    let id = s.id;
    let kind = s.kind;
    let web = matches!(kind, Kind::Tab | Kind::Panel | Kind::Ext);
    let mut tok = 0i64;
    let set = wv.Settings()?;
    set.SetIsStatusBarEnabled(web && kind != Kind::Ext)?;
    set.SetAreDevToolsEnabled(web)?;
    set.SetIsZoomControlEnabled(web)?;
    set.SetAreHostObjectsAllowed(false)?;
    if let Ok(x) = set.cast::<ICoreWebView2Settings3>() { let _ = x.SetAreBrowserAcceleratorKeysEnabled(web); }
    // Slipway has its own vault, so the engine's separate password store stays off.
    if let Ok(x) = set.cast::<ICoreWebView2Settings4>() { let _ = x.SetIsPasswordAutosaveEnabled(false); let _ = x.SetIsGeneralAutofillEnabled(web); }
    if let Ok(x) = set.cast::<ICoreWebView2Settings5>() { let _ = x.SetIsPinchZoomEnabled(web); }
    if let Ok(x) = set.cast::<ICoreWebView2Settings6>() { let _ = x.SetIsSwipeNavigationEnabled(web); }
    if kind == Kind::Chrome {
        if let Ok(x) = set.cast::<ICoreWebView2Settings9>() { let _ = x.SetIsNonClientRegionSupportEnabled(true); }
    }

    ctl.add_AcceleratorKeyPressed(&AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
        let Some(a) = a else { return Ok(()) };
        let (mut k, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND(0), 0u32);
        a.KeyEventKind(&mut k)?;
        a.VirtualKey(&mut vk)?;
        if k != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && k != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN { return Ok(()) }
        if kind == Kind::Ext && vk == VK_ESCAPE.0 as u32 { push(Ev::CloseSelf(kind, id)); return Ok(()) }
        let down = |v: VIRTUAL_KEY| GetKeyState(v.0 as i32) < 0;
        if let Some(c) = key_command(vk, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU)) {
            a.SetHandled(true)?;
            push(Ev::Key(c));
        }
        Ok(())
    })), &mut tok)?;

    wv.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |_, a| {
        if let Some(a) = a {
            push(Ev::Msg(kind, id, gets(|p| a.Source(p)), gets(|p| a.WebMessageAsJson(p))));
        }
        Ok(())
    })), &mut tok)?;

    // --- every request this view makes
    let sh = s.clone();
    wv.add_WebResourceRequested(&WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
        if let Some(a) = a { if let Err(e) = on_request(&sh, &a) { sys::log(&format!("request: {e}")) } }
        Ok(())
    })), &mut tok)?;
    let all = windows::core::w!("*");
    let wide = wv.cast::<ICoreWebView2_22>().and_then(|x| x.AddWebResourceRequestedFilterWithRequestSourceKinds(all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL));
    if wide.is_err() { wv.AddWebResourceRequestedFilter(all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?; }

    if !web { return Ok(()) }

    let nop = || AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
    if kind != Kind::Ext { wv.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(include_str!("../../ui/content.js")), &nop())?; }
    if kind != Kind::Ext && CFG.with(|c| c.borrow()["gpc"] == true) {
        wv.AddScriptToExecuteOnDocumentCreated(windows::core::w!("try{Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get:()=>true,configurable:true})}catch(e){}"), &nop())?;
    }

    let (sh, w2) = (s.clone(), wv.clone());
    wv.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, a| {
        let Some(a) = a else { return Ok(()) };
        let url = gets(|p| a.Uri(p));
        let mut nk = COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT;
        if let Ok(a3) = a.cast::<ICoreWebView2NavigationStartingEventArgs3>() { let _ = a3.NavigationKind(&mut nk); }
        if omni::is_internal(&url) {
            // Web pages may not open Slipway's own pages.
            let from_us = omni::is_internal(&sh.doc.borrow()) || nk != COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT;
            if !sh.allow_internal.replace(false) && !from_us { return a.SetCancel(true) }
        } else if kind != Kind::Ext && nk == COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT {
            let on = |k: &str| CFG.with(|c| c.borrow()[k] == true);
            // Leave form posts alone: restarting one would lose what was typed.
            let mut has_body = BOOL(1);
            if let Ok(h) = a.RequestHeaders() { let _ = h.Contains(windows::core::w!("Content-Type"), &mut has_body); }
            if !has_body.as_bool() {
                let h = omni::host(&url);
                let shields = on("shields") && !with_store(|s| s.flag(slipway_core::store::Flag::ShieldsOff, &h));
                let mut to = url.clone();
                if on("debounce") && shields { if let Some(t) = super::BOUNCE.with(|b| b.borrow().target(&to)) { to = t } }
                if on("stripTracking") { if let Some(t) = omni::strip_tracking(&to) { to = t } }
                let mut upgraded = false;
                if on("httpsUpgrade") && !sh.http_ok.borrow().contains(&omni::host(&to)) { if let Some(t) = omni::upgrade(&to) { to = t; upgraded = true } }
                if to != url {
                    a.SetCancel(true)?;
                    push(Ev::Go(kind, id, to, upgraded));
                    return Ok(());
                }
            }
        }
        let mut nav = 0u64;
        let _ = a.NavigationId(&mut nav);
        sh.nav.set(nav);
        sh.blocked.set(0);
        let host = omni::host(&url);
        sh.shields.set(kind != Kind::Ext && CFG.with(|c| c.borrow()["shields"] == true) && !with_store(|s| s.flag(slipway_core::store::Flag::ShieldsOff, &host)));
        *sh.doc.borrow_mut() = url.clone();
        // Swap in the blocking scripts for the page we're about to show.
        let gen = sh.gen.get() + 1;
        sh.gen.set(gen);
        for old in sh.scripts.borrow_mut().drain(..) { let _ = w2.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old)); }
        let real_page = sh.shields.get() && url.starts_with("http") && !omni::is_internal(&url);
        if real_page {
            let farble = CFG.with(|c| c.borrow()["fingerprint"] == true).then(|| format!("try{{{}({})}}catch(e){{}}", include_str!("../../ui/farble.js").trim(), super::SEED.with(|s| *s)));
            for js in [farble, with_blocker(|b| b.page_script(&url)).flatten()].into_iter().flatten() {
                let (s2, w3) = (sh.clone(), w2.clone());
                let _ = w2.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(js), &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, sid| {
                    if s2.gen.get() == gen { s2.scripts.borrow_mut().push(sid) } else { let _ = w3.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(sid)); }
                    Ok(())
                })));
            }
        }
        push(Ev::NavStart(kind, id, url));
        Ok(())
    })), &mut tok)?;

    let sh = s.clone();
    wv.add_SourceChanged(&SourceChangedEventHandler::create(Box::new(move |w, _| {
        if let Some(w) = w { *sh.doc.borrow_mut() = gets(|p| w.Source(p)); }
        push(Ev::Nav(kind, id));
        Ok(())
    })), &mut tok)?;
    wv.add_HistoryChanged(&HistoryChangedEventHandler::create(Box::new(move |_, _| { push(Ev::Nav(kind, id)); Ok(()) })), &mut tok)?;
    wv.add_DocumentTitleChanged(&DocumentTitleChangedEventHandler::create(Box::new(move |_, _| { push(Ev::Title(kind, id)); Ok(()) })), &mut tok)?;
    let sh = s.clone();
    wv.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |w, a| {
        let mut st = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
        let mut nav = 0u64;
        if let Some(a) = &a { let _ = a.NavigationId(&mut nav); }
        if nav != sh.nav.get() { return Ok(()) }
        let ok = a.is_some_and(|a| { let _ = a.WebErrorStatus(&mut st); getb(|p| a.IsSuccess(p)) });
        if let Some(w) = w { *sh.doc.borrow_mut() = gets(|p| w.Source(p)); }
        let unreachable = matches!(st, COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT | COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE | COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN);
        push(Ev::NavDone(kind, id, ok, unreachable));
        Ok(())
    })), &mut tok)?;

    let sh = s.clone();
    wv.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
        let Some(a) = a else { return Ok(()) };
        let url = gets(|p| a.Uri(p));
        a.SetHandled(true)?;
        let pushy = kind != Kind::Ext && !getb(|p| a.IsUserInitiated(p));
        let ad = sh.shields.get() && with_blocker(|b| !matches!(b.check(&url, &sh.doc.borrow(), "other"), Verdict::Allow)).unwrap_or(false);
        if (pushy && !omni::is_internal(&sh.doc.borrow())) || ad || omni::is_internal(&url) && !omni::is_internal(&sh.doc.borrow()) {
            sh.blocked.set(sh.blocked.get() + 1);
            push(Ev::Dirty);
            return Ok(());
        }
        let d = a.GetDeferral()?;
        push(Ev::NewWindow(id, a, d, url));
        Ok(())
    })), &mut tok)?;
    wv.add_WindowCloseRequested(&WindowCloseRequestedEventHandler::create(Box::new(move |_, _| { push(Ev::CloseSelf(kind, id)); Ok(()) })), &mut tok)?;
    wv.add_ContainsFullScreenElementChanged(&ContainsFullScreenElementChangedEventHandler::create(Box::new(move |w, _| {
        push(Ev::PageFull(id, w.is_some_and(|w| getb(|p| w.ContainsFullScreenElement(p)))));
        Ok(())
    })), &mut tok)?;
    wv.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(move |_, a| {
        let mut k = COREWEBVIEW2_PROCESS_FAILED_KIND(0);
        if let Some(a) = a { let _ = a.ProcessFailedKind(&mut k); }
        sys::log(&format!("engine process failed: {}", k.0));
        if k == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED { push(Ev::EngineDied) }
        Ok(())
    })), &mut tok)?;

    if let Ok(w8) = wv.cast::<ICoreWebView2_8>() {
        let _ = w8.add_IsDocumentPlayingAudioChanged(&IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |_, _| { push(Ev::Audio(kind, id)); Ok(()) })), &mut tok);
        let _ = w8.add_IsMutedChanged(&IsMutedChangedEventHandler::create(Box::new(move |_, _| { push(Ev::Audio(kind, id)); Ok(()) })), &mut tok);
    }
    if let Ok(w15) = wv.cast::<ICoreWebView2_15>() {
        let me = w15.clone();
        let _ = w15.add_FaviconChanged(&FaviconChangedEventHandler::create(Box::new(move |_, _| {
            let host = omni::host(&gets(|p| me.Source(p)));
            if host.is_empty() || gets(|p| me.FaviconUri(p)).is_empty() { return Ok(()) }
            let _ = me.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &GetFaviconCompletedHandler::create(Box::new(move |r, st| {
                if let (Ok(()), Some(st)) = (r, st) { push(Ev::Icon(host, sys::read_stream(&st))) }
                Ok(())
            })));
            Ok(())
        })), &mut tok);
    }
    if let Ok(w4) = wv.cast::<ICoreWebView2_4>() {
        let _ = w4.add_DownloadStarting(&DownloadStartingEventHandler::create(Box::new(move |_, a| {
            let Some(a) = a else { return Ok(()) };
            let op = a.DownloadOperation()?;
            push(Ev::Download(op, gets(|p| a.ResultFilePath(p))));
            Ok(())
        })), &mut tok);
    }
    if let Ok(w11) = wv.cast::<ICoreWebView2_11>() {
        let sh = s.clone();
        let _ = w11.add_ContextMenuRequested(&ContextMenuRequestedEventHandler::create(Box::new(move |_, a| {
            let Some(a) = a else { return Ok(()) };
            if omni::is_internal(&sh.doc.borrow()) { return Ok(()) }
            let (t, items) = (a.ContextMenuTarget()?, a.MenuItems()?);
            let env: ICoreWebView2Environment9 = ENV.with(|e| e.borrow().clone()).ok_or(E_POINTER)?.cast()?;
            let mut n = 0u32;
            items.Count(&mut n)?;
            for i in (0..n).rev() {
                if gets(|p| items.GetValueAtIndex(i)?.Name(p)) == "openLinkInNewWindow" { let _ = items.RemoveValueAtIndex(i); }
            }
            let add = |label: &str, url: String| -> Result<()> {
                let it = env.CreateContextMenuItem(&HSTRING::from(label), None, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND)?;
                let mut t = 0i64;
                it.add_CustomItemSelected(&CustomItemSelectedEventHandler::create(Box::new(move |_, _| { push(Ev::OpenBehind(id, url.clone())); Ok(()) })), &mut t)?;
                items.InsertValueAtIndex(0, &it)
            };
            if getb(|p| t.HasSelection(p)) {
                let q = gets(|p| t.SelectionText(p));
                let q = q.trim();
                if !q.is_empty() && q.len() < 400 {
                    let engine = CFG.with(|c| c.borrow()["engine"].as_str().unwrap_or("").to_string());
                    let short: String = q.chars().take(28).collect();
                    add(&format!("Search {} for \u{201c}{}{}\u{201d}", omni::engine_name(&engine), short.replace('&', "&&"), if q.chars().count() > 28 { "\u{2026}" } else { "" }), omni::search_url(&engine, q))?;
                }
            }
            if getb(|p| t.HasLinkUri(p)) {
                let u = gets(|p| t.LinkUri(p));
                if u.starts_with("http") && !omni::is_internal(&u) { add("Open link in new tab", u)?; }
            }
            Ok(())
        })), &mut tok);
    }
    Ok(())
}

unsafe fn on_request(s: &Rc<Shared>, a: &ICoreWebView2WebResourceRequestedEventArgs) -> Result<()> {
    let req = a.Request()?;
    let url = gets(|p| req.Uri(p));
    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
    a.ResourceContext(&mut ctx)?;
    let doc = s.doc.borrow().clone();
    let bare = |u: &str| u.split('#').next().unwrap_or("").to_string();
    let main = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && bare(&url) == bare(&doc);
    let ours = matches!(s.kind, Kind::Chrome | Kind::Popup);
    if omni::is_internal(&url) {
        // Only Slipway's own pages may load Slipway's files; otherwise a site could probe your icons for places you've been.
        return if ours || omni::is_internal(&doc) { serve(a, &url[omni::INTERNAL.len()..]) } else { respond(a, 403, "", &[]) };
    }
    if ours { return respond(a, 403, "", &[]) }
    if s.kind == Kind::Ext { return Ok(()) }
    if omni::is_internal(&doc) || !url.starts_with("http") && !url.starts_with("ws") { return Ok(()) }
    if main {
        if CFG.with(|c| c.borrow()["gpc"] == true) { let _ = req.Headers()?.SetHeader(windows::core::w!("Sec-GPC"), windows::core::w!("1")); }
        return Ok(());
    }
    if !s.shields.get() { return Ok(()) }
    let kind = match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "sub_frame",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_TEXT_TRACK => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE => "xhr",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_CSP_VIOLATION_REPORT => "csp_report",
        _ => "other",
    };
    match with_blocker(|b| b.check(&url, &doc, kind)) {
        None | Some(Verdict::Allow) => return Ok(()),
        Some(Verdict::Block) => respond(a, 403, "Access-Control-Allow-Origin: *", &[])?,
        Some(Verdict::Replace(mime, body)) => respond(a, 200, &format!("Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *"), &body)?,
    }
    s.blocked.set(s.blocked.get() + 1);
    super::TALLY.with(|t| t.set(t.get() + 1));
    push(Ev::Dirty);
    Ok(())
}

unsafe fn respond(a: &ICoreWebView2WebResourceRequestedEventArgs, status: i32, headers: &str, body: &[u8]) -> Result<()> {
    let env = ENV.with(|e| e.borrow().clone()).ok_or(E_POINTER)?;
    let stream = if body.is_empty() { None } else { SHCreateMemStream(Some(body)) };
    let r = env.CreateWebResourceResponse(stream.as_ref(), status, &HSTRING::from(if status == 200 { "OK" } else { "Blocked" }), &HSTRING::from(headers))?;
    a.SetResponse(&r)
}

const CSP: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store";

unsafe fn serve(a: &ICoreWebView2WebResourceRequestedEventArgs, path: &str) -> Result<()> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or("");
    let ok = |mime: &str, b: &[u8]| respond(a, 200, &format!("Content-Type: {mime}; charset=utf-8\r\n{CSP}"), b);
    macro_rules! ui { ($f:literal) => { include_bytes!(concat!("../../ui/", $f)) } }
    match path {
        "shared.js" => ok("text/javascript", ui!("shared.js")),
        "chrome.js" => ok("text/javascript", ui!("chrome.js")),
        "popup.js" => ok("text/javascript", ui!("popup.js")),
        "pages.js" => ok("text/javascript", ui!("pages.js")),
        "shared.css" => ok("text/css", ui!("shared.css")),
        "chrome.css" => ok("text/css", ui!("chrome.css")),
        "popup.css" => ok("text/css", ui!("popup.css")),
        "pages.css" => ok("text/css", ui!("pages.css")),
        "chrome" => ok("text/html", ui!("chrome.html")),
        "popup" => ok("text/html", ui!("popup.html")),
        "icon" => {
            let host = query.strip_prefix("h=").map(|h| omni::percent_decode(h)).unwrap_or_default();
            match super::icon(&host) {
                Some(png) => respond(a, 200, "Content-Type: image/png\r\nCache-Control: max-age=600", &png),
                None => respond(a, 404, "Cache-Control: no-store", &[]),
            }
        }
        "exticon" => {
            let ext = query.strip_prefix("id=").unwrap_or("");
            match with_store(|s| s.get(&format!("ext:{ext}"))).and_then(|d| slipway_core::import::extension_icon(std::path::Path::new(&d))) {
                Some(b) => {
                    let mime = if b.starts_with(b"\x89PNG") { "image/png" } else if b.starts_with(b"\xff\xd8") { "image/jpeg" } else { "image/svg+xml" };
                    respond(a, 200, &format!("Content-Type: {mime}\r\n{CSP}"), &b)
                }
                None => respond(a, 404, "Cache-Control: no-store", &[]),
            }
        }
        "wallpaper" => match std::fs::read(sys::data_dir().join("wallpaper")) {
            Ok(b) => {
                let mime = if b.starts_with(b"\x89PNG") { "image/png" } else if b.starts_with(b"RIFF") { "image/webp" } else { "image/jpeg" };
                respond(a, 200, &format!("Content-Type: {mime}\r\nCache-Control: max-age=600"), &b)
            }
            Err(_) => respond(a, 404, "", &[]),
        },
        _ => ok("text/html", ui!("pages.html")),
    }
}
