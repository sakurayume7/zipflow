//! Bandizip-style Explorer context menu handler for ZipFlow.
//!
//! Presents a single top-level `ZipFlow` submenu with extraction actions for
//! archive files, and compression actions for folders. Executes actions by
//! launching `zipflow.exe` next to this DLL.

use std::cell::RefCell;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::Ordering;

use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_NOINTERFACE, E_POINTER, HMODULE, S_OK,
    SEVERITY_SUCCESS,
};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IClassFactory, IClassFactory_Impl, IDataObject, STGMEDIUM,
    TYMED_HGLOBAL,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::UI::Shell::{
    CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, DragQueryFileW, GCS_HELPTEXTA, GCS_HELPTEXTW,
    GCS_VALIDATEA, GCS_VALIDATEW, GCS_VERBA, GCS_VERBW, HDROP, IContextMenu, IContextMenu_Impl,
    IShellExtInit, IShellExtInit_Impl,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, InsertMenuItemW, MF_SEPARATOR, MF_STRING,
    MENUITEMINFOW, MFS_ENABLED, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MFT_STRING,
};
use windows::core::{
    BOOL, GUID, HRESULT, IUnknown, Interface, PSTR, PWSTR, Ref as WinRef, Result as WinResult,
    implement,
};

use crate::{DLL_HMODULE, INSTANCE_COUNT};

const ARCHIVE_EXTS: &[&str] = &[
    ".zip", ".7z", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2", ".tbz2",
];

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

#[implement(IShellExtInit, IContextMenu)]
pub struct ZipFlowMenu {
    paths: RefCell<Vec<PathBuf>>,
    cmd_base: RefCell<u32>,
}

impl Default for ZipFlowMenu {
    fn default() -> Self {
        INSTANCE_COUNT.fetch_add(1, Ordering::SeqCst);
        Self {
            paths: RefCell::new(Vec::new()),
            cmd_base: RefCell::new(0),
        }
    }
}

impl Drop for ZipFlowMenu {
    fn drop(&mut self) {
        INSTANCE_COUNT.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IShellExtInit_Impl for ZipFlowMenu_Impl {
    fn Initialize(
        &self,
        _folder_idl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST,
        data_obj: WinRef<'_, IDataObject>,
        _prog_id: windows::Win32::System::Registry::HKEY,
    ) -> WinResult<()> {
        let Some(obj) = &*data_obj else {
            return Ok(());
        };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0.cast_unsigned(),
            ptd: ptr::null_mut(),
        };
        // SAFETY: FORMATETC is fully initialized.
        let mut medium: STGMEDIUM = unsafe { obj.GetData(&fmt)? };
        let hglobal = unsafe { medium.u.hGlobal };
        if medium.tymed != TYMED_HGLOBAL.0.cast_unsigned() || hglobal.is_invalid() {
            unsafe { ReleaseStgMedium(&mut medium) };
            return Err(E_FAIL.into());
        }
        let hdrop = HDROP(hglobal.0);
        // SAFETY: CF_HDROP guarantees a valid DROPFILES global handle.
        let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
            let mut buf = vec![0u16; len + 1];
            unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
            paths.push(PathBuf::from(
                String::from_utf16_lossy(&buf[..len]),
            ));
        }
        unsafe { ReleaseStgMedium(&mut medium) };
        self.this.paths.replace(paths);
        Ok(())
    }
}

impl IContextMenu_Impl for ZipFlowMenu_Impl {
    fn QueryContextMenu(
        &self,
        menu: HMENU,
        menu_index: u32,
        min_cmd_id: u32,
        _max_cmd_id: u32,
        flags: u32,
    ) -> HRESULT {
        if flags & CMF_DEFAULTONLY != 0 {
            return S_OK;
        }
        let paths = self.this.paths.borrow();
        let Some(first) = paths.first() else {
            return S_OK;
        };
        self.this.cmd_base.replace(min_cmd_id);

        let is_dir = first.is_dir();
        let is_archive = !is_dir
            && first
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| ARCHIVE_EXTS.contains(&format!(".{}", e.to_ascii_lowercase()).as_str()))
                .unwrap_or(false);
        if !is_dir && !is_archive {
            return S_OK;
        }

        // SAFETY: menu handle is supplied by the shell.
        let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
            return E_FAIL;
        };

        let mut labels: Vec<Vec<u16>> = Vec::new();
        let mut add_item = |id: u32, text: &str| {
            let w = wide(text);
            let ok = unsafe { AppendMenuW(sub, MF_STRING, id as usize, windows::core::PCWSTR(w.as_ptr())) };
            labels.push(w);
            ok.is_ok()
        };

        let count = if is_dir {
            add_item(min_cmd_id + 1, "使用 ZipFlow 压缩为 ZIP");
            add_item(min_cmd_id + 2, "使用 ZipFlow 压缩为 7Z");
            2
        } else {
            add_item(min_cmd_id + 1, "解压到此处");
            add_item(min_cmd_id + 2, "智能解压到此处");
            let target_label = if paths.len() == 1 {
                let stem = first
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "archive".into());
                format!("解压到 {stem}\\")
            } else {
                "解压到各自同名文件夹\\".to_string()
            };
            add_item(min_cmd_id + 3, &target_label);
            let _ = unsafe { AppendMenuW(sub, MF_SEPARATOR, 0, windows::core::PCWSTR::null()) };
            add_item(min_cmd_id + 4, "解压到其他文件夹...");
            add_item(min_cmd_id + 5, "用 ZipFlow 打开...");
            5
        };

        let title = wide("ZipFlow");
        let item = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
            fType: MFT_STRING,
            fState: MFS_ENABLED,
            wID: min_cmd_id,
            hSubMenu: sub,
            dwTypeData: PWSTR(title.as_ptr().cast_mut()),
            cch: (title.len() - 1) as u32,
            ..Default::default()
        };
        // SAFETY: title and submenu remain alive for the duration of the call.
        if unsafe { InsertMenuItemW(menu, menu_index, true, &item) }.is_err() {
            let _ = unsafe { DestroyMenu(sub) };
            return E_FAIL;
        }
        let _ = labels;

        // Largest assigned command ID offset + 1.
        make_hresult(SEVERITY_SUCCESS as i32, 0, (count + 1) as i32)
    }

    fn InvokeCommand(&self, info: *const CMINVOKECOMMANDINFO) -> WinResult<()> {
        if info.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: pointer checked above, shell supplies a valid struct.
        let info = unsafe { &*info };
        let raw = info.lpVerb.0 as usize;
        if (raw >> 16) != 0 {
            return Ok(());
        }
        let cmd = (raw & 0xFFFF) as u32;
        let base = *self.this.cmd_base.borrow();
        let Some(offset) = cmd.checked_sub(base) else {
            return Ok(());
        };
        let paths = self.this.paths.borrow();
        let is_dir = paths.first().is_some_and(|p| p.is_dir());

        let flags: &[&str] = if is_dir {
            match offset {
                1 => &["--context-compress", "zip"],
                2 => &["--context-compress", "7z"],
                _ => return Ok(()),
            }
        } else {
            match offset {
                1 => &["--context-extract-here"],
                2 => &["--context-smart-extract"],
                3 => &["--context-extract"],
                4 => &["--context-extract-dialog"],
                5 => &["--context-open"],
                _ => return Ok(()),
            }
        };

        let Some(exe) = zipflow_exe() else {
            return Err(E_FAIL.into());
        };
        for path in paths.iter() {
            let _ = std::process::Command::new(&exe).args(flags).arg(path).spawn();
        }
        Ok(())
    }

    fn GetCommandString(
        &self,
        _cmd_id: usize,
        flags: u32,
        _reserved: *const u32,
        name_out: PSTR,
        name_out_len: u32,
    ) -> WinResult<()> {
        match flags {
            GCS_VALIDATEA | GCS_VALIDATEW => S_OK.ok(),
            GCS_VERBA => {
                if name_out.is_null() {
                    return Err(E_POINTER.into());
                }
                let verb = b"zipflow\0";
                let len = (name_out_len as usize).min(verb.len());
                unsafe {
                    ptr::copy_nonoverlapping(verb.as_ptr(), name_out.as_ptr(), len);
                }
                S_OK.ok()
            }
            GCS_VERBW => {
                if name_out.is_null() {
                    return Err(E_POINTER.into());
                }
                let verb = wide("zipflow");
                let len = (name_out_len as usize / 2).min(verb.len());
                unsafe {
                    ptr::copy_nonoverlapping(
                        verb.as_ptr(),
                        name_out.as_ptr().cast::<u16>(),
                        len,
                    );
                }
                S_OK.ok()
            }
            GCS_HELPTEXTA | GCS_HELPTEXTW => Err(E_NOTIMPL.into()),
            _ => Err(E_NOTIMPL.into()),
        }
    }
}

fn zipflow_exe() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let len = unsafe {
        GetModuleFileNameW(
            Some(HMODULE(ptr::with_exposed_provenance_mut(
                DLL_HMODULE.load(Ordering::SeqCst),
            ))),
            &mut buf,
        )
    } as usize;
    if len == 0 {
        return None;
    }
    let dll = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    let exe = dll.with_file_name("zipflow.exe");
    exe.is_file().then_some(exe)
}

fn make_hresult(sev: i32, fac: i32, code: i32) -> HRESULT {
    HRESULT((sev << 31) | (fac << 16) | code)
}

#[implement(IClassFactory)]
pub struct ZipFlowClassFactory;

impl IClassFactory_Impl for ZipFlowClassFactory_Impl {
    fn CreateInstance(
        &self,
        outer: WinRef<'_, IUnknown>,
        iface_id: *const GUID,
        obj_out: *mut *mut c_void,
    ) -> WinResult<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if iface_id.is_null() || obj_out.is_null() {
            return Err(E_POINTER.into());
        }
        let iface_id = unsafe { *iface_id };
        let obj_out = unsafe { &mut *obj_out };
        *obj_out = ptr::null_mut();
        match iface_id {
            IUnknown::IID => *obj_out = IUnknown::from(ZipFlowMenu::default()).into_raw(),
            IShellExtInit::IID => *obj_out = IShellExtInit::from(ZipFlowMenu::default()).into_raw(),
            IContextMenu::IID => *obj_out = IContextMenu::from(ZipFlowMenu::default()).into_raw(),
            _ => return Err(E_NOINTERFACE.into()),
        }
        Ok(())
    }

    fn LockServer(&self, lock: BOOL) -> WinResult<()> {
        if lock.as_bool() {
            INSTANCE_COUNT.fetch_add(1, Ordering::SeqCst);
        } else {
            INSTANCE_COUNT.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}
