//! Minimal file logging + panic capture for diagnostics.
//!
//! Everything the app prints also goes to
//! `~/.local/state/grammarly-bridge/app.log`, and panic messages (with a
//! backtrace) are written there before the process dies. The
//! `scripts/collect-diagnostics.sh` script bundles that log with system state.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Keep the log from growing forever when the app is left running.
const MAX_LOG_BYTES: u64 = 1024 * 1024;

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn init() {
    let Some(path) = default_log_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_if_large(&path);
    let _ = LOG_PATH.set(path);

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown location".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture();
        append(&format!(
            "PANIC at {location}: {info}\n--- backtrace ---\n{backtrace}\n--- end backtrace ---"
        ));
        default_hook(info);
    }));

    info(format!(
        "starting grammarly-bridge {} (pid {})",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    ));
}

pub fn info(message: impl AsRef<str>) {
    let message = message.as_ref();
    println!("[grammarly-bridge] {message}");
    append(&format!("INFO  {message}"));
}

pub fn error(message: impl AsRef<str>) {
    let message = message.as_ref();
    eprintln!("[grammarly-bridge] {message}");
    append(&format!("ERROR {message}"));
}

fn default_log_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".local").join("state")))?;
    Some(base.join("grammarly-bridge").join("app.log"))
}

fn rotate_if_large(path: &PathBuf) {
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.len() > MAX_LOG_BYTES {
            let previous = path.with_extension("log.1");
            let _ = fs::rename(path, previous);
        }
    }
}

fn append(line: &str) {
    let Some(path) = LOG_PATH.get() else {
        return;
    };
    let _guard = LOG_LOCK.lock();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {line}", timestamp());
    }
}

/// UTC timestamp without pulling in a date crate.
fn timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let time = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

/// Convert days since 1970-01-01 to (year, month, day) (Howard Hinnant's
/// algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (year + if month <= 2 { 1 } else { 0 }, month, day)
}
