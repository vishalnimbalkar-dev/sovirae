//! Opens Sovirae at login. The entry has the name earlier versions used, so
//! an update replaces theirs instead of adding a second one.

use std::path::Path;

const NAME: &str = if cfg!(feature = "installed") { "Sovirae" } else { "Sovirae Next" };
const ARGUMENT: &str = "--minimized";

/// Whether this copy may open at login. Only the packaged app: a development
/// build moves or disappears, and so does a copy run from a disk image.
pub fn allowed() -> bool {
    let from_image = std::env::current_exe()
        .is_ok_and(|e| e.starts_with("/Volumes") || e.to_string_lossy().contains("/AppTranslocation/"));
    cfg!(feature = "installed") && !from_image
}

/// Adds or removes the entry. The setting is saved either way.
pub fn set(on: bool) -> Result<(), String> {
    if on && !allowed() {
        log::info!("start at login saved; this build is not registered as the login item");
        return Ok(());
    }
    let result = if on { exe().and_then(|exe| add(&exe, true)) } else { remove() };
    result.map_err(|e| e.to_string())
}

/// Points an existing entry at this copy, after an update or a move.
pub fn refresh() {
    if allowed() {
        if let Err(e) = exe().and_then(|exe| add(&exe, false)) {
            log::warn!("start at login could not be refreshed: {e}");
        }
    }
}

fn exe() -> std::io::Result<std::path::PathBuf> {
    // An AppImage runs from a temporary mount; the image itself stays.
    match std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux")) {
        Some(image) => Ok(image.into()),
        None => std::env::current_exe(),
    }
}

#[cfg(target_os = "linux")]
fn entry() -> std::io::Result<std::path::PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| super::home().map(|h| h.join(".config")))
        .ok_or_else(|| std::io::Error::other("the home folder is unknown"))?;
    Ok(config.join("autostart").join(format!("{NAME}.desktop")))
}

#[cfg(target_os = "macos")]
fn entry() -> std::io::Result<std::path::PathBuf> {
    let home = super::home().ok_or_else(|| std::io::Error::other("the home folder is unknown"))?;
    Ok(home.join("Library/LaunchAgents").join(format!("{NAME}.plist")))
}

#[cfg(target_os = "linux")]
fn contents(exe: &Path) -> String {
    // Quoted as the desktop entry format asks, twice escaped: once for the
    // quotes, once for the file.
    let mut path = String::new();
    for c in exe.to_string_lossy().chars() {
        match c {
            '\\' => path.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                path.push_str("\\\\");
                path.push(c);
            }
            '%' => path.push_str("%%"),
            c => path.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={NAME}\nComment=Opens {NAME} at login\n\
         Exec=\"{path}\" {ARGUMENT}\nStartupNotify=false\nTerminal=false\n"
    )
}

#[cfg(target_os = "macos")]
fn contents(exe: &Path) -> String {
    let path = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
  <dict>
  <key>Label</key>
  <string>{NAME}</string>
  <key>ProgramArguments</key>
  <array><string>{path}</string><string>{ARGUMENT}</string></array>
  <key>RunAtLoad</key>
  <true/>
  </dict>
</plist>
"#
    )
}

#[cfg(unix)]
fn add(exe: &Path, _chosen: bool) -> std::io::Result<()> {
    let entry = entry()?;
    if let Some(folder) = entry.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(entry, contents(exe))
}

#[cfg(unix)]
fn remove() -> std::io::Result<()> {
    match std::fs::remove_file(entry()?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `chosen` is false when only the path is refreshed: then an entry the user
/// switched off in Task Manager stays off.
#[cfg(windows)]
fn add(exe: &Path, chosen: bool) -> std::io::Result<()> {
    let command = format!("\"{}\" {ARGUMENT}", exe.display());
    let text: Vec<u8> = command.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    registry::write(registry::RUN, NAME, windows::Win32::System::Registry::REG_SZ, &text)?;
    if chosen {
        let on = [2u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        registry::write(registry::APPROVED, NAME, windows::Win32::System::Registry::REG_BINARY, &on)?;
    }
    Ok(())
}

#[cfg(windows)]
fn remove() -> std::io::Result<()> {
    registry::delete(registry::RUN, NAME)
}

#[cfg(windows)]
mod registry {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_VALUE_TYPE};

    pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Task Manager's switch for each entry.
    pub const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    fn result(code: WIN32_ERROR) -> std::io::Result<()> {
        if code.is_ok() { Ok(()) } else { Err(std::io::Error::from_raw_os_error(code.0 as i32)) }
    }

    pub fn write(key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> std::io::Result<()> {
        // SAFETY: `data` is valid for its stated length during the call.
        result(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(name),
                kind.0,
                Some(data.as_ptr().cast()),
                data.len() as u32,
            )
        })
    }

    pub fn delete(key: &str, name: &str) -> std::io::Result<()> {
        // SAFETY: plain registry call.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            code => result(code),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_entry_starts_this_copy_hidden() {
        let entry = contents(Path::new("/opt/My $App/100%/sovirae"));
        assert!(entry.contains("Exec=\"/opt/My \\\\$App/100%%/sovirae\" --minimized\n"), "{entry}");
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
    }

    #[test]
    fn a_development_build_is_never_registered() {
        #[cfg(not(feature = "installed"))]
        {
            assert!(!allowed());
            assert!(set(true).is_ok());
            assert!(!entry().unwrap().exists());
        }
    }
}
