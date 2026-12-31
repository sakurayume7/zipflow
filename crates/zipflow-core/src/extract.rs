use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use sevenz_rust2::Password;
use zip::ZipArchive;

use crate::encoding::recover_zip_names;
use crate::error::{Error, Result};
use crate::format::{detect_format, open_tar_reader, ArchiveFormat};
use crate::security::{check_bomb, safe_join, SecurityLimits};

#[derive(Debug, Clone, Default)]
pub struct ExtractOptions {
    pub limits: SecurityLimits,
    pub overwrite: bool,
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current: String,
}

#[derive(Debug, Clone)]
pub struct ExtractReport {
    pub dest: PathBuf,
    pub files: usize,
    pub total_bytes: u64,
}

type ProgressFn<'a> = Option<&'a dyn Fn(Progress)>;

/// Extract all entries with Zip Slip and decompression-bomb protection.
pub fn extract_archive(
    archive_path: &Path,
    dest_dir: &Path,
    options: &ExtractOptions,
    on_progress: ProgressFn<'_>,
) -> Result<ExtractReport> {
    let format = detect_format(archive_path)?;
    if !format.can_read() {
        return Err(Error::UnsupportedFormat(format.label().into()));
    }
    fs::create_dir_all(dest_dir)?;

    let info = crate::list::list_archive(archive_path)?;
    let total_bytes = info.total_uncompressed;
    let mut report = ExtractReport {
        dest: dest_dir.to_path_buf(),
        files: 0,
        total_bytes: 0,
    };

    match format {
        ArchiveFormat::Zip => {
            let file = File::open(archive_path)?;
            let mut archive = ZipArchive::new(file)?;
            let displayed: Vec<String> = (0..archive.len())
                .map(|i| archive.by_index(i).map(|f| f.name().to_owned()))
                .collect::<std::result::Result<_, _>>()?;
            let names = recover_zip_names(&displayed);
            for (idx, name) in names.iter().enumerate() {
                let mut f = archive.by_index(idx)?;
                let target = safe_join(dest_dir, name)?;
                if f.is_dir() {
                    fs::create_dir_all(&target)?;
                    continue;
                }
                if f.encrypted() {
                    return Err(Error::Encrypted);
                }
                check_bomb(
                    f.compressed_size(),
                    f.size(),
                    report.total_bytes,
                    idx,
                    &options.limits,
                )?;
                write_entry(&mut f, &target, options.overwrite, &mut report, total_bytes, name, on_progress)?;
            }
        }
        ArchiveFormat::SevenZip => {
            let mut reader = sevenz_rust2::ArchiveReader::open(archive_path, Password::from(""))?;
            let mut idx = 0usize;
            let result = reader.for_each_entries(|entry, data| {
                let name = entry.name().replace('\\', "/");
                let target = match safe_join(dest_dir, &name) {
                    Ok(p) => p,
                    Err(e) => return Err(sevenz_rust2::Error::Other(e.to_string().into())),
                };
                if entry.is_directory() {
                    fs::create_dir_all(&target)?;
                    idx += 1;
                    return Ok(true);
                }
                if let Err(e) = check_bomb(
                    entry.compressed_size,
                    entry.size(),
                    report.total_bytes,
                    idx,
                    &options.limits,
                ) {
                    return Err(sevenz_rust2::Error::Other(e.to_string().into()));
                }
                if let Err(e) = write_entry(
                    data,
                    &target,
                    options.overwrite,
                    &mut report,
                    total_bytes,
                    &name,
                    on_progress,
                ) {
                    return Err(sevenz_rust2::Error::Other(e.to_string().into()));
                }
                idx += 1;
                Ok(true)
            });
            // IO errors from write_entry are wrapped in sevenz_rust2::Error::Other;
            // surface them cleanly rather than as an opaque 7z error.
            if let Err(e) = result {
                return Err(Error::Other(e.to_string()));
            }
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            let file = File::open(archive_path)?;
            let reader = open_tar_reader(format, file)?;
            let mut archive = tar::Archive::new(reader);
            for (idx, item) in archive.entries()?.enumerate() {
                let mut e = item?;
                let name = e.path()?.to_string_lossy().replace('\\', "/");
                let target = safe_join(dest_dir, &name)?;
                if e.header().entry_type().is_dir() {
                    fs::create_dir_all(&target)?;
                    continue;
                }
                check_bomb(
                    e.size(),
                    e.size(),
                    report.total_bytes,
                    idx,
                    &options.limits,
                )?;
                write_entry(&mut e, &target, options.overwrite, &mut report, total_bytes, &name, on_progress)?;
            }
        }
        other => return Err(Error::UnsupportedFormat(other.label().into())),
    }

    Ok(report)
}

fn write_entry<R: Read + ?Sized>(
    reader: &mut R,
    target: &Path,
    overwrite: bool,
    report: &mut ExtractReport,
    total_bytes: u64,
    name: &str,
    on_progress: ProgressFn<'_>,
) -> Result<()> {
    if !overwrite && target.exists() {
        return Err(Error::Other(format!("目标文件已存在: {}", target.display())));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if target.symlink_metadata().is_ok() {
        fs::remove_file(target)?;
    }
    let file = File::create(target)?;
    let mut writer = BufWriter::new(file);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        report.total_bytes += n as u64;
        if let Some(cb) = on_progress {
            cb(Progress {
                done_bytes: report.total_bytes,
                total_bytes,
                current: name.to_string(),
            });
        }
    }
    writer.flush()?;
    report.files += 1;
    Ok(())
}
