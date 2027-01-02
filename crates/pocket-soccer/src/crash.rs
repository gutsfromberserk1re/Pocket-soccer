//! Startup steps and panics go to `pocket-soccer-log.txt`.
use std::{fs, io::Write, path::{Path, PathBuf}, sync::OnceLock};

static FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn start(dir: &Path) {
    let mut path = dir.join("pocket-soccer-log.txt");
    // Keep the previous run, which is the one that crashed if the game was reopened.
    let _ = fs::rename(&path, path.with_file_name("pocket-soccer-log.old.txt"));
    if fs::write(&path, "").is_err() { path = std::env::temp_dir().join("pocket-soccer-log.txt"); }
    let _ = FILE.set(path);
    log(&format!("start {} {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(&format!("CRASH: {info}\n{}", std::backtrace::Backtrace::force_capture()));
        previous(info);
    }));
}

pub fn log(line: &str) {
    let Some(path) = FILE.get() else { return };
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}
