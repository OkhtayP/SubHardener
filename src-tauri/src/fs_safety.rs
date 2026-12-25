use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MIN_REQUIRED_FREE_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB safety floor
const SAFETY_HEADROOM_BYTES: u64 = 32 * 1024 * 1024; // 32 MiB muxing overhead
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Rejects paths with NUL bytes, control line breaks, or empty strings.
pub fn validate_path_safety(path: &Path, label: &str) -> Result<(), String> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(format!("مسیر {label} خالی است."));
    }
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(format!("مسیر {label} شامل کاراکترهای غیرمجاز است."));
    }
    Ok(())
}

/// Validates input and output paths without touching the filesystem.
pub fn validate_conversion_paths(input: &Path, output: &Path) -> Result<(), String> {
    validate_path_safety(input, "ورودی")?;
    validate_path_safety(output, "خروجی")?;

    if !input.is_file() {
        return Err("فایل ورودی وجود ندارد.".to_string());
    }
    if let Some(ext) = output.extension().and_then(|v| v.to_str()) {
        let ext = ext.to_ascii_lowercase();
        if !["mp4", "m4v", "mkv"].contains(&ext.as_str()) {
            return Err("فرمت خروجی در این نسخه باید MP4، M4V یا MKV باشد.".to_string());
        }
    } else {
        return Err("فایل خروجی باید پسوند داشته باشد.".to_string());
    }

    if output.exists() {
        return Err(
            "فایل خروجی از قبل وجود دارد؛ مسیر دیگری انتخاب کن تا فایل قبلی ناخواسته بازنویسی نشود."
                .to_string(),
        );
    }

    let parent = output_parent_dir(output);
    if !parent.is_dir() {
        return Err("پوشه مقصد وجود ندارد.".to_string());
    }

    let input_canonical = input
        .canonicalize()
        .map_err(|e| format!("مسیر ورودی معتبر نیست: {e}"))?;
    let output_parent = parent
        .canonicalize()
        .map_err(|e| format!("مسیر پوشه خروجی معتبر نیست: {e}"))?;
    let output_name = output.file_name().ok_or("نام فایل خروجی معتبر نیست.")?;
    let output_candidate = output_parent.join(output_name);

    if paths_refer_to_same_file(&input_canonical, &output_candidate) {
        return Err("فایل اصلی و فایل خروجی نمی‌توانند یکسان باشند.".to_string());
    }
    Ok(())
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a == b
            || a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub fn output_parent_dir(output: &Path) -> &Path {
    output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Estimates minimum free space required on the destination volume.
pub fn estimate_required_disk_bytes(input_size_bytes: Option<u64>) -> u64 {
    match input_size_bytes {
        Some(size) if size > 0 => {
            let scaled = size
                .saturating_add(size / 5)
                .saturating_add(SAFETY_HEADROOM_BYTES);
            scaled.max(MIN_REQUIRED_FREE_BYTES)
        }
        _ => MIN_REQUIRED_FREE_BYTES,
    }
}

/// Pure threshold check so disk-space validation can be deterministically unit-tested.
pub fn validate_available_space(available_bytes: u64, required_bytes: u64) -> Result<(), String> {
    if available_bytes < required_bytes {
        let avail_mb = available_bytes / (1024 * 1024);
        let req_mb = required_bytes.div_ceil(1024 * 1024);
        return Err(format!(
            "فضای آزاد دیسک در مسیر مقصد کافی نیست (موجود: {avail_mb} مگابایت، حداقل موردنیاز تخمینی: {req_mb} مگابایت)."
        ));
    }
    Ok(())
}

/// Checks real free disk space on the destination directory's filesystem.
pub fn check_destination_disk_space(
    output: &Path,
    input_size_bytes: Option<u64>,
) -> Result<u64, String> {
    let parent = output_parent_dir(output);
    let available = fs4::available_space(parent)
        .map_err(|e| format!("بررسی فضای آزاد دیسک مقصد ممکن نشد: {e}"))?;
    let required = estimate_required_disk_bytes(input_size_bytes);
    validate_available_space(available, required)?;
    Ok(available)
}

/// Performs an OS-level atomic rename that NEVER replaces an existing destination file.
///
/// - On Linux: uses `renameat2(AT_FDCWD, src, AT_FDCWD, dst, RENAME_NOREPLACE)`.
/// - On Windows: uses `MoveFileExW(src, dst, 0)` (explicitly without `MOVEFILE_REPLACE_EXISTING`).
/// - On other platforms: returns `ErrorKind::Unsupported` so the caller fails safely rather
///   than falling back to a racy `exists()` + `rename()`.
fn atomic_rename_noreplace(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        const AT_FDCWD: i32 = -100;
        const RENAME_NOREPLACE: u32 = 1;

        unsafe extern "C" {
            fn renameat2(
                olddirfd: i32,
                oldpath: *const std::ffi::c_char,
                newdirfd: i32,
                newpath: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }

        let c_src = CString::new(src.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "NUL byte in source path"))?;
        let c_dst = CString::new(dst.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "NUL byte in destination path"))?;

        // SAFETY: `c_src` and `c_dst` are valid NUL-terminated strings for the duration of the call.
        let rc = unsafe {
            renameat2(
                AT_FDCWD,
                c_src.as_ptr(),
                AT_FDCWD,
                c_dst.as_ptr(),
                RENAME_NOREPLACE,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        unsafe extern "system" {
            fn MoveFileExW(
                lp_existing_file_name: *const u16,
                lp_new_file_name: *const u16,
                dw_flags: u32,
            ) -> i32;
        }

        let wide_src: Vec<u16> = src
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let wide_dst: Vec<u16> = dst
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: Both pointers reference valid NUL-terminated UTF-16 buffers.
        // Flags = 0 intentionally omits MOVEFILE_REPLACE_EXISTING so Windows fails with
        // ERROR_ALREADY_EXISTS / ERROR_FILE_EXISTS instead of overwriting an existing file.
        let ok = unsafe { MoveFileExW(wide_src.as_ptr(), wide_dst.as_ptr(), 0) };
        if ok != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (src, dst);
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "atomic no-replace rename is not supported on this platform",
        ))
    }
}

/// Owns a unique temporary output file inside the destination directory.
///
/// Guarantees:
/// - Never writes directly to `final_path`.
/// - Never deletes `final_path` on error, cancel, or drop.
/// - On `commit()`, publishes atomically without EVER overwriting an existing `final_path`
///   (no TOCTOU `exists()` + `rename()` fallback).
/// - If the destination filesystem supports neither `hard_link` nor atomic no-replace rename,
///   fails safely while keeping any existing destination intact and removing the temp file.
#[derive(Debug)]
pub struct AtomicOutput {
    temp_path: PathBuf,
    final_path: PathBuf,
    committed: bool,
}

impl AtomicOutput {
    pub fn reserve(final_path: &Path) -> Result<Self, String> {
        let parent = output_parent_dir(final_path);
        let ext = final_path
            .extension()
            .and_then(|v| v.to_str())
            .filter(|s| !s.is_empty())
            .ok_or("فایل خروجی باید پسوند معتبر داشته باشد.")?;

        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        for attempt in 0..32u32 {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let temp_name = format!(".subhardener-tmp-{pid}-{nanos}-{seq}-{attempt}.{ext}");
            let temp_path = parent.join(temp_name);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
            {
                Ok(_) => {
                    return Ok(Self {
                        temp_path,
                        final_path: final_path.to_path_buf(),
                        committed: false,
                    });
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(format!(
                        "ایجاد فایل موقت در پوشه مقصد ممکن نشد (دسترسی نوشتن را بررسی کن): {err}"
                    ));
                }
            }
        }

        Err("ساخت نام یکتا برای فایل موقت در پوشه مقصد ناموفق بود.".to_string())
    }

    pub fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    /// Atomically publishes the completed temp file to `final_path` without ever
    /// overwriting an existing file at `final_path`.
    pub fn commit(self) -> Result<PathBuf, String> {
        self.commit_with_ops(|src, dst| fs::hard_link(src, dst), atomic_rename_noreplace)
    }

    /// Internal testable commit pipeline allowing deterministic simulation of
    /// hard-link unavailability and filesystem no-replace failures.
    pub fn commit_with_ops<HL, NR>(
        mut self,
        hard_link_op: HL,
        noreplace_rename_op: NR,
    ) -> Result<PathBuf, String>
    where
        HL: FnOnce(&Path, &Path) -> io::Result<()>,
        NR: FnOnce(&Path, &Path) -> io::Result<()>,
    {
        if !self.temp_path.is_file() {
            return Err("فایل موقت خروجی برای نهایی‌سازی پیدا نشد.".to_string());
        }

        // Primary atomic no-replace path: hard_link fails with AlreadyExists on NTFS and POSIX.
        match hard_link_op(&self.temp_path, &self.final_path) {
            Ok(()) => {
                self.committed = true;
                let _ = fs::remove_file(&self.temp_path);
                return Ok(self.final_path.clone());
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                return Err(
                    "فایل مقصد در حین پردازش ایجاد شده است؛ برای جلوگیری از بازنویسی، فایل موجود حفظ شد و فایل موقت پاک می‌شود."
                        .to_string(),
                );
            }
            Err(_) => {
                // Hard links may be unavailable (e.g., FAT32/exFAT/FUSE).
                // Use OS-level atomic no-replace rename — NEVER racy `exists()` + `rename()`.
            }
        }

        match noreplace_rename_op(&self.temp_path, &self.final_path) {
            Ok(()) => {
                self.committed = true;
                Ok(self.final_path.clone())
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Err(
                "فایل مقصد از قبل وجود دارد؛ برای جلوگیری از بازنویسی، فایل موجود حفظ شد و فایل موقت پاک می‌شود."
                    .to_string(),
            ),
            Err(err) => Err(format!(
                "فایل‌سیستم مقصد از انتشار اتمیک بدون بازنویسی پشتیبانی نکرد؛ برای حفظ امنیت فایل‌های موجود عملیات متوقف شد ({err})."
            )),
        }
    }
}

impl Drop for AtomicOutput {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temp_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Barrier};

    fn make_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "subhardener-fs-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_output_never_overwrites_existing_file_on_commit() {
        let dir = make_test_dir("no-overwrite");
        let final_path = dir.join("existing.mp4");
        fs::write(&final_path, b"ORIGINAL_USER_DATA").unwrap();

        let atomic = AtomicOutput::reserve(&final_path).unwrap();
        let temp_path = atomic.temp_path().to_path_buf();
        fs::write(&temp_path, b"NEW_ENCODED_DATA").unwrap();

        let err = atomic
            .commit()
            .expect_err("commit must fail when destination already exists");
        assert!(err.contains("بازنویسی"));

        // Existing user file MUST remain untouched.
        assert_eq!(fs::read(&final_path).unwrap(), b"ORIGINAL_USER_DATA");
        // Temp file MUST be cleaned up automatically on drop.
        assert!(!temp_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_output_noreplace_fallback_works_when_hard_link_unavailable() {
        let dir = make_test_dir("noreplace-fallback");
        let final_ok = dir.join("published.mp4");

        // 1. Hard link unavailable, destination absent -> atomic renameat2(RENAME_NOREPLACE) succeeds.
        let atomic = AtomicOutput::reserve(&final_ok).unwrap();
        let temp_path = atomic.temp_path().to_path_buf();
        fs::write(&temp_path, b"FALLBACK_OK").unwrap();

        let published = atomic
            .commit_with_ops(
                |_, _| Err(io::Error::new(ErrorKind::Unsupported, "no hard_link")),
                atomic_rename_noreplace,
            )
            .expect("atomic no-replace fallback must succeed when destination is absent");
        assert_eq!(published, final_ok);
        assert_eq!(fs::read(&final_ok).unwrap(), b"FALLBACK_OK");
        assert!(!temp_path.exists());

        // 2. Hard link unavailable, destination ALREADY EXISTS -> atomic no-replace MUST fail & preserve!
        let atomic2 = AtomicOutput::reserve(&final_ok).unwrap();
        let temp_path2 = atomic2.temp_path().to_path_buf();
        fs::write(&temp_path2, b"MUST_NOT_OVERWRITE").unwrap();

        let err = atomic2
            .commit_with_ops(
                |_, _| Err(io::Error::new(ErrorKind::Unsupported, "no hard_link")),
                atomic_rename_noreplace,
            )
            .expect_err("atomic no-replace fallback must reject existing destination");
        assert!(err.contains("بازنویسی"));
        assert_eq!(fs::read(&final_ok).unwrap(), b"FALLBACK_OK");
        assert!(!temp_path2.exists(), "temp file must be cleaned up on drop");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_output_fails_safely_when_neither_hard_link_nor_noreplace_supported() {
        let dir = make_test_dir("unsupported-fs");
        let final_path = dir.join("protected.mp4");
        fs::write(&final_path, b"EXISTING_SAFE").unwrap();

        let atomic = AtomicOutput::reserve(&final_path).unwrap();
        let temp_path = atomic.temp_path().to_path_buf();
        fs::write(&temp_path, b"NEW_DATA").unwrap();

        let err = atomic
            .commit_with_ops(
                |_, _| Err(io::Error::new(ErrorKind::Unsupported, "no hard_link")),
                |_, _| Err(io::Error::new(ErrorKind::Unsupported, "no renameat2")),
            )
            .expect_err("must fail safely when filesystem cannot guarantee no-replace");
        assert!(err.contains("اتمیک") || err.contains("بازنویسی"));
        assert_eq!(fs::read(&final_path).unwrap(), b"EXISTING_SAFE");
        assert!(!temp_path.exists(), "temp file must be cleaned up on drop");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_output_concurrent_destination_creation_race_never_overwrites() {
        let dir = make_test_dir("concurrent-race");
        for iter in 0..10 {
            let final_path = dir.join(format!("race_{iter}.mp4"));
            let atomic = AtomicOutput::reserve(&final_path).unwrap();
            let temp_path = atomic.temp_path().to_path_buf();
            fs::write(&temp_path, b"ATOMIC_WINNER").unwrap();

            let barrier = Arc::new(Barrier::new(2));
            let b2 = Arc::clone(&barrier);
            let fp2 = final_path.clone();

            let racer = std::thread::spawn(move || {
                b2.wait();
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&fp2)
                    .and_then(|mut f| f.write_all(b"RACER_WINNER"))
            });

            barrier.wait();
            let commit_res = atomic.commit();
            let racer_res = racer.join().unwrap();

            // Exactly one writer must win; the winner's payload must be intact, never corrupted.
            match (commit_res.is_ok(), racer_res.is_ok()) {
                (true, false) => {
                    assert_eq!(fs::read(&final_path).unwrap(), b"ATOMIC_WINNER");
                }
                (false, true) => {
                    assert_eq!(fs::read(&final_path).unwrap(), b"RACER_WINNER");
                }
                other => panic!("unexpected race outcome (commit, racer) = {other:?}"),
            }
            assert!(!temp_path.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_output_drop_cleans_temp_without_touching_final() {
        let dir = make_test_dir("drop-cleanup");
        let final_path = dir.join("protected.mp4");
        fs::write(&final_path, b"KEEP_ME").unwrap();

        let temp_path = {
            let atomic = AtomicOutput::reserve(&final_path).unwrap();
            let p = atomic.temp_path().to_path_buf();
            fs::write(&p, b"PARTIAL_DATA").unwrap();
            p
        };

        assert!(!temp_path.exists());
        assert_eq!(fs::read(&final_path).unwrap(), b"KEEP_ME");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_output_commit_moves_temp_to_final_and_removes_temp() {
        let dir = make_test_dir("commit-ok");
        let final_path = dir.join("فیلم خروجی [1080p].mp4");

        let atomic = AtomicOutput::reserve(&final_path).unwrap();
        let temp_path = atomic.temp_path().to_path_buf();
        {
            let mut f = OpenOptions::new().write(true).open(&temp_path).unwrap();
            f.write_all(b"VALID_MP4_PAYLOAD").unwrap();
        }

        let published = atomic.commit().unwrap();
        assert_eq!(published, final_path);
        assert_eq!(fs::read(&final_path).unwrap(), b"VALID_MP4_PAYLOAD");
        assert!(!temp_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_paths_rejects_existing_output_and_same_file() {
        let dir = make_test_dir("validate");
        let input = dir.join("input.mkv");
        let existing_out = dir.join("out.mp4");
        fs::write(&input, b"video").unwrap();
        fs::write(&existing_out, b"old").unwrap();

        assert!(validate_conversion_paths(&input, &existing_out).is_err());
        assert!(validate_conversion_paths(&input, &input).is_err());
        assert!(validate_conversion_paths(&input, &dir.join("new.mp4")).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_paths_rejects_control_characters() {
        assert!(validate_path_safety(Path::new("bad\npath.mp4"), "خروجی").is_err());
        assert!(validate_path_safety(Path::new("bad\0path.mp4"), "خروجی").is_err());
        assert!(validate_path_safety(Path::new("   "), "ورودی").is_err());
    }

    #[test]
    fn disk_space_threshold_detects_insufficient_space() {
        let req = estimate_required_disk_bytes(Some(100 * 1024 * 1024));
        assert!(req >= 120 * 1024 * 1024);
        assert!(validate_available_space(50 * 1024 * 1024, req).is_err());
        assert!(validate_available_space(req, req).is_ok());
        assert!(validate_available_space(req + 1024, req).is_ok());
    }

    #[test]
    fn real_disk_space_check_succeeds_on_temp_dir() {
        let dir = make_test_dir("disk-real");
        let out = dir.join("video.mp4");
        let avail = check_destination_disk_space(&out, Some(1024)).unwrap();
        assert!(avail >= MIN_REQUIRED_FREE_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }
}
