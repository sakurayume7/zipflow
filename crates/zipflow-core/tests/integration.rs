use std::fs;
use std::io::Write;
use std::path::PathBuf;

use zipflow_core::create_archive;
use zipflow_core::extract_archive;
use zipflow_core::list_archive;
use zipflow_core::preview_entry;
use zipflow_core::ArchiveFormat;
use zipflow_core::CompressionLevel;
use zipflow_core::ExtractOptions;
use zipflow_core::Preview;
use zipflow_core::SecurityLimits;

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zipflow_test_{}_{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn make_source(tag: &str) -> PathBuf {
    let root = tmp_dir(tag);
    let src = root.join("src");
    fs::create_dir_all(src.join("nested")).unwrap();
    fs::write(src.join("中文文档.txt"), "你好，ZipFlow！\n安全解压测试").unwrap();
    fs::write(src.join("nested").join("hello.md"), "# Hello\n世界").unwrap();
    src
}

#[test]
fn zip_roundtrip_chinese_and_preview() {
    let src = make_source("zip");
    let root = src.parent().unwrap();
    let out = root.join("out.zip");
    let dest = root.join("extracted");

    create_archive(
        ArchiveFormat::Zip,
        &[src.clone()],
        &out,
        CompressionLevel::Balanced,
        None,
    )
    .unwrap();

    let info = list_archive(&out).unwrap();
    assert_eq!(info.format, ArchiveFormat::Zip);
    assert!(info.entries.iter().any(|e| e.path == "中文文档.txt"));
    assert!(info.entries.iter().any(|e| e.path == "nested/hello.md"));

    match preview_entry(&out, "中文文档.txt").unwrap() {
        Preview::Text { content, .. } => assert!(content.contains("你好，ZipFlow")),
        other => panic!("expected text preview, got {other:?}"),
    }

    let report = extract_archive(&out, &dest, &ExtractOptions::default(), None).unwrap();
    assert_eq!(report.files, 2);
    assert_eq!(
        fs::read_to_string(dest.join("中文文档.txt")).unwrap(),
        "你好，ZipFlow！\n安全解压测试"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn seven_zip_roundtrip() {
    let src = make_source("7z");
    let root = src.parent().unwrap();
    let out = root.join("out.7z");
    let dest = root.join("extracted");

    create_archive(
        ArchiveFormat::SevenZip,
        &[src.clone()],
        &out,
        CompressionLevel::Balanced,
        None,
    )
    .unwrap();

    let info = list_archive(&out).unwrap();
    assert_eq!(info.format, ArchiveFormat::SevenZip);
    assert!(info.entries.iter().any(|e| e.path == "中文文档.txt"));

    let report = extract_archive(&out, &dest, &ExtractOptions::default(), None).unwrap();
    assert_eq!(report.files, 2);
    assert_eq!(
        fs::read_to_string(dest.join("nested").join("hello.md")).unwrap(),
        "# Hello\n世界"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn tar_gz_roundtrip() {
    let src = make_source("targz");
    let root = src.parent().unwrap();
    let out = root.join("out.tar.gz");
    let dest = root.join("extracted");

    create_archive(
        ArchiveFormat::TarGz,
        &[src.clone()],
        &out,
        CompressionLevel::Fast,
        None,
    )
    .unwrap();

    let info = list_archive(&out).unwrap();
    assert_eq!(info.format, ArchiveFormat::TarGz);
    assert!(info.entries.iter().any(|e| e.path == "中文文档.txt"));

    let report = extract_archive(&out, &dest, &ExtractOptions::default(), None).unwrap();
    assert_eq!(report.files, 2);
    assert_eq!(
        fs::read_to_string(dest.join("中文文档.txt")).unwrap(),
        "你好，ZipFlow！\n安全解压测试"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn zip_slip_is_blocked() {
    let root = tmp_dir("slip");
    let malicious = root.join("evil.zip");
    {
        let file = fs::File::create(&malicious).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("../escaped.txt", options).unwrap();
        zip.write_all(b"pwned").unwrap();
        zip.finish().unwrap();
    }
    let dest = root.join("out");
    let result = extract_archive(&malicious, &dest, &ExtractOptions::default(), None);
    assert!(result.is_err(), "Zip Slip archive must be rejected");
    assert!(!root.join("escaped.txt").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn size_limit_is_enforced() {
    let src = make_source("limit");
    let root = src.parent().unwrap();
    let out = root.join("out.zip");
    create_archive(ArchiveFormat::Zip, &[src.clone()], &out, CompressionLevel::Fast, None).unwrap();

    let mut options = ExtractOptions::default();
    options.limits = SecurityLimits {
        max_single_file: 5,
        ..Default::default()
    };
    assert!(extract_archive(&out, &root.join("out"), &options, None).is_err());
    let _ = fs::remove_dir_all(root);
}
