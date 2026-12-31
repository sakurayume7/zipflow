use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Component, Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{Error, Result};
use crate::format::{open_tar_writer, ArchiveFormat};
use crate::extract::Progress;

#[derive(Debug, Clone, Copy, Default)]
pub enum CompressionLevel {
    Fast,
    #[default]
    Balanced,
    Maximum,
}

impl CompressionLevel {
    pub fn zip_level(self) -> i32 {
        match self {
            Self::Fast => 1,
            Self::Balanced => 6,
            Self::Maximum => 9,
        }
    }
}

type ProgressFn<'a> = Option<&'a dyn Fn(Progress)>;

/// Create an archive from one or more files / directories.
/// Paths inside the archive are relative to the common parent directory.
pub fn create_archive(
    format: ArchiveFormat,
    sources: &[PathBuf],
    output: &Path,
    level: CompressionLevel,
    on_progress: ProgressFn<'_>,
) -> Result<u64> {
    if !format.can_write() {
        return Err(Error::UnsupportedFormat(format!(
            "暂不支持创建 {} 格式",
            format.label()
        )));
    }
    if sources.is_empty() {
        return Err(Error::Other("没有选择要压缩的文件".into()));
    }
    for src in sources {
        if !src.exists() {
            return Err(Error::NotFound(src.display().to_string()));
        }
        if output.starts_with(src) {
            return Err(Error::Other("输出归档不能位于源目录内部".into()));
        }
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }

    match format {
        ArchiveFormat::Zip => create_zip(sources, output, level, on_progress),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            create_tar(format, sources, output, level, on_progress)
        }
        ArchiveFormat::SevenZip => create_seven_zip(sources, output, on_progress),
        other => Err(Error::UnsupportedFormat(other.label().into())),
    }
}

struct Item {
    rel: String,
    path: PathBuf,
    is_dir: bool,
}

fn collect_items(sources: &[PathBuf]) -> Result<(Vec<Item>, u64)> {
    let mut items: Vec<Item> = Vec::new();
    let mut seen = HashSet::new();
    let mut total = 0u64;

    if sources.len() == 1 && sources[0].is_file() {
        let p = &sources[0];
        let name = p
            .file_name()
            .ok_or_else(|| Error::Other("无效文件名".into()))?
            .to_string_lossy()
            .to_string();
        total = fs::metadata(p)?.len();
        items.push(Item { rel: name, path: p.clone(), is_dir: false });
        return Ok((items, total));
    }

    let base = if sources.len() == 1 {
        sources[0].clone()
    } else {
        common_parent(sources)
    };

    for src in sources {
        if src.is_file() {
            let rel = src
                .strip_prefix(&base)
                .unwrap_or(src)
                .to_string_lossy()
                .replace('\\', "/");
            if seen.insert(rel.clone()) {
                total += fs::metadata(src)?.len();
                items.push(Item { rel, path: src.clone(), is_dir: false });
            }
        } else {
            for entry in walkdir::WalkDir::new(src).follow_links(false) {
                let entry = entry.map_err(|e| Error::Other(e.to_string()))?;
                let path = entry.path();
                let rel = path
                    .strip_prefix(&base)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.is_empty() || !seen.insert(rel.clone()) {
                    continue;
                }
                let is_dir = entry.file_type().is_dir();
                if !is_dir {
                    total += entry
                        .metadata()
                        .map_err(|e| Error::Other(e.to_string()))?
                        .len();
                }
                items.push(Item {
                    rel,
                    path: path.to_path_buf(),
                    is_dir,
                });
            }
        }
    }
    items.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok((items, total))
}

fn common_parent(paths: &[PathBuf]) -> PathBuf {
    let mut iterators: Vec<_> = paths.iter().map(|p| p.components()).collect();
    let mut common = PathBuf::new();
    loop {
        let mut head = None;
        let mut all_match = true;
        for it in &mut iterators {
            match it.clone().next() {
                Some(c) => match head {
                    None => head = Some(c),
                    Some(ref h) if *h == c => {}
                    _ => {
                        all_match = false;
                        break;
                    }
                },
                None => {
                    all_match = false;
                    break;
                }
            }
        }
        if !all_match {
            break;
        }
        if let Some(c) = head {
            if matches!(c, Component::Prefix(_) | Component::RootDir) {
                common.push(c.as_os_str());
            } else {
                common.push(c.as_os_str());
            }
            for it in &mut iterators {
                it.next();
            }
        } else {
            break;
        }
    }
    if common.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        common
    }
}

fn create_zip(
    sources: &[PathBuf],
    output: &Path,
    level: CompressionLevel,
    on_progress: ProgressFn<'_>,
) -> Result<u64> {
    let (items, total) = collect_items(sources)?;
    let writer = BufWriter::new(File::create(output)?);
    let mut zip = ZipWriter::new(writer);
    let mut done = 0u64;

    for item in &items {
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level.zip_level() as i64))
            .large_file(true);
        if item.is_dir {
            zip.add_directory(format!("{}/", item.rel), options)?;
            continue;
        }
        zip.start_file(&item.rel, options)?;
        let mut reader = BufReader::new(File::open(&item.path)?);
        done += io::copy(&mut reader, &mut zip)?;
        if let Some(cb) = on_progress {
            cb(Progress {
                done_bytes: done,
                total_bytes: total,
                current: item.rel.clone(),
            });
        }
    }
    zip.finish()?;
    Ok(done)
}

fn create_tar(
    format: ArchiveFormat,
    sources: &[PathBuf],
    output: &Path,
    level: CompressionLevel,
    on_progress: ProgressFn<'_>,
) -> Result<u64> {
    let (items, total) = collect_items(sources)?;
    let writer = BufWriter::new(File::create(output)?);
    let compressor = open_tar_writer(format, writer, level.zip_level())?;
    let mut builder = tar::Builder::new(compressor);
    let mut done = 0u64;

    for item in &items {
        if item.is_dir {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, &item.rel, io::empty())?;
        } else {
            builder.append_path_with_name(&item.path, &item.rel)?;
            done += fs::metadata(&item.path)?.len();
        }
        if let Some(cb) = on_progress {
            cb(Progress {
                done_bytes: done,
                total_bytes: total,
                current: item.rel.clone(),
            });
        }
    }
    let compressor = builder.into_inner()?;
    drop(compressor);
    Ok(done)
}

fn create_seven_zip(
    sources: &[PathBuf],
    output: &Path,
    on_progress: ProgressFn<'_>,
) -> Result<u64> {
    let (items, total) = collect_items(sources)?;
    if sources.len() == 1 {
        sevenz_rust2::compress_to_path(&sources[0], output)?;
        if let Some(cb) = on_progress {
            cb(Progress {
                done_bytes: total,
                total_bytes: total,
                current: output.display().to_string(),
            });
        }
        return Ok(total);
    }

    // 7z's high-level helper takes a single root path; stage multiple sources
    // via hard links (falling back to copies) in a temporary directory.
    let staging = std::env::temp_dir().join(format!("zipflow_7z_stage_{}", std::process::id()));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let mut used = HashSet::new();
    let stage_result = (|| -> Result<()> {
        for item in &items {
            if item.is_dir {
                continue;
            }
            let file_name = Path::new(&item.rel)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let mut dest_name = file_name.clone();
            let mut n = 2;
            while !used.insert(dest_name.clone()) {
                dest_name = format!("{}_{}", file_name, n);
                n += 1;
            }
            let dest = staging.join(dest_name);
            if fs::hard_link(&item.path, &dest).is_err() {
                fs::copy(&item.path, &dest)?;
            }
        }
        sevenz_rust2::compress_to_path(&staging, output)?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    stage_result?;
    if let Some(cb) = on_progress {
        cb(Progress {
            done_bytes: total,
            total_bytes: total,
            current: output.display().to_string(),
        });
    }
    Ok(total)
}
