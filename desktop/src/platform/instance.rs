//! One running copy per user and identity. The first holds a file lock,
//! which the system releases even after a crash, and listens on a socket;
//! later starts ask it to show its window and end.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use speakit_app::Dirs;

use super::{emit, Event};
use crate::shell::Sender;

const SHOW: &str = "show";
/// Started by the login item or Chrome's helper: it already runs, so
/// there is nothing to show.
const QUIET: &str = "quiet";

/// True when this copy should run; false when another one already does.
pub fn first(tx: &Sender) -> bool {
    let Some(dirs) = Dirs::standard(crate::app::IDENTITY) else { return true };
    let quiet = std::env::args().any(|a| a == "--background" || a == "--minimized");
    let tx = tx.clone();
    match claim(&dirs.data, if quiet { QUIET } else { SHOW }, move |request| {
        if request == SHOW {
            emit(&tx, Event::Open(None));
        }
    }) {
        Ok(first) => first,
        Err(e) => {
            // Two copies are better than none.
            log::warn!("single instance: {e}");
            true
        }
    }
}

/// Becomes the running copy in `folder` and calls `received` for each later
/// start, or sends `request` to the one that is.
fn claim(folder: &Path, request: &str, received: impl Fn(&str) + Send + 'static) -> std::io::Result<bool> {
    std::fs::create_dir_all(folder)?;
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(folder.join("instance.lock"))?;
    let path = folder.join("instance.sock");
    match lock.try_lock() {
        Ok(()) => {
            // A leftover of a crashed copy; nobody listens on it.
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path)?;
            std::thread::Builder::new().name("instance".into()).spawn(move || listen(lock, listener, received))?;
            Ok(true)
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            // The first copy may still be starting to listen.
            for _ in 0..20 {
                if let Ok(mut stream) = UnixStream::connect(&path) {
                    writeln!(stream, "{request}")?;
                    return Ok(false);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            log::warn!("single instance: the running copy does not answer");
            Ok(false)
        }
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Holds `_lock` for as long as the app runs.
fn listen(_lock: File, listener: UnixListener, received: impl Fn(&str)) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let mut line = String::new();
        if BufReader::new(stream).read_line(&mut line).is_ok() {
            received(line.trim());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_second_start_reaches_the_first() {
        let folder = std::env::temp_dir().join(format!("sovirae-instance-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("instance.sock"), "left by a crash").unwrap();
        let (tx, rx) = channel();
        assert!(claim(&folder, SHOW, move |r| tx.send(r.to_string()).unwrap()).unwrap());
        assert!(!claim(&folder, SHOW, |_| ()).unwrap());
        assert!(!claim(&folder, QUIET, |_| ()).unwrap());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), SHOW);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), QUIET);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
