//! COM InprocServer32 + Windows TSF Profile & Category registration (`regsvr32`).

use windows::core::{s, w, GUID, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, BOOL, E_FAIL, S_OK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT,
    KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIPCAP_COMLESS,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIPCAP_UIELEMENTENABLED, GUID_TFCAT_TIP_KEYBOARD,
    ITfCategoryMgr, ITfInputProcessorProfileMgr,
};

use crate::dll_path;
use crate::guid::{
    CLSID_STR, CLSID_LUMING_IME, DISPLAY_NAME, GUID_PROFILE_LUMING_IME, LANGID_ZH_CN, PROFILE_STR,
};

const ILOT_UNINSTALL: u32 = 0x0000_0001;

/// Invoke Windows `input.dll!InstallLayoutOrTip` dynamically so the profile appears/disappears
/// immediately in Windows 10/11 `Win+Space` without requiring sign-out.
fn call_install_layout_or_tip(flags: u32) {
    let tip_desc = format!("0804:{CLSID_STR}{PROFILE_STR}");
    let wide = to_wide_null(&tip_desc);
    unsafe {
        if let Ok(hmod) = LoadLibraryW(w!("input.dll")) {
            if let Some(proc_fn) = GetProcAddress(hmod, s!("InstallLayoutOrTip")) {
                type InstallLayoutOrTipFn = unsafe extern "system" fn(*const u16, u32) -> BOOL;
                let func: InstallLayoutOrTipFn = std::mem::transmute(proc_fn);
                let _ = func(wide.as_ptr(), flags);
            }
            let _ = FreeLibrary(hmod);
        }
    }
}

const CATEGORIES: &[GUID] = &[
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
    GUID_TFCAT_TIPCAP_COMLESS,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
];

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_reg_sz(root: HKEY, subkey: &str, name: Option<&str>, value: &str) -> windows::core::Result<()> {
    let sub_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(sub_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()?;
    }

    let val_w = to_wide_null(value);
    let bytes = unsafe {
        std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2)
    };
    let name_w = name.map(to_wide_null);
    let name_ptr = match name_w {
        Some(ref v) => PCWSTR(v.as_ptr()),
        None => PCWSTR::null(),
    };

    let res = unsafe { RegSetValueExW(hkey, name_ptr, 0, REG_SZ, Some(bytes)).ok() };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

pub fn register_server() -> windows::core::HRESULT {
    let Some(path) = dll_path() else {
        return E_FAIL;
    };

    let clsid_key = format!(r"CLSID\{CLSID_STR}");
    let inproc_key = format!(r"CLSID\{CLSID_STR}\InprocServer32");

    if set_reg_sz(HKEY_CLASSES_ROOT, &clsid_key, None, "Luming IME Text Service").is_err() {
        return E_FAIL;
    }
    if set_reg_sz(HKEY_CLASSES_ROOT, &inproc_key, None, &path).is_err() {
        return E_FAIL;
    }
    if set_reg_sz(HKEY_CLASSES_ROOT, &inproc_key, Some("ThreadingModel"), "Apartment").is_err() {
        return E_FAIL;
    }

    unsafe {
        let hr_co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = hr_co.is_ok();

        let reg_res = (|| -> windows::core::Result<()> {
            let mgr: ITfInputProcessorProfileMgr =
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
            let desc: Vec<u16> = DISPLAY_NAME.encode_utf16().collect();
            let icon: Vec<u16> = path.encode_utf16().collect();
            // Unregister any stale profile with the same GUID first so Windows refreshes display name & icon path.
            let _ = mgr.UnregisterProfile(
                &CLSID_LUMING_IME,
                LANGID_ZH_CN,
                &GUID_PROFILE_LUMING_IME,
                0,
            );
            mgr.RegisterProfile(
                &CLSID_LUMING_IME,
                LANGID_ZH_CN,
                &GUID_PROFILE_LUMING_IME,
                &desc,
                &icon,
                0,
                windows::Win32::UI::Input::KeyboardAndMouse::HKL::default(),
                0,
                true,
                0,
            )?;

            let cat: ITfCategoryMgr =
                CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
            for guid in CATEGORIES {
                cat.RegisterCategory(&CLSID_LUMING_IME, guid, &CLSID_LUMING_IME)?;
            }
            Ok(())
        })();

        if need_uninit {
            CoUninitialize();
        }

        match reg_res {
            Ok(()) => {
                call_install_layout_or_tip(0);
                S_OK
            }
            Err(e) => e.code(),
        }
    }
}

pub fn unregister_server() -> windows::core::HRESULT {
    call_install_layout_or_tip(ILOT_UNINSTALL);
    unsafe {
        let hr_co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = hr_co.is_ok();

        if let Ok(cat) =
            CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
        {
            for guid in CATEGORIES {
                let _ = cat.UnregisterCategory(&CLSID_LUMING_IME, guid, &CLSID_LUMING_IME);
            }
        }

        if let Ok(mgr) = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let _ = mgr.UnregisterProfile(&CLSID_LUMING_IME, LANGID_ZH_CN, &GUID_PROFILE_LUMING_IME, 0);
        }

        if need_uninit {
            CoUninitialize();
        }

        let clsid_key = to_wide_null(&format!(r"CLSID\{CLSID_STR}"));
        let _ = RegDeleteTreeW(HKEY_CLASSES_ROOT, PCWSTR(clsid_key.as_ptr()));
    }
    S_OK
}
