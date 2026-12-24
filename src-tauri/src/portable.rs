use serde::Serialize;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct DataLocationInfo {
    pub data_dir: String,
    pub portable: bool,
    pub portable_fallback: bool,
}

/// Determine the directory beside the running application binary (handling Linux AppImage
/// and macOS `.app` bundle).
pub fn app_anchor_dir() -> Option<PathBuf> {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let p = PathBuf::from(appimage);
        if let Some(parent) = p.parent() {
            return Some(parent.to_path_buf());
        }
    }
    let exe = std::env::current_exe().ok()?;
    #[cfg(target_os = "macos")]
    {
        // .../Bahith.app/Contents/MacOS/bahith-app -> parent of Bahith.app
        if let Some(macos_dir) = exe.parent()
            && let Some(contents) = macos_dir.parent()
            && let Some(app_bundle) = contents.parent()
            && app_bundle.extension().and_then(|s| s.to_str()) == Some("app")
            && let Some(parent) = app_bundle.parent()
        {
            return Some(parent.to_path_buf());
        }
    }
    exe.parent().map(Path::to_path_buf)
}

/// On Windows portable-full builds, if `webview2/` exists beside the executable,
/// point WebView2 to that Fixed Version runtime BEFORE creating any window.
pub fn configure_portable_webview2() {
    #[cfg(target_os = "windows")]
    {
        if let Some(anchor) = app_anchor_dir() {
            let wv2 = anchor.join("webview2");
            if wv2.is_dir() {
                // SAFETY: called at process startup before spawning threads or Tauri runtime.
                unsafe {
                    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &wv2);
                }
            }
        }
    }
}

/// Resolve the data directory according to docs/06-packaging.md:
/// - If `portable.flag` exists beside the app, try `bahith-data/` there.
/// - If read-only, fall back to OS app-data dir and set `portable_fallback = true`.
/// - Otherwise use OS app-data dir (`<data_local_dir>/bahith`).
pub fn resolve_data_location() -> DataLocationInfo {
    let os_data = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("bahith");

    if let Some(anchor) = app_anchor_dir()
        && anchor.join("portable.flag").exists()
    {
        let portable_dir = anchor.join("bahith-data");
        if is_writable_dir(&portable_dir) {
            return DataLocationInfo {
                data_dir: portable_dir.to_string_lossy().to_string(),
                portable: true,
                portable_fallback: false,
            };
        }
        let _ = std::fs::create_dir_all(&os_data);
        return DataLocationInfo {
            data_dir: os_data.to_string_lossy().to_string(),
            portable: false,
            portable_fallback: true,
        };
    }

    let _ = std::fs::create_dir_all(&os_data);
    DataLocationInfo {
        data_dir: os_data.to_string_lossy().to_string(),
        portable: false,
        portable_fallback: false,
    }
}

fn is_writable_dir(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".bahith_write_probe");
    if std::fs::write(&probe, b"ok").is_ok() {
        let _ = std::fs::remove_file(&probe);
        true
    } else {
        false
    }
}

/// If `folder` is on the same root/drive as the app anchor directory, compute a relative path
/// so portable flash-drive indexes survive drive-letter or mount-point changes.
pub fn compute_path_rel_app(folder: &Path) -> Option<String> {
    let anchor = app_anchor_dir()?;
    let anchor_c = std::fs::canonicalize(anchor).ok()?;
    let folder_c = std::fs::canonicalize(folder).ok()?;

    let a_comps: Vec<Component<'_>> = anchor_c.components().collect();
    let f_comps: Vec<Component<'_>> = folder_c.components().collect();
    if a_comps.first() != f_comps.first() {
        return None;
    }

    let mut common = 0usize;
    while common < a_comps.len() && common < f_comps.len() && a_comps[common] == f_comps[common] {
        common += 1;
    }

    let mut rel = PathBuf::new();
    for _ in common..a_comps.len() {
        rel.push("..");
    }
    for comp in &f_comps[common..] {
        rel.push(comp.as_os_str());
    }
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Resolve a saved folder path: prefer stored absolute `path` if it exists; otherwise try
/// `path_rel_app` resolved against the current `app_anchor_dir()`.
pub fn resolve_saved_folder_path(path: &str, path_rel_app: Option<&str>) -> PathBuf {
    let p = PathBuf::from(path);
    if p.exists() {
        return p;
    }
    if let Some(rel) = path_rel_app
        && let Some(anchor) = app_anchor_dir()
    {
        let cand = anchor.join(rel);
        if cand.exists() {
            return cand;
        }
    }
    p
}
