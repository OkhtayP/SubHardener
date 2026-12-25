#[cfg(not(windows))]
use crate::media::{run_command_with_limits, tool_command};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::time::Duration;

#[cfg(not(windows))]
const FONT_CMD_TIMEOUT: Duration = Duration::from_secs(5);
pub const MAX_FONT_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_TTC_FONTS: usize = 64;

/// Core Persian letters whose glyph coverage in an SFNT `cmap` table proves Persian support.
const MANDATORY_PERSIAN_CODEPOINTS: &[u32] = &[
    0x067E, // پ
    0x0686, // چ
    0x0698, // ژ
    0x06AF, // گ
    0x0627, // ا
    0x0628, // ب
    0x0633, // س
    0x0644, // ل
    0x0645, // م
    0x0646, // ن
    0x0648, // و
    0x0647, // ه
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredFont {
    pub family: String,
    pub persian_capable: bool,
    pub source: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontDiscoveryResult {
    pub fonts: Vec<DiscoveredFont>,
    pub default_font: Option<String>,
    pub persian_font_count: usize,
    pub warning_fa: Option<String>,
    pub bundled_fonts_dir: Option<String>,
}

/// Priority order of known Persian-capable font families (preferred first).
/// Used for default-font ranking and as fallback ONLY when a font binary cannot be inspected
/// (e.g., Windows registry-only entries). When a font file (`.ttf`/`.otf`/`.ttc`) is scanned,
/// actual SFNT `cmap` glyph coverage takes precedence over name heuristics.
const PERSIAN_PRIORITY_FONTS: &[&str] = &[
    "Vazirmatn",
    "Vazir",
    "Tahoma",
    "Noto Sans Arabic",
    "Noto Naskh Arabic",
    "Segoe UI",
    "IRANSans",
    "IRANYekan",
    "Anjoman",
    "Sahel",
    "Shabnam",
    "Samim",
    "Amiri",
    "Scheherazade New",
    "Scheherazade",
    "Rubik",
    "Noto Kufi Arabic",
    "B Nazanin",
    "B Mitra",
    "B Roya",
    "B Zar",
    "DejaVu Sans",
    "Arial",
    "Calibri",
    "Times New Roman",
    "Dubai",
    "Arabic Typesetting",
    "Simplified Arabic",
    "Traditional Arabic",
];

/// Checks whether a font family name is known to support Persian/Arabic script.
/// Used ONLY as a fallback when binary `cmap` glyph coverage is unavailable.
pub fn is_known_persian_font_family(family: &str) -> bool {
    let lower = family.trim().to_ascii_lowercase();
    PERSIAN_PRIORITY_FONTS
        .iter()
        .any(|known| known.to_ascii_lowercase() == lower)
        || lower.contains("vazir")
        || lower.contains("iran")
        || lower.contains("nazanin")
        || lower.contains("arabic")
        || lower.contains("persian")
        || lower.contains("farsi")
        || lower.contains("shabnam")
        || lower.contains("sahel")
        || lower.contains("samim")
        || lower.contains("yekan")
        || lower.contains("nastaliq")
        || lower.contains("estedad")
        || lower.contains("parastoo")
        || lower.contains("tanha")
        || lower.contains("gandom")
        || lower.contains("lalezar")
        || lower.contains("mikha")
        || lower.contains("peyda")
        || lower.contains("kalameh")
        || lower.contains("dana")
        || lower.contains("amiri")
        || lower.contains("anjoman")
        || lower.contains("scheherazade")
}

/// Selects the best default Persian-capable font from discovered fonts without hardcoding
/// a font that is not installed on the user's computer.
pub fn pick_best_persian_font(fonts: &[DiscoveredFont]) -> Option<String> {
    for preferred in PERSIAN_PRIORITY_FONTS {
        if let Some(found) = fonts
            .iter()
            .find(|f| f.persian_capable && f.family.eq_ignore_ascii_case(preferred))
        {
            return Some(found.family.clone());
        }
    }
    fonts
        .iter()
        .find(|f| f.persian_capable)
        .map(|f| f.family.clone())
}

/// Checks if a custom/portable `fonts/` folder exists next to the executable.
pub fn find_portable_fonts_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    [
        exe_dir.join("fonts"),
        exe_dir.join("resources").join("fonts"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_dir() && dir_has_font_files(candidate))
}

fn dir_has_font_files(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
    })
}

/// Discovers installed fonts on the host OS (never modifying or installing system fonts).
pub fn discover_system_fonts() -> FontDiscoveryResult {
    let mut map: BTreeMap<String, DiscoveredFont> = BTreeMap::new();

    #[cfg(windows)]
    discover_windows_fonts(&mut map);

    #[cfg(not(windows))]
    discover_fontconfig_fonts(&mut map);

    let portable_dir = find_portable_fonts_dir();
    if let Some(ref pdir) = portable_dir {
        scan_font_directory(pdir, "portable", &mut map);
    }

    let mut fonts: Vec<DiscoveredFont> = map.into_values().collect();
    fonts.sort_by(|a, b| {
        b.persian_capable
            .cmp(&a.persian_capable)
            .then_with(|| b.recommended.cmp(&a.recommended))
            .then_with(|| {
                a.family
                    .to_ascii_lowercase()
                    .cmp(&b.family.to_ascii_lowercase())
            })
    });

    let persian_font_count = fonts.iter().filter(|f| f.persian_capable).count();
    let default_font = pick_best_persian_font(&fonts);

    let warning_fa = if persian_font_count == 0 {
        Some(
            "هیچ فونت شناخته‌شده دارای پشتیبانی فارسی در سیستم پیدا نشد. پیشنهاد می‌شود فونت Vazirmatn یا Tahoma نصب یا در پوشه fonts قرار داده شود."
                .to_string(),
        )
    } else {
        None
    };

    FontDiscoveryResult {
        fonts,
        default_font,
        persian_font_count,
        warning_fa,
        bundled_fonts_dir: portable_dir.map(|p| p.to_string_lossy().to_string()),
    }
}

fn insert_discovered_font(
    map: &mut BTreeMap<String, DiscoveredFont>,
    family: String,
    persian_capable: bool,
    source: &str,
) {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return;
    }
    let recommended = persian_capable
        && PERSIAN_PRIORITY_FONTS
            .iter()
            .take(12)
            .any(|p| p.eq_ignore_ascii_case(trimmed));
    let key = trimmed.to_ascii_lowercase();
    map.entry(key)
        .and_modify(|e| {
            e.persian_capable |= persian_capable;
            e.recommended |= recommended;
        })
        .or_insert_with(|| DiscoveredFont {
            family: trimmed.to_string(),
            persian_capable,
            source: source.to_string(),
            recommended,
        });
}

#[cfg(not(windows))]
fn discover_fontconfig_fonts(map: &mut BTreeMap<String, DiscoveredFont>) {
    let mut cmd = tool_command("fc-list");
    cmd.args([":lang=fa", "--format=%{family}\n"]);
    if let Ok(output) = run_command_with_limits(cmd, FONT_CMD_TIMEOUT, 2 * 1024 * 1024, 64 * 1024)
        && output.status.success()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            for raw_family in line.split(',') {
                let family = raw_family.trim();
                if !family.is_empty() {
                    insert_discovered_font(map, family.to_string(), true, "system");
                }
            }
        }
    }

    if map.is_empty() {
        for dir in [
            PathBuf::from("/usr/share/fonts"),
            PathBuf::from("/usr/local/share/fonts"),
        ] {
            if dir.is_dir() {
                scan_font_directory(&dir, "system", map);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let user_fonts = PathBuf::from(home).join(".local/share/fonts");
            if user_fonts.is_dir() {
                scan_font_directory(&user_fonts, "user", map);
            }
        }
    }
}

#[cfg(windows)]
fn discover_windows_fonts(map: &mut BTreeMap<String, DiscoveredFont>) {
    // 1. Scan Windows system and per-user font directories using real SFNT `name` + `cmap`
    //    glyph coverage inspection.
    if let Ok(windir) = std::env::var("WINDIR") {
        let sys_fonts = PathBuf::from(windir).join("Fonts");
        if sys_fonts.is_dir() {
            scan_font_directory(&sys_fonts, "windows-system", map);
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let user_fonts = PathBuf::from(local_app)
            .join("Microsoft")
            .join("Windows")
            .join("Fonts");
        if user_fonts.is_dir() {
            scan_font_directory(&user_fonts, "windows-user", map);
        }
    }

    // 2. Supplement with Windows registry display names via native Win32 Registry API
    //    (zero subprocesses — avoids spawning powershell.exe/reg.exe on startup)
    //    without overriding binary-verified `cmap` results already discovered above.
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as isize;
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for display_name in enum_windows_registry_font_names(root) {
            add_windows_display_entry_if_absent(&display_name, map);
        }
    }
}

#[cfg(windows)]
fn enum_windows_registry_font_names(root: isize) -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;

    const KEY_READ: u32 = 0x0002_0019;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_NO_MORE_ITEMS: i32 = 259;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            hkey: isize,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut isize,
        ) -> i32;
        fn RegEnumValueW(
            hkey: isize,
            dw_index: u32,
            lp_value_name: *mut u16,
            lpcch_value_name: *mut u32,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegCloseKey(hkey: isize) -> i32;
    }

    let subkey: Vec<u16> =
        std::ffi::OsStr::new(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
    let mut handle: isize = 0;
    // SAFETY: `subkey` is NUL-terminated UTF-16 and `handle` is a valid out-pointer.
    let rc = unsafe { RegOpenKeyExW(root, subkey.as_ptr(), 0, KEY_READ, &mut handle) };
    if rc != ERROR_SUCCESS || handle == 0 {
        return Vec::new();
    }

    let mut names = Vec::new();
    let mut buf = vec![0u16; 512];
    let mut index: u32 = 0;
    loop {
        let mut len: u32 = buf.len() as u32;
        // SAFETY: `buf` has capacity `len` u16 elements and `handle` is an open registry key.
        let status = unsafe {
            RegEnumValueW(
                handle,
                index,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_SUCCESS && len > 0 {
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            if !name.trim().is_empty() {
                names.push(name);
            }
        }
        index = index.saturating_add(1);
        if index > 10_000 {
            break;
        }
    }
    // SAFETY: `handle` was successfully opened by RegOpenKeyExW above.
    unsafe {
        RegCloseKey(handle);
    }
    names
}

/// Parses `reg query "...\Fonts"` output into font family entries (testable on all OSes).
pub fn parse_windows_reg_fonts(output: &str, map: &mut BTreeMap<String, DiscoveredFont>) {
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((raw_name, _rest)) = trimmed.split_once("REG_SZ") else {
            continue;
        };
        add_windows_display_entry_if_absent(raw_name.trim(), map);
    }
}

fn add_windows_display_entry_if_absent(
    raw_display_name: &str,
    map: &mut BTreeMap<String, DiscoveredFont>,
) {
    let mut base = raw_display_name.trim().to_string();
    for suffix in ["(TrueType)", "(OpenType)", "(All res)", "(VGA res)"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.trim().to_string();
        }
    }
    for part in base.split('&') {
        let cleaned = clean_windows_font_display_name(part.trim());
        if cleaned.is_empty() {
            continue;
        }
        let key = cleaned.to_ascii_lowercase();
        if map.contains_key(&key) {
            // Preserve binary `cmap`-verified classification when already scanned on disk.
            continue;
        }
        let persian_capable = is_known_persian_font_family(&cleaned);
        insert_discovered_font(map, cleaned, persian_capable, "windows-registry");
    }
}

fn clean_windows_font_display_name(raw: &str) -> String {
    let mut name = raw.trim().to_string();
    for suffix in ["(TrueType)", "(OpenType)", "(All res)", "(VGA res)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.trim().to_string();
        }
    }
    let styles = [
        " Bold Italic",
        " SemiBold Italic",
        " ExtraBold Italic",
        " Medium Italic",
        " Light Italic",
        " ExtraLight",
        " SemiBold",
        " ExtraBold",
        " Regular",
        " Medium",
        " Light",
        " Thin",
        " Black",
        " Heavy",
        " Condensed",
        " Narrow",
        " Bold",
        " Italic",
    ];
    loop {
        let mut changed = false;
        for style in styles {
            if let Some(stripped) = name.strip_suffix(style) {
                name = stripped.trim().to_string();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    name
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSfntFace {
    pub family: String,
    /// `Some(true/false)` when `cmap` table was inspected; `None` if no usable `cmap` subtable existed.
    pub cmap_persian_capable: Option<bool>,
}

/// Extracts TrueType/OpenType family names directly from a `.ttf`, `.otf`, or `.ttc` binary file.
pub fn extract_ttf_family_names(path: &Path) -> Vec<String> {
    inspect_sfnt_file(path)
        .into_iter()
        .map(|f| f.family)
        .collect()
}

/// Inspects a `.ttf`, `.otf`, or `.ttc` file (capped at 16 MiB and 64 TTC faces) and extracts
/// each face's family name (`name` table) AND real Persian glyph coverage (`cmap` table).
pub fn inspect_sfnt_file(path: &Path) -> Vec<ParsedSfntFace> {
    let Ok(meta) = fs::metadata(path) else {
        return Vec::new();
    };
    if meta.len() == 0 || meta.len() > MAX_FONT_FILE_BYTES {
        return Vec::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    parse_sfnt_faces(&bytes)
}

pub fn parse_sfnt_faces(bytes: &[u8]) -> Vec<ParsedSfntFace> {
    if bytes.len() < 12 || (bytes.len() as u64) > MAX_FONT_FILE_BYTES {
        return Vec::new();
    }
    let mut faces: Vec<ParsedSfntFace> = Vec::new();
    if &bytes[0..4] == b"ttcf" {
        let num_fonts = read_u32_be(bytes, 8).unwrap_or(0) as usize;
        let max_fonts = num_fonts.min(MAX_TTC_FONTS);
        for i in 0..max_fonts {
            if let Some(offset) = read_u32_be(bytes, 12 + i * 4)
                && let Some(face) = parse_single_sfnt_face(bytes, offset as usize)
                && !faces
                    .iter()
                    .any(|f| f.family.eq_ignore_ascii_case(&face.family))
            {
                faces.push(face);
            }
        }
    } else if let Some(face) = parse_single_sfnt_face(bytes, 0) {
        faces.push(face);
    }
    faces
}

fn find_sfnt_table(
    bytes: &[u8],
    sfnt_offset: usize,
    target_tag: &[u8; 4],
) -> Option<(usize, usize)> {
    if sfnt_offset.checked_add(12)? > bytes.len() {
        return None;
    }
    let tag = &bytes[sfnt_offset..sfnt_offset + 4];
    let valid_sfnt = tag == [0x00, 0x01, 0x00, 0x00] || tag == b"OTTO" || tag == b"true";
    if !valid_sfnt {
        return None;
    }
    let num_tables = read_u16_be(bytes, sfnt_offset + 4)? as usize;
    let table_dir_start = sfnt_offset + 12;

    for i in 0..num_tables {
        let rec = table_dir_start.checked_add(i * 16)?;
        if rec.checked_add(16)? > bytes.len() {
            break;
        }
        if &bytes[rec..rec + 4] == target_tag {
            let off = read_u32_be(bytes, rec + 8)? as usize;
            let len = read_u32_be(bytes, rec + 12)? as usize;
            return Some((off, len));
        }
    }
    None
}

fn parse_single_sfnt_face(bytes: &[u8], sfnt_offset: usize) -> Option<ParsedSfntFace> {
    let family = parse_single_sfnt_name(bytes, sfnt_offset)?;
    let cmap_persian_capable = parse_single_sfnt_cmap_persian(bytes, sfnt_offset);
    Some(ParsedSfntFace {
        family,
        cmap_persian_capable,
    })
}

fn parse_single_sfnt_name(bytes: &[u8], sfnt_offset: usize) -> Option<String> {
    let (tbl_off, name_table_len) = find_sfnt_table(bytes, sfnt_offset, b"name")?;
    let tbl_end = tbl_off.checked_add(name_table_len)?.min(bytes.len());
    if tbl_off + 6 > tbl_end {
        return None;
    }

    let count = read_u16_be(bytes, tbl_off + 2)? as usize;
    let string_storage_offset = tbl_off.checked_add(read_u16_be(bytes, tbl_off + 4)? as usize)?;

    let mut preferred_family: Option<String> = None; // Name ID 16
    let mut legacy_family: Option<String> = None; // Name ID 1

    for i in 0..count {
        let rec = tbl_off + 6 + i * 12;
        if rec + 12 > tbl_end {
            break;
        }
        let platform_id = read_u16_be(bytes, rec)?;
        let _encoding_id = read_u16_be(bytes, rec + 2)?;
        let language_id = read_u16_be(bytes, rec + 4)?;
        let name_id = read_u16_be(bytes, rec + 6)?;
        let length = read_u16_be(bytes, rec + 8)? as usize;
        let offset = read_u16_be(bytes, rec + 10)? as usize;

        if name_id != 1 && name_id != 16 {
            continue;
        }
        let str_start = string_storage_offset.checked_add(offset)?;
        let str_end = str_start.checked_add(length)?;
        if str_end > tbl_end {
            continue;
        }
        let raw = &bytes[str_start..str_end];

        let decoded = if platform_id == 3 || platform_id == 0 {
            if !raw.len().is_multiple_of(2) {
                continue;
            }
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        } else if platform_id == 1 && raw.is_ascii() {
            String::from_utf8(raw.to_vec()).ok()
        } else {
            None
        };

        let Some(candidate) = decoded
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let is_english_win = platform_id == 3 && language_id == 0x0409;
        if name_id == 16 {
            if preferred_family.is_none() || is_english_win {
                preferred_family = Some(candidate);
            }
        } else if name_id == 1 && (legacy_family.is_none() || is_english_win) {
            legacy_family = Some(candidate);
        }
    }

    preferred_family.or(legacy_family)
}

/// Inspects the SFNT `cmap` table (Format 4 BMP and Format 12 Full Unicode) to verify whether
/// the font actually contains glyphs for Persian script (`پ چ ژ گ`, `ک`/`ك`, `ی`/`ي`, core Arabic).
fn parse_single_sfnt_cmap_persian(bytes: &[u8], sfnt_offset: usize) -> Option<bool> {
    let (cmap_off, cmap_len) = find_sfnt_table(bytes, sfnt_offset, b"cmap")?;
    let cmap_end = cmap_off.checked_add(cmap_len)?.min(bytes.len());
    if cmap_off + 4 > cmap_end {
        return None;
    }

    let num_tables = read_u16_be(bytes, cmap_off + 2)? as usize;
    let mut best_subtable: Option<(u8, usize)> = None; // (priority, abs_offset)

    for i in 0..num_tables {
        let rec = cmap_off + 4 + i * 8;
        if rec + 8 > cmap_end {
            break;
        }
        let platform_id = read_u16_be(bytes, rec)?;
        let encoding_id = read_u16_be(bytes, rec + 2)?;
        let sub_rel = read_u32_be(bytes, rec + 4)? as usize;
        let Some(sub_abs) = cmap_off.checked_add(sub_rel) else {
            continue;
        };
        if sub_abs + 4 > cmap_end {
            continue;
        }
        let format = read_u16_be(bytes, sub_abs)?;
        if format != 4 && format != 12 {
            continue;
        }
        let priority = match (platform_id, encoding_id, format) {
            (3, 10, 12) | (0, 4, 12) => 4,
            (3, 1, 4) | (0, 3, 4) => 3,
            (0, _, 12) => 2,
            (0, _, 4) => 1,
            _ => 0,
        };
        if priority > 0 && best_subtable.is_none_or(|(p, _)| priority > p) {
            best_subtable = Some((priority, sub_abs));
        }
    }

    let (_, sub_off) = best_subtable?;
    let format = read_u16_be(bytes, sub_off)?;

    let has_glyph = |cp: u32| -> bool {
        match format {
            4 => cmap_format4_has_glyph(bytes, sub_off, cmap_end, cp),
            12 => cmap_format12_has_glyph(bytes, sub_off, cmap_end, cp),
            _ => false,
        }
    };

    let all_mandatory = MANDATORY_PERSIAN_CODEPOINTS.iter().all(|&cp| has_glyph(cp));
    let has_kaf = has_glyph(0x06A9) || has_glyph(0x0643); // ک or ك
    let has_yeh = has_glyph(0x06CC) || has_glyph(0x064A); // ی or ي
    Some(all_mandatory && has_kaf && has_yeh)
}

fn cmap_format4_has_glyph(bytes: &[u8], sub_off: usize, limit: usize, cp: u32) -> bool {
    if cp > 0xFFFF || sub_off + 14 > limit {
        return false;
    }
    let cp16 = cp as u16;
    let Some(seg_count_x2) = read_u16_be(bytes, sub_off + 6) else {
        return false;
    };
    let seg_count = (seg_count_x2 / 2) as usize;
    let end_codes_off = sub_off + 14;
    let start_codes_off = end_codes_off + seg_count * 2 + 2; // +2 reservedPad
    let id_delta_off = start_codes_off + seg_count * 2;
    let id_range_off = id_delta_off + seg_count * 2;
    if id_range_off + seg_count * 2 > limit {
        return false;
    }

    for i in 0..seg_count {
        let Some(end_code) = read_u16_be(bytes, end_codes_off + i * 2) else {
            return false;
        };
        if cp16 > end_code {
            continue;
        }
        let Some(start_code) = read_u16_be(bytes, start_codes_off + i * 2) else {
            return false;
        };
        if cp16 < start_code {
            return false;
        }
        let Some(id_delta) = read_u16_be(bytes, id_delta_off + i * 2) else {
            return false;
        };
        let range_entry_off = id_range_off + i * 2;
        let Some(id_range_offset) = read_u16_be(bytes, range_entry_off) else {
            return false;
        };
        let glyph_id = if id_range_offset == 0 {
            cp16.wrapping_add(id_delta)
        } else {
            let glyph_off =
                range_entry_off + (id_range_offset as usize) + ((cp16 - start_code) as usize) * 2;
            match read_u16_be(bytes, glyph_off) {
                Some(0) | None => 0,
                Some(g) => g.wrapping_add(id_delta),
            }
        };
        return glyph_id != 0;
    }
    false
}

fn cmap_format12_has_glyph(bytes: &[u8], sub_off: usize, limit: usize, cp: u32) -> bool {
    if sub_off + 16 > limit {
        return false;
    }
    let Some(num_groups) = read_u32_be(bytes, sub_off + 12) else {
        return false;
    };
    let groups_off = sub_off + 16;
    let max_groups = (num_groups as usize).min((limit.saturating_sub(groups_off)) / 12);
    for i in 0..max_groups {
        let rec = groups_off + i * 12;
        let (Some(start), Some(end), Some(start_gid)) = (
            read_u32_be(bytes, rec),
            read_u32_be(bytes, rec + 4),
            read_u32_be(bytes, rec + 8),
        ) else {
            return false;
        };
        if cp >= start && cp <= end {
            return start_gid.saturating_add(cp - start) != 0;
        }
    }
    false
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn infer_family_from_filename(stem: &str) -> Option<String> {
    let lower = stem.to_ascii_lowercase();
    let known_map = [
        ("tahoma", "Tahoma"),
        ("arial", "Arial"),
        ("segoeui", "Segoe UI"),
        ("vazirmatn", "Vazirmatn"),
        ("vazir", "Vazir"),
        ("notosansarabic", "Noto Sans Arabic"),
        ("notonaskharabic", "Noto Naskh Arabic"),
        ("notokufiarabic", "Noto Kufi Arabic"),
        ("dejavusans", "DejaVu Sans"),
        ("calibri", "Calibri"),
        ("times", "Times New Roman"),
        ("iransans", "IRANSans"),
        ("iranyekan", "IRANYekan"),
        ("amiri", "Amiri"),
        ("anjoman", "Anjoman"),
        ("scheherazade", "Scheherazade"),
        ("rubik", "Rubik"),
        ("bnazanin", "B Nazanin"),
        ("bmitra", "B Mitra"),
        ("broya", "B Roya"),
        ("bzar", "B Zar"),
        ("sahel", "Sahel"),
        ("shabnam", "Shabnam"),
        ("samim", "Samim"),
    ];
    for (prefix, family) in known_map {
        if lower.starts_with(prefix) {
            return Some(family.to_string());
        }
    }
    None
}

const MAX_FONT_SCAN_DEPTH: usize = 6;

fn scan_font_directory(dir: &Path, source: &str, map: &mut BTreeMap<String, DiscoveredFont>) {
    scan_font_directory_depth(dir, source, map, 0);
}

fn scan_font_directory_depth(
    dir: &Path,
    source: &str,
    map: &mut BTreeMap<String, DiscoveredFont>,
    depth: usize,
) {
    if depth > MAX_FONT_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Do not follow symlinks/junctions: a cyclic link must not recurse forever.
        if entry.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        if path.is_dir() {
            scan_font_directory_depth(&path, source, map, depth + 1);
            continue;
        }
        let is_font = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"));
        if !is_font {
            continue;
        }

        let faces = inspect_sfnt_file(&path);
        if !faces.is_empty() {
            for face in faces {
                // Prefer actual `cmap` glyph coverage over name heuristics whenever `cmap` was parsed.
                let persian_capable = face
                    .cmap_persian_capable
                    .unwrap_or_else(|| is_known_persian_font_family(&face.family));
                insert_discovered_font(map, face.family, persian_capable, source);
            }
        } else if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && let Some(inferred) = infer_family_from_filename(stem)
        {
            let persian_capable = is_known_persian_font_family(&inferred);
            insert_discovered_font(map, inferred, persian_capable, source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal valid SFNT (`.ttf` or `.otf`) binary in memory with both a `name`
    /// table (Unicode Platform 0 or Windows Platform 3) and a `cmap` Format 4 subtable.
    fn build_synthetic_sfnt(
        sfnt_tag: &[u8; 4],
        family: &str,
        platform_id: u16,
        include_persian_glyphs: bool,
    ) -> Vec<u8> {
        let utf16_bytes: Vec<u8> = family
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();

        // Build `name` table: header (6) + 1 record (12) + string bytes
        let mut name_tbl = Vec::new();
        name_tbl.extend_from_slice(&0u16.to_be_bytes()); // format
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // count
        name_tbl.extend_from_slice(&18u16.to_be_bytes()); // stringOffset
        name_tbl.extend_from_slice(&platform_id.to_be_bytes());
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // encodingID
        name_tbl.extend_from_slice(&0x0409u16.to_be_bytes()); // languageID
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // nameID = 1 (Family)
        name_tbl.extend_from_slice(&(utf16_bytes.len() as u16).to_be_bytes());
        name_tbl.extend_from_slice(&0u16.to_be_bytes()); // offset
        name_tbl.extend_from_slice(&utf16_bytes);

        // Build `cmap` table with Format 4 subtable
        let (start_code, end_code): (u16, u16) = if include_persian_glyphs {
            (0x0600, 0x06FF)
        } else {
            (0x0041, 0x007A)
        };
        let mut fmt4 = Vec::new();
        fmt4.extend_from_slice(&4u16.to_be_bytes()); // format 4
        fmt4.extend_from_slice(&32u16.to_be_bytes()); // length
        fmt4.extend_from_slice(&0u16.to_be_bytes()); // language
        fmt4.extend_from_slice(&4u16.to_be_bytes()); // segCountX2 = 2 segments * 2
        fmt4.extend_from_slice(&2u16.to_be_bytes()); // searchRange
        fmt4.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
        fmt4.extend_from_slice(&2u16.to_be_bytes()); // rangeShift
        // endCodes: [end_code, 0xFFFF]
        fmt4.extend_from_slice(&end_code.to_be_bytes());
        fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
        fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        // startCodes: [start_code, 0xFFFF]
        fmt4.extend_from_slice(&start_code.to_be_bytes());
        fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
        // idDelta: [1, 1] -> maps every codepoint in segment to non-zero glyph ID
        fmt4.extend_from_slice(&1u16.to_be_bytes());
        fmt4.extend_from_slice(&1u16.to_be_bytes());
        // idRangeOffset: [0, 0]
        fmt4.extend_from_slice(&0u16.to_be_bytes());
        fmt4.extend_from_slice(&0u16.to_be_bytes());

        let mut cmap_tbl = Vec::new();
        cmap_tbl.extend_from_slice(&0u16.to_be_bytes()); // version
        cmap_tbl.extend_from_slice(&1u16.to_be_bytes()); // numTables
        cmap_tbl.extend_from_slice(&3u16.to_be_bytes()); // platform 3 (Windows)
        cmap_tbl.extend_from_slice(&1u16.to_be_bytes()); // encoding 1 (Unicode BMP)
        cmap_tbl.extend_from_slice(&12u32.to_be_bytes()); // subtable offset
        cmap_tbl.extend_from_slice(&fmt4);

        // Assemble SFNT: header (12) + 2 table records (32) = 44 bytes
        let cmap_offset = 44u32;
        let name_offset = cmap_offset + cmap_tbl.len() as u32;
        let mut sfnt = Vec::new();
        sfnt.extend_from_slice(sfnt_tag);
        sfnt.extend_from_slice(&2u16.to_be_bytes()); // numTables
        sfnt.extend_from_slice(&32u16.to_be_bytes());
        sfnt.extend_from_slice(&1u16.to_be_bytes());
        sfnt.extend_from_slice(&0u16.to_be_bytes());
        // Table record: cmap
        sfnt.extend_from_slice(b"cmap");
        sfnt.extend_from_slice(&0u32.to_be_bytes());
        sfnt.extend_from_slice(&cmap_offset.to_be_bytes());
        sfnt.extend_from_slice(&(cmap_tbl.len() as u32).to_be_bytes());
        // Table record: name
        sfnt.extend_from_slice(b"name");
        sfnt.extend_from_slice(&0u32.to_be_bytes());
        sfnt.extend_from_slice(&name_offset.to_be_bytes());
        sfnt.extend_from_slice(&(name_tbl.len() as u32).to_be_bytes());
        sfnt.extend_from_slice(&cmap_tbl);
        sfnt.extend_from_slice(&name_tbl);
        sfnt
    }

    #[test]
    fn picks_best_available_persian_font_without_hardcoding() {
        let fonts = vec![
            DiscoveredFont {
                family: "Arial".into(),
                persian_capable: true,
                source: "system".into(),
                recommended: false,
            },
            DiscoveredFont {
                family: "Vazirmatn".into(),
                persian_capable: true,
                source: "system".into(),
                recommended: true,
            },
            DiscoveredFont {
                family: "Tahoma".into(),
                persian_capable: true,
                source: "system".into(),
                recommended: true,
            },
        ];
        assert_eq!(pick_best_persian_font(&fonts).as_deref(), Some("Vazirmatn"));

        let no_persian = vec![DiscoveredFont {
            family: "Courier".into(),
            persian_capable: false,
            source: "system".into(),
            recommended: false,
        }];
        assert_eq!(pick_best_persian_font(&no_persian), None);
    }

    #[test]
    fn recognizes_amiri_anjoman_scheherazade_and_rubik_in_fallback_registry_list() {
        for fam in [
            "Amiri",
            "Anjoman",
            "Scheherazade",
            "Scheherazade New",
            "Rubik",
        ] {
            assert!(
                is_known_persian_font_family(fam),
                "{fam} should be recognized as Persian-capable fallback family"
            );
        }
    }

    #[test]
    fn parses_otf_and_ttc_with_unicode_and_windows_names_and_real_cmap_coverage() {
        // 1. OTF (`OTTO`) with Unicode Platform 0 name and real Persian cmap coverage
        let otf_bytes = build_synthetic_sfnt(b"OTTO", "Anjoman", 0, true);
        let otf_faces = parse_sfnt_faces(&otf_bytes);
        assert_eq!(otf_faces.len(), 1);
        assert_eq!(otf_faces[0].family, "Anjoman");
        assert_eq!(otf_faces[0].cmap_persian_capable, Some(true));

        // 2. Real TTC (`ttcf`) containing two faces:
        //    Face 0: Persian-capable "Amiri" (Windows Platform 3)
        //    Face 1: Misleadingly named "FakeVazir" with ONLY Latin glyphs in cmap -> MUST be false!
        let face0 = build_synthetic_sfnt(&[0x00, 0x01, 0x00, 0x00], "Amiri", 3, true);
        let face1 = build_synthetic_sfnt(&[0x00, 0x01, 0x00, 0x00], "FakeVazir", 3, false);

        // Patch internal table offsets inside each SFNT to be relative to TTC start
        let header_len = 12 + 2 * 4; // ttcf + ver + numFonts + 2 offsets = 20 bytes
        let off0 = header_len as u32;
        let off1 = (header_len + face0.len()) as u32;

        let mut face0_shifted = face0;
        let mut face1_shifted = face1;
        for (face, delta) in [(&mut face0_shifted, off0), (&mut face1_shifted, off1)] {
            for t in 0..2 {
                let off_pos = 12 + t * 16 + 8;
                let orig = u32::from_be_bytes(face[off_pos..off_pos + 4].try_into().unwrap());
                face[off_pos..off_pos + 4].copy_from_slice(&(orig + delta).to_be_bytes());
            }
        }

        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        ttc.extend_from_slice(&2u32.to_be_bytes());
        ttc.extend_from_slice(&off0.to_be_bytes());
        ttc.extend_from_slice(&off1.to_be_bytes());
        ttc.extend_from_slice(&face0_shifted);
        ttc.extend_from_slice(&face1_shifted);

        let ttc_faces = parse_sfnt_faces(&ttc);
        assert_eq!(ttc_faces.len(), 2);
        assert_eq!(ttc_faces[0].family, "Amiri");
        assert_eq!(ttc_faces[0].cmap_persian_capable, Some(true));
        assert_eq!(ttc_faces[1].family, "FakeVazir");
        assert_eq!(
            ttc_faces[1].cmap_persian_capable,
            Some(false),
            "cmap glyph coverage MUST override misleading font name"
        );
    }

    #[test]
    fn parses_windows_registry_font_entries_including_ttc_and_extended_weights() {
        let reg_out = r#"
HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts
    Tahoma (TrueType)    REG_SZ    tahoma.ttf
    Tahoma Bold (TrueType)    REG_SZ    tahomabd.ttf
    Vazirmatn Thin (TrueType)    REG_SZ    Vazirmatn-Thin.ttf
    Segoe UI SemiBold Italic (TrueType)    REG_SZ    seguisbi.ttf
    Cambria & Cambria Math (TrueType)    REG_SZ    cambria.ttc
    Arabic Typesetting & Traditional Arabic (TrueType)    REG_SZ    arabtype.ttc
"#;
        let mut map = BTreeMap::new();
        parse_windows_reg_fonts(reg_out, &mut map);
        assert!(map.contains_key("tahoma"));
        assert!(map.contains_key("vazirmatn"));
        assert!(map.contains_key("segoe ui"));
        assert!(map.contains_key("cambria"));
        assert!(map.contains_key("cambria math"));
        assert!(map.contains_key("arabic typesetting"));
        assert!(map.contains_key("traditional arabic"));
        assert!(map["vazirmatn"].persian_capable);
        assert!(map["traditional arabic"].persian_capable);
    }

    #[test]
    fn extracts_real_ttf_family_name_and_cmap_coverage_from_installed_fonts() {
        // Real Persian-capable TTF on Linux host
        let persian_candidates = [
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf"),
        ];
        if let Some(font_path) = persian_candidates.into_iter().find(|p| p.is_file()) {
            let faces = inspect_sfnt_file(&font_path);
            assert!(!faces.is_empty(), "expected SFNT face from {:?}", font_path);
            assert_eq!(
                faces[0].cmap_persian_capable,
                Some(true),
                "expected real Persian cmap coverage in {:?}",
                font_path
            );
        }

        // Synthetic Latin-only SFNT -> cmap MUST classify as false on all hosts.
        let latin_bytes = build_synthetic_sfnt(&[0x00, 0x01, 0x00, 0x00], "LatinOnly", 3, false);
        let latin_faces = parse_sfnt_faces(&latin_bytes);
        assert_eq!(latin_faces.len(), 1);
        assert_eq!(latin_faces[0].cmap_persian_capable, Some(false));
    }
}
