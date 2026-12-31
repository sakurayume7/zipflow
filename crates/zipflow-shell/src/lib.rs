#![cfg(windows)]

mod menu;

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, E_NOINTERFACE, E_POINTER, HINSTANCE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::core::{BOOL, GUID, HRESULT, Interface};

pub(crate) static INSTANCE_COUNT: AtomicU32 = AtomicU32::new(0);
pub(crate) static DLL_HMODULE: AtomicUsize = AtomicUsize::new(0);

pub(crate) const CLS_ID: GUID = GUID::from_u128(0x7f4a9d2e_3b81_4c6f_9e12_a8d5c71b40f3);

#[unsafe(no_mangle)]
extern "system" fn DllMain(dll: HINSTANCE, reason: u32, _reserved: *const c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DLL_HMODULE.store(dll.0.expose_provenance(), Ordering::SeqCst);
    }
    true.into()
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if INSTANCE_COUNT.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(
    cls_id: *const GUID,
    iface_id: *const GUID,
    obj_out: *mut *mut c_void,
) -> HRESULT {
    if obj_out.is_null() || cls_id.is_null() || iface_id.is_null() {
        return E_POINTER;
    }
    unsafe {
        *obj_out = ptr::null_mut();
        if *cls_id != CLS_ID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        if *iface_id != IClassFactory::IID {
            return E_NOINTERFACE;
        }
        *obj_out = IClassFactory::from(menu::ZipFlowClassFactory).into_raw();
    }
    S_OK
}
