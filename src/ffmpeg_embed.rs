use crate::config::AppConfig;
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const EMBEDDED_FFMPEG_ZST: &[u8] = include_bytes!("../assets/ffmpeg.exe.zst");
static EXTRACT_LOCK: Mutex<()> = Mutex::new(());

/// Returns the target extraction path for the bundled standalone ffmpeg.exe.
pub fn embedded_ffmpeg_target_path() -> Result<PathBuf, String> {
    let base = AppConfig::app_data_dir()
        .ok_or_else(|| "Unable to resolve local app data directory".to_string())?;
    Ok(base.join("bin").join("ffmpeg.exe"))
}

/// Returns the stamp string matching the currently embedded ffmpeg.exe binary.
pub fn expected_stamp() -> String {
    format!("{}:{}", env!("CARGO_PKG_VERSION"), EMBEDDED_FFMPEG_ZST.len())
}

fn stamp_path_for(exe_path: &Path) -> PathBuf {
    exe_path.with_file_name("ffmpeg.stamp")
}

fn is_extraction_up_to_date(exe_path: &Path, stamp_path: &Path, stamp: &str) -> bool {
    let Ok(meta) = std::fs::metadata(exe_path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }
    match std::fs::read_to_string(stamp_path) {
        Ok(existing) => existing.trim() == stamp,
        Err(_) => false,
    }
}

fn ensure_embedded_ffmpeg_at(
    target: &Path,
    compressed: &[u8],
    stamp: &str,
) -> Result<PathBuf, String> {
    let stamp_path = stamp_path_for(target);
    if is_extraction_up_to_date(target, &stamp_path, stamp) {
        return Ok(target.to_path_buf());
    }

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let tmp_path = target.with_extension("exe.tmp");
    let decompress_result = (|| -> Result<(), String> {
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(Cursor::new(compressed))
            .map_err(|e| format!("Failed to initialize zstd decoder: {e}"))?;
        let mut out = File::create(&tmp_path).map_err(|e| e.to_string())?;

        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!("Failed to decompress embedded ffmpeg: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(err) = decompress_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&tmp_path, target) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to finalize ffmpeg.exe: {err}"));
    }

    let stamp_tmp = stamp_path.with_extension("stamp.tmp");
    if let Err(err) = std::fs::write(&stamp_tmp, stamp)
        .and_then(|_| std::fs::rename(&stamp_tmp, &stamp_path))
    {
        let _ = std::fs::remove_file(&stamp_tmp);
        return Err(format!("Failed to write ffmpeg.stamp: {err}"));
    }

    Ok(target.to_path_buf())
}

/// Decompresses the bundled zstd-compressed ffmpeg.exe on demand if missing, empty, or outdated.
pub fn ensure_embedded_ffmpeg() -> Result<PathBuf, String> {
    let _guard = EXTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let target = embedded_ffmpeg_target_path()?;
    let stamp = expected_stamp();
    ensure_embedded_ffmpeg_at(&target, EMBEDDED_FFMPEG_ZST, &stamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    // Valid RFC 8878 zstd frame with single raw block containing b"MZ\x90\x00".
    const SAMPLE_ZST: &[u8] = &[
        0x28, 0xB5, 0x2F, 0xFD, // zstd magic
        0x20, 0x04, // FHD: single segment, 1-byte FCS = 4
        0x21, 0x00, 0x00, // Block header: last=1, raw=0, size=4
        b'M', b'Z', 0x90, 0x00,
    ];

    fn make_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ydl_ffmpeg_test_{name}_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stamp_extracts_skips_and_reextracts_on_version_or_missing_or_empty() {
        let dir = make_temp_dir("stamp");
        let exe = dir.join("ffmpeg.exe");
        let stamp_file = stamp_path_for(&exe);

        // 1. Fresh directory -> extracts exe and writes stamp.
        let out = ensure_embedded_ffmpeg_at(&exe, SAMPLE_ZST, "0.1.0:13").unwrap();
        assert_eq!(out, exe);
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ\x90\x00");
        assert_eq!(std::fs::read_to_string(&stamp_file).unwrap(), "0.1.0:13");
        assert!(is_extraction_up_to_date(&exe, &stamp_file, "0.1.0:13"));

        // 2. Same stamp + non-empty exe -> skips extraction (verify sentinel content preserved).
        std::fs::write(&exe, b"SENTINEL").unwrap();
        ensure_embedded_ffmpeg_at(&exe, SAMPLE_ZST, "0.1.0:13").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"SENTINEL");

        // 3. Updated stamp -> re-extracts and updates stamp.
        ensure_embedded_ffmpeg_at(&exe, SAMPLE_ZST, "0.2.0:13").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ\x90\x00");
        assert_eq!(std::fs::read_to_string(&stamp_file).unwrap(), "0.2.0:13");

        // 4. Empty exe -> treated as invalid and re-extracted even if stamp matches.
        std::fs::write(&exe, b"").unwrap();
        assert!(!is_extraction_up_to_date(&exe, &stamp_file, "0.2.0:13"));
        ensure_embedded_ffmpeg_at(&exe, SAMPLE_ZST, "0.2.0:13").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ\x90\x00");

        // 5. Missing exe -> re-extracted even if stamp remains.
        std::fs::remove_file(&exe).unwrap();
        assert!(!is_extraction_up_to_date(&exe, &stamp_file, "0.2.0:13"));
        ensure_embedded_ffmpeg_at(&exe, SAMPLE_ZST, "0.2.0:13").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ\x90\x00");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expected_stamp_contains_version_and_size() {
        let s = expected_stamp();
        let expected_prefix = format!("{}:", env!("CARGO_PKG_VERSION"));
        assert!(s.starts_with(&expected_prefix));
        assert!(s.ends_with(&EMBEDDED_FFMPEG_ZST.len().to_string()));
    }
}
