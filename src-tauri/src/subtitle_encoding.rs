use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Hard cap for text subtitle files read into memory during encoding inspection (32 MiB).
pub const MAX_TEXT_SUBTITLE_BYTES: u64 = 32 * 1024 * 1024;

/// Official Unicode Consortium Windows-1256 (CP1256) mapping for bytes 0x80..=0xFF.
/// Verified against Unicode CP1256.TXT (including Persian letters پ چ ژ گ ک, ZWNJ 0x9D,
/// and exact diacritic positions 0xF0..=0xFA).
const CP1256_HIGH: [char; 128] = [
    '\u{20AC}', '\u{067E}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0679}', '\u{2039}', '\u{0152}', '\u{0686}', '\u{0698}', '\u{0688}',
    '\u{06AF}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{06A9}', '\u{2122}', '\u{0691}', '\u{203A}', '\u{0153}', '\u{200C}', '\u{200D}', '\u{06BA}',
    '\u{00A0}', '\u{060C}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{06BE}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{061B}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{061F}',
    '\u{06C1}', '\u{0621}', '\u{0622}', '\u{0623}', '\u{0624}', '\u{0625}', '\u{0626}', '\u{0627}',
    '\u{0628}', '\u{0629}', '\u{062A}', '\u{062B}', '\u{062C}', '\u{062D}', '\u{062E}', '\u{062F}',
    '\u{0630}', '\u{0631}', '\u{0632}', '\u{0633}', '\u{0634}', '\u{0635}', '\u{0636}', '\u{00D7}',
    '\u{0637}', '\u{0638}', '\u{0639}', '\u{063A}', '\u{0640}', '\u{0641}', '\u{0642}', '\u{0643}',
    '\u{00E0}', '\u{0644}', '\u{00E2}', '\u{0645}', '\u{0646}', '\u{0647}', '\u{0648}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{0649}', '\u{064A}', '\u{00EE}', '\u{00EF}',
    '\u{064B}', '\u{064C}', '\u{064D}', '\u{064E}', '\u{00F4}', '\u{064F}', '\u{0650}', '\u{00F7}',
    '\u{0651}', '\u{00F9}', '\u{0652}', '\u{00FB}', '\u{00FC}', '\u{200E}', '\u{200F}', '\u{06D2}',
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1256,
    Unknown,
}

impl DetectedEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 (BOM)",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1256 => "Windows-1256 (فارسی/عربی)",
            Self::Unknown => "نامشخص",
        }
    }

    pub fn needs_normalization(self) -> bool {
        !matches!(self, Self::Utf8)
    }
}

#[derive(Debug, Clone)]
pub struct SubtitleEncodingReport {
    pub encoding: DetectedEncoding,
    pub confidence: &'static str,
    pub decoded_text: Option<String>,
    pub has_persian_or_arabic: bool,
    pub is_ass_or_ssa: bool,
    pub has_custom_styles: bool,
    pub style_count: usize,
    pub has_override_tags: bool,
    pub referenced_fonts: Vec<String>,
    pub warnings: Vec<String>,
}

/// RAII guard for a normalized temporary subtitle copy.
/// Never modifies or deletes the user's original subtitle file.
#[derive(Debug)]
pub struct StagedSubtitle {
    pub path: PathBuf,
    is_temp: bool,
}

impl StagedSubtitle {
    pub fn original(path: PathBuf) -> Self {
        Self {
            path,
            is_temp: false,
        }
    }

    pub fn temporary(path: PathBuf) -> Self {
        Self {
            path,
            is_temp: true,
        }
    }

    pub fn is_temporary(&self) -> bool {
        self.is_temp
    }
}

impl Drop for StagedSubtitle {
    fn drop(&mut self) {
        if self.is_temp {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub fn decode_windows_1256(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            out.push(CP1256_HIGH[(b - 0x80) as usize]);
        }
    }
    out
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String, String> {
    if !bytes.len().is_multiple_of(2) {
        return Err("طول بایت‌های فایل UTF-16 معتبر نیست (تعداد بایت فرد است).".to_string());
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect();
    String::from_utf16(&units)
        .map_err(|_| "فایل UTF-16 دارای کاراکترهای شکسته (surrogate نامعتبر) است.".to_string())
}

fn is_arabic_or_persian_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

fn is_cp1256_diacritic_byte(b: u8) -> bool {
    matches!(b, 0xF0..=0xF3 | 0xF5 | 0xF6 | 0xF8 | 0xFA)
}

/// High-frequency Persian/Arabic letters in the 0xE1..=0xED block (`ل م ن ه و ى ي`),
/// which appear heavily in real Persian/Arabic text and are ABSENT in uppercase CP1251 Cyrillic.
fn is_cp1256_e_block_core(b: u8) -> bool {
    matches!(b, 0xE1 | 0xE3..=0xE6 | 0xEC | 0xED)
}

/// Persian-specific CP1256 codepoints (`پ چ ژ گ ک ZWNJ ، ؛ ؟`).
fn is_cp1256_persian_specific(b: u8) -> bool {
    matches!(
        b,
        0x81 | 0x8D | 0x8E | 0x90 | 0x98 | 0x9D | 0xA1 | 0xBA | 0xBF
    )
}

fn is_cp1256_core_persian_arabic_byte(b: u8) -> bool {
    is_cp1256_persian_specific(b)
        || is_cp1256_e_block_core(b)
        || matches!(b, 0x9E | 0xC1..=0xD6 | 0xD8..=0xDF | 0xFD | 0xFE)
}

fn contains_arabic_or_persian(text: &str) -> bool {
    text.chars().any(is_arabic_or_persian_char)
}

/// Heuristic check for BOM-less UTF-16 subtitle files (common in older Windows tools).
fn detect_bomless_utf16(bytes: &[u8]) -> Option<DetectedEncoding> {
    if bytes.len() < 8 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let sample_len = bytes.len().min(512) & !1;
    let sample = &bytes[..sample_len];
    let pairs = sample_len / 2;
    let mut even_nuls = 0usize;
    let mut odd_nuls = 0usize;
    for chunk in sample.as_chunks::<2>().0 {
        if chunk[0] == 0 {
            even_nuls += 1;
        }
        if chunk[1] == 0 {
            odd_nuls += 1;
        }
    }
    if odd_nuls * 5 >= pairs && even_nuls * 20 <= pairs {
        return Some(DetectedEncoding::Utf16Le);
    }
    if even_nuls * 5 >= pairs && odd_nuls * 20 <= pairs {
        return Some(DetectedEncoding::Utf16Be);
    }
    None
}

/// Evaluates whether non-UTF-8 bytes reliably represent Windows-1256 Persian/Arabic text,
/// while rejecting Windows-1251 (uppercase, lowercase, and mixed-case Cyrillic),
/// Windows-1252 (Western), short ambiguous sequences, and binary payloads.
fn looks_like_windows_1256(bytes: &[u8]) -> bool {
    // Reject binary control bytes (excluding tab, LF, CR, FF).
    if bytes
        .iter()
        .any(|&b| b == 0x00 || (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C)))
    {
        return false;
    }

    let mut high_bytes = 0usize;
    let mut core_persian_arabic_bytes = 0usize;
    let mut e_block_or_persian_bytes = 0usize;
    let mut diacritic_bytes = 0usize;
    let mut suspicious_bytes = 0usize;
    let mut consecutive_diacritics = 0usize;
    let mut max_consecutive_diacritics = 0usize;

    for &b in bytes {
        if b >= 0x80 {
            high_bytes += 1;
            if is_cp1256_diacritic_byte(b) {
                diacritic_bytes += 1;
                consecutive_diacritics += 1;
                if consecutive_diacritics > max_consecutive_diacritics {
                    max_consecutive_diacritics = consecutive_diacritics;
                }
            } else {
                consecutive_diacritics = 0;
                if is_cp1256_core_persian_arabic_byte(b) {
                    core_persian_arabic_bytes += 1;
                    if is_cp1256_e_block_core(b) || is_cp1256_persian_specific(b) {
                        e_block_or_persian_bytes += 1;
                    }
                } else if matches!(
                    b,
                    0xA2..=0xA9
                        | 0xAC..=0xAF
                        | 0xB0..=0xB9
                        | 0xBC..=0xBE
                        | 0xC0 // Urdu Heh Goal; uppercase Cyrillic 'А' in CP1251
                        | 0xD7 // Multiplication sign; uppercase Cyrillic 'Ч' in CP1251
                        | 0xE0
                        | 0xE2
                        | 0xE7..=0xEB
                        | 0xEE
                        | 0xEF
                        | 0xF4
                        | 0xF9
                        | 0xFB
                        | 0xFC
                        | 0xFF // Urdu Yeh Barree; lowercase Cyrillic 'я' in CP1251
                ) {
                    suspicious_bytes += 1;
                }
            }
        } else {
            consecutive_diacritics = 0;
        }
    }

    // Avoid aggressive guessing on tiny 1..=3 byte ambiguous non-ASCII payloads.
    if high_bytes < 4 || core_persian_arabic_bytes == 0 {
        return false;
    }

    // 3+ consecutive harakat diacritics never occur in real Persian/Arabic text,
    // whereas Cyrillic Windows-1251 produces them constantly.
    if max_consecutive_diacritics >= 3 {
        return false;
    }

    // Uppercase Cyrillic CP1251 lies entirely in 0xC0..=0xDF and has ZERO bytes in
    // 0xE1..=0xED (ل م ن ه و ى ي) or Persian-specific codepoints (پ چ ژ گ ک ZWNJ).
    if e_block_or_persian_bytes == 0 {
        return false;
    }
    if high_bytes >= 6 && e_block_or_persian_bytes * 100 < high_bytes * 15 {
        return false;
    }

    core_persian_arabic_bytes * 100 >= high_bytes * 70
        && diacritic_bytes * 100 <= high_bytes * 20
        && suspicious_bytes * 100 <= high_bytes * 10
}

pub fn inspect_ass_metadata(text: &str, ext_hint: &str) -> (bool, bool, usize, bool, Vec<String>) {
    let lower_ext = ext_hint.to_ascii_lowercase();
    let has_script_info = text.contains("[Script Info]") || text.contains("[script info]");
    let has_styles_section = text.contains("[V4+ Styles]")
        || text.contains("[V4 Styles]")
        || text.contains("[v4+ styles]");
    let is_ass =
        lower_ext == "ass" || lower_ext == "ssa" || (has_script_info && has_styles_section);

    if !is_ass {
        return (false, false, 0, false, Vec::new());
    }

    let mut style_count = 0usize;
    let mut has_override_tags = false;
    let mut referenced_fonts = Vec::new();
    let mut in_styles = false;
    let mut fontname_col: usize = 1;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            let lower = line.to_ascii_lowercase();
            in_styles = lower == "[v4+ styles]" || lower == "[v4 styles]";
            continue;
        }
        if in_styles && let Some(fmt_rest) = line.strip_prefix("Format:") {
            if let Some(idx) = fmt_rest
                .split(',')
                .position(|col| col.trim().eq_ignore_ascii_case("Fontname"))
            {
                fontname_col = idx;
            }
        } else if in_styles && let Some(rest) = line.strip_prefix("Style:") {
            style_count += 1;
            let parts: Vec<&str> = rest.split(',').collect();
            if let Some(raw_font) = parts.get(fontname_col) {
                let font = raw_font.trim().trim_start_matches('@');
                if !font.is_empty()
                    && !referenced_fonts
                        .iter()
                        .any(|f: &String| f.eq_ignore_ascii_case(font))
                {
                    referenced_fonts.push(font.to_string());
                }
            }
        } else if line.starts_with("Dialogue:") && line.contains("{\\") {
            has_override_tags = true;
            let mut rest = line;
            while let Some(pos) = rest.find("\\fn") {
                let after = &rest[pos + 3..];
                let end = after.find(['\\', '}']).unwrap_or(after.len());
                let inline_font = after[..end].trim().trim_start_matches('@');
                if !inline_font.is_empty()
                    && !referenced_fonts
                        .iter()
                        .any(|f: &String| f.eq_ignore_ascii_case(inline_font))
                {
                    referenced_fonts.push(inline_font.to_string());
                }
                rest = &after[end..];
            }
        }
    }

    let has_custom_styles = style_count > 0 || has_override_tags;
    (
        true,
        has_custom_styles,
        style_count,
        has_override_tags,
        referenced_fonts,
    )
}

/// Detects subtitle file encoding and decodes safely without silent corruption.
pub fn detect_subtitle_encoding(
    bytes: &[u8],
    ext_hint: &str,
) -> Result<SubtitleEncodingReport, String> {
    if bytes.is_empty() {
        return Err("فایل زیرنویس خالی است.".to_string());
    }

    let mut warnings = Vec::new();
    let (encoding, confidence, decoded_text) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        match std::str::from_utf8(&bytes[3..]) {
            Ok(s) => (DetectedEncoding::Utf8Bom, "high", Some(s.to_string())),
            Err(_) => {
                warnings.push(
                    "فایل دارای نشانگر UTF-8 BOM است اما بایت‌های UTF-8 نامعتبر دارد.".to_string(),
                );
                (DetectedEncoding::Unknown, "low", None)
            }
        }
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        match decode_utf16(&bytes[2..], true) {
            Ok(s) => (DetectedEncoding::Utf16Le, "high", Some(s)),
            Err(e) => {
                warnings.push(e);
                (DetectedEncoding::Unknown, "low", None)
            }
        }
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        match decode_utf16(&bytes[2..], false) {
            Ok(s) => (DetectedEncoding::Utf16Be, "high", Some(s)),
            Err(e) => {
                warnings.push(e);
                (DetectedEncoding::Unknown, "low", None)
            }
        }
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        if bytes.contains(&0x00) {
            if let Some(utf16_enc) = detect_bomless_utf16(bytes) {
                let le = utf16_enc == DetectedEncoding::Utf16Le;
                match decode_utf16(bytes, le) {
                    Ok(u) => (utf16_enc, "medium", Some(u)),
                    Err(e) => {
                        warnings.push(e);
                        (DetectedEncoding::Unknown, "low", None)
                    }
                }
            } else {
                warnings.push(
                    "فایل شامل بایت‌های صفر (NUL) است و یک فایل زیرنویس UTF-8 سالم نیست."
                        .to_string(),
                );
                (DetectedEncoding::Unknown, "low", None)
            }
        } else {
            (DetectedEncoding::Utf8, "high", Some(s.to_string()))
        }
    } else if let Some(utf16_enc) = detect_bomless_utf16(bytes) {
        let le = utf16_enc == DetectedEncoding::Utf16Le;
        match decode_utf16(bytes, le) {
            Ok(s) => (utf16_enc, "medium", Some(s)),
            Err(e) => {
                warnings.push(e);
                (DetectedEncoding::Unknown, "low", None)
            }
        }
    } else if looks_like_windows_1256(bytes) {
        let decoded = decode_windows_1256(bytes);
        warnings.push(
            "انکدینگ فایل Windows-1256 تشخیص داده شد؛ هنگام تبدیل یک نسخه موقت UTF-8 ساخته می‌شود و فایل اصلی دست‌نخورده می‌ماند."
                .to_string(),
        );
        (DetectedEncoding::Windows1256, "medium", Some(decoded))
    } else {
        warnings.push(
            "انکدینگ فایل زیرنویس به‌طور مطمئن شناسایی نشد (UTF-8 / UTF-16 / Windows-1256 معتبر نیست). برای جلوگیری از خراب شدن حروف فارسی، ابتدا فایل را با UTF-8 ذخیره کن."
                .to_string(),
        );
        (DetectedEncoding::Unknown, "low", None)
    };

    let (is_ass_or_ssa, has_custom_styles, style_count, has_override_tags, referenced_fonts) =
        match decoded_text.as_deref() {
            Some(text) => inspect_ass_metadata(text, ext_hint),
            None => (
                matches!(ext_hint.to_ascii_lowercase().as_str(), "ass" | "ssa"),
                false,
                0,
                false,
                Vec::new(),
            ),
        };

    let has_persian_or_arabic = decoded_text
        .as_deref()
        .is_some_and(contains_arabic_or_persian);

    Ok(SubtitleEncodingReport {
        encoding,
        confidence,
        decoded_text,
        has_persian_or_arabic,
        is_ass_or_ssa,
        has_custom_styles,
        style_count,
        has_override_tags,
        referenced_fonts,
        warnings,
    })
}

/// Reads at most `max_bytes + 1` from `reader` so files growing after metadata inspection
/// (TOCTOU) can never cause unbounded memory allocation.
pub fn read_subtitle_reader_bounded<R: Read>(reader: R, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let limit = max_bytes.saturating_add(1);
    reader
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("خواندن فایل زیرنویس ممکن نشد: {e}"))?;
    if (bytes.len() as u64) > max_bytes {
        return Err(format!(
            "حجم فایل زیرنویس بیش از حد مجاز ({} مگابایت) است؛ لطفاً مطمئن شو فایل متنی صحیح انتخاب شده است.",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(bytes)
}

pub fn analyze_subtitle_file(path: &Path) -> Result<SubtitleEncodingReport, String> {
    let file = File::open(path).map_err(|e| format!("باز کردن فایل زیرنویس ممکن نشد: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("بررسی مشخصات فایل زیرنویس ممکن نشد: {e}"))?;
    if meta.len() > MAX_TEXT_SUBTITLE_BYTES {
        return Err(format!(
            "حجم فایل زیرنویس بیش از حد مجاز ({} مگابایت) است؛ لطفاً مطمئن شو فایل متنی صحیح انتخاب شده است.",
            MAX_TEXT_SUBTITLE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = read_subtitle_reader_bounded(file, MAX_TEXT_SUBTITLE_BYTES)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    detect_subtitle_encoding(&bytes, ext)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BidiOpenKind {
    EmbedOverride, // LRE, RLE, LRO, RLO -> closed by PDF
    Isolate,       // LRI, RLI, FSI -> closed by PDI
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BidiBalanceReport {
    pub has_explicit_controls: bool,
    pub balanced: bool,
    pub has_outer_rtl: bool,
}

/// Validates nesting and matching pairs of explicit Unicode BiDi directional controls.
pub fn analyze_bidi_controls(s: &str) -> BidiBalanceReport {
    let mut stack: Vec<BidiOpenKind> = Vec::new();
    let mut has_explicit = false;
    let mut malformed = false;

    for ch in s.chars() {
        match ch {
            '\u{202A}' | '\u{202B}' | '\u{202D}' | '\u{202E}' => {
                has_explicit = true;
                stack.push(BidiOpenKind::EmbedOverride);
            }
            '\u{2066}' | '\u{2067}' | '\u{2068}' => {
                has_explicit = true;
                stack.push(BidiOpenKind::Isolate);
            }
            '\u{202C}' => {
                has_explicit = true;
                if stack.last() == Some(&BidiOpenKind::EmbedOverride) {
                    stack.pop();
                } else {
                    malformed = true;
                }
            }
            '\u{2069}' => {
                has_explicit = true;
                if stack.last() == Some(&BidiOpenKind::Isolate) {
                    stack.pop();
                } else {
                    malformed = true;
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        malformed = true;
    }

    let balanced = !malformed;
    let trimmed = s.trim();
    let has_outer_rtl =
        balanced && (trimmed.starts_with('\u{200F}') || is_wrapped_in_single_outer_rtl(trimmed));

    BidiBalanceReport {
        has_explicit_controls: has_explicit,
        balanced,
        has_outer_rtl,
    }
}

fn is_wrapped_in_single_outer_rtl(trimmed: &str) -> bool {
    let (open_ch, close_ch, expected_kind) =
        if trimmed.starts_with('\u{202B}') && trimmed.ends_with('\u{202C}') {
            ('\u{202B}', '\u{202C}', BidiOpenKind::EmbedOverride)
        } else if trimmed.starts_with('\u{2067}') && trimmed.ends_with('\u{2069}') {
            ('\u{2067}', '\u{2069}', BidiOpenKind::Isolate)
        } else {
            return false;
        };

    // Ensure the opening control at index 0 is NOT closed before the final character.
    let mut stack: Vec<BidiOpenKind> = Vec::new();
    let total_chars = trimmed.chars().count();
    for (idx, ch) in trimmed.chars().enumerate() {
        if idx == 0 {
            debug_assert_eq!(ch, open_ch);
            stack.push(expected_kind);
            continue;
        }
        match ch {
            '\u{202A}' | '\u{202B}' | '\u{202D}' | '\u{202E}' => {
                stack.push(BidiOpenKind::EmbedOverride);
            }
            '\u{2066}' | '\u{2067}' | '\u{2068}' => {
                stack.push(BidiOpenKind::Isolate);
            }
            '\u{202C}' => {
                if stack.last() == Some(&BidiOpenKind::EmbedOverride) {
                    stack.pop();
                } else {
                    return false;
                }
            }
            '\u{2069}' => {
                if stack.last() == Some(&BidiOpenKind::Isolate) {
                    stack.pop();
                } else {
                    return false;
                }
            }
            _ => {}
        }
        if stack.is_empty() && idx + 1 < total_chars {
            // Outer wrapper closed early (e.g. two separate segments `RLE..PDF text RLE..PDF`).
            return false;
        }
    }
    let _ = close_ch;
    stack.is_empty()
}

/// Safe policy for malformed BiDi controls:
/// - Preserves all properly matched directional pairs.
/// - Drops unmatched/orphan closers (`PDF`/`PDI`) and mismatched cross-nested closers.
/// - Appends matching closers in LIFO order for any unclosed openers at end-of-line.
pub fn sanitize_malformed_bidi_controls(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut stack: Vec<BidiOpenKind> = Vec::new();

    for ch in s.chars() {
        match ch {
            '\u{202A}' | '\u{202B}' | '\u{202D}' | '\u{202E}' => {
                stack.push(BidiOpenKind::EmbedOverride);
                out.push(ch);
            }
            '\u{2066}' | '\u{2067}' | '\u{2068}' => {
                stack.push(BidiOpenKind::Isolate);
                out.push(ch);
            }
            '\u{202C}' => {
                if stack.last() == Some(&BidiOpenKind::EmbedOverride) {
                    stack.pop();
                    out.push(ch);
                }
                // Else: drop orphan or mismatched PDF.
            }
            '\u{2069}' => {
                if stack.last() == Some(&BidiOpenKind::Isolate) {
                    stack.pop();
                    out.push(ch);
                }
                // Else: drop orphan or mismatched PDI.
            }
            _ => out.push(ch),
        }
    }

    while let Some(open) = stack.pop() {
        match open {
            BidiOpenKind::EmbedOverride => out.push('\u{202C}'),
            BidiOpenKind::Isolate => out.push('\u{2069}'),
        }
    }

    out
}

/// Splits leading SRT/ASS inline tags (e.g. `{\an8}`, `<i>`, `<font color="...">`)
/// and trailing closing tags (`</i>`, `</font>`) so BiDi wrappers stay strictly on
/// dialogue text and never corrupt markup.
fn split_srt_edge_tags(line: &str) -> (&str, &str, &str) {
    let mut start = 0usize;
    let bytes = line.as_bytes();
    while start < bytes.len() {
        let rest = &line[start..];
        if rest.starts_with("{\\")
            && let Some(close) = rest.find('}')
        {
            start += close + 1;
            continue;
        }
        if rest.starts_with('<')
            && let Some(close) = rest.find('>')
        {
            let tag = &rest[1..close];
            if !tag.is_empty() && !tag.contains('<') && !tag.starts_with('/') {
                start += close + 1;
                continue;
            }
        }
        break;
    }

    let mut end = line.len();
    while end > start {
        let head = &line[start..end];
        if head.ends_with('>')
            && let Some(open) = head.rfind("</")
        {
            let tag = &head[open + 2..head.len() - 1];
            if !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric()) {
                end = start + open;
                continue;
            }
        }
        break;
    }

    (&line[..start], &line[start..end], &line[end..])
}

fn is_url_body_char(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\'')
}

fn trim_trailing_sentence_punct(slice: &str) -> &str {
    slice.trim_end_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ';' | ':' | ')' | ']' | '}' | '،' | '؛' | '؟' | '»' | '"'
        )
    })
}

fn match_ltr_technical_span(text: &str, start: usize) -> Option<usize> {
    let rest = &text[start..];
    let bytes = rest.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let prev_char = text[..start].chars().next_back();
    let prev_is_ascii_alnum = prev_char.is_some_and(|c| c.is_ascii_alphanumeric());

    // 1. URLs: http://..., https://..., www....
    if !prev_is_ascii_alnum
        && (rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with("www."))
    {
        let mut end = 0usize;
        while end < bytes.len() && is_url_body_char(bytes[end]) {
            end += 1;
        }
        let cleaned = trim_trailing_sentence_punct(&rest[..end]);
        if cleaned.len() >= 5 {
            return Some(cleaned.len());
        }
    }

    // 2. Negative numbers: -42, -3.14, -1,000
    if bytes[0] == b'-'
        && bytes.len() >= 2
        && bytes[1].is_ascii_digit()
        && !prev_is_ascii_alnum
        && prev_char != Some('-')
    {
        let mut end = 2usize;
        while end < bytes.len() {
            if bytes[end].is_ascii_digit() {
                end += 1;
            } else if matches!(bytes[end], b'.' | b',')
                && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
            {
                end += 2;
            } else {
                break;
            }
        }
        return Some(end);
    }

    // 3. Technical ASCII spans: times (12:30, 09:45:12), dates (2026/12/25, 2026-12-25),
    //    versions & technical identifiers (1.0.0-rc.1, v2.4.1, H.264, UTF-8, Windows-1256).
    if !prev_is_ascii_alnum && bytes[0].is_ascii_alphanumeric() {
        let mut end = 0usize;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric()
                || matches!(bytes[end], b'.' | b'-' | b'/' | b':' | b'_'))
        {
            end += 1;
        }
        let candidate = trim_trailing_sentence_punct(&rest[..end]);
        if candidate.len() >= 3 && is_technical_ltr_token(candidate) {
            return Some(candidate.len());
        }
    }

    None
}

fn is_technical_ltr_token(token: &str) -> bool {
    let has_digit = token.bytes().any(|b| b.is_ascii_digit());
    if !has_digit {
        return false;
    }

    // Time: HH:MM or HH:MM:SS (e.g. 12:30, 09:45:12, 12:30:45.500)
    if token.contains(':') {
        let parts: Vec<&str> = token.split(':').collect();
        if (parts.len() == 2 || parts.len() == 3)
            && parts.iter().enumerate().all(|(idx, p)| {
                if idx == parts.len() - 1 {
                    let (sec, frac) = p.split_once('.').unwrap_or((p, ""));
                    !sec.is_empty()
                        && sec.len() <= 2
                        && sec.bytes().all(|b| b.is_ascii_digit())
                        && frac.bytes().all(|b| b.is_ascii_digit())
                } else {
                    !p.is_empty() && p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit())
                }
            })
        {
            return true;
        }
    }

    // Date with '/' or '-': e.g., 2026/12/25, 25/12/2026, 2026-12-25
    if token.contains('/') {
        let parts: Vec<&str> = token.split('/').collect();
        if parts.len() >= 2
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return true;
        }
    }

    // Hyphenated or dotted technical/version token containing digits + separator
    // (e.g. 1.0.0-rc.1, 2026-12-25, v2.4.1, H.264, UTF-8, Windows-1256).
    let has_internal_sep = token.contains('-') || token.contains('.');
    if has_internal_sep {
        let first = token.as_bytes()[0];
        let last = *token.as_bytes().last().unwrap_or(&0);
        if first.is_ascii_alphanumeric() && last.is_ascii_alphanumeric() {
            // Require either a hyphen, or 2+ dots (1.0.0), or letter+dot+digit (v1.2, H.264).
            let dot_count = token.bytes().filter(|&b| b == b'.').count();
            let has_letter = token.bytes().any(|b| b.is_ascii_alphabetic());
            if token.contains('-') || dot_count >= 2 || has_letter {
                return true;
            }
        }
    }

    false
}

/// Deliberate character-level tokenizer that isolates LTR technical tokens (URLs, times like
/// `12:30`, dates like `2026/12/25` & `2026-12-25`, negative numbers like `-42`, and versions
/// like `1.0.0-rc.1`) inside RTL Persian text with Unicode LRI (`U+2066`) / PDI (`U+2069`).
///
/// Respects existing isolate nesting depth so already-isolated tokens are never double-wrapped.
pub fn isolate_ltr_technical_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut isolate_depth = 0usize;
    let mut i = 0usize;

    while i < text.len() {
        let rest = &text[i..];

        // Never inject BiDi isolate characters inside inline ASS `{...}` override blocks.
        if rest.starts_with('{')
            && let Some(close) = rest.find('}')
        {
            out.push_str(&rest[..=close]);
            i += close + 1;
            continue;
        }

        // Never inject BiDi isolate characters inside inline HTML/VTT `<...>` markup tags.
        if rest.starts_with('<')
            && let Some(close) = rest.find('>')
        {
            let inside = &rest[1..close];
            if !inside.is_empty() && !inside.contains('<') {
                out.push_str(&rest[..=close]);
                i += close + 1;
                continue;
            }
        }

        let ch = rest.chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if matches!(ch, '\u{2066}' | '\u{2067}' | '\u{2068}') {
            isolate_depth += 1;
            out.push(ch);
            i += ch_len;
            continue;
        }
        if ch == '\u{2069}' {
            isolate_depth = isolate_depth.saturating_sub(1);
            out.push(ch);
            i += ch_len;
            continue;
        }

        if isolate_depth == 0
            && let Some(span_len) = match_ltr_technical_span(text, i)
        {
            out.push('\u{2066}');
            out.push_str(&text[i..i + span_len]);
            out.push('\u{2069}');
            i += span_len;
            continue;
        }

        out.push(ch);
        i += ch_len;
    }

    out
}

/// Wraps Persian/Arabic dialogue lines in SRT/VTT files with Unicode RLE (`U+202B`)
/// and PDF (`U+202C`) so libass/FriBidi uses RTL base paragraph direction for trailing
/// punctuation and mixed Persian-English sentences.
///
/// - Skips cue indices, timestamps (`-->`), WebVTT cue IDs, and multi-line WebVTT
///   `NOTE`/`STYLE`/`REGION` blocks.
/// - Keeps leading/trailing SRT/ASS tags (`{\an8}`, `<i>`, `</i>`) outside the BiDi wrapper.
/// - Validates existing BiDi controls: preserves valid balanced outer RTL wrappers without
///   duplicating, preserves valid inner controls, and safely repairs malformed/unbalanced
///   controls instead of skipping the line.
/// - Isolates LTR technical tokens (`12:30`, `2026/12/25`, `2026-12-25`, `-12`, `1.0.0-rc.1`,
///   URLs) with LRI/PDI while skipping inline markup tags.
/// - Dedicated to SRT/VTT; ASS/SSA files are handled separately by `wrap_persian_ass_dialogue_with_rle`.
pub fn wrap_persian_srt_lines_with_rle(text: &str) -> (String, bool) {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    let is_vtt = lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .is_some_and(|first| first.starts_with("WEBVTT"));

    let mut changed = false;
    let mut in_vtt_non_cue_block = false;
    let mut out = String::with_capacity(text.len() + 64);

    for (idx, &line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim();

        if trimmed.is_empty() {
            in_vtt_non_cue_block = false;
            out.push_str(line);
            continue;
        }

        if is_vtt
            && (trimmed.starts_with("WEBVTT")
                || trimmed.starts_with("NOTE")
                || trimmed.starts_with("STYLE")
                || trimmed.starts_with("REGION"))
        {
            in_vtt_non_cue_block = !trimmed.starts_with("WEBVTT");
            out.push_str(line);
            continue;
        }

        if in_vtt_non_cue_block {
            out.push_str(line);
            continue;
        }

        // Skip pure numeric cue index, timestamp line, or WebVTT cue identifier right before `-->`.
        let next_is_timestamp = lines.get(idx + 1).is_some_and(|n| n.contains("-->"));
        let is_metadata = trimmed.chars().all(|c| c.is_ascii_digit())
            || trimmed.contains("-->")
            || next_is_timestamp;

        if is_metadata {
            out.push_str(line);
            continue;
        }

        let (lead_tags, core, trail_tags) = split_srt_edge_tags(line);
        if core.trim().is_empty() || !contains_arabic_or_persian(core) {
            out.push_str(line);
            continue;
        }

        let analysis = analyze_bidi_controls(core);
        if analysis.has_outer_rtl {
            // Already cleanly wrapped in balanced RTL controls -> preserve untouched.
            out.push_str(line);
            continue;
        }

        let clean_core = if analysis.balanced {
            core.to_string()
        } else {
            sanitize_malformed_bidi_controls(core)
        };

        let post_analysis = analyze_bidi_controls(&clean_core);
        if post_analysis.has_outer_rtl {
            out.push_str(lead_tags);
            out.push_str(&clean_core);
            out.push_str(trail_tags);
            if clean_core != core {
                changed = true;
            }
        } else {
            let isolated = isolate_ltr_technical_tokens(&clean_core);
            out.push_str(lead_tags);
            out.push('\u{202B}');
            out.push_str(&isolated);
            out.push('\u{202C}');
            out.push_str(trail_tags);
            changed = true;
        }
    }
    (out, changed)
}

fn split_leading_ass_tags(segment: &str) -> (&str, &str) {
    let mut pos = 0usize;
    while pos < segment.len() {
        let rest = &segment[pos..];
        if rest.starts_with('{')
            && let Some(close) = rest.find('}')
        {
            pos += close + 1;
            continue;
        }
        break;
    }
    (&segment[..pos], &segment[pos..])
}

fn wrap_single_ass_line_segment(segment: &str) -> (String, bool) {
    let (lead_tags, core) = split_leading_ass_tags(segment);
    if core.trim().is_empty() || !contains_arabic_or_persian(core) {
        return (segment.to_string(), false);
    }

    let analysis = analyze_bidi_controls(core);
    if analysis.has_outer_rtl {
        return (segment.to_string(), false);
    }

    let clean_core = if analysis.balanced {
        core.to_string()
    } else {
        sanitize_malformed_bidi_controls(core)
    };

    let post_analysis = analyze_bidi_controls(&clean_core);
    if post_analysis.has_outer_rtl {
        let changed = clean_core != core;
        (format!("{lead_tags}{clean_core}"), changed)
    } else {
        let isolated = isolate_ltr_technical_tokens(&clean_core);
        (format!("{lead_tags}\u{202B}{isolated}\u{202C}"), true)
    }
}

/// Wrap Persian ASS dialogue text in an RTL embedding so libass keeps
/// mixed Persian/Latin punctuation order. Respects `[Events]` `Format:` column
/// count, splits on `\N`/`\n` hard breaks, and keeps all `{...}` override tags
/// untouched.
pub fn wrap_persian_ass_dialogue_with_rle(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len() + 64);
    let mut changed = false;
    let mut in_events = false;
    let mut text_col: usize = 9;

    for line in text.split_inclusive('\n') {
        let (body, newline) = match line.strip_suffix('\n') {
            Some(b) => (
                b.strip_suffix('\r').unwrap_or(b),
                if b.ends_with('\r') { "\r\n" } else { "\n" },
            ),
            None => (line, ""),
        };
        let trimmed = body.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_events = trimmed.eq_ignore_ascii_case("[Events]");
            out.push_str(line);
            continue;
        }
        if in_events && let Some(fmt_rest) = trimmed.strip_prefix("Format:") {
            if let Some(idx) = fmt_rest
                .split(',')
                .position(|col| col.trim().eq_ignore_ascii_case("Text"))
            {
                text_col = idx;
            }
            out.push_str(line);
            continue;
        }
        if !body.starts_with("Dialogue:") {
            out.push_str(line);
            continue;
        }

        let num_fields = text_col + 1;
        let mut parts: Vec<&str> = body.splitn(num_fields, ',').collect();
        if parts.len() < num_fields || !contains_arabic_or_persian(parts[text_col]) {
            out.push_str(line);
            continue;
        }

        // Split dialogue on ASS hard line breaks (\N and \n) outside {...} tags so
        // every Persian line preserves RTL base direction in FriBidi/libass.
        let dialogue = parts[text_col];
        let mut rebuilt = String::with_capacity(dialogue.len() + 16);
        let mut seg_start = 0usize;
        let mut i = 0usize;
        let mut in_tag = false;
        let mut line_changed = false;
        let bytes = dialogue.as_bytes();

        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    in_tag = true;
                    i += 1;
                }
                b'}' => {
                    in_tag = false;
                    i += 1;
                }
                b'\\' if !in_tag && i + 1 < bytes.len() && matches!(bytes[i + 1], b'N' | b'n') => {
                    let (seg_out, seg_ch) = wrap_single_ass_line_segment(&dialogue[seg_start..i]);
                    rebuilt.push_str(&seg_out);
                    rebuilt.push_str(&dialogue[i..i + 2]);
                    line_changed |= seg_ch;
                    i += 2;
                    seg_start = i;
                }
                _ => {
                    i += 1;
                }
            }
        }
        let (tail_out, tail_ch) = wrap_single_ass_line_segment(&dialogue[seg_start..]);
        rebuilt.push_str(&tail_out);
        line_changed |= tail_ch;

        if !line_changed {
            out.push_str(line);
            continue;
        }

        parts[text_col] = &rebuilt;
        out.push_str(&parts.join(","));
        out.push_str(newline);
        changed = true;
    }
    (out, changed)
}

/// Normalizes Arabic Yeh (`ي` U+064A) and Arabic Kaf (`ك` U+0643) to Persian
/// forms (`ی` U+06CC, `ک` U+06A9) when a Windows-1256 file contains Persian
/// characters or ZWNJ, preventing double-dotted final Yeh in Persian fonts.
pub fn normalize_cp1256_persian_ye_kaf(text: &str) -> String {
    let looks_persian = text.chars().any(|c| {
        matches!(
            c,
            '\u{067E}' | '\u{0686}' | '\u{0698}' | '\u{06AF}' | '\u{06A9}' | '\u{200C}'
        )
    });
    if !looks_persian {
        return text.to_string();
    }
    text.chars()
        .map(|c| match c {
            '\u{064A}' => '\u{06CC}',
            '\u{0643}' => '\u{06A9}',
            _ => c,
        })
        .collect()
}

/// Prepares a subtitle file for FFmpeg/libass without ever modifying the original file.
pub fn prepare_working_subtitle(
    original_path: &Path,
) -> Result<(StagedSubtitle, SubtitleEncodingReport), String> {
    let report = analyze_subtitle_file(original_path)?;
    if report.encoding == DetectedEncoding::Unknown {
        return Err(report.warnings.into_iter().next().unwrap_or_else(|| {
            "انکدینگ فایل زیرنویس قابل تشخیص نیست؛ لطفاً فایل را با UTF-8 ذخیره کن.".to_string()
        }));
    }

    let decoded = report
        .decoded_text
        .as_deref()
        .ok_or("متن زیرنویس پس از رمزگشایی در دسترس نیست.")?;

    let clean_raw = decoded.strip_prefix('\u{FEFF}').unwrap_or(decoded);
    let normalized_owned;
    let clean_decoded = if report.encoding == DetectedEncoding::Windows1256 {
        normalized_owned = normalize_cp1256_persian_ye_kaf(clean_raw);
        normalized_owned.as_str()
    } else {
        clean_raw
    };
    let (final_text, rtl_wrapped) = if report.is_ass_or_ssa && report.has_persian_or_arabic {
        wrap_persian_ass_dialogue_with_rle(clean_decoded)
    } else if !report.is_ass_or_ssa && report.has_persian_or_arabic {
        wrap_persian_srt_lines_with_rle(clean_decoded)
    } else {
        (clean_decoded.to_string(), false)
    };

    if !report.encoding.needs_normalization() && !rtl_wrapped {
        return Ok((
            StagedSubtitle::original(original_path.to_path_buf()),
            report,
        ));
    }

    let ext = original_path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("srt");

    let temp_dir = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    for attempt in 0..32u32 {
        let candidate = temp_dir.join(format!("subhardener-norm-{pid}-{nanos}-{attempt}.{ext}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(final_text.as_bytes()).map_err(|e| {
                    let _ = fs::remove_file(&candidate);
                    format!("نوشتن نسخه موقت UTF-8 زیرنویس ناموفق بود: {e}")
                })?;
                return Ok((StagedSubtitle::temporary(candidate), report));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!("ساخت فایل موقت زیرنویس ممکن نشد: {e}"));
            }
        }
    }

    Err("ایجاد فایل موقت یکتا برای زیرنویس ناموفق بود.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn full_128_byte_cp1256_table_matches_official_unicode_standard() {
        // Complete Unicode Consortium CP1256.TXT verification for all 128 high bytes (0x80..=0xFF).
        let expected: [u32; 128] = [
            0x20AC, 0x067E, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0679,
            0x2039, 0x0152, 0x0686, 0x0698, 0x0688, 0x06AF, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022,
            0x2013, 0x2014, 0x06A9, 0x2122, 0x0691, 0x203A, 0x0153, 0x200C, 0x200D, 0x06BA, 0x00A0,
            0x060C, 0x00A2, 0x00A3, 0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x06BE, 0x00AB,
            0x00AC, 0x00AD, 0x00AE, 0x00AF, 0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6,
            0x00B7, 0x00B8, 0x00B9, 0x061B, 0x00BB, 0x00BC, 0x00BD, 0x00BE, 0x061F, 0x06C1, 0x0621,
            0x0622, 0x0623, 0x0624, 0x0625, 0x0626, 0x0627, 0x0628, 0x0629, 0x062A, 0x062B, 0x062C,
            0x062D, 0x062E, 0x062F, 0x0630, 0x0631, 0x0632, 0x0633, 0x0634, 0x0635, 0x0636, 0x00D7,
            0x0637, 0x0638, 0x0639, 0x063A, 0x0640, 0x0641, 0x0642, 0x0643, 0x00E0, 0x0644, 0x00E2,
            0x0645, 0x0646, 0x0647, 0x0648, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB, 0x0649, 0x064A,
            0x00EE, 0x00EF, 0x064B, 0x064C, 0x064D, 0x064E, 0x00F4, 0x064F, 0x0650, 0x00F7, 0x0651,
            0x00F9, 0x0652, 0x00FB, 0x00FC, 0x200E, 0x200F, 0x06D2,
        ];
        for (i, &code) in expected.iter().enumerate() {
            let byte = (0x80 + i) as u8;
            let decoded = decode_windows_1256(&[byte]);
            let expected_ch = char::from_u32(code).unwrap();
            assert_eq!(
                decoded.chars().next().unwrap(),
                expected_ch,
                "CP1256 mismatch at byte 0x{byte:02X}"
            );
        }
    }

    #[test]
    fn ass_persian_dialogue_is_rtl_wrapped_preserving_tags() {
        let ass = "[Events]\nDialogue: 0,0:00:00.00,0:00:03.00,Default,,0,0,0,,سلام! این یک زیرنویس ASS فارسی است.\nDialogue: 0,0:00:03.50,0:00:06.00,Default,,0,0,0,,{\\an8}این خط بالای صفحه است.\n";
        let (out, changed) = wrap_persian_ass_dialogue_with_rle(ass);
        assert!(changed);
        assert!(out.contains("\u{202B}سلام!"));
        assert!(out.contains("{\\an8}\u{202B}این خط"));
    }

    #[test]
    fn detects_utf8_and_utf8_bom_persian_srt() {
        let srt = "1\n00:00:00,000 --> 00:00:02,000\nسلام دنیا! می‌روم.\n";
        let r = detect_subtitle_encoding(srt.as_bytes(), "srt").unwrap();
        assert_eq!(r.encoding, DetectedEncoding::Utf8);
        assert!(r.has_persian_or_arabic);
        assert!(!r.is_ass_or_ssa);

        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(srt.as_bytes());
        let r_bom = detect_subtitle_encoding(&bom, "srt").unwrap();
        assert_eq!(r_bom.encoding, DetectedEncoding::Utf8Bom);
        assert!(r_bom.decoded_text.unwrap().contains("می\u{200C}روم"));
    }

    #[test]
    fn detects_utf16_le_be_and_bomless_utf16_persian_srt() {
        let srt = "1\n00:00:00,000 --> 00:00:02,000\nپژواک چکاوک گنجشک\n";

        let mut le_bom = vec![0xFF, 0xFE];
        for u in srt.encode_utf16() {
            le_bom.extend_from_slice(&u.to_le_bytes());
        }
        let r_le = detect_subtitle_encoding(&le_bom, "srt").unwrap();
        assert_eq!(r_le.encoding, DetectedEncoding::Utf16Le);
        assert!(r_le.decoded_text.unwrap().contains("پژواک"));

        let mut be_bom = vec![0xFE, 0xFF];
        for u in srt.encode_utf16() {
            be_bom.extend_from_slice(&u.to_be_bytes());
        }
        let r_be = detect_subtitle_encoding(&be_bom, "srt").unwrap();
        assert_eq!(r_be.encoding, DetectedEncoding::Utf16Be);
        assert!(r_be.decoded_text.unwrap().contains("گنجشک"));

        let mut le_nobom = Vec::new();
        for u in srt.encode_utf16() {
            le_nobom.extend_from_slice(&u.to_le_bytes());
        }
        let r_nobom = detect_subtitle_encoding(&le_nobom, "srt").unwrap();
        assert_eq!(r_nobom.encoding, DetectedEncoding::Utf16Le);
    }

    #[test]
    fn detects_and_decodes_windows_1256_persian_letters_diacritics_and_zwnj() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"1\r\n00:00:00,000 --> 00:00:02,000\r\n");
        bytes.extend_from_slice(&[
            0xD3, 0xE1, 0xC7, 0xE3, b' ', // سلام
            0x81, 0x8D, 0x8E, 0x90, 0x98, b' ', // پچژگک
            0xE3, 0xED, 0x9D, 0xD1, 0xE6, 0xE3, 0xBF, // می‌روم؟
        ]);
        let r = detect_subtitle_encoding(&bytes, "srt").unwrap();
        assert_eq!(r.encoding, DetectedEncoding::Windows1256);
        assert!(r.has_persian_or_arabic);
        let text = r.decoded_text.unwrap();
        assert!(text.contains("سلام"));
        assert!(text.contains("پچژگک"));
        assert!(text.contains("مي\u{200C}روم؟"));
    }

    #[test]
    fn rejects_cp1251_cyrillic_uppercase_lowercase_mixed_and_short_ambiguous() {
        // Exact audit sample: uppercase Cyrillic "СРОЧНО: НОВОСТИ ИЗ МОСКВЫ" in Windows-1251
        let upper_ru = b"1\r\n00:00:00,000 --> 00:00:02,000\r\n\xD1\xD0\xCE\xD7\xCD\xCE: \xCD\xCE\xC2\xCE\xD1\xD2\xC8 \xC8\xC7 \xCC\xCE\xD1\xCA\xC2\xDB\r\n";
        assert_eq!(
            detect_subtitle_encoding(upper_ru, "srt").unwrap().encoding,
            DetectedEncoding::Unknown,
            "uppercase Cyrillic CP1251 must NOT be misdetected as Windows-1256"
        );

        // Uppercase Cyrillic without 'Ч' (0xD7): "НОВОСТИ ИЗ МОСКВЫ"
        let upper_ru_no_ch = b"1\n00:00:00,000 --> 00:00:02,000\n\xCD\xCE\xC2\xCE\xD1\xD2\xC8 \xC8\xC7 \xCC\xCE\xD1\xCA\xC2\xDB\n";
        assert_eq!(
            detect_subtitle_encoding(upper_ru_no_ch, "srt")
                .unwrap()
                .encoding,
            DetectedEncoding::Unknown
        );

        // Lowercase Cyrillic "привет мир это тест"
        let lower_ru = b"1\n00:00:00,000 --> 00:00:02,000\n\xEF\xF0\xE8\xE2\xE5\xF2 \xEC\xE8\xF0 \xFD\xF2\xEE \xF2\xE5\xF1\xF2\n";
        assert_eq!(
            detect_subtitle_encoding(lower_ru, "srt").unwrap().encoding,
            DetectedEncoding::Unknown
        );

        // Mixed-case Cyrillic "Новости из Москвы"
        let mixed_ru = b"1\n00:00:00,000 --> 00:00:02,000\n\xCD\xEE\xE2\xEE\xF1\xF2\xE8 \xE8\xE7 \xCC\xEE\xF1\xEA\xE2\xFB\n";
        assert_eq!(
            detect_subtitle_encoding(mixed_ru, "srt").unwrap().encoding,
            DetectedEncoding::Unknown
        );

        // Short ambiguous 2-byte sequence (insufficient confidence -> Unknown)
        let short_ambig = b"1\n00:00:00,000 --> 00:00:02,000\n\xD1\xCE\n";
        assert_eq!(
            detect_subtitle_encoding(short_ambig, "srt")
                .unwrap()
                .encoding,
            DetectedEncoding::Unknown
        );
    }

    #[test]
    fn rejects_unidentifiable_non_utf8_encoding_instead_of_corrupting() {
        let iso_latin =
            b"1\n00:00:00,000 --> 00:00:02,000\nCaf\xE9 \xE8 \xE9 \xEA \xEB \xFC \xFB \xA3 \xA5\n";
        let r = detect_subtitle_encoding(iso_latin, "srt").unwrap();
        assert_eq!(r.encoding, DetectedEncoding::Unknown);
        assert!(r.decoded_text.is_none());
    }

    #[test]
    fn validates_and_repairs_unbalanced_bidi_controls_while_preserving_balanced_ones() {
        // 1. Orphan PDF in Persian line -> repaired (orphan dropped) and wrapped cleanly with RLE..PDF
        let orphan_pdf = "1\n00:00:00,000 --> 00:00:01,000\nسلام\u{202C} دنیا!\n";
        let (fixed1, ch1) = wrap_persian_srt_lines_with_rle(orphan_pdf);
        assert!(ch1);
        assert!(fixed1.contains("\u{202B}سلام دنیا!\u{202C}"));
        assert!(analyze_bidi_controls(fixed1.lines().nth(2).unwrap()).balanced);

        // 2. Unclosed LRI -> closed with PDI and wrapped in RLE..PDF
        let unclosed_lri = "1\n00:00:00,000 --> 00:00:01,000\nنسخه \u{2066}1.0 فارسی\n";
        let (fixed2, ch2) = wrap_persian_srt_lines_with_rle(unclosed_lri);
        assert!(ch2);
        let line2 = fixed2.lines().nth(2).unwrap();
        assert!(analyze_bidi_controls(line2).balanced);
        assert!(line2.starts_with('\u{202B}') && line2.ends_with('\u{202C}'));

        // 3. Reversed PDF...RLE -> orphan PDF dropped, unclosed RLE closed cleanly
        let reversed = "1\n00:00:00,000 --> 00:00:01,000\n\u{202C}سلام \u{202B}دنیا\n";
        let (fixed3, _) = wrap_persian_srt_lines_with_rle(reversed);
        let line3 = fixed3.lines().nth(2).unwrap();
        assert!(analyze_bidi_controls(line3).balanced);

        // 4. Already balanced outer RLE..PDF -> preserved untouched (no duplicate wrapping!)
        let already_wrapped = "1\n00:00:00,000 --> 00:00:01,000\n\u{202B}سلام دنیا!\u{202C}\n";
        let (fixed4, ch4) = wrap_persian_srt_lines_with_rle(already_wrapped);
        assert!(!ch4);
        assert_eq!(fixed4, already_wrapped);

        // 5. Valid balanced inner LRI..PDI without outer RTL -> inner preserved, outer RLE added once
        let inner_only = "1\n00:00:00,000 --> 00:00:01,000\nساعت \u{2066}12:30\u{2069} است.\n";
        let (fixed5, ch5) = wrap_persian_srt_lines_with_rle(inner_only);
        assert!(ch5);
        assert!(fixed5.contains("\u{202B}ساعت \u{2066}12:30\u{2069} است.\u{202C}"));
        // Must NOT double-wrap `\u{2066}\u{2066}12:30\u{2069}\u{2069}`
        assert!(!fixed5.contains("\u{2066}\u{2066}"));
    }

    #[test]
    fn isolates_times_dates_negative_numbers_versions_urls_and_adjacent_punctuation() {
        let input = "جلسه ساعت (12:30) در تاریخ 2026/12/25، یعنی 2026-12-25 با دمای -12.5 و نسخه 1.0.0-rc.1 در https://example.com/a-b؟";
        let out = isolate_ltr_technical_tokens(input);
        assert!(out.contains("(\u{2066}12:30\u{2069})"), "got: {out}");
        assert!(out.contains("\u{2066}2026/12/25\u{2069}،"), "got: {out}");
        assert!(out.contains("\u{2066}2026-12-25\u{2069}"), "got: {out}");
        assert!(out.contains("\u{2066}-12.5\u{2069}"), "got: {out}");
        assert!(out.contains("\u{2066}1.0.0-rc.1\u{2069}"), "got: {out}");
        assert!(
            out.contains("\u{2066}https://example.com/a-b\u{2069}؟"),
            "got: {out}"
        );
    }

    #[test]
    fn wraps_persian_srt_safely_around_tags_vtt_blocks_and_tokens() {
        let vtt = "\
WEBVTT

NOTE این یک یادداشت فارسی است
خط دوم یادداشت

STYLE
::cue { color: white; }

cue-persian-1
00:00:00.000 --> 00:00:02.000
{\\an8}<i>نسخه 1.0.0-rc.1 و https://example.com/test؟</i>
";
        let (wrapped, changed) = wrap_persian_srt_lines_with_rle(vtt);
        assert!(changed);
        assert!(wrapped.contains("NOTE این یک یادداشت فارسی است\nخط دوم یادداشت"));
        assert!(!wrapped.contains("\u{202B}NOTE"));
        assert!(!wrapped.contains("\u{202B}cue-persian-1"));
        assert!(wrapped.contains(
            "{\\an8}<i>\u{202B}نسخه \u{2066}1.0.0-rc.1\u{2069} و \u{2066}https://example.com/test\u{2069}؟\u{202C}</i>"
        ));
    }

    #[test]
    fn enforces_bounded_read_exact_boundaries_and_toctou_growth() {
        let cap = 1024u64;
        // 1 byte below limit -> OK
        assert_eq!(
            read_subtitle_reader_bounded(Cursor::new(vec![b'a'; 1023]), cap)
                .unwrap()
                .len(),
            1023
        );
        // Exactly the limit -> OK
        assert_eq!(
            read_subtitle_reader_bounded(Cursor::new(vec![b'a'; 1024]), cap)
                .unwrap()
                .len(),
            1024
        );
        // 1 byte above limit (even if metadata previously reported smaller size) -> Err
        assert!(read_subtitle_reader_bounded(Cursor::new(vec![b'a'; 1025]), cap).is_err());

        // Missing file -> metadata/open failure error
        let missing = std::env::temp_dir().join("subhardener-does-not-exist-999999.srt");
        assert!(analyze_subtitle_file(&missing).is_err());
    }

    #[test]
    fn preserves_ass_styles_and_extracts_format_and_inline_fonts() {
        let ass = "\
[Script Info]
ScriptType: v4.00+

[V4+ Styles]
Format: Name, SecondaryColour, Fontname, Fontsize
Style: Main,&H000000FF,Vazirmatn,42
Style: Sign,&H000000FF,@Tahoma,32

[Events]
Dialogue: 0,0:00:00.00,0:00:02.00,Main,,0,0,0,,{\\an8\\fnIRANSans}سلام دنیا
";
        let r = detect_subtitle_encoding(ass.as_bytes(), "ass").unwrap();
        assert!(r.is_ass_or_ssa);
        assert!(r.has_custom_styles);
        assert_eq!(r.style_count, 2);
        assert!(r.has_override_tags);
        assert_eq!(r.referenced_fonts, vec!["Vazirmatn", "Tahoma", "IRANSans"]);
    }

    #[test]
    fn staged_working_copy_preserves_original_file_and_cleans_up_temp() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "subhardener-enc-test-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();

        let orig = dir.join("win1256.srt");
        let orig_bytes = b"1\r\n00:00:00,000 --> 00:00:01,000\r\n\xD3\xE1\xC7\xE3\r\n";
        fs::write(&orig, orig_bytes).unwrap();

        let staged_path = {
            let (staged, report) = prepare_working_subtitle(&orig).unwrap();
            assert_eq!(report.encoding, DetectedEncoding::Windows1256);
            assert!(staged.is_temporary());
            assert_ne!(staged.path, orig);
            let content = fs::read_to_string(&staged.path).unwrap();
            assert!(content.contains("سلام"));
            staged.path.clone()
        };

        assert!(!staged_path.exists());
        assert_eq!(fs::read(&orig).unwrap(), orig_bytes);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ass_midline_override_tags_and_multiline_breaks_are_preserved() {
        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:00.00,0:00:03.00,Default,,0,0,0,,{\\an8}{\\fad(200,200)}خط اول {\\blur1.5\\fnVazir-2}نسخه 1.0.0\\Nخط دوم فارسی!\n";
        let (out, changed) = wrap_persian_ass_dialogue_with_rle(ass);
        assert!(changed);
        assert!(out.contains("{\\an8}{\\fad(200,200)}\u{202B}خط اول {\\blur1.5\\fnVazir-2}نسخه \u{2066}1.0.0\u{2069}\u{202C}\\N\u{202B}خط دوم فارسی!\u{202C}"), "got: {out}");
    }

    #[test]
    fn srt_midline_html_tags_and_note_dialogue_lines_are_safe() {
        let srt = "1\n00:00:00,000 --> 00:00:02,000\nNOTE: یادداشت مهم با <font color=\"#12-34\">نسخه 2.0</font>\n";
        let (out, changed) = wrap_persian_srt_lines_with_rle(srt);
        assert!(changed);
        assert!(
            out.contains("<font color=\"#12-34\">"),
            "HTML tag attribute must not be corrupted: {out}"
        );
        assert!(
            out.contains("\u{202B}NOTE: یادداشت"),
            "SRT line starting with NOTE must still be wrapped: {out}"
        );
    }

    #[test]
    fn cp1256_persian_ye_kaf_normalizes_only_persian_text() {
        let persian = "مي\u{200C}روم پچژگك";
        assert_eq!(
            normalize_cp1256_persian_ye_kaf(persian),
            "می\u{200C}روم پچژگک"
        );
        let pure_arabic = "مرحبا بكم في عالم";
        assert_eq!(normalize_cp1256_persian_ye_kaf(pure_arabic), pure_arabic);
    }
}
