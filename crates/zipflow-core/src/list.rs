use std::fs::File;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::encoding::recover_zip_names;
use crate::error::{Error, Result};
use crate::format::{detect_format, open_tar_reader, ArchiveFormat};

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Normalized display path inside the archive (forward slashes).
    pub path: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
    pub encrypted: bool,
}

#[derive(Debug, Clone)]
pub struct ArchiveInfo {
    pub path: PathBuf,
    pub format: ArchiveFormat,
    pub entries: Vec<ArchiveEntry>,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
    pub archive_size: u64,
}

impl ArchiveInfo {
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dir).count()
    }
}

/// Read archive metadata and entry listing without extracting.
pub fn list_archive(path: &Path) -> Result<ArchiveInfo> {
    let format = detect_format(path)?;
    if !format.can_read() {
        return Err(Error::UnsupportedFormat(format!(
            "暂不支持读取 {} 格式（可尝试转成 ZIP / 7z / tar.gz）",
            format.label()
        )));
    }
    let archive_size = std::fs::metadata(path)?.len();
    let mut entries = match format {
        ArchiveFormat::Zip => list_zip(path)?,
        ArchiveFormat::SevenZip => list_seven_zip(path)?,
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => list_tar(path, format)?,
        other => return Err(Error::UnsupportedFormat(other.label().into())),
    };
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let total_uncompressed = entries.iter().map(|e| e.size).sum();
    let total_compressed = entries.iter().map(|e| e.compressed_size).sum();
    Ok(ArchiveInfo {
        path: path.to_path_buf(),
        format,
        entries,
        total_uncompressed,
        total_compressed,
        archive_size,
    })
}

fn list_zip(path: &Path) -> Result<Vec<ArchiveEntry>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let displayed: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).map(|f| f.name().to_owned()))
        .collect::<std::result::Result<_, _>>()?;
    let names = recover_zip_names(&displayed);

    let mut entries = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let f = archive.by_index(i)?;
        entries.push(ArchiveEntry {
            path: name.replace('\\', "/"),
            size: f.size(),
            compressed_size: f.compressed_size(),
            is_dir: f.is_dir(),
            encrypted: f.encrypted(),
        });
    }
    Ok(entries)
}

fn list_seven_zip(path: &Path) -> Result<Vec<ArchiveEntry>> {
    let archive = sevenz_rust2::Archive::open(path)?;
    let mut entries = Vec::with_capacity(archive.files.len());
    for (i, e) in archive.files.iter().enumerate() {
        if e.is_anti_item {
            continue;
        }
        entries.push(ArchiveEntry {
            path: e.name().replace('\\', "/"),
            size: e.size(),
            compressed_size: e.compressed_size,
            is_dir: e.is_directory(),
            encrypted: archive.is_file_encrypted(i),
        });
    }
    Ok(entries)
}

fn list_tar(path: &Path, format: ArchiveFormat) -> Result<Vec<ArchiveEntry>> {
    let file = File::open(path)?;
    let reader = open_tar_reader(format, file)?;
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();
    for item in archive.entries()? {
        let e = item?;
        let name = e.path()?.to_string_lossy().replace('\\', "/");
        let is_dir = e.header().entry_type().is_dir();
        entries.push(ArchiveEntry {
            path: name,
            size: e.size(),
            compressed_size: e.size(),
            is_dir,
            encrypted: false,
        });
    }
    Ok(entries)
}
