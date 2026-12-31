//! Small Windows services: encryption, Hello, dialogs, registry, clipboard, process priority.
use super::{post_bg, Bg, Src};
use std::path::PathBuf;
use windows::core::{h, w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::{Com::*, DataExchange::*, Memory::*, ProcessStatus::*, Registry::*, Threading::*};
use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, *};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SLIPWAY_DATA") { return PathBuf::from(d) }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Slipway")
}
pub fn app_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}
pub fn log(msg: &str) {
    use std::io::Write;
    let p = data_dir().join("slipway.log");
    if std::fs::metadata(&p).map(|m| m.len() > 512_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", slipway_core::store::now(), msg);
    }
}

// ---- encryption tied to this Windows account
const SALT: &[u8] = b"Slipway saved login v1";
fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 }
}
unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
    std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
    let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
    v
}
pub fn seal(b: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&blob(b), PCWSTR::null(), Some(&blob(SALT)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        Some(take(out))
    }
}
pub fn unseal(b: &[u8]) -> Option<String> {
    unsafe {
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&blob(b), None, Some(&blob(SALT)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        String::from_utf8(take(out)).ok()
    }
}

/// Asks for a PIN, fingerprint or face. The answer arrives as Bg::Hello.
pub fn hello(hwnd: isize) {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult as R, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ask = || -> windows::core::Result<R> {
            let f: IUserConsentVerifierInterop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
            let op: windows_future::IAsyncOperation<R> = f.RequestVerificationForWindowAsync(HWND(hwnd as _), h!("Slipway wants to show a saved password"))?;
            op.join()
        };
        let ok = match ask() {
            // Without Hello set up there is nothing to ask for; the data is still locked to this account.
            Ok(R::Verified | R::DeviceNotPresent | R::NotConfiguredForUser) => true,
            Ok(_) => false,
            Err(e) => { log(&format!("hello: {e}")); false }
        };
        post_bg(Bg::Hello(ok));
    });
}

#[derive(Clone, Copy)]
pub enum Pick { Csv, Picture, Folder }
/// Shows a file picker on its own thread so the browser keeps running.
pub fn pick(what: Pick, hwnd: isize, src: Src, id: i64) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let run = || -> windows::core::Result<PathBuf> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let f = match what {
                Pick::Csv => [COMDLG_FILTERSPEC { pszName: w!("Password export"), pszSpec: w!("*.csv") }],
                _ => [COMDLG_FILTERSPEC { pszName: w!("Pictures"), pszSpec: w!("*.jpg;*.jpeg;*.png;*.webp") }],
            };
            match what { Pick::Folder => d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS)?, _ => d.SetFileTypes(&f)? }
            d.Show(Some(HWND(hwnd as _)))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            Ok(PathBuf::from(s))
        };
        post_bg(Bg::Picked(what, src, id, run().ok()));
    });
}

pub fn open_shell(target: &str, args: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), &HSTRING::from(args), None, SW_SHOWNORMAL); }
}
pub fn reveal(path: &str) {
    unsafe {
        let pidl = ILCreateFromPathW(&HSTRING::from(path));
        if !pidl.is_null() {
            let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
            ILFree(Some(pidl));
        }
    }
}
pub fn spawn_self(arg: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg(arg).spawn();
    }
}

pub fn is_default_browser() -> bool {
    unsafe {
        let mut buf = [0u16; 128];
        let mut n = (buf.len() * 2) as u32;
        let key = w!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice");
        let r = RegGetValueW(HKEY_CURRENT_USER, key, w!("ProgId"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n));
        r.is_ok() && PWSTR(buf.as_mut_ptr()).to_string().is_ok_and(|s| s == "SlipwayHTML")
    }
}

/// Copies a password, keeps it out of clipboard history, and returns a marker to clear it later.
pub fn copy_secret(hwnd: HWND, s: &str) -> Option<u32> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let put = |fmt: u32, bytes: &[u8]| -> Option<()> {
            let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
            let p = GlobalLock(g) as *mut u8;
            if p.is_null() { return None }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(fmt, Some(HANDLE(g.0))).ok().map(|_| ())
        };
        let _ = EmptyClipboard();
        let wide: Vec<u8> = s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
        let ok = put(13 /* CF_UNICODETEXT */, &wide);
        put(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &[0; 4]);
        put(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), &[0; 4]);
        put(RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")), &[0; 4]);
        let _ = CloseClipboard();
        ok.map(|_| GetClipboardSequenceNumber())
    }
}
pub fn clear_secret(hwnd: HWND, marker: u32) {
    unsafe {
        if GetClipboardSequenceNumber() == marker && OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

/// Private memory of a set of processes, in MB.
pub fn memory_mb(pids: &[u32]) -> u64 {
    let mut sum = 0u64;
    for &pid in pids {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
            let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
            let n = std::mem::size_of_val(&c) as u32;
            if K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, n).as_bool() {
                sum += c.PrivateUsage as u64;
            }
            let _ = CloseHandle(h);
        }
    }
    sum >> 20
}
/// Steps out of a game's way, or back to normal.
pub fn yield_cpu(pids: &[u32], on: bool) {
    for &pid in pids {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) else { continue };
            let _ = SetPriorityClass(h, if on { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
            let s = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
                StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
            };
            let _ = SetProcessInformation(h, ProcessPowerThrottling, &s as *const _ as _, std::mem::size_of_val(&s) as u32);
            let _ = CloseHandle(h);
        }
    }
}
pub fn game_running() -> bool {
    unsafe { matches!(SHQueryUserNotificationState(), Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_BUSY)) }
}

pub unsafe fn read_stream(s: &IStream) -> Vec<u8> {
    let (mut out, mut buf) = (vec![], [0u8; 8192]);
    loop {
        let mut n = 0u32;
        let r = s.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut n));
        if r.is_err() || n == 0 || out.len() > 2_000_000 { break }
        out.extend_from_slice(&buf[..n as usize]);
    }
    out
}
