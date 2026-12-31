use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Guardrails against Zip Slip / Tar Slip and decompression bombs.
#[derive(Debug, Clone)]
pub struct SecurityLimits {
    /// Maximum total bytes written across all entries (default 10 GiB).
    pub max_total_uncompressed: u64,
    /// Maximum bytes for a single entry (default 2 GiB).
    pub max_single_file: u64,
    /// Maximum number of entries (default 100_000).
    pub max_entries: usize,
    /// Maximum ratio of uncompressed / compressed bytes (default 500x).
    pub max_compression_ratio: f64,
    /// Maximum directory nesting inside the archive (default 32).
    pub max_depth: usize,
}

impl Default for SecurityLimits {
    fn default() -> Self {
        Self {
            max_total_uncompressed: 10 * 1024 * 1024 * 1024,
            max_single_file: 2 * 1024 * 1024 * 1024,
            max_entries: 100_000,
            max_compression_ratio: 500.0,
            max_depth: 32,
        }
    }
}

/// Validate an untrusted archive entry name and join it onto `dest`.
///
/// Rejects absolute paths, drive letters, UNC paths, `..` traversal, NUL bytes,
/// Windows reserved device names, and paths escaping `dest` through symlinks.
pub fn safe_join(dest: &Path, entry_name: &str) -> Result<PathBuf> {
    if entry_name.is_empty() {
        return Err(Error::Security("空的归档条目名".into()));
    }
    if entry_name.contains('\0') || entry_name.chars().any(|c| c.is_control()) {
        return Err(Error::Security(format!("条目名包含非法控制字符: {entry_name}")));
    }

    let normalized = entry_name.replace('\\', "/");
    if normalized.starts_with('/') || normalized.starts_with("//") {
        return Err(Error::Security(format!("拒绝绝对路径: {entry_name}")));
    }

    let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(Error::Security(format!("无效条目名: {entry_name}")));
    }

    // Reject Windows drive prefix / UNC encoded in first segment.
    if let Some(first) = parts.first() {
        if first.len() >= 2 && first.as_bytes()[1] == b':' {
            return Err(Error::Security(format!("拒绝盘符路径: {entry_name}")));
        }
    }

    for part in &parts {
        if *part == ".." {
            return Err(Error::Security(format!("检测到路径穿越 (..): {entry_name}")));
        }
        if is_windows_reserved_name(part) {
            return Err(Error::Security(format!("拒绝 Windows 保留设备名: {entry_name}")));
        }
    }

    if parts.len() > 64 {
        return Err(Error::Security(format!("条目路径层级过深: {entry_name}")));
    }

    let mut out = dest.to_path_buf();
    for part in parts {
        // Ensure no existing ancestor is a symlink / reparse point.
        if let Ok(meta) = out.symlink_metadata() {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(Error::Security(format!("目标父路径不是普通目录: {}", out.display())));
            }
        }
        out.push(part);
    }

    let dest_norm = if dest.exists() {
        std::fs::canonicalize(dest)?
    } else {
        normalize_path(dest)
    };
    let out_norm = if out.exists() {
        std::fs::canonicalize(&out)?
    } else {
        normalize_path(&out)
    };
    if !path_key(&out_norm).starts_with(&path_key(&dest_norm)) {
        return Err(Error::Security(format!("条目逃逸目标目录: {entry_name}")));
    }
    Ok(out)
}

/// Compare paths consistently on Windows: strip `\\?\` verbatim prefix and
/// normalize separators / case.
fn path_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    s.to_lowercase()
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn is_windows_reserved_name(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

/// Reject obvious decompression-bomb ratios and size limits.
pub fn check_bomb(
    compressed_bytes: u64,
    uncompressed_bytes: u64,
    total_so_far: u64,
    entry_count: usize,
    limits: &SecurityLimits,
) -> Result<()> {
    if entry_count > limits.max_entries {
        return Err(Error::Security(format!(
            "条目数量超过限制 ({})",
            limits.max_entries
        )));
    }
    if uncompressed_bytes > limits.max_single_file {
        return Err(Error::Security(format!(
            "单文件超过限制 ({} bytes)",
            limits.max_single_file
        )));
    }
    if total_so_far.saturating_add(uncompressed_bytes) > limits.max_total_uncompressed {
        return Err(Error::Security(format!(
            "解压总大小超过限制 ({} bytes)",
            limits.max_total_uncompressed
        )));
    }
    if compressed_bytes > 0 && uncompressed_bytes > 1024 * 1024 {
        let ratio = uncompressed_bytes as f64 / compressed_bytes as f64;
        if ratio > limits.max_compression_ratio {
            return Err(Error::Security(format!(
                "压缩比异常 ({ratio:.0}x)，疑似压缩炸弹"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zip_slip() {
        let base = std::env::temp_dir().join("zipflow_safe_join_test");
        assert!(safe_join(&base, "../evil.txt").is_err());
        assert!(safe_join(&base, "a/../../evil.txt").is_err());
        assert!(safe_join(&base, "/etc/passwd").is_err());
        assert!(safe_join(&base, "C:/Windows/system32.dll").is_err());
        assert!(safe_join(&base, "a/CON.txt").is_err());
        assert!(safe_join(&base, "ok/中文.txt").is_ok());
    }
}
