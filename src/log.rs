//! Minimal file logger, enabled with `--log <path>`. MacSlide is a GUI app
//! without a console, so this is the only way to see what it did.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();

pub fn init(path: Option<&Path>) {
    let file = path.and_then(|p| File::create(p).ok());
    let _ = LOG.set(Mutex::new(file));
}

pub fn write(msg: impl AsRef<str>) {
    if let Some(m) = LOG.get() {
        if let Ok(mut guard) = m.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = writeln!(file, "[{}] {}", stamp(), msg.as_ref());
                let _ = file.flush();
            }
        }
    }
}

fn stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}.{:03}", now.as_secs(), now.subsec_millis())
}

/// `logline!("…")` — appends one line to the log file (no-op without `--log`).
#[macro_export]
macro_rules! logline {
    ($($arg:tt)*) => {
        $crate::log::write(format!($($arg)*))
    };
}
