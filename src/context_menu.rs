//! Windows Explorer context-menu integration (per-user, no elevation required).
//!
//! Uses the classic Shell registry verbs under `HKCU\Software\Classes`, which work
//! on Windows 10 and Windows 11. On Windows 11 they appear under "Show more options"
//! (Shift + right-click), unless the user pins ZipFlow to the top-level menu.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use zipflow_core::utils::format_bytes;
use zipflow_core::{
    ArchiveFormat, CompressionLevel, ExtractOptions, create_archive, extract_archive,
};

const ARCHIVE_EXTS: &[&str] = &[
    ".zip", ".7z", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2", ".tbz2",
];

const MARKER_KEY: &str = r"Software\ZipFlow";

type HKEY = *mut std::ffi::c_void;
const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
const KEY_ALL_ACCESS: u32 = 0x000F_003F;
const REG_SZ: u32 = 1;
const ERROR_SUCCESS: i32 = 0;
const MB_OK: u32 = 0;
const MB_ICONERROR: u32 = 0x0000_0010;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        h_key: HKEY,
        sub_key: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam_desired: u32,
        security: *const std::ffi::c_void,
        result: *mut HKEY,
        disposition: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(
        h_key: HKEY,
        sub_key: *const u16,
        options: u32,
        sam_desired: u32,
        result: *mut HKEY,
    ) -> i32;
    fn RegSetValueExW(
        h_key: HKEY,
        value_name: *const u16,
        reserved: u32,
        value_type: u32,
        data: *const u8,
        data_len: u32,
    ) -> i32;
    fn RegQueryValueExW(
        h_key: HKEY,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    fn RegDeleteTreeW(h_key: HKEY, sub_key: *const u16) -> i32;
    fn RegCloseKey(h_key: HKEY) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(
        hwnd: *mut std::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        kind: u32,
    ) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn from_wide(units: &[u16]) -> OsString {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    OsString::from_wide(&units[..end])
}

struct RegKey(HKEY);

impl RegKey {
    fn create(path: &str) -> Result<Self, String> {
        let mut handle: HKEY = std::ptr::null_mut();
        let mut disposition = 0u32;
        let code = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut handle,
                &mut disposition,
            )
        };
        if code != ERROR_SUCCESS {
            return Err(format!("无法创建注册表键 {path} (错误码 {code})"));
        }
        Ok(Self(handle))
    }

    fn open(path: &str) -> Option<Self> {
        let mut handle: HKEY = std::ptr::null_mut();
        let code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                KEY_ALL_ACCESS,
                &mut handle,
            )
        };
        (code == ERROR_SUCCESS).then_some(Self(handle))
    }

    fn set_sz(&self, name: &str, value: &str) -> Result<(), String> {
        let data = wide(value);
        let code = unsafe {
            RegSetValueExW(
                self.0,
                wide(name).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        if code != ERROR_SUCCESS {
            return Err(format!("无法写入注册表值 {name} (错误码 {code})"));
        }
        Ok(())
    }

    fn get_sz(&self, name: &str) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let code = unsafe {
            RegQueryValueExW(
                self.0,
                wide(name).as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut u8,
                &mut len,
            )
        };
        (code == ERROR_SUCCESS).then(|| from_wide(&buf).to_string_lossy().to_string())
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn delete_tree(path: &str) -> Result<(), String> {
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(path).as_ptr()) };
    if code == ERROR_SUCCESS || code == 2 {
        // ERROR_FILE_NOT_FOUND means already absent.
        Ok(())
    } else {
        Err(format!("无法删除注册表键 {path} (错误码 {code})"))
    }
}

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("zipflow.exe"))
}

fn command_line(flag: &str, arg: &str) -> String {
    let exe = exe_path().display().to_string();
    format!("\"{exe}\" {flag} \"{arg}\"")
}

/// Install shell verbs. Idempotent: overwrites only entries owned by ZipFlow.
pub fn install() -> Result<(), String> {
    let exe = exe_path();
    if !exe.is_file() {
        return Err("无法确定 zipflow.exe 路径".into());
    }
    let exe_s = exe.display().to_string();
    let icon = format!("{exe_s},0");

    // Archive file verbs, scoped by extension via SystemFileAssociations.
    for ext in ARCHIVE_EXTS {
        let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");

        let open = RegKey::create(&format!(r"{base}\ZipFlow.Open"))?;
        open.set_sz("", "使用 ZipFlow 打开查看")?;
        open.set_sz("Icon", &icon)?;
        open.set_sz("Position", "Top")?;
        RegKey::create(&format!(r"{base}\ZipFlow.Open\command"))?
            .set_sz("", &command_line("--context-open", "%1"))?;

        let here = RegKey::create(&format!(r"{base}\ZipFlow.ExtractHere"))?;
        here.set_sz("", "解压到当前文件夹")?;
        here.set_sz("Icon", &icon)?;
        RegKey::create(&format!(r"{base}\ZipFlow.ExtractHere\command"))?
            .set_sz("", &command_line("--context-extract-here", "%1"))?;

        let folder = RegKey::create(&format!(r"{base}\ZipFlow.ExtractToFolder"))?;
        folder.set_sz("", "解压到同名文件夹")?;
        folder.set_sz("Icon", &icon)?;
        RegKey::create(&format!(r"{base}\ZipFlow.ExtractToFolder\command"))?
            .set_sz("", &command_line("--context-extract", "%1"))?;
    }

    // Directory verbs.
    let dir_base = r"Software\Classes\Directory\shell";
    let zip = RegKey::create(&format!(r"{dir_base}\ZipFlow.CompressZip"))?;
    zip.set_sz("", "使用 ZipFlow 压缩为 ZIP")?;
    zip.set_sz("Icon", &icon)?;
    zip.set_sz("Position", "Top")?;
    RegKey::create(&format!(r"{dir_base}\ZipFlow.CompressZip\command"))?
        .set_sz("", &format!("\"{exe_s}\" --context-compress zip \"%1\""))?;

    let seven = RegKey::create(&format!(r"{dir_base}\ZipFlow.Compress7z"))?;
    seven.set_sz("", "使用 ZipFlow 压缩为 7Z")?;
    seven.set_sz("Icon", &icon)?;
    RegKey::create(&format!(r"{dir_base}\ZipFlow.Compress7z\command"))?
        .set_sz("", &format!("\"{exe_s}\" --context-compress 7z \"%1\""))?;

    // Folder background (right-click empty area inside a directory).
    let bg_base = r"Software\Classes\Directory\Background\shell";
    let bg_zip = RegKey::create(&format!(r"{bg_base}\ZipFlow.CompressHereZip"))?;
    bg_zip.set_sz("", "将当前文件夹压缩为 ZIP")?;
    bg_zip.set_sz("Icon", &icon)?;
    RegKey::create(&format!(r"{bg_base}\ZipFlow.CompressHereZip\command"))?
        .set_sz("", &format!("\"{exe_s}\" --context-compress zip \"%V\""))?;

    let bg_seven = RegKey::create(&format!(r"{bg_base}\ZipFlow.CompressHere7z"))?;
    bg_seven.set_sz("", "将当前文件夹压缩为 7Z")?;
    bg_seven.set_sz("Icon", &icon)?;
    RegKey::create(&format!(r"{bg_base}\ZipFlow.CompressHere7z\command"))?
        .set_sz("", &format!("\"{exe_s}\" --context-compress 7z \"%V\""))?;

    // Single-file compression (any file type).
    let star_base = r"Software\Classes\*\shell";
    let file_zip = RegKey::create(&format!(r"{star_base}\ZipFlow.CompressZip"))?;
    file_zip.set_sz("", "使用 ZipFlow 压缩为 ZIP")?;
    file_zip.set_sz("Icon", &icon)?;
    RegKey::create(&format!(r"{star_base}\ZipFlow.CompressZip\command"))?
        .set_sz("", &format!("\"{exe_s}\" --context-compress zip \"%1\""))?;

    // Marker for status detection and exe relocation tracking.
    RegKey::create(MARKER_KEY)?.set_sz("InstalledExe", &exe_s)?;

    Ok(())
}

/// Remove all ZipFlow-owned shell verbs. Other software's entries are untouched.
pub fn uninstall() -> Result<(), String> {
    for ext in ARCHIVE_EXTS {
        let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");
        delete_tree(&format!(r"{base}\ZipFlow.Open"))?;
        delete_tree(&format!(r"{base}\ZipFlow.ExtractHere"))?;
        delete_tree(&format!(r"{base}\ZipFlow.ExtractToFolder"))?;
    }
    delete_tree(r"Software\Classes\Directory\shell\ZipFlow.CompressZip")?;
    delete_tree(r"Software\Classes\Directory\shell\ZipFlow.Compress7z")?;
    delete_tree(r"Software\Classes\Directory\Background\shell\ZipFlow.CompressHereZip")?;
    delete_tree(r"Software\Classes\Directory\Background\shell\ZipFlow.CompressHere7z")?;
    delete_tree(r"Software\Classes\*\shell\ZipFlow.CompressZip")?;
    delete_tree(MARKER_KEY)?;
    Ok(())
}

pub fn is_installed() -> bool {
    RegKey::open(MARKER_KEY)
        .and_then(|k| k.get_sz("InstalledExe"))
        .is_some()
}

/// Refresh registered command paths when zipflow.exe has been moved.
pub fn repair_if_moved() {
    if let Some(Some(registered)) = RegKey::open(MARKER_KEY).map(|k| k.get_sz("InstalledExe")) {
        let current = exe_path().display().to_string();
        if !registered.eq_ignore_ascii_case(&current) {
            let _ = install();
        }
    }
}

fn message_box(text: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide("ZipFlow").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn unique_output(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    candidate
}

/// Headless worker for Explorer shell verbs. Returns true if handled.
pub fn run_context_action(args: &[String]) -> bool {
    let Some(flag) = args.get(1).map(|s| s.as_str()) else {
        return false;
    };
    match flag {
        "--install-context-menu" => match install() {
            Ok(()) => println!("ZipFlow 右键菜单已安装（当前用户，无需管理员权限）"),
            Err(e) => {
                eprintln!("安装失败: {e}");
                std::process::exit(1);
            }
        },
        "--uninstall-context-menu" => match uninstall() {
            Ok(()) => println!("ZipFlow 右键菜单已卸载"),
            Err(e) => {
                eprintln!("卸载失败: {e}");
                std::process::exit(1);
            }
        },
        "--context-extract" | "--context-extract-here" => {
            let Some(archive) = args.get(2) else {
                return false;
            };
            let archive = PathBuf::from(archive);
            let dest = if flag == "--context-extract-here" {
                archive.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
            } else {
                let stem = archive
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "extracted".into());
                archive.parent().unwrap_or_else(|| Path::new(".")).join(stem)
            };
            let mut options = ExtractOptions::default();
            options.overwrite = true;
            match extract_archive(&archive, &dest, &options, None) {
                Ok(report) => {
                    println!(
                        "已解压 {} 个文件 ({}) → {}",
                        report.files,
                        format_bytes(report.total_bytes),
                        report.dest.display()
                    );
                }
                Err(e) => {
                    message_box(&format!("解压失败：\n{}\n\n{}", archive.display(), e));
                    std::process::exit(1);
                }
            }
        }
        "--context-compress" => {
            let (Some(kind), Some(target)) = (args.get(2), args.get(3)) else {
                return false;
            };
            let format = match kind.as_str() {
                "zip" => ArchiveFormat::Zip,
                "7z" => ArchiveFormat::SevenZip,
                _ => return false,
            };
            let target = PathBuf::from(target);
            let Some(parent) = target.parent() else {
                return false;
            };
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            let stem = target
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "archive".into());
            let output = unique_output(parent, &stem, format.default_extension());
            match create_archive(format, &[target.clone()], &output, CompressionLevel::Balanced, None)
            {
                Ok(bytes) => {
                    println!("已压缩 → {} ({})", output.display(), format_bytes(bytes));
                }
                Err(e) => {
                    message_box(&format!("压缩失败：\n{}\n\n{}", target.display(), e));
                    std::process::exit(1);
                }
            }
        }
        _ => return false,
    }
    true
}
