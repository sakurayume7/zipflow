//! Windows Explorer context-menu integration via a COM Shell extension.
//!
//! `zipflow_shell.dll` registers a top-level `ZipFlow` submenu directly in the
//! Windows 11 / Windows 10 Explorer menu (Bandizip style). Registration is
//! per-user under `HKCU` and requires no administrator privileges.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use zipflow_core::utils::format_bytes;
use zipflow_core::{
    ArchiveFormat, CompressionLevel, ExtractOptions, create_archive, extract_archive, list_archive,
};

const ARCHIVE_EXTS: &[&str] = &[
    ".zip", ".7z", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2", ".tbz2",
];

const CLSID: &str = "{7F4A9D2E-3B81-4C6F-9E12-A8D5C71B40F3}";
const MARKER_KEY: &str = r"Software\ZipFlow";
const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
const SHCNF_IDLIST: u32 = 0;

type HKEY = *mut c_void;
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
        security: *const c_void,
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

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(
        hwnd: *mut c_void,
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

fn notify_shell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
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
        Ok(())
    } else {
        Err(format!("无法删除注册表键 {path} (错误码 {code})"))
    }
}

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("zipflow.exe"))
}

pub fn dll_path() -> PathBuf {
    exe_path().with_file_name("zipflow_shell.dll")
}

fn clsid_key() -> String {
    format!(r"Software\Classes\CLSID\{CLSID}")
}

fn handler_key(scope: &str) -> String {
    format!(r"Software\Classes\{scope}\ShellEx\ContextMenuHandlers\ZipFlow")
}

/// Register the COM shell extension for all supported archive types + folders.
pub fn install() -> Result<(), String> {
    let exe = exe_path();
    let dll = dll_path();
    if !dll.is_file() {
        return Err("未找到 zipflow_shell.dll，请先执行 cargo build --release --workspace".into());
    }
    let exe_s = exe.display().to_string();
    let dll_s = dll.display().to_string();

    // Remove legacy static verbs from earlier versions so no duplicate items appear.
    uninstall_legacy()?;

    // COM class registration (per-user, no elevation).
    let clsid = clsid_key();
    RegKey::create(&clsid)?.set_sz("", "ZipFlow Shell Extension")?;
    let inproc = RegKey::create(&format!(r"{clsid}\InprocServer32"))?;
    inproc.set_sz("", &dll_s)?;
    inproc.set_sz("ThreadingModel", "Apartment")?;

    // Context menu handlers for archive extensions and directories.
    for ext in ARCHIVE_EXTS {
        let scope = format!(r"SystemFileAssociations\{ext}");
        RegKey::create(&handler_key(&scope))?.set_sz("", CLSID)?;
    }
    RegKey::create(&handler_key("Directory"))?.set_sz("", CLSID)?;

    // Ensure the CLSID is not blocked for this user.
    let _ = delete_tree(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked\{CLSID}"
    ));

    RegKey::create(MARKER_KEY)?.set_sz("InstalledExe", &exe_s)?;
    RegKey::open(MARKER_KEY)
        .ok_or_else(|| "无法写入安装标记".to_string())?
        .set_sz("ShellMode", "com")?;

    notify_shell();
    Ok(())
}

/// Remove all ZipFlow shell registrations (COM + legacy).
pub fn uninstall() -> Result<(), String> {
    for ext in ARCHIVE_EXTS {
        let scope = format!(r"SystemFileAssociations\{ext}");
        delete_tree(&handler_key(&scope))?;
    }
    delete_tree(&handler_key("Directory"))?;
    delete_tree(&clsid_key())?;
    uninstall_legacy()?;
    delete_tree(MARKER_KEY)?;
    notify_shell();
    Ok(())
}

/// Clean up the earlier static-verb registry entries (v0.1.0 - v0.1.2).
fn uninstall_legacy() -> Result<(), String> {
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
    Ok(())
}

pub fn is_installed() -> bool {
    let marker = match RegKey::open(MARKER_KEY) {
        Some(k) => k,
        None => return false,
    };
    let mode = marker.get_sz("ShellMode").unwrap_or_default();
    let clsid = match RegKey::open(&format!(r"{}\InprocServer32", clsid_key())) {
        Some(k) => k,
        None => return false,
    };
    mode == "com"
        && clsid.get_sz("").is_some()
        && dll_path().is_file()
}

/// Refresh registered paths when zipflow.exe / zipflow_shell.dll has been moved.
pub fn repair_if_moved() {
    let Some(marker) = RegKey::open(MARKER_KEY) else {
        return;
    };
    let Some(registered) = marker.get_sz("InstalledExe") else {
        return;
    };
    let current = exe_path().display().to_string();
    if !registered.eq_ignore_ascii_case(&current) {
        let _ = install();
        return;
    }
    if let Some(inproc) = RegKey::open(&format!(r"{}\InprocServer32", clsid_key())) {
        let dll = dll_path().display().to_string();
        if inproc.get_sz("").as_deref() != Some(dll.as_str()) {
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

fn archive_stem(archive: &Path) -> String {
    archive
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into())
}

fn parent_of(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        parent.to_path_buf()
    }
}

fn headless_extract(archive: &Path, dest: &Path, label: &str) {
    let mut options = ExtractOptions::default();
    options.overwrite = true;
    match extract_archive(archive, dest, &options, None) {
        Ok(report) => {
            println!(
                "{label} · {} 个文件 ({}) → {}",
                report.files,
                format_bytes(report.total_bytes),
                report.dest.display()
            );
        }
        Err(e) => {
            message_box(&format!("{label}失败：\n{}\n\n{}", archive.display(), e));
            std::process::exit(1);
        }
    }
}

/// Smart extract (Bandizip semantics):
/// - multiple top-level entries -> create `<archive_stem>\` and extract there
/// - a single top-level entry -> extract directly into the archive's directory
fn smart_extract(archive: &Path) {
    let info = match list_archive(archive) {
        Ok(i) => i,
        Err(e) => {
            message_box(&format!("智能解压失败：\n{}\n\n{}", archive.display(), e));
            std::process::exit(1);
        }
    };
    let mut roots: HashSet<String> = HashSet::new();
    for entry in &info.entries {
        let first = entry
            .path
            .trim_start_matches(['/', '\\'])
            .split(['/', '\\'])
            .next()
            .unwrap_or("");
        if !first.is_empty() {
            roots.insert(first.to_string());
        }
    }
    let parent = parent_of(archive);
    let dest = if roots.len() > 1 {
        parent.join(archive_stem(archive))
    } else {
        parent
    };
    headless_extract(archive, &dest, "智能解压到此处");
}

/// Headless worker for Explorer shell verbs. Returns true if handled.
pub fn run_context_action(args: &[String]) -> bool {
    let Some(flag) = args.get(1).map(|s| s.as_str()) else {
        return false;
    };
    match flag {
        "--install-context-menu" => match install() {
            Ok(()) => println!("ZipFlow 右键菜单已安装（COM Shell 扩展，无需管理员权限）"),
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
        // 解压到此处：不判断包内结构，直接解压到当前目录。
        "--context-extract-here" => {
            let Some(archive) = args.get(2) else {
                return false;
            };
            let archive = PathBuf::from(archive);
            headless_extract(&archive, &parent_of(&archive), "解压到此处");
        }
        // 智能解压到此处：多顶层条目放同名文件夹，单条目直接放当前目录。
        "--context-smart-extract" => {
            let Some(archive) = args.get(2) else {
                return false;
            };
            smart_extract(&PathBuf::from(archive));
        }
        // 解压到 <归档名>\：无论包内结构，直接放到同名文件夹。
        "--context-extract" => {
            let Some(archive) = args.get(2) else {
                return false;
            };
            let archive = PathBuf::from(archive);
            let dest = parent_of(&archive).join(archive_stem(&archive));
            headless_extract(&archive, &dest, "解压到同名文件夹");
        }
        // 解压到其他文件夹... / 用 ZipFlow 打开...：交由 GUI 处理。
        "--context-extract-dialog" | "--context-open" => return false,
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
            let parent = parent_of(&target);
            let output = unique_output(&parent, &archive_stem(&target), format.default_extension());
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
