use std::{env, fs, process::Command};
/// Adds the icon, version and manifest to the exe.
fn main() {
    println!("cargo:rerun-if-changed=installer");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return }
    let (dir, out, v) = (env::var("CARGO_MANIFEST_DIR").unwrap().replace('\\', "/"), env::var("OUT_DIR").unwrap(), env::var("CARGO_PKG_VERSION").unwrap());
    let commas = v.replace('.', ",");
    let rc = format!("1 ICON \"{dir}/installer/slipway.ico\"\n1 24 \"{dir}/installer/slipway.manifest\"\n1 VERSIONINFO\nFILEVERSION {commas},0\nPRODUCTVERSION {commas},0\nBEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904b0\"\nBEGIN\nVALUE \"FileDescription\", \"Slipway\"\nVALUE \"ProductName\", \"Slipway\"\nVALUE \"FileVersion\", \"{v}\"\nVALUE \"ProductVersion\", \"{v}\"\nEND\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n");
    fs::write(format!("{out}/app.rc"), rc).unwrap();
    let gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let res = format!("{out}/app.{}", if gnu { "o" } else { "res" });
    let ok = if gnu {
        let tool = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
        Command::new(tool).args([&format!("{out}/app.rc"), "-O", "coff", "-o", &res]).status()
    } else {
        // Not on PATH unless a developer prompt is open, so look in the Windows SDK.
        let mut found: Vec<_> = fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").into_iter().flatten().flatten().map(|d| d.path().join(r"x64\rc.exe")).filter(|p| p.exists()).collect();
        found.sort();
        Command::new(found.pop().unwrap_or_else(|| "rc.exe".into())).args(["/nologo", "/fo", &res, &format!("{out}/app.rc")]).status()
    };
    assert!(ok.is_ok_and(|s| s.success()), "couldn't compile the icon resource");
    println!("cargo:rustc-link-arg-bins={res}");
}
