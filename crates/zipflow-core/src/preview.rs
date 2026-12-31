use std::fs::File;
use std::io::Read;
use std::path::Path;

use encoding_rs::GBK;
use sevenz_rust2::Password;

use crate::error::{Error, Result};
use crate::format::{detect_format, open_tar_reader, ArchiveFormat};
use crate::utils::{is_image_extension, is_text_extension};

/// Maximum bytes read into memory for a preview.
pub const MAX_PREVIEW_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Preview {
    Text {
        content: String,
        encoding: &'static str,
        truncated: bool,
    },
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        format: String,
    },
    Hex {
        bytes: Vec<u8>,
        total_size: u64,
    },
}

/// Read a single entry's preview data without extracting the archive.
pub fn preview_entry(archive_path: &Path, entry_path: &str) -> Result<Preview> {
    let format = detect_format(archive_path)?;
    let data = read_entry_bytes(archive_path, format, entry_path)?;
    let lower = entry_path.to_ascii_lowercase();

    // Image preview
    if is_image_extension(&lower) || looks_like_image(&data) {
        let img = image::load_from_memory(&data)?;
        let width = img.width();
        let height = img.height();
        let rgba = img.to_rgba8().into_raw();
        let format = match image::guess_format(&data) {
            Ok(f) => format!("{:?}", f),
            Err(_) => "IMAGE".to_string(),
        };
        return Ok(Preview::Image {
            width,
            height,
            rgba,
            format,
        });
    }

    let truncated = data.len() >= MAX_PREVIEW_BYTES as usize;
    // Text preview
    if is_text_extension(&lower) || looks_like_text(&data) {
        let (content, encoding) = decode_text(&data);
        return Ok(Preview::Text {
            content,
            encoding,
            truncated,
        });
    }

    Ok(Preview::Hex {
        bytes: data[..data.len().min(256)].to_vec(),
        total_size: data.len() as u64,
    })
}

fn read_entry_bytes(path: &Path, format: ArchiveFormat, entry: &str) -> Result<Vec<u8>> {
    let limit = MAX_PREVIEW_BYTES as usize;
    match format {
        ArchiveFormat::Zip => {
            let file = File::open(path)?;
            let mut archive = zip::ZipArchive::new(file)?;
            let f = archive.by_name(entry)?;
            if f.encrypted() {
                return Err(Error::Encrypted);
            }
            let mut buf = Vec::new();
            f.take(limit as u64).read_to_end(&mut buf)?;
            Ok(buf)
        }
        ArchiveFormat::SevenZip => {
            let mut reader = sevenz_rust2::ArchiveReader::open(path, Password::from(""))?;
            let data = reader.read_file(entry)?;
            Ok(data[..data.len().min(limit)].to_vec())
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            let file = File::open(path)?;
            let outer = open_tar_reader(format, file)?;
            let mut archive = tar::Archive::new(outer);
            for item in archive.entries()? {
                let e = item?;
                let name = e.path()?.to_string_lossy().replace('\\', "/");
                if name == entry {
                    let mut buf = Vec::new();
                    e.take(limit as u64).read_to_end(&mut buf)?;
                    return Ok(buf);
                }
            }
            Err(Error::NotFound(entry.to_string()))
        }
        other => Err(Error::UnsupportedFormat(other.label().into())),
    }
}

fn looks_like_image(data: &[u8]) -> bool {
    data.starts_with(b"\x89PNG\r\n\x1a\n")
        || data.starts_with(b"\xff\xd8\xff")
        || data.starts_with(b"GIF8")
        || data.starts_with(b"RIFF") && data.len() >= 12 && &data[8..12] == b"WEBP"
        || data.starts_with(b"BM")
}

fn looks_like_text(data: &[u8]) -> bool {
    if data.is_empty() {
        return true;
    }
    let sample = &data[..data.len().min(4096)];
    if sample.contains(&0) {
        return false;
    }
    let control = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0c))
        .count();
    control * 20 < sample.len()
}

fn decode_text(data: &[u8]) -> (String, &'static str) {
    match std::str::from_utf8(data) {
        Ok(s) => (s.to_string(), "UTF-8"),
        Err(_) => {
            let (cow, _) = GBK.decode_without_bom_handling(data);
            (cow.into_owned(), "GBK")
        }
    }
}
