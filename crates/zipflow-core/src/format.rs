use std::path::Path;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    SevenZip,
    Tar,
    TarGz,
    TarZst,
    TarXz,
    TarBz2,
    Gzip,
    Zstd,
}

impl ArchiveFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZip => "7Z",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarZst => "TAR.ZST",
            Self::TarXz => "TAR.XZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::Gzip => "GZ",
            Self::Zstd => "ZST",
        }
    }

    /// Whether ZipFlow can read this format.
    pub fn can_read(self) -> bool {
        matches!(
            self,
            Self::Zip | Self::SevenZip | Self::Tar | Self::TarGz | Self::TarZst
        )
    }

    /// Whether ZipFlow can create this format.
    pub fn can_write(self) -> bool {
        matches!(
            self,
            Self::Zip | Self::SevenZip | Self::Tar | Self::TarGz | Self::TarZst
        )
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "zip" | "apk" | "jar" | "docx" | "xlsx" | "pptx" | "epub" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "tar" => Some(Self::Tar),
            "gz" | "tgz" | "tar.gz" => Some(Self::TarGz),
            "zst" | "tzst" | "tar.zst" => Some(Self::TarZst),
            "xz" | "txz" | "tar.xz" => Some(Self::TarXz),
            "bz2" | "tbz2" | "tar.bz2" => Some(Self::TarBz2),
            _ => None,
        }
    }

    pub fn default_extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarZst => "tar.zst",
            Self::TarXz => "tar.xz",
            Self::TarBz2 => "tar.bz2",
            Self::Gzip => "gz",
            Self::Zstd => "zst",
        }
    }
}

/// Detect archive format from file extension, verified by magic bytes when available.
pub fn detect_format(path: &Path) -> Result<ArchiveFormat> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    let ext_format = if file_name.ends_with(".tar.gz") || file_name.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if file_name.ends_with(".tar.zst") || file_name.ends_with(".tzst") {
        Some(ArchiveFormat::TarZst)
    } else if file_name.ends_with(".tar.xz") || file_name.ends_with(".txz") {
        Some(ArchiveFormat::TarXz)
    } else if file_name.ends_with(".tar.bz2") || file_name.ends_with(".tbz2") {
        Some(ArchiveFormat::TarBz2)
    } else {
        path.extension()
            .and_then(|e| e.to_str())
            .and_then(ArchiveFormat::from_extension)
    };

    let magic = read_magic(path)?;
    let magic_format = detect_magic(&magic);

    // Office / EPUB files are ZIP containers; trust extension for those.
    if let (Some(_ext), Some(ArchiveFormat::Zip)) = (ext_format, magic_format) {
        if matches!(
            path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
            "docx" | "xlsx" | "pptx" | "epub" | "apk" | "jar"
        ) {
            return Ok(ArchiveFormat::Zip);
        }
    }

    if let Some(f) = magic_format {
        return Ok(f);
    }
    ext_format.ok_or_else(|| Error::UnsupportedFormat(file_name))
}

fn read_magic(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 262];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

pub fn detect_magic(buf: &[u8]) -> Option<ArchiveFormat> {
    if buf.len() >= 4 && &buf[..4] == b"7z\xbc\xaf" {
        return Some(ArchiveFormat::SevenZip);
    }
    if buf.len() >= 4 && &buf[..2] == b"PK" && matches!(buf[2], 3 | 5 | 7) {
        return Some(ArchiveFormat::Zip);
    }
    if buf.len() >= 2 && &buf[..2] == b"\x1f\x8b" {
        return Some(ArchiveFormat::TarGz);
    }
    if buf.len() >= 6 && &buf[..6] == b"\xfd7zXZ\x00" {
        return Some(ArchiveFormat::TarXz);
    }
    if buf.len() >= 3 && &buf[..3] == b"BZh" {
        return Some(ArchiveFormat::TarBz2);
    }
    if buf.len() >= 4 && &buf[..4] == b"\x28\xb5\x2f\xfd" {
        return Some(ArchiveFormat::TarZst);
    }
    if buf.len() >= 262 && &buf[257..262] == b"ustar" {
        return Some(ArchiveFormat::Tar);
    }
    None
}

/// Open a tar stream with the appropriate outer decompressor.
pub(crate) fn open_tar_reader(format: ArchiveFormat, file: std::fs::File) -> Result<Box<dyn std::io::Read>> {
    match format {
        ArchiveFormat::Tar => Ok(Box::new(file)),
        ArchiveFormat::TarGz => Ok(Box::new(flate2::read::GzDecoder::new(file))),
        ArchiveFormat::TarZst => Ok(Box::new(zstd::stream::read::Decoder::new(file)?)),
        other => Err(Error::UnsupportedFormat(format!("{:?}", other))),
    }
}

/// Wrap a writer with the appropriate outer compressor for tar.
pub(crate) fn open_tar_writer<W: std::io::Write + 'static>(
    format: ArchiveFormat,
    writer: W,
    level: i32,
) -> Result<Box<dyn std::io::Write>> {
    match format {
        ArchiveFormat::Tar => Ok(Box::new(writer)),
        ArchiveFormat::TarGz => Ok(Box::new(flate2::write::GzEncoder::new(
            writer,
            flate2::Compression::new(level.clamp(1, 9) as u32),
        ))),
        ArchiveFormat::TarZst => {
            let enc = zstd::stream::write::Encoder::new(writer, level)?;
            Ok(Box::new(enc.auto_finish()))
        }
        other => Err(Error::UnsupportedFormat(format!("{:?}", other))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_detection() {
        assert_eq!(detect_magic(b"PK\x03\x04rest"), Some(ArchiveFormat::Zip));
        assert_eq!(detect_magic(b"7z\xbc\xaf\x27\x1c"), Some(ArchiveFormat::SevenZip));
        assert_eq!(detect_magic(b"\x1f\x8b\x08"), Some(ArchiveFormat::TarGz));
        assert_eq!(detect_magic(b"\x28\xb5\x2f\xfd"), Some(ArchiveFormat::TarZst));
        assert_eq!(detect_magic(b"plain text"), None);
    }
}
