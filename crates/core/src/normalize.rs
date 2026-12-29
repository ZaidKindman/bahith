use unicode_normalization::UnicodeNormalization;

/// Normalized text together with a per-character byte span mapping back to the original string.
///
/// For every char `i` in `text`, `orig_spans[i]` is `(start_byte, end_byte)` in the original input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedText {
    pub text: String,
    pub orig_spans: Vec<(usize, usize)>,
}

/// Normalize text with full Arabic normalization (rules 1-6) and return a char-to-original-byte map.
pub fn normalize_with_map(input: &str) -> NormalizedText {
    normalize_internal(input, true)
}

/// Normalize text with full Arabic normalization (rules 1-6).
pub fn normalize(input: &str) -> String {
    normalize_internal(input, true).text
}

/// Light normalization for exact-letter matching ("مطابقة دقيقة للحروف"):
/// applies NFKC, strips harakat/tatweel/bidi, normalizes digits, lowercases, collapses whitespace,
/// while preserving hamza/alef/taa-marbuta/alef-maksura/Persian variants (skips rules 3 & 4).
pub fn normalize_light(input: &str) -> String {
    normalize_internal(input, false).text
}

/// Light normalization with original byte offset map.
pub fn normalize_light_with_map(input: &str) -> NormalizedText {
    normalize_internal(input, false)
}

fn is_removed_mark(c: char) -> bool {
    matches!(
        c,
        // Arabic harakat / diacritics & superscript alef
        '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            // Arabic honorifics & Quranic annotation marks
            | '\u{0610}'..='\u{061A}'
            | '\u{06D6}'..='\u{06ED}'
            | '\u{08D3}'..='\u{08FF}'
            // Tatweel (kashida)
            | '\u{0640}'
            // ZWJ, ZWNJ, LRM, RLM, ALM, BOM, bidi embeddings/isolates
            | '\u{200C}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{061C}'
            | '\u{FEFF}'
    )
}

fn normalize_arabic_letter(c: char) -> char {
    match c {
        // Rule 3: Alef variants -> ا ; ى -> ي ; ة -> ه ; ؤ -> و ; ئ -> ي
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' => 'ي',
        'ة' => 'ه',
        'ؤ' => 'و',
        'ئ' => 'ي',
        // Rule 4: Persian/Kurdish keyboard variants
        'ی' => 'ي',
        'ک' => 'ك',
        _ => c,
    }
}

fn normalize_digit(c: char) -> char {
    match c {
        // Rule 5: Arabic-Indic (٠-٩)
        '\u{0660}'..='\u{0669}' => char::from_u32(('0' as u32) + (c as u32 - 0x0660)).unwrap_or(c),
        // Extended Arabic-Indic / Persian (۰-۹)
        '\u{06F0}'..='\u{06F9}' => char::from_u32(('0' as u32) + (c as u32 - 0x06F0)).unwrap_or(c),
        // Arabic decimal separator (٫) and thousands separator (٬)
        '\u{066B}' => '.',
        '\u{066C}' => ',',
        _ => c,
    }
}

fn normalize_internal(input: &str, fold_arabic_letters: bool) -> NormalizedText {
    let mut text = String::with_capacity(input.len());
    let mut orig_spans: Vec<(usize, usize)> = Vec::with_capacity(input.chars().count());

    let mut pending_ws: Option<(usize, usize)> = None;
    let mut has_emitted_non_ws = false;

    for (byte_idx, orig_ch) in input.char_indices() {
        let orig_end = byte_idx + orig_ch.len_utf8();

        // Check whitespace before NFKC? NFKC can turn NBSP (U+00A0) into ' ', so handle after NFKC.
        // Apply Rule 1: NFKC per original char so we preserve exact original byte spans.
        let mut buf = [0u8; 4];
        let s = orig_ch.encode_utf8(&mut buf);
        for nfkc_ch in s.nfkc() {
            // Rule 2: remove harakat, Quranic marks, tatweel, ZWJ/ZWNJ, bidi controls.
            if is_removed_mark(nfkc_ch) {
                continue;
            }

            // Rule 6: collapse all whitespace and line breaks to one space.
            if nfkc_ch.is_whitespace() {
                if has_emitted_non_ws {
                    pending_ws = Some(match pending_ws {
                        Some((start, _)) => (start, orig_end),
                        None => (byte_idx, orig_end),
                    });
                }
                continue;
            }

            // Flush pending whitespace before emitting a non-whitespace char.
            if let Some(ws_span) = pending_ws.take() {
                text.push(' ');
                orig_spans.push(ws_span);
            }

            let mut ch = normalize_digit(nfkc_ch);
            if fold_arabic_letters {
                ch = normalize_arabic_letter(ch);
            }

            // Rule 6: lowercase other scripts.
            for lower_ch in ch.to_lowercase() {
                text.push(lower_ch);
                orig_spans.push((byte_idx, orig_end));
            }
            has_emitted_non_ws = true;
        }
    }

    NormalizedText { text, orig_spans }
}

/// Map a byte range `(norm_start_byte, norm_end_byte)` in `norm.text` back to a byte range
/// `(orig_start_byte, orig_end_byte)` in `original`.
///
/// Extends `orig_end_byte` over any trailing combining harakat in `original` so highlights
/// never visually split an Arabic base letter from its diacritics.
pub fn map_norm_bytes_to_orig(
    original: &str,
    norm: &NormalizedText,
    norm_start_byte: usize,
    norm_end_byte: usize,
) -> Option<(usize, usize)> {
    if norm_start_byte >= norm_end_byte || norm_end_byte > norm.text.len() {
        return None;
    }
    let char_start = norm.text[..norm_start_byte].chars().count();
    let char_len = norm.text[norm_start_byte..norm_end_byte].chars().count();
    if char_len == 0 || char_start + char_len > norm.orig_spans.len() {
        return None;
    }
    let orig_start = norm.orig_spans[char_start].0;
    let mut orig_end = norm.orig_spans[char_start + char_len - 1].1;

    // Include any immediately following diacritics/harakat attached to the last matched letter.
    while orig_end < original.len() {
        if let Some(next_ch) = original[orig_end..].chars().next()
            && matches!(
                next_ch,
                '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0610}'..='\u{061A}'
            )
        {
            orig_end += next_ch.len_utf8();
            continue;
        }
        break;
    }

    Some((orig_start, orig_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule1_nfkc_presentation_forms() {
        // U+FEFB = ARABIC LIGATURE LAM WITH ALEF ISOLATED FORM (ﻻ)
        // U+FB50 = ARABIC LETTER ALEF WASLA ISOLATED FORM (ﭐ)
        let input = "\u{FEFB} \u{FEDF}\u{FEAE}\u{FE91}";
        let out = normalize(input);
        assert_eq!(out, "لا لرب");
    }

    #[test]
    fn rule2_removes_harakat_tatweel_quranic_and_bidi() {
        let input = "الْمَـخْزَنُ\u{200F}\u{200C}\u{0670}\u{06D6} الرَّئِيسِيُّ";
        let out = normalize(input);
        assert_eq!(out, "المخزن الرييسي");
    }

    #[test]
    fn rule3_arabic_letter_folding() {
        assert_eq!(normalize("أحمد إبراهيم آمال ٱسم"), "احمد ابراهيم امال اسم");
        assert_eq!(
            normalize("مستشفى مدرسة شؤون رئيس"),
            "مستشفي مدرسه شوون رييس"
        );
    }

    #[test]
    fn rule4_persian_kurdish_variants() {
        assert_eq!(normalize("کتاب فارسی"), "كتاب فارسي");
    }

    #[test]
    fn rule5_digits_normalization() {
        assert_eq!(
            normalize("عام ٢٠٢٦ ورقم ۰۱۲۳۴۵۶۷۸۹ ومبلغ ١٥٠٬٠٠٠٫٥٠"),
            "عام 2026 ورقم 0123456789 ومبلغ 150,000.50"
        );
        assert_eq!(normalize("١٢٫٥"), normalize("12.5"));
        assert_eq!(normalize_light("١٥٠٬٠٠٠"), normalize_light("150,000"));
    }

    #[test]
    fn rule6_lowercase_and_whitespace_collapse() {
        assert_eq!(
            normalize("  Hello\n\t  WORLD   \r\n  INV-2026  "),
            "hello world inv-2026"
        );
    }

    #[test]
    fn light_normalization_preserves_hamza_and_taa_marbuta() {
        let input = "أَحْمَدُ فِي المَدْرَسَةِ ٢٠٢٦";
        assert_eq!(normalize_light(input), "أحمد في المدرسة 2026");
        assert_eq!(normalize(input), "احمد في المدرسه 2026");
    }

    #[test]
    fn offset_map_highlights_original_with_harakat_and_ligatures() {
        let orig = "تقريرُ \u{FEFB}زِمٌ في الْمَـخْزَنِ الرَّئِيسِيِّ ٢٠٢٦";
        let norm = normalize_with_map(orig);
        assert_eq!(norm.text, "تقرير لازم في المخزن الرييسي 2026");

        // Locate "مخزن" inside "المخزن"
        let needle = normalize("مخزن");
        let pos = norm.text.find(&needle).expect("needle found");
        let (os, oe) = map_norm_bytes_to_orig(orig, &norm, pos, pos + needle.len()).unwrap();
        assert_eq!(&orig[os..oe], "مَـخْزَنِ");

        // Locate "لازم" where "لا" came from NFKC ligature U+FEFB
        let needle2 = normalize("لازم");
        let pos2 = norm.text.find(&needle2).expect("needle2 found");
        let (os2, oe2) = map_norm_bytes_to_orig(orig, &norm, pos2, pos2 + needle2.len()).unwrap();
        assert_eq!(&orig[os2..oe2], "\u{FEFB}زِمٌ");
    }
}
