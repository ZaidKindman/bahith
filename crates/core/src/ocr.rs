use crate::error::{CoreError, CoreResult};
use image::{DynamicImage, GrayImage, imageops};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use xberg_tesseract::TesseractAPI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrQuality {
    Fast,
    #[default]
    Accurate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrPage {
    pub text: String,
    pub confidence: f32,
}

/// Pluggable OCR engine trait. Allows swapping or adding engines (e.g., PaddleOCR ONNX)
/// without changing the extraction pipeline.
pub trait OcrEngine: Send + Sync {
    fn recognize(&self, image: &DynamicImage) -> CoreResult<OcrPage>;
}

/// Static Tesseract OCR engine (`ara+eng`) using bundled tessdata models.
/// Never relies on system `TESSDATA_PREFIX`.
pub struct TesseractOcrEngine {
    tessdata_dir: PathBuf,
    low_end_mode: bool,
    api: Mutex<TesseractAPI>,
}

impl TesseractOcrEngine {
    pub fn new(quality: OcrQuality, explicit_dir: Option<&Path>) -> CoreResult<Self> {
        Self::new_with_options(quality, explicit_dir, false)
    }

    pub fn new_with_options(
        quality: OcrQuality,
        explicit_dir: Option<&Path>,
        low_end_mode: bool,
    ) -> CoreResult<Self> {
        let effective_quality = if low_end_mode {
            OcrQuality::Fast
        } else {
            quality
        };
        let raw_dir = locate_tessdata_dir(effective_quality, explicit_dir)?;
        let dir = prepare_tesseract_datapath(&raw_dir, effective_quality);
        let api = TesseractAPI::new()
            .map_err(|e| CoreError::Corrupt(format!("tesseract new failed: {e}")))?;
        api.init(&dir, "ara+eng").map_err(|e| {
            CoreError::Corrupt(format!("tesseract init failed at {}: {e}", dir.display()))
        })?;
        let _ = api.set_variable("user_defined_dpi", if low_end_mode { "150" } else { "300" });
        Ok(Self {
            tessdata_dir: dir,
            low_end_mode,
            api: Mutex::new(api),
        })
    }

    pub fn tessdata_dir(&self) -> &Path {
        &self.tessdata_dir
    }

    fn detect_orientation(&self, gray: &GrayImage) -> Option<i32> {
        let osd_dir = if self.tessdata_dir.join("osd.traineddata").exists() {
            self.tessdata_dir.clone()
        } else {
            let best_sibling = self
                .tessdata_dir
                .parent()
                .map(|p| p.join("best"))
                .filter(|p| p.join("osd.traineddata").exists())?;
            prepare_tesseract_datapath(&best_sibling, OcrQuality::Accurate)
        };
        let osd = TesseractAPI::new().ok()?;
        osd.init(&osd_dir, "osd").ok()?;
        let (w, h) = gray.dimensions();
        osd.set_image(gray.as_raw(), w as i32, h as i32, 1, w as i32)
            .ok()?;
        let _ = osd.set_source_resolution(300);
        let (orient_deg, orient_conf, _script, _script_conf) = osd.detect_os().ok()?;
        if orient_conf >= 1.5 && matches!(orient_deg, 90 | 180 | 270) {
            Some(orient_deg)
        } else {
            None
        }
    }

    fn recognize_gray(&self, gray: &GrayImage) -> CoreResult<OcrPage> {
        let api = self
            .api
            .lock()
            .map_err(|_| CoreError::Corrupt("tesseract lock poisoned".to_string()))?;
        let (w, h) = gray.dimensions();
        api.set_image(gray.as_raw(), w as i32, h as i32, 1, w as i32)
            .map_err(|e| CoreError::Corrupt(format!("tesseract set_image failed: {e}")))?;
        let _ = api.set_source_resolution(if self.low_end_mode { 150 } else { 300 });
        let raw_text = api
            .get_utf8_text()
            .map_err(|e| CoreError::Corrupt(format!("tesseract get_utf8_text failed: {e}")))?;
        let text = fix_arabic_indic_zero_dots(raw_text.trim());
        let conf = api.mean_text_conf().unwrap_or(0) as f32;
        Ok(OcrPage {
            text,
            confidence: conf.clamp(0.0, 100.0),
        })
    }
}

impl OcrEngine for TesseractOcrEngine {
    fn recognize(&self, image: &DynamicImage) -> CoreResult<OcrPage> {
        let max_side = if self.low_end_mode { 2000 } else { 4000 };
        let mut gray = preprocess_for_ocr_with_limit(image, max_side);

        // 1. Try OSD orientation detection when image is large enough
        if let Some(deg) = self.detect_orientation(&gray) {
            gray = rotate_gray(&gray, deg);
        }

        let mut best = self.recognize_gray(&gray)?;
        if self.low_end_mode {
            // Low-end PC mode: single-pass fast path unless text is completely empty (< 5 chars),
            // in which case probe 270°/90° once on a compact 1200px copy.
            if count_meaningful_chars(&best.text) < 5 {
                let mut best_score = score_ocr_page(&best);
                let probe_base = downscale_if_larger(&gray, 1200);
                for deg in [270, 90] {
                    let cand_img = rotate_gray(&probe_base, deg);
                    if let Ok(cand) = self.recognize_gray(&cand_img) {
                        let s = score_ocr_page(&cand);
                        if s > best_score {
                            best = cand;
                            best_score = s;
                        }
                    }
                }
            }
            return Ok(best);
        }

        let mut best_score = score_ocr_page(&best);

        // 2. Fallback orientation probe if OSD missed a rotated scan (e.g. single-line page).
        // Probe on a max-1600px copy so it is fast and avoids tall-glyph splitting.
        if best.confidence < 78.0 || count_meaningful_chars(&best.text) < 15 {
            let probe_base = downscale_if_larger(&gray, 1600);
            let mut best_deg = 0;
            for deg in [0, 270, 90, 180] {
                let candidate_img = if deg == 0 {
                    probe_base.clone()
                } else {
                    rotate_gray(&probe_base, deg)
                };
                if let Ok(cand) = self.recognize_gray(&candidate_img) {
                    let s = score_ocr_page(&cand);
                    if s > best_score {
                        best = cand;
                        best_score = s;
                        best_deg = deg;
                    }
                }
            }
            if best_deg != 0 {
                gray = rotate_gray(&gray, best_deg);
            }
        }

        // 3. Large-font / high-res fallback: Tesseract LSTM can split very tall glyphs (>60px)
        // vertically into two lines; if confidence is still below 90 on a large image (>1800px),
        // retry at 1500px longest side and keep whichever scores better.
        let (w, h) = gray.dimensions();
        if best.confidence < 90.0 && w.max(h) > 1800 {
            let resized = downscale_if_larger(&gray, 1500);
            if let Ok(cand) = self.recognize_gray(&resized)
                && score_ocr_page(&cand) > best_score
            {
                best = cand;
            }
        }

        Ok(best)
    }
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{061C}'
    )
}

fn is_arabic_indic_digit(c: char) -> bool {
    matches!(c, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}')
}

/// OCR post-processing for leading Arabic-Indic zero (`٠`):
/// In Arabic typography `٠` is rendered as a centered dot, so Tesseract can read a leading
/// `٠` before Arabic-Indic digits (e.g. phone numbers `٠٧٧٠١٢٣٤٥٦٧` or dates `٢٠٢٦/٠٥/٠٩`)
/// as `.` (`.٧٧٠١٢٣٤٥٦٧`). Replace `.`/`·`/`•` with `٠` ONLY when immediately followed by
/// an Arabic-Indic digit and NOT preceded by a digit or letter (so decimals like `١٢.٥` and
/// sentence periods like `المستودعات. ١٢٣` remain completely untouched).
pub(crate) fn fix_arabic_indic_zero_dots(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    let mut prev_non_bidi: Option<char> = None;

    for (i, &ch) in chars.iter().enumerate() {
        if matches!(ch, '.' | '·' | '•') {
            let next_non_bidi = chars[i + 1..]
                .iter()
                .copied()
                .find(|&c| !is_bidi_control(c));
            let immediately_followed_by_indic =
                chars.get(i + 1).copied().is_some_and(is_arabic_indic_digit)
                    || (chars.get(i + 1).copied().is_some_and(is_bidi_control)
                        && next_non_bidi.is_some_and(is_arabic_indic_digit));
            let preceded_by_boundary = match prev_non_bidi {
                None => true,
                Some(p) => {
                    p.is_whitespace()
                        || matches!(
                            p,
                            ':' | '/' | '-' | '(' | '[' | '،' | ',' | ';' | '=' | '+' | '"'
                        )
                }
            };
            if immediately_followed_by_indic && preceded_by_boundary {
                out.push('٠');
                prev_non_bidi = Some('٠');
                continue;
            }
        }
        out.push(ch);
        if !is_bidi_control(ch) {
            prev_non_bidi = Some(ch);
        }
    }
    out
}

fn downscale_if_larger(gray: &GrayImage, max_side: u32) -> GrayImage {
    let (w, h) = gray.dimensions();
    let longest = w.max(h);
    if longest <= max_side {
        return gray.clone();
    }
    let scale = max_side as f32 / longest as f32;
    let nw = ((w as f32) * scale).round().max(1.0) as u32;
    let nh = ((h as f32) * scale).round().max(1.0) as u32;
    imageops::resize(gray, nw, nh, imageops::FilterType::Lanczos3)
}

fn score_ocr_page(page: &OcrPage) -> f32 {
    let meaningful = count_meaningful_chars(&page.text);
    if meaningful == 0 {
        return 0.0;
    }
    // Prefer high confidence and coherent alphanumeric text over noisy punctuation fragments
    let non_ws = page
        .text
        .chars()
        .filter(|c| !c.is_whitespace())
        .count()
        .max(1);
    let coherence = meaningful as f32 / non_ws as f32;
    page.confidence * coherence * (meaningful.min(60) as f32).sqrt()
}

fn count_meaningful_chars(s: &str) -> usize {
    s.chars().filter(|c| c.is_alphanumeric()).count()
}

fn rotate_gray(img: &GrayImage, deg_cw: i32) -> GrayImage {
    match deg_cw.rem_euclid(360) {
        90 => imageops::rotate90(img),
        180 => imageops::rotate180(img),
        270 => imageops::rotate270(img),
        _ => img.clone(),
    }
}

/// Preprocess an image for Tesseract LSTM OCR:
/// - Convert to grayscale (do not force hard binarization, which hurts anti-aliased Arabic glyphs)
/// - Upscale small images (< 1000 px on longest side) 2x with Lanczos3, capped at `max_side`.
pub fn preprocess_for_ocr(image: &DynamicImage) -> GrayImage {
    preprocess_for_ocr_with_limit(image, 4000)
}

pub fn preprocess_for_ocr_with_limit(image: &DynamicImage, max_side: u32) -> GrayImage {
    let gray = image.to_luma8();
    let (w, h) = gray.dimensions();
    let longest = w.max(h);
    let filter = if max_side <= 2000 {
        imageops::FilterType::Triangle
    } else {
        imageops::FilterType::Lanczos3
    };
    if longest > 0 && longest < 800 {
        let cap = 1400.min(max_side) as f32;
        let scale = (2.0_f32).min(cap / longest as f32);
        let nw = ((w as f32) * scale).round() as u32;
        let nh = ((h as f32) * scale).round() as u32;
        imageops::resize(&gray, nw, nh, filter)
    } else if longest > max_side {
        let scale = max_side as f32 / longest as f32;
        let nw = ((w as f32) * scale).round() as u32;
        let nh = ((h as f32) * scale).round() as u32;
        imageops::resize(&gray, nw, nh, filter)
    } else {
        gray
    }
}

/// Locate the bundled tessdata directory for the requested quality.
/// Never reads system `TESSDATA_PREFIX`.
pub fn locate_tessdata_dir(
    quality: OcrQuality,
    explicit_dir: Option<&Path>,
) -> CoreResult<PathBuf> {
    let sub = match quality {
        OcrQuality::Fast => "fast",
        OcrQuality::Accurate => "best",
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = explicit_dir {
        candidates.push(d.join(sub));
        candidates.push(d.to_path_buf());
    }
    if let Ok(env_dir) = std::env::var("BAHITH_TESSDATA_DIR") {
        let p = PathBuf::from(env_dir);
        candidates.push(p.join(sub));
        candidates.push(p);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("tessdata").join(sub));
        candidates.push(exe_dir.join("resources").join("tessdata").join(sub));
        #[cfg(target_os = "macos")]
        {
            candidates.push(exe_dir.join("../Resources/tessdata").join(sub));
        }
    }
    candidates.push(PathBuf::from("resources/tessdata").join(sub));
    candidates.push(PathBuf::from("../../resources/tessdata").join(sub));
    if let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") {
        candidates.push(
            PathBuf::from(manifest)
                .join("../../resources/tessdata")
                .join(sub),
        );
    }
    #[cfg(target_os = "linux")]
    candidates.push(PathBuf::from("/usr/lib/Bahith/tessdata").join(sub));

    for dir in candidates {
        let clean = crate::normalize_host_path(&dir);
        if clean.join("ara.traineddata").exists() && clean.join("eng.traineddata").exists() {
            return Ok(clean);
        }
    }

    Err(CoreError::Corrupt(format!(
        "bundled tessdata ({sub}) not found"
    )))
}

/// Ensure the tessdata path passed to C++ `TessBaseAPIInit3` is compatible with Windows
/// `fopen()` (no `\\?\` verbatim prefix, and pure-ASCII even when the user's Windows
/// profile folder contains Arabic or other Unicode characters).
fn prepare_tesseract_datapath(dir: &Path, quality: OcrQuality) -> PathBuf {
    let clean = crate::normalize_host_path(dir);

    #[cfg(target_os = "windows")]
    {
        let s = clean.to_string_lossy();
        if s.is_ascii() {
            return PathBuf::from(s.replace('\\', "/"));
        }

        // 1. Try Windows 8.3 short path (pure ASCII when enabled on the NTFS volume)
        if let Some(short) = windows_short_path(&clean) {
            let short_s = short.to_string_lossy();
            if short_s.is_ascii() {
                return PathBuf::from(short_s.replace('\\', "/"));
            }
        }

        // 2. Fallback: mirror the 3 traineddata files to a pure-ASCII local cache directory
        let sub = match quality {
            OcrQuality::Fast => "fast",
            OcrQuality::Accurate => "best",
        };
        let ascii_bases: Vec<PathBuf> = [
            std::env::var_os("ProgramData")
                .map(PathBuf::from)
                .map(|p| p.join("Bahith").join("tessdata").join(sub)),
            std::env::var_os("PUBLIC")
                .map(PathBuf::from)
                .map(|p| p.join("Bahith").join("tessdata").join(sub)),
            Some(std::env::temp_dir().join("bahith-tessdata").join(sub)),
        ]
        .into_iter()
        .flatten()
        .filter(|p| p.to_string_lossy().is_ascii())
        .collect();

        for target in ascii_bases {
            if mirror_tessdata_files(&clean, &target) {
                return PathBuf::from(target.to_string_lossy().replace('\\', "/"));
            }
        }

        return PathBuf::from(s.replace('\\', "/"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = quality;
        clean
    }
}

#[cfg(target_os = "windows")]
fn windows_short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetShortPathNameW(
            lpsz_short_path: *const u16,
            lpsz_long_path: *mut u16,
            cch_buffer: u32,
        ) -> u32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let needed = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), needed) };
    if written == 0 || written >= needed {
        return None;
    }
    buf.truncate(written as usize);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf)))
}

#[cfg(target_os = "windows")]
fn mirror_tessdata_files(src: &Path, dst: &Path) -> bool {
    if std::fs::create_dir_all(dst).is_err() {
        return false;
    }
    for name in ["ara.traineddata", "eng.traineddata", "osd.traineddata"] {
        let s = src.join(name);
        if !s.exists() {
            if name == "osd.traineddata" {
                continue;
            }
            return false;
        }
        let d = dst.join(name);
        let need_copy = match (std::fs::metadata(&s), std::fs::metadata(&d)) {
            (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
            _ => true,
        };
        if need_copy && std::fs::copy(&s, &d).is_err() {
            return false;
        }
    }
    dst.join("ara.traineddata").exists() && dst.join("eng.traineddata").exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::extract::ExtractOptions;
    use crate::normalize::normalize;
    use crate::scan::{ScanOptions, index_folder_in_process, now_unix_secs};

    fn levenshtein<T: PartialEq>(a: &[T], b: &[T]) -> usize {
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        let mut curr = vec![0usize; b.len() + 1];
        for (i, ca) in a.iter().enumerate() {
            curr[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let cost = usize::from(ca != cb);
                curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            }
            std::mem::swap(&mut prev, &mut curr);
        }
        prev[b.len()]
    }

    fn eval_accuracy(gt_norm: &str, pred_norm: &str) -> (f64, f64) {
        let gt_chars: Vec<char> = gt_norm.chars().collect();
        let pred_chars: Vec<char> = pred_norm.chars().collect();
        let char_dist = levenshtein(&gt_chars, &pred_chars);
        let char_acc = 1.0 - (char_dist as f64 / gt_chars.len().max(1) as f64);

        let gt_words: Vec<&str> = gt_norm.split_whitespace().collect();
        let pred_words: Vec<&str> = pred_norm.split_whitespace().collect();
        let word_dist = levenshtein(&gt_words, &pred_words);
        let word_acc = 1.0 - (word_dist as f64 / gt_words.len().max(1) as f64);
        (char_acc.max(0.0) * 100.0, word_acc.max(0.0) * 100.0)
    }

    #[test]
    fn m3_ocr_eval_accuracy_and_all_ocr_fixtures() {
        let engine = TesseractOcrEngine::new(OcrQuality::Accurate, None)
            .expect("bundled tessdata_best should load");

        // 1. OCR Evaluation on tests/ocr_eval/
        let eval_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ocr_eval");
        let gt = std::fs::read_to_string(eval_dir.join("ground_truth.txt")).unwrap();
        let gt_norm = normalize(&gt);

        for name in ["clean_300dpi.png", "clean_150dpi.png", "rotated_300dpi.png"] {
            let img = image::open(eval_dir.join(name)).unwrap();
            let res = engine.recognize(&img).unwrap();
            let pred_norm = normalize(&res.text);
            let (char_acc, word_acc) = eval_accuracy(&gt_norm, &pred_norm);
            eprintln!(
                "[OCR_EVAL] {name}: char_acc={char_acc:.2}% word_acc={word_acc:.2}% conf={:.1}",
                res.confidence
            );
            if name == "clean_300dpi.png" {
                assert!(
                    word_acc >= 90.0,
                    "clean 300 DPI word accuracy {word_acc:.2}% below 90% target; got: {pred_norm}"
                );
            }
        }

        // 2. Full fixture folder indexing WITH OCR enabled
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let mut db = Database::open_in_memory().unwrap();
        let folder_id = db
            .upsert_folder(&fixtures.to_string_lossy(), None, now_unix_secs())
            .unwrap();

        let stats = index_folder_in_process(
            &mut db,
            folder_id,
            &fixtures,
            &ScanOptions::default(),
            &ExtractOptions::default(),
            Some(&engine),
        )
        .unwrap();
        assert!(stats.extracted >= 18);

        let ocr_checks = [
            ("invoice_scan.png", "مستودع الجنوبي"),
            ("receipt.jpg", "النقل البري"),
            ("rotated_90.png", "الاعتماد الفني"),
            ("scanned_doc.pdf", "التعاون المشترك"),
            ("circular.pdf", "السلامه المهنيه"),
            ("with_embedded_scan.docx", "موافقه المدير"),
        ];
        let files = db.list_folder_files(folder_id).unwrap();
        for (rel, expected_norm) in ocr_checks {
            let f = files
                .iter()
                .find(|x| x.rel_path == rel)
                .unwrap_or_else(|| panic!("missing {rel}"));
            let doc_id = f.document_id.unwrap();
            let pages = db.get_document_pages(doc_id).unwrap();
            let all_norm: String = pages
                .iter()
                .map(|p| p.norm_text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                all_norm.contains(expected_norm),
                "OCR fixture {rel} missing '{expected_norm}'; got: '{all_norm}'"
            );
        }
    }

    #[test]
    fn low_end_mode_speed_and_accuracy_eval() {
        let eval_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ocr_eval");
        let gt = std::fs::read_to_string(eval_dir.join("ground_truth.txt")).unwrap();
        let gt_norm = normalize(&gt);

        let eng_normal = TesseractOcrEngine::new_with_options(OcrQuality::Accurate, None, false)
            .expect("normal engine");
        let eng_low = TesseractOcrEngine::new_with_options(OcrQuality::Accurate, None, true)
            .expect("low-end engine");

        for name in ["clean_300dpi.png", "clean_150dpi.png", "rotated_300dpi.png"] {
            let img = image::open(eval_dir.join(name)).unwrap();

            let t0 = std::time::Instant::now();
            let r_norm = eng_normal.recognize(&img).unwrap();
            let ms_norm = t0.elapsed().as_millis();
            let (ca_n, wa_n) = eval_accuracy(&gt_norm, &normalize(&r_norm.text));

            let t1 = std::time::Instant::now();
            let r_low = eng_low.recognize(&img).unwrap();
            let ms_low = t1.elapsed().as_millis();
            let (ca_l, wa_l) = eval_accuracy(&gt_norm, &normalize(&r_low.text));

            eprintln!(
                "[LOW_END_COMPARE] {name}: normal=({ca_n:.2}% char, {wa_n:.2}% word, {ms_norm}ms) | low_end=({ca_l:.2}% char, {wa_l:.2}% word, {ms_low}ms)"
            );
            assert!(
                ca_l >= 80.0,
                "low-end char accuracy too low on {name}: {ca_l:.2}%"
            );
        }
    }

    #[test]
    fn fix_arabic_indic_zero_dots_handles_phones_and_dates_without_breaking_decimals() {
        assert_eq!(
            fix_arabic_indic_zero_dots("رقم الهاتف: \u{200E}.٧٧٠١٢٣٤٥٦٧\u{200F}"),
            "رقم الهاتف: \u{200E}٠٧٧٠١٢٣٤٥٦٧\u{200F}"
        );
        assert_eq!(
            fix_arabic_indic_zero_dots("تاريخ ٢٠٢٦/.٥/.٩"),
            "تاريخ ٢٠٢٦/٠٥/٠٩"
        );
        // Decimals and sentence-ending periods must remain untouched
        assert_eq!(fix_arabic_indic_zero_dots("المبلغ ١٢.٥٠"), "المبلغ ١٢.٥٠");
        assert_eq!(
            fix_arabic_indic_zero_dots("Value 0.5 and .5"),
            "Value 0.5 and .5"
        );
        assert_eq!(
            fix_arabic_indic_zero_dots("لإدارة المشتريات والمستودعات. ١٢٣"),
            "لإدارة المشتريات والمستودعات. ١٢٣"
        );
    }

    #[test]
    fn arabic_indic_digits_ocr_and_bidirectional_search_parity() {
        use crate::search::{QueryMode, SearchQuery, SortBy, search_folder};

        let eval_img = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/ocr_eval/arabic_indic_digits.png");
        let tmp = tempfile::tempdir().unwrap();
        let img_path = tmp.path().join("فاتورة_٢٠٢٦.png");
        std::fs::copy(&eval_img, &img_path).unwrap();

        for (label, low_end) in [("accurate", false), ("low_end", true)] {
            let engine = TesseractOcrEngine::new_with_options(OcrQuality::Accurate, None, low_end)
                .expect("bundled Arabic-Indic tessdata should load");
            let mut db = Database::open_in_memory().unwrap();
            let folder_id = db
                .upsert_folder(&tmp.path().to_string_lossy(), None, now_unix_secs())
                .unwrap();
            let stats = index_folder_in_process(
                &mut db,
                folder_id,
                tmp.path(),
                &ScanOptions::default(),
                &ExtractOptions {
                    low_end_mode: low_end,
                    ..ExtractOptions::default()
                },
                Some(&engine),
            )
            .unwrap();
            assert_eq!(stats.extracted, 1, "{label} should extract digit image");
            let doc_id = db.list_folder_files(folder_id).unwrap()[0]
                .document_id
                .unwrap();
            let extracted_pages = db.get_document_pages(doc_id).unwrap();
            let full_raw = extracted_pages
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let full_norm = extracted_pages
                .iter()
                .map(|p| p.norm_text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            eprintln!("[DIGITS_OCR {label}] raw={full_raw:?}\nnorm={full_norm:?}");

            let pairs = [
                ("54321", "٥٤٣٢١"),
                ("2026/12/29", "٢٠٢٦/١٢/٢٩"),
                ("150000", "١٥٠٠٠٠"),
                ("07701234567", "٠٧٧٠١٢٣٤٥٦٧"),
                ("1234567890", "١٢٣٤٥٦٧٨٩٠"),
                ("9876543210", "٩٨٧٦٥٤٣٢١٠"),
                ("4089", "٤٠٨٩"),
                ("2025", "٢٠٢٥"),
            ];

            for (en_q, ar_q) in pairs {
                for exact_letters in [false, true] {
                    let mk = |q: &str| SearchQuery {
                        folder_id: Some(folder_id),
                        query: q.to_string(),
                        mode: QueryMode::Phrase,
                        search_filenames: true,
                        exact_letters,
                        only_low_confidence: false,
                        file_types: vec![],
                        subfolder: None,
                        modified_after_ns: None,
                        modified_before_ns: None,
                        sort: SortBy::Relevance,
                        limit: 20,
                        offset: 0,
                    };
                    let r_en = search_folder(&db, &mk(en_q)).unwrap();
                    let r_ar = search_folder(&db, &mk(ar_q)).unwrap();
                    assert_eq!(
                        r_en.total_files, 1,
                        "[{label} exact={exact_letters}] English query '{en_q}' missed Arabic-Indic OCR image"
                    );
                    assert_eq!(
                        r_ar.total_files, 1,
                        "[{label} exact={exact_letters}] Arabic-Indic query '{ar_q}' missed Arabic-Indic OCR image"
                    );
                    assert_eq!(
                        r_en.hits[0].file_id, r_ar.hits[0].file_id,
                        "[{label}] English '{en_q}' and Arabic '{ar_q}' returned different files"
                    );
                    assert_eq!(
                        r_en.hits[0].match_count, r_ar.hits[0].match_count,
                        "[{label}] English '{en_q}' and Arabic '{ar_q}' match counts differed"
                    );
                    assert!(
                        r_en.hits[0].snippet.iter().any(|s| s.highlighted),
                        "[{label}] snippet should highlight matched Arabic-Indic digits for '{en_q}'"
                    );
                }
            }
        }
    }
}
