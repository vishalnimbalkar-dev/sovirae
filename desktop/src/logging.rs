//! The diagnostic log (spec §14): problems and start-up lines, never the
//! text being read. The file stays under 2 MB, with one older file kept.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

const LIMIT: u64 = 2 << 20;

/// Starts logging to the app's log folder, and to the terminal if there is one.
pub fn start() {
    let file = folder().map(|f| f.join("sovirae.log")).and_then(|path| match Rolling::open(&path) {
        Ok(file) => Some(file),
        Err(e) => {
            eprintln!("no log file: {}: {e}", path.display());
            None
        }
    });
    let verbose = std::env::var("SOVIRAE_LOG").ok().and_then(|l| l.parse().ok()).unwrap_or(LevelFilter::Info);
    if log::set_boxed_logger(Box::new(Logger { file: Mutex::new(file), ours: verbose })).is_ok() {
        log::set_max_level(verbose.max(LevelFilter::Warn));
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        log::error!("stopped unexpectedly at {}", panic.location().map(ToString::to_string).unwrap_or_default());
        default(panic);
    }));
}

/// The folder earlier versions used, so the log stays where it was.
fn folder() -> Option<PathBuf> {
    let name = std::env::var("SOVIRAE_DATA_NAME").ok().filter(|n| !n.is_empty());
    let name = name.as_deref().unwrap_or(crate::app::IDENTITY);
    if cfg!(target_os = "macos") {
        return Some(crate::platform::home()?.join("Library/Logs").join(name));
    }
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
    let local = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| Some(crate::platform::home()?.join(".local/share")))
    };
    Some(local?.join(name).join("logs"))
}

struct Logger {
    file: Mutex<Option<Rolling>>,
    /// Level for Sovirae's own code; other libraries report problems only.
    ours: LevelFilter,
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        let target = m.target();
        let limit = if target.starts_with("sovirae") || target.starts_with("speakit") {
            self.ours
        } else if target.starts_with("zbus") || target.starts_with("gpui::text_system") {
            // Both warn about ordinary things: portals and font fallback.
            LevelFilter::Error
        } else {
            LevelFilter::Warn
        };
        m.level() <= limit
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let level = if r.level() == Level::Info { "INFO " } else { r.level().as_str() };
        let line = format!("{} {level} {}: {}\n", stamp(secs), r.target(), r.args());
        // Fails without a terminal, which is usual for a desktop app.
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            file.write(&line);
        }
    }

    fn flush(&self) {}
}

/// UTC, as `2027-01-31 09:05:00Z`.
fn stamp(secs: u64) -> String {
    let (days, time) = (secs / 86_400, secs % 86_400);
    // Days to a date, by Howard Hinnant's method.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let day = doy - (153 * mp + 2) / 5 + 1;
    format!("{year}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

/// A file that starts over at the limit, keeping the previous one.
struct Rolling {
    path: PathBuf,
    file: File,
    size: u64,
}

impl Rolling {
    fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata()?.len();
        Ok(Self { path: path.into(), file, size })
    }

    fn write(&mut self, line: &str) {
        if self.size + line.len() as u64 > LIMIT {
            // Renaming keeps the open file; the new one takes its place.
            let old = self.path.with_extension("old.log");
            if std::fs::rename(&self.path, old).is_ok() {
                if let Ok(next) = Self::open(&self.path) {
                    *self = next;
                }
            }
        }
        if self.size + line.len() as u64 <= LIMIT && self.file.write_all(line.as_bytes()).is_ok() {
            self.size += line.len() as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "1970-01-01 00:00:00Z");
        assert_eq!(stamp(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(stamp(1_798_761_599), "2026-12-31 23:59:59Z");
    }

    #[test]
    fn the_file_starts_over_at_the_limit() {
        let folder = std::env::temp_dir().join(format!("sovirae-log-{}", std::process::id()));
        let path = folder.join("sovirae.log");
        let mut log = Rolling::open(&path).unwrap();
        let line = "x".repeat(1023) + "\n";
        for _ in 0..5000 {
            log.write(&line);
        }
        let size = |p: &Path| std::fs::metadata(p).unwrap().len();
        assert!(size(&path) <= LIMIT);
        assert_eq!(size(&path.with_extension("old.log")), LIMIT);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
