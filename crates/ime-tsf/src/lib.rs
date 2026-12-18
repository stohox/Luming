//! Thin Windows 64-bit TSF COM DLL (`luming_tsf.dll`) for 鹿鸣 Luming.
//! Exports standard COM in-proc server entry points (`DllMain`, `DllGetClassObject`,
//! `DllCanUnloadNow`, `DllRegisterServer`, `DllUnregisterServer`).

mod guid;
mod pipe_client;
mod register;
mod text_service;

use std::ffi::c_void;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

use windows::core::{implement, Interface, GUID, HRESULT, IUnknown};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, HINSTANCE,
    HMODULE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

use crate::guid::CLSID_LUMING_IME;
use crate::text_service::LumingTextService;

static DLL_HMODULE: AtomicUsize = AtomicUsize::new(0);
static OBJECT_COUNT: AtomicI32 = AtomicI32::new(0);

pub(crate) fn inc_object_count() {
    OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn dec_object_count() {
    OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
}

pub(crate) fn dll_path() -> Option<String> {
    let raw = DLL_HMODULE.load(Ordering::Relaxed);
    if raw == 0 {
        return None;
    }
    let hmod = HMODULE(raw as *mut _);
    let mut buf = [0u16; 512];
    let len = unsafe { GetModuleFileNameW(hmod, &mut buf) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    String::from_utf16(&buf[..len]).ok()
}

#[implement(IClassFactory)]
struct LumingClassFactory;

impl LumingClassFactory {
    fn new() -> Self {
        inc_object_count();
        Self
    }
}

impl Drop for LumingClassFactory {
    fn drop(&mut self) {
        dec_object_count();
    }
}

impl IClassFactory_Impl for LumingClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            *ppvobject = std::ptr::null_mut();
        }
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let service: IUnknown = LumingTextService::new().into();
        let hr = unsafe { service.query(riid, ppvobject) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(hr.into())
        }
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        if flock.as_bool() {
            inc_object_count();
        } else {
            dec_object_count();
        }
        Ok(())
    }
}

#[no_mangle]
pub extern "system" fn DllMain(
    hmodule: HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DLL_HMODULE.store(hmodule.0 as usize, Ordering::Relaxed);
        unsafe {
            let _ = DisableThreadLibraryCalls(HMODULE(hmodule.0));
        }
    }
    BOOL(1)
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    catch_unwind(|| {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
            if *rclsid != CLSID_LUMING_IME {
                return CLASS_E_CLASSNOTAVAILABLE;
            }
            let factory: IClassFactory = LumingClassFactory::new().into();
            factory.query(riid, ppv)
        }
    })
    .unwrap_or(E_FAIL)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECT_COUNT.load(Ordering::Relaxed) <= 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    catch_unwind(register::register_server).unwrap_or(E_FAIL)
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    catch_unwind(register::unregister_server).unwrap_or(E_FAIL)
}
