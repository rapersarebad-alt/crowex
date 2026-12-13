//! Per-user install and uninstall. No admin rights, no system folders.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(if cfg!(windows) { "Crowex" } else { "crowex" })
}

/// Where the installed app lives.
pub fn install_dir() -> PathBuf {
    #[cfg(windows)]
    return dirs::data_local_dir().unwrap_or_default().join("Programs").join("Crowex");
    #[cfg(not(windows))]
    return data_dir().join("app");
}

pub fn exe_name() -> &'static str { if cfg!(windows) { "Crowex.exe" } else { "crowex" } }

fn current_exe() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).unwrap_or_default()
}

/// True when this process runs from the per-user install, or from a system package (/usr).
pub fn running_installed() -> bool {
    let exe = current_exe();
    let dir = install_dir().canonicalize().unwrap_or_else(|_| install_dir());
    exe.starts_with(&dir) || exe.starts_with("/usr/") || exe.starts_with("/opt/")
}

pub fn installed_version() -> Option<String> {
    std::fs::read_to_string(install_dir().join("version.txt")).ok().map(|s| s.trim().to_string())
}

pub fn needs_install(data: &Path) -> bool {
    if running_installed() { return false }
    // a newer download than what is installed always offers the update, even after "Try it first"
    let newer = installed_version().map_or(false, |v| v != crate::VERSION);
    newer || !data.join("portable").exists()
}

pub fn mark_portable(data: &Path) { let _ = std::fs::write(data.join("portable"), crate::VERSION); }

pub fn info() -> Value {
    json!({"dir": install_dir().display().to_string(), "update": installed_version().is_some(),
        "installed_version": installed_version().unwrap_or_default(), "linux": cfg!(target_os = "linux"), "busy": false})
}

/// Copy this executable into the install folder and register it. Returns the installed exe.
pub fn install(desktop: bool, menu: bool) -> Result<PathBuf, String> {
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join(exe_name());
    let src = current_exe();
    if src != target {
        // a running old copy cannot be overwritten on Windows, but it can be renamed out of the way
        if target.exists() { let old = dir.join(format!("{}.old", exe_name())); let _ = std::fs::remove_file(&old); let _ = std::fs::rename(&target, &old); }
        std::fs::copy(&src, &target).map_err(|e| format!("could not copy the app: {e}"))?;
    }
    std::fs::write(dir.join("version.txt"), crate::VERSION).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    crate::win::register(&target, desktop, menu)?;
    #[cfg(target_os = "linux")]
    crate::lin::register(&target, desktop, menu)?;
    let _ = std::fs::remove_file(data_dir().join("portable"));
    Ok(target)
}

/// Remove shortcuts and registration now, then the files once this process has exited.
pub fn uninstall(wipe: bool, data: &Path) {
    #[cfg(windows)]
    crate::win::unregister(wipe, data);
    #[cfg(target_os = "linux")]
    crate::lin::unregister(wipe, data);
}

/// File name for a download, from the URL or what the engine suggested.
pub fn download_name(url: &str, suggested: &Path) -> String {
    let from_engine = suggested.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty());
    let from_url = url::Url::parse(url).ok().and_then(|u| u.path_segments().and_then(|s| s.last().map(str::to_owned))).filter(|n| !n.is_empty());
    let name = from_engine.or(from_url).unwrap_or_else(|| "download".into());
    // never let a name climb out of the Downloads folder
    name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_").trim_start_matches('.').chars().take(180).collect::<String>()
}

/// `dir/name`, or `dir/name (2)` and so on if that file exists.
pub fn unique(dir: &Path, name: &str) -> PathBuf {
    let name = if name.is_empty() { "download" } else { name };
    let p = dir.join(name);
    if !p.exists() { return p }
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") };
    (2..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_names_are_safe() {
        assert_eq!(download_name("https://x.com/a/report.pdf", Path::new("")), "report.pdf");
        assert_eq!(download_name("https://x.com/", Path::new("../../evil.sh")), "evil.sh");
        assert_eq!(download_name("https://x.com/", Path::new("")), "download");
        let d = std::env::temp_dir().join("cx-unique-test");
        let _ = std::fs::create_dir_all(&d);
        std::fs::write(d.join("a.txt"), "x").unwrap();
        assert_eq!(unique(&d, "a.txt"), d.join("a (2).txt"));
    }
}
