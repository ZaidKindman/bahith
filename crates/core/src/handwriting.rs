use crate::error::{CoreError, CoreResult};
use crate::extract::image_ext::apply_exif_orientation;
use crate::extract::pdf::get_pdfium;
use crate::extract::{ExtractedPage, PageSource};
use crate::limits::MAX_IMAGE_PIXELS;
use crate::normalize_host_path;
use image::{DynamicImage, ImageReader, imageops};
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const DEFAULT_HANDWRITING_PROMPT: &str = "Transcribe the Arabic text in this image exactly as written. Include only the diacritics (tashkeel) that are visible in the image.";

fn default_schema_version() -> u32 {
    1
}

fn default_handwriting_prompt() -> String {
    DEFAULT_HANDWRITING_PROMPT.to_string()
}

fn default_ctx_size() -> u32 {
    8192
}

fn default_image_max_tokens() -> u32 {
    4096
}

fn default_max_image_pixels() -> u64 {
    2_400_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandwritingPackManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub pack_id: String,
    pub display_name: String,
    #[serde(default)]
    pub platform: String,
    pub runtime_bin: String,
    pub model_file: String,
    pub mmproj_file: String,
    #[serde(default = "default_handwriting_prompt")]
    pub prompt: String,
    #[serde(default = "default_ctx_size")]
    pub ctx_size: u32,
    #[serde(default = "default_image_max_tokens")]
    pub image_max_tokens: u32,
    #[serde(default = "default_max_image_pixels")]
    pub max_image_pixels: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandwritingPackStatus {
    pub installed: bool,
    pub ready: bool,
    pub managed: bool,
    pub pack_dir: Option<String>,
    pub pack_id: Option<String>,
    pub display_name: Option<String>,
    pub model_name: Option<String>,
    pub total_bytes: u64,
    pub missing_reason: Option<String>,
}

impl HandwritingPackStatus {
    pub fn not_installed() -> Self {
        Self {
            installed: false,
            ready: false,
            managed: false,
            pack_dir: None,
            pack_id: None,
            display_name: None,
            model_name: None,
            total_bytes: 0,
            missing_reason: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedHandwritingPack {
    pub pack_dir: PathBuf,
    pub runtime_bin: PathBuf,
    pub model_path: PathBuf,
    pub mmproj_path: PathBuf,
    pub manifest: HandwritingPackManifest,
}

#[derive(Debug, Clone)]
pub struct HandwritingOptions {
    pub low_end_mode: bool,
    pub pdfium_dir: Option<PathBuf>,
    pub page_timeout_secs: u64,
}

impl Default for HandwritingOptions {
    fn default() -> Self {
        Self {
            low_end_mode: false,
            pdfium_dir: None,
            page_timeout_secs: 180,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandwritingProgress {
    pub file_id: i64,
    pub page_no: i64,
    pub total_pages: i64,
}

/// Current host platform identifier used in pack manifests.
pub fn current_pack_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows-x64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "macos-arm64"
        } else {
            "macos-x64"
        }
    } else {
        "linux-x64"
    }
}

fn dir_size_bytes(dir: &Path) -> u64 {
    walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

fn resolve_relative_safe(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = normalize_host_path(base);
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn discover_pack_files_without_manifest(dir: &Path) -> Option<HandwritingPackManifest> {
    let mut runtime_rel: Option<String> = None;
    let mut model_rel: Option<String> = None;
    let mut mmproj_rel: Option<String> = None;

    let expected_bin = if cfg!(target_os = "windows") {
        "llama-mtmd-cli.exe"
    } else {
        "llama-mtmd-cli"
    };

    for entry in walkdir::WalkDir::new(dir)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel_p) = entry.path().strip_prefix(dir) else {
            continue;
        };
        let rel = rel_p.to_string_lossy().replace('\\', "/");
        let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();

        if fname == expected_bin && runtime_rel.is_none() {
            runtime_rel = Some(rel);
        } else if fname.ends_with(".gguf") {
            if fname.contains("mmproj") {
                if mmproj_rel.is_none() {
                    mmproj_rel = Some(rel);
                }
            } else if model_rel.is_none() {
                model_rel = Some(rel);
            }
        }
    }

    if runtime_rel.is_none() && model_rel.is_none() && mmproj_rel.is_none() {
        return None;
    }

    let model_display = model_rel
        .as_deref()
        .and_then(|s| Path::new(s).file_stem().and_then(|x| x.to_str()))
        .unwrap_or("حزمة خط اليد المحلية")
        .to_string();

    Some(HandwritingPackManifest {
        schema_version: 1,
        pack_id: "custom-gguf-pack".to_string(),
        display_name: model_display,
        platform: current_pack_platform().to_string(),
        runtime_bin: runtime_rel.unwrap_or_default(),
        model_file: model_rel.unwrap_or_default(),
        mmproj_file: mmproj_rel.unwrap_or_default(),
        prompt: default_handwriting_prompt(),
        ctx_size: default_ctx_size(),
        image_max_tokens: default_image_max_tokens(),
        max_image_pixels: default_max_image_pixels(),
    })
}

/// Inspect a candidate handwriting offline pack directory and verify runtime + model + mmproj.
pub fn inspect_handwriting_pack(
    dir: &Path,
    managed: bool,
) -> (HandwritingPackStatus, Option<ResolvedHandwritingPack>) {
    let clean_dir = normalize_host_path(dir);
    if !clean_dir.is_dir() {
        return (HandwritingPackStatus::not_installed(), None);
    }

    let manifest_path = clean_dir.join("manifest.json");
    let manifest = if manifest_path.is_file() {
        match fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| serde_json::from_str::<HandwritingPackManifest>(&s).ok())
        {
            Some(m) => m,
            None => {
                return (
                    HandwritingPackStatus {
                        installed: true,
                        ready: false,
                        managed,
                        pack_dir: Some(clean_dir.to_string_lossy().to_string()),
                        pack_id: None,
                        display_name: None,
                        model_name: None,
                        total_bytes: dir_size_bytes(&clean_dir),
                        missing_reason: Some("invalid_manifest".to_string()),
                    },
                    None,
                );
            }
        }
    } else if let Some(m) = discover_pack_files_without_manifest(&clean_dir) {
        m
    } else {
        return (
            HandwritingPackStatus {
                installed: true,
                ready: false,
                managed,
                pack_dir: Some(clean_dir.to_string_lossy().to_string()),
                pack_id: None,
                display_name: None,
                model_name: None,
                total_bytes: dir_size_bytes(&clean_dir),
                missing_reason: Some("invalid_pack".to_string()),
            },
            None,
        );
    };

    let total_bytes = dir_size_bytes(&clean_dir);
    let model_name = Path::new(&manifest.model_file)
        .file_name()
        .and_then(|s| s.to_str())
        .map(String::from);

    if !manifest.platform.is_empty()
        && manifest.platform != "any"
        && manifest.platform != current_pack_platform()
    {
        return (
            HandwritingPackStatus {
                installed: true,
                ready: false,
                managed,
                pack_dir: Some(clean_dir.to_string_lossy().to_string()),
                pack_id: Some(manifest.pack_id),
                display_name: Some(manifest.display_name),
                model_name,
                total_bytes,
                missing_reason: Some("wrong_platform".to_string()),
            },
            None,
        );
    }

    let runtime_path = (!manifest.runtime_bin.is_empty())
        .then(|| resolve_relative_safe(&clean_dir, &manifest.runtime_bin))
        .flatten();
    let model_path = (!manifest.model_file.is_empty())
        .then(|| resolve_relative_safe(&clean_dir, &manifest.model_file))
        .flatten();
    let mmproj_path = (!manifest.mmproj_file.is_empty())
        .then(|| resolve_relative_safe(&clean_dir, &manifest.mmproj_file))
        .flatten();

    let missing_reason = if !runtime_path.as_ref().is_some_and(|p| p.is_file()) {
        Some("missing_runtime".to_string())
    } else if !model_path.as_ref().is_some_and(|p| p.is_file()) {
        Some("missing_model".to_string())
    } else if !mmproj_path.as_ref().is_some_and(|p| p.is_file()) {
        Some("missing_mmproj".to_string())
    } else {
        None
    };

    if let Some(reason) = missing_reason {
        return (
            HandwritingPackStatus {
                installed: true,
                ready: false,
                managed,
                pack_dir: Some(clean_dir.to_string_lossy().to_string()),
                pack_id: Some(manifest.pack_id),
                display_name: Some(manifest.display_name),
                model_name,
                total_bytes,
                missing_reason: Some(reason),
            },
            None,
        );
    }

    let resolved = ResolvedHandwritingPack {
        pack_dir: clean_dir.clone(),
        runtime_bin: runtime_path.unwrap(),
        model_path: model_path.unwrap(),
        mmproj_path: mmproj_path.unwrap(),
        manifest: manifest.clone(),
    };

    let status = HandwritingPackStatus {
        installed: true,
        ready: true,
        managed,
        pack_dir: Some(clean_dir.to_string_lossy().to_string()),
        pack_id: Some(manifest.pack_id),
        display_name: Some(manifest.display_name),
        model_name,
        total_bytes,
        missing_reason: None,
    };

    (status, Some(resolved))
}

/// Safely extract and verify an offline handwriting pack `.zip` archive into `dest_dir`.
/// Never modifies the source `.zip` file. Uses a staging directory so failed imports never
/// corrupt an existing installed pack.
pub fn import_handwriting_pack_zip(
    zip_path: &Path,
    dest_dir: &Path,
) -> CoreResult<HandwritingPackStatus> {
    let clean_zip = normalize_host_path(zip_path);
    let clean_dest = normalize_host_path(dest_dir);

    let file = File::open(&clean_zip)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| CoreError::Corrupt(format!("invalid pack zip: {e}")))?;

    // Validate every raw entry path against zip-slip BEFORE checking for a top-level wrapper folder.
    let mut top_dirs: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| CoreError::Corrupt(format!("zip entry error: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| CoreError::Corrupt(format!("zip name error: {e}")))?
            .to_string();
        if Path::new(&name).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(CoreError::LimitExceeded(format!("unsafe zip path: {name}")));
        }
        let trimmed = name.trim_start_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let first = trimmed.split('/').next().unwrap_or("");
        if !first.is_empty()
            && first != "."
            && first != ".."
            && !top_dirs.contains(&first.to_string())
        {
            top_dirs.push(first.to_string());
        }
    }
    let strip_prefix = if top_dirs.len() == 1
        && !matches!(top_dirs[0].as_str(), "runtime" | "model" | "manifest.json")
    {
        Some(format!("{}/", top_dirs[0]))
    } else {
        None
    };

    let staging = clean_dest.with_extension("staging");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging)?;

    let extract_result = (|| -> CoreResult<()> {
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| CoreError::Corrupt(format!("zip entry error: {e}")))?;
            let raw_name = entry
                .name()
                .map_err(|e| CoreError::Corrupt(format!("zip name error: {e}")))?
                .to_string();
            let rel_str = match &strip_prefix {
                Some(pref) => raw_name.strip_prefix(pref).unwrap_or(&raw_name),
                None => raw_name.as_str(),
            };
            if rel_str.is_empty() {
                continue;
            }

            let out_path = resolve_relative_safe(&staging, rel_str)
                .ok_or_else(|| CoreError::LimitExceeded(format!("unsafe zip path: {raw_name}")))?;

            if entry.is_dir() {
                fs::create_dir_all(&out_path)?;
                continue;
            }

            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }

            #[cfg(unix)]
            {
                let unix_mode = entry.unix_mode().unwrap_or(0);
                // Preserve relative symlinks (e.g. libllama.so.1 -> libllama.so.1.2.0) safely inside staging
                if (unix_mode & 0o170000) == 0o120000 {
                    let mut target_str = String::new();
                    entry.read_to_string(&mut target_str)?;
                    let target_p = Path::new(target_str.trim());
                    if !target_p.is_absolute()
                        && !target_p
                            .components()
                            .any(|c| matches!(c, Component::ParentDir))
                    {
                        let _ = std::os::unix::fs::symlink(target_p, &out_path);
                        continue;
                    }
                }
            }

            let mut out_file = File::create(&out_path)?;
            io::copy(&mut entry, &mut out_file)?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    let perm = mode & 0o777;
                    if perm != 0 {
                        let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(perm));
                    }
                }
            }
        }
        Ok(())
    })();

    if let Err(e) = extract_result {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    // Ensure runtime binary has +x on Unix
    let (status, resolved) = inspect_handwriting_pack(&staging, true);
    let Some(res) = resolved else {
        let reason = status
            .missing_reason
            .unwrap_or_else(|| "invalid_pack".to_string());
        let _ = fs::remove_dir_all(&staging);
        return Err(CoreError::Corrupt(reason));
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&res.runtime_bin, fs::Permissions::from_mode(0o755));
    }

    if clean_dest.exists() {
        let backup = clean_dest.with_extension("old");
        if backup.exists() {
            let _ = fs::remove_dir_all(&backup);
        }
        fs::rename(&clean_dest, &backup)?;
        if let Err(e) = fs::rename(&staging, &clean_dest) {
            let _ = fs::rename(&backup, &clean_dest);
            let _ = fs::remove_dir_all(&staging);
            return Err(e.into());
        }
        let _ = fs::remove_dir_all(&backup);
    } else {
        if let Some(parent) = clean_dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&staging, &clean_dest)?;
    }

    let (final_status, _) = inspect_handwriting_pack(&clean_dest, true);
    Ok(final_status)
}

/// Remove an app-managed offline handwriting pack directory.
pub fn remove_managed_handwriting_pack(managed_dir: &Path) -> CoreResult<()> {
    let clean = normalize_host_path(managed_dir);
    if clean.exists() {
        fs::remove_dir_all(&clean)?;
    }
    Ok(())
}

/// Scale an image according to VLM OCR best practices (Nuqta 0.8B guide):
/// - Normal mode: target up to `max_pixels` (default 2.4 MP); enlarge small full-page scans
///   (`long <= 2 * short && short >= 450`) to target pixels; leave thin line crops untouched.
/// - Low-end mode: cap at `min(max_pixels, 1_200_000)` (~1.2 MP) for ~2x faster CPU inference.
pub fn scale_image_for_vlm(
    img: &DynamicImage,
    max_pixels: u64,
    low_end_mode: bool,
) -> DynamicImage {
    let target_pixels = if low_end_mode {
        max_pixels.min(1_200_000)
    } else {
        max_pixels.clamp(600_000, 2_400_000)
    };
    let w = img.width().max(1);
    let h = img.height().max(1);
    let cur_pixels = u64::from(w) * u64::from(h);
    let short = w.min(h);
    let long = w.max(h);

    let is_page_shaped = long <= short.saturating_mul(2) && short >= 450;

    let scale = if cur_pixels > target_pixels {
        (target_pixels as f64 / cur_pixels as f64).sqrt()
    } else if is_page_shaped && cur_pixels < target_pixels {
        (target_pixels as f64 / cur_pixels as f64).sqrt().min(2.2)
    } else {
        1.0
    };

    if (scale - 1.0).abs() < 0.04 {
        return img.clone();
    }

    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    let filter = if low_end_mode {
        imageops::FilterType::Triangle
    } else {
        imageops::FilterType::Lanczos3
    };
    DynamicImage::ImageRgb8(imageops::resize(&img.to_rgb8(), nw, nh, filter))
}

/// Clean raw stdout from `llama-mtmd-cli`:
/// - Drops `<think>...</think>` blocks (including unclosed `<think>` prefix if truncated)
/// - Strips `llama.cpp` status/performance lines if present
/// - Normalizes line endings and trims surrounding whitespace.
pub fn clean_vlm_ocr_output(raw: &str) -> String {
    let mut s = raw.replace("\r\n", "\n");

    // Remove all `<think>...</think>` blocks
    while let Some(start) = s.find("<think>") {
        if let Some(end_rel) = s[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            s.replace_range(start..end, "");
        } else {
            s.truncate(start);
            break;
        }
    }

    let cleaned_lines: Vec<&str> = s
        .lines()
        .filter(|line| {
            let t = line.trim();
            !(t.starts_with("encoding image slice")
                || t.starts_with("image slice encoded")
                || t.starts_with("decoding image batch")
                || t.starts_with("image decoded")
                || t.starts_with("llama_perf_")
                || t.starts_with("common_perf_")
                || t == "EOF by user"
                || t == ">")
        })
        .collect();

    cleaned_lines.join("\n").trim().to_string()
}

/// Run the offline `llama-mtmd-cli` process on a single image, enforcing strict offline mode
/// (`--offline --no-mmproj-auto`), bounded timeout, cancellation, and no console window on Windows.
pub fn run_handwriting_on_image(
    pack: &ResolvedHandwritingPack,
    image: &DynamicImage,
    opts: &HandwritingOptions,
    cancel: Option<&AtomicBool>,
) -> CoreResult<String> {
    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
        return Err(CoreError::Cancelled);
    }

    let scaled = scale_image_for_vlm(image, pack.manifest.max_image_pixels, opts.low_end_mode);
    let tmp_png = tempfile::Builder::new()
        .prefix("bahith_hw_")
        .suffix(".png")
        .tempfile()?;
    scaled
        .to_rgb8()
        .save_with_format(tmp_png.path(), image::ImageFormat::Png)
        .map_err(|e| CoreError::Corrupt(format!("handwriting png save failed: {e}")))?;

    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let threads = if opts.low_end_mode {
        (cores / 2).clamp(1, 2)
    } else {
        cores.clamp(2, 8)
    };
    let image_max_tokens = if opts.low_end_mode {
        pack.manifest.image_max_tokens.min(2048)
    } else {
        pack.manifest.image_max_tokens.max(1024)
    };

    let clean_bin = normalize_host_path(&pack.runtime_bin);
    let clean_model = normalize_host_path(&pack.model_path);
    let clean_mmproj = normalize_host_path(&pack.mmproj_path);
    let clean_img = normalize_host_path(tmp_png.path());
    let runtime_dir = clean_bin
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| pack.pack_dir.clone());

    let mut cmd = if opts.low_end_mode && cfg!(unix) && Path::new("/usr/bin/nice").exists() {
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "10"]).arg(&clean_bin);
        c
    } else {
        Command::new(&clean_bin)
    };

    cmd.current_dir(&runtime_dir)
        .arg("--offline")
        .arg("--no-mmproj-auto")
        .arg("--no-warmup")
        .arg("--log-disable")
        .arg("-m")
        .arg(&clean_model)
        .arg("--mmproj")
        .arg(&clean_mmproj)
        .arg("--image")
        .arg(&clean_img)
        .arg("-c")
        .arg(pack.manifest.ctx_size.to_string())
        .arg("--image-max-tokens")
        .arg(image_max_tokens.to_string())
        .arg("--temp")
        .arg("0")
        .arg("--top-k")
        .arg("1")
        .arg("--repeat-penalty")
        .arg("1.0")
        .arg("-n")
        .arg("2048")
        .arg("-t")
        .arg(threads.to_string())
        .arg("-p")
        .arg(&pack.manifest.prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "linux")]
    {
        let existing = std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let mut paths = vec![runtime_dir.clone()];
        paths.extend(std::env::split_paths(&existing));
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("LD_LIBRARY_PATH", joined);
        }
    }

    #[cfg(target_os = "macos")]
    {
        let existing = std::env::var_os("DYLD_LIBRARY_PATH").unwrap_or_default();
        let mut paths = vec![runtime_dir.clone()];
        paths.extend(std::env::split_paths(&existing));
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("DYLD_LIBRARY_PATH", joined);
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        let flags = if opts.low_end_mode {
            CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        } else {
            CREATE_NO_WINDOW
        };
        cmd.creation_flags(flags);
    }

    let mut child = cmd.spawn().map_err(|e| {
        CoreError::WorkerCrash(format!(
            "failed to launch handwriting runtime {}: {e}",
            clean_bin.display()
        ))
    })?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| CoreError::WorkerCrash("missing handwriting stdout".to_string()))?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| CoreError::WorkerCrash("missing handwriting stderr".to_string()))?;

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).to_string()
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).to_string()
    });

    let timeout = Duration::from_secs(opts.page_timeout_secs.max(15));
    let started = Instant::now();
    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CoreError::Cancelled);
        }
        match child.try_wait()? {
            Some(st) => break st,
            None => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CoreError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    };

    let stdout_str = out_handle.join().unwrap_or_default();
    let stderr_str = err_handle.join().unwrap_or_default();

    if !status.success() {
        let tail: String = stderr_str.chars().take(400).collect();
        return Err(CoreError::WorkerCrash(format!(
            "handwriting runtime exited with {status}: {tail}"
        )));
    }

    Ok(clean_vlm_ocr_output(&stdout_str))
}

/// Extract text from an image or PDF file using the installed Offline Handwriting Pack.
/// Never modifies the source file (read-only). Calls `on_progress(page_no, total_pages)` before
/// processing each page.
pub fn extract_file_with_handwriting<F>(
    path: &Path,
    pack: &ResolvedHandwritingPack,
    opts: &HandwritingOptions,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> CoreResult<Vec<ExtractedPage>>
where
    F: FnMut(i64, i64),
{
    let clean_path = normalize_host_path(path);
    let ext = clean_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "pdf" {
        let pdfium_guard = get_pdfium(opts.pdfium_dir.as_deref())?;
        let rendered_pages: Vec<DynamicImage> = {
            let pdfium = pdfium_guard
                .lock()
                .map_err(|_| CoreError::Corrupt("pdfium lock poisoned".to_string()))?;
            let doc = match pdfium.load_pdf_from_file(&clean_path, None) {
                Ok(d) => d,
                Err(PdfiumError::PdfiumLibraryInternalError(
                    PdfiumInternalError::PasswordError,
                )) => return Err(CoreError::Encrypted),
                Err(e) => return Err(CoreError::Corrupt(format!("pdfium load failed: {e}"))),
            };
            let (dpi, max_side): (f32, f32) = if opts.low_end_mode {
                (150.0, 1600.0)
            } else {
                (220.0, 2200.0)
            };
            let mut imgs = Vec::new();
            for page in doc.pages().iter() {
                let scale = dpi / 72.0;
                let raw_w = (page.width().value * scale).round().max(1.0);
                let raw_h = (page.height().value * scale).round().max(1.0);
                let factor = if raw_w.max(raw_h) > max_side {
                    max_side / raw_w.max(raw_h)
                } else {
                    1.0
                };
                let target_w = (raw_w * factor).round() as i32;
                let target_h = (raw_h * factor).round() as i32;
                let cfg = PdfRenderConfig::new()
                    .set_target_width(target_w)
                    .set_maximum_height(target_h);
                let img = page
                    .render_with_config(&cfg)
                    .map_err(|e| CoreError::Corrupt(format!("pdf render failed: {e}")))?
                    .as_image()
                    .map_err(|e| CoreError::Corrupt(format!("pdf bitmap failed: {e}")))?;
                imgs.push(img);
            }
            imgs
        };

        let total = rendered_pages.len() as i64;
        let mut out = Vec::with_capacity(rendered_pages.len());
        for (idx, img) in rendered_pages.iter().enumerate() {
            let page_no = (idx as i64) + 1;
            on_progress(page_no, total.max(1));
            let text = run_handwriting_on_image(pack, img, opts, cancel)?;
            out.push(ExtractedPage {
                page_no,
                text,
                source: PageSource::Ocr,
                confidence: Some(92.0),
            });
        }
        return Ok(out);
    }

    if matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "webp"
    ) {
        let reader = ImageReader::open(&clean_path)?
            .with_guessed_format()
            .map_err(|e| CoreError::Corrupt(format!("image format guess failed: {e}")))?;
        let (w, h) = reader
            .into_dimensions()
            .map_err(|e| CoreError::Corrupt(format!("corrupt image header: {e}")))?;
        if u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
            return Err(CoreError::LimitExceeded(
                "image exceeds max pixels".to_string(),
            ));
        }
        let mut img = image::open(&clean_path)
            .map_err(|e| CoreError::Corrupt(format!("image decode failed: {e}")))?;
        img = apply_exif_orientation(&clean_path, img);

        on_progress(1, 1);
        let text = run_handwriting_on_image(pack, &img, opts, cancel)?;
        return Ok(vec![ExtractedPage {
            page_no: 1,
            text,
            source: PageSource::Ocr,
            confidence: Some(92.0),
        }]);
    }

    Err(CoreError::Corrupt(format!(
        "handwriting OCR supports PDF and image files, got: {ext}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Database, NewPage};
    use crate::normalize::normalize;
    use crate::scan::now_unix_secs;
    use crate::search::{QueryMode, SearchQuery, SortBy, search_folder};
    use std::io::Write;

    #[test]
    fn clean_vlm_output_strips_think_and_llama_noise() {
        let raw = "encoding image slice 1/1\n<think>\ninternal thoughts\n</think>\nفاتورة مكتوبة بخط اليد رقم ٥٤٣٢١\nالمبلغ ١٥٠٠٠٠ دينار\nllama_perf_context_print: total time = 1200 ms\nEOF by user\n";
        let cleaned = clean_vlm_ocr_output(raw);
        assert_eq!(
            cleaned,
            "فاتورة مكتوبة بخط اليد رقم ٥٤٣٢١\nالمبلغ ١٥٠٠٠٠ دينار"
        );
    }

    #[test]
    fn scale_image_respects_vlm_pixel_budgets() {
        // Huge 4000x3000 image gets scaled down to <= 2.4MP (normal) and <= 1.2MP (low-end)
        let huge = DynamicImage::new_rgb8(4000, 3000);
        let s_norm = scale_image_for_vlm(&huge, 2_400_000, false);
        let px_norm = u64::from(s_norm.width()) * u64::from(s_norm.height());
        assert!((2_200_000..=2_450_000).contains(&px_norm));

        let s_low = scale_image_for_vlm(&huge, 2_400_000, true);
        let px_low = u64::from(s_low.width()) * u64::from(s_low.height());
        assert!((1_050_000..=1_250_000).contains(&px_low));

        // Small page-shaped scan (600x800 = 0.48MP) gets enlarged cleanly
        let small_page = DynamicImage::new_rgb8(600, 800);
        let s_up = scale_image_for_vlm(&small_page, 2_400_000, false);
        assert!(s_up.width() > 600 && s_up.height() > 800);
    }

    #[test]
    fn import_handwriting_pack_zip_rejects_zip_slip() {
        let tmp = tempfile::tempdir().unwrap();
        let bad_zip = tmp.path().join("bad.zip");
        {
            let f = File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        let dest = tmp.path().join("pack");
        let err = import_handwriting_pack_zip(&bad_zip, &dest).unwrap_err();
        assert!(matches!(err, CoreError::LimitExceeded(_)));
        assert!(!dest.exists());
    }

    #[cfg(unix)]
    #[test]
    fn offline_handwriting_pack_import_run_and_search_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("Bahith-handwriting-pack-test.zip");

        // Build a genuine .zip offline pack with a wrapper folder, manifest.json,
        // dummy GGUF weights, and a real executable runtime shim that verifies all CLI flags
        // and verifies the rendered PNG exists before returning Arabic handwritten text.
        let runtime_script = r#"#!/bin/sh
set -e
HAS_OFFLINE=0
HAS_IMG=""
HAS_MODEL=""
HAS_MMPROJ=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --offline) HAS_OFFLINE=1; shift ;;
    --image) HAS_IMG="$2"; shift 2 ;;
    -m) HAS_MODEL="$2"; shift 2 ;;
    --mmproj) HAS_MMPROJ="$2"; shift 2 ;;
    *) shift ;;
  esac
done
[ "$HAS_OFFLINE" = "1" ] || exit 11
[ -f "$HAS_IMG" ] || exit 12
[ -f "$HAS_MODEL" ] || exit 13
[ -f "$HAS_MMPROJ" ] || exit 14
printf '<think></think>\nمذكرة مكتوبة بخط اليد رقم ٥٤٣٢١ بتاريخ ٢٠٢٦/١٢/٣٠\n'
"#;

        let manifest = HandwritingPackManifest {
            schema_version: 1,
            pack_id: "nuqta-arabic-ocr-0.8b-q4".to_string(),
            display_name: "حزمة نقطة العربية (اختبار)".to_string(),
            platform: current_pack_platform().to_string(),
            runtime_bin: "runtime/llama-mtmd-cli".to_string(),
            model_file: "model/nuqta-ocr-0.8b-Q4_K_M.gguf".to_string(),
            mmproj_file: "model/nuqta-ocr-0.8b-mmproj-f16.gguf".to_string(),
            prompt: default_handwriting_prompt(),
            ctx_size: 8192,
            image_max_tokens: 4096,
            max_image_pixels: 2_400_000,
        };

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            let exec_opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);

            zw.start_file("bahith-hw-pack/manifest.json", opts).unwrap();
            zw.write_all(serde_json::to_string_pretty(&manifest).unwrap().as_bytes())
                .unwrap();

            zw.start_file("bahith-hw-pack/runtime/llama-mtmd-cli", exec_opts)
                .unwrap();
            zw.write_all(runtime_script.as_bytes()).unwrap();

            zw.start_file("bahith-hw-pack/model/nuqta-ocr-0.8b-Q4_K_M.gguf", opts)
                .unwrap();
            zw.write_all(b"GGUF-MODEL-FIXTURE").unwrap();

            zw.start_file("bahith-hw-pack/model/nuqta-ocr-0.8b-mmproj-f16.gguf", opts)
                .unwrap();
            zw.write_all(b"GGUF-MMPROJ-FIXTURE").unwrap();

            zw.finish().unwrap();
        }

        let managed_dir = tmp.path().join("handwriting-pack");
        let status = import_handwriting_pack_zip(&zip_path, &managed_dir).unwrap();
        assert!(status.installed && status.ready && status.managed);
        assert_eq!(status.pack_id.as_deref(), Some("nuqta-arabic-ocr-0.8b-q4"));

        let (_, resolved) = inspect_handwriting_pack(&managed_dir, true);
        let pack = resolved.expect("pack should resolve");

        // 1. Run handwriting extraction on a real image fixture
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let mut progress_seen = Vec::new();
        let img_pages = extract_file_with_handwriting(
            &fixtures.join("invoice_scan.png"),
            &pack,
            &HandwritingOptions::default(),
            None,
            |pg, tot| progress_seen.push((pg, tot)),
        )
        .unwrap();
        assert_eq!(progress_seen, vec![(1, 1)]);
        assert_eq!(img_pages.len(), 1);
        assert!(img_pages[0].text.contains("مذكرة مكتوبة بخط اليد"));
        assert!(img_pages[0].text.contains("٥٤٣٢١"));

        // 2. Run handwriting extraction on a real PDF fixture (renders via bundled PDFium!)
        let pdf_pages = extract_file_with_handwriting(
            &fixtures.join("scanned_doc.pdf"),
            &pack,
            &HandwritingOptions::default(),
            None,
            |_, _| {},
        )
        .unwrap();
        assert!(!pdf_pages.is_empty());
        assert!(pdf_pages[0].text.contains("٥٤٣٢١"));

        // 3. Save into SQLite FTS5 and verify bidirectional EN/AR digit & Arabic phrase search!
        let mut db = Database::open_in_memory().unwrap();
        let folder_id = db
            .upsert_folder(&fixtures.to_string_lossy(), None, now_unix_secs())
            .unwrap();
        let doc_id = db
            .upsert_document_pending("hw_test_hash", crate::PIPELINE_VERSION)
            .unwrap();
        db.upsert_file(
            folder_id,
            Some(doc_id),
            "invoice_scan.png",
            "invoice_scan.png",
            &normalize("invoice_scan.png"),
            "png",
            1000,
            1000,
            true,
        )
        .unwrap();
        let new_pages: Vec<NewPage> = img_pages
            .iter()
            .map(|p| NewPage {
                page_no: p.page_no,
                text: p.text.clone(),
                norm_text: normalize(&p.text),
                source: p.source.as_str().to_string(),
                confidence: p.confidence,
            })
            .collect();
        db.upsert_pages_batch(doc_id, &new_pages).unwrap();
        db.mark_document_done(doc_id, new_pages.len() as i64, Some(92.0), now_unix_secs())
            .unwrap();

        for q in ["54321", "٥٤٣٢١", "مكتوبة بخط اليد", "2026/12/30"] {
            let resp = search_folder(
                &db,
                &SearchQuery {
                    folder_id: Some(folder_id),
                    query: q.to_string(),
                    mode: QueryMode::Phrase,
                    search_filenames: false,
                    exact_letters: false,
                    only_low_confidence: false,
                    file_types: vec![],
                    subfolder: None,
                    modified_after_ns: None,
                    modified_before_ns: None,
                    sort: SortBy::Relevance,
                    limit: 10,
                    offset: 0,
                },
            )
            .unwrap();
            assert_eq!(resp.total_files, 1, "handwriting query '{q}' should match");
        }

        // 4. Clean removal
        remove_managed_handwriting_pack(&managed_dir).unwrap();
        assert!(!managed_dir.exists());
    }
}
