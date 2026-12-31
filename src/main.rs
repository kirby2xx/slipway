#![windows_subsystem = "windows"]
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    eprintln!("Slipway runs on Windows. The tests run anywhere: cargo test --lib");
}
