//! Core install, locked-DLL in-place upgrade, Windows "Installed Apps" registration,
//! de-elevated Medium-Integrity launch, and clean uninstallation logic for 鹿鸣 Luming.

use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, TokenPrimary, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    CreateProcessWithTokenW, OpenProcess, OpenProcessToken, CREATE_NO_WINDOW,
    LOGON_WITH_PROFILE, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INSTALL_DIR: &str = r"C:\Program Files\Luming";
const LEGACY_DIR: &str = r"C:\Program Files\ZenIme";
const UNINSTALL_REG_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LumingIME";
const RUN_REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

static EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

#[derive(Debug)]
pub struct PayloadEntry {
    pub name: String,
    pub data: Vec<u8>,
}

/// Unpack the compressed payload embedded in `Luming-Setup.exe`.
pub fn unpack_payload() -> Result<Vec<PayloadEntry>, String> {
    let buf = EMBEDDED_PAYLOAD;
    if buf.len() < 8 || &buf[..4] != b"LMG1" {
        return Err("安装包内置资源损坏（无效文件头）".to_string());
    }
    let count = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    let mut off = 8usize;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if off + 2 > buf.len() {
            return Err("安装包内置资源损坏（名称长度越界）".to_string());
        }
        let nlen = u16::from_le_bytes([buf[off], buf[off + 1]]) as usize;
        off += 2;
        if off + nlen + 4 > buf.len() {
            return Err("安装包内置资源损坏（数据长度越界）".to_string());
        }
        let name = String::from_utf8(buf[off..off + nlen].to_vec())
            .map_err(|_| "安装包文件名非有效 UTF-8".to_string())?;
        off += nlen;
        let clen = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        off += 4;
        if off + clen > buf.len() {
            return Err("安装包内置资源损坏（压缩体截断）".to_string());
        }
        let data = miniz_oxide::inflate::decompress_to_vec(&buf[off..off + clen])
            .map_err(|e| format!("解压 {name} 失败：{e:?}"))?;
        off += clen;
        entries.push(PayloadEntry { name, data });
    }
    Ok(entries)
}

/// Query currently installed version from HKLM Uninstall registry key (if any).
pub fn detect_installed_version() -> Option<String> {
    let sub = to_wide_null(UNINSTALL_REG_KEY);
    let val = to_wide_null("DisplayVersion");
    let mut buf = vec![0u16; 64];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .is_ok()
    };
    if ok && size >= 2 {
        let len = (size as usize / 2).saturating_sub(1);
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    if Path::new(INSTALL_DIR).join("Luming.exe").is_file() {
        return Some("已安装".to_string());
    }
    None
}

pub fn perform_install<F>(auto_start: bool, mut progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    progress(0.08, "正在校验内置组件…");
    let entries = unpack_payload()?;
    for required in ["Luming.exe", "luming_tsf.dll", "base.dict"] {
        if !entries.iter().any(|e| e.name == required) {
            return Err(format!("安装包未包含完整组件（缺少 {required}）"));
        }
    }
    let has_dll32 = entries.iter().any(|e| e.name == "luming_tsf32.dll");

    progress(0.18, "正在停止旧版服务并清理残留…");
    stop_running_servers();
    cleanup_legacy_zenime();

    let install_dir = PathBuf::from(INSTALL_DIR);
    fs::create_dir_all(&install_dir).map_err(|e| format!("创建安装目录失败：{e}"))?;

    progress(0.35, "正在释放 鹿鸣 Luming 核心文件…");
    let mut total_bytes = 0u64;
    for entry in &entries {
        total_bytes += entry.data.len() as u64;
        let dst = install_dir.join(&entry.name);
        write_file_with_locked_fallback(&dst, &entry.data)?;
    }

    progress(0.55, "正在写入卸载程序…");
    if let Ok(self_exe) = env::current_exe() {
        let uninstall_exe = install_dir.join("Uninstall.exe");
        if self_exe != uninstall_exe {
            if let Ok(self_bytes) = fs::read(&self_exe) {
                total_bytes += self_bytes.len() as u64;
                let _ = write_file_with_locked_fallback(&uninstall_exe, &self_bytes);
            }
        }
    }

    progress(0.68, "正在配置 UWP 沙箱读取权限…");
    let _ = run_hidden(
        "icacls.exe",
        &[INSTALL_DIR, "/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/Q"],
    );

    progress(0.80, "正在向 Windows TSF 注册输入法（64 位 / 32 位）…");
    // COM registration is bitness-specific: a 32-bit host can only load a 32-bit
    // InprocServer32 DLL. Register the 32-bit shell with SysWOW64's 32-bit regsvr32
    // so it lands in the WOW6432Node CLSID view, then the 64-bit shell with the
    // default (System32) regsvr32. Register 64-bit last so the shared TSF language
    // profile keeps pointing at the 64-bit DLL for its icon.
    if has_dll32 {
        let regsvr32_32 = syswow64_regsvr32();
        let dll32_path = install_dir.join("luming_tsf32.dll");
        if regsvr32_32.is_file() {
            let code32 = run_hidden(
                &regsvr32_32.to_string_lossy(),
                &["/s", &dll32_path.to_string_lossy()],
            )?;
            if code32 != 0 {
                return Err(format!("32 位 regsvr32 注册输入法失败（退出码 {code32}）"));
            }
        }
    }
    let dll_path = install_dir.join("luming_tsf.dll");
    let reg_code = run_hidden(
        "regsvr32.exe",
        &["/s", &dll_path.to_string_lossy()],
    )?;
    if reg_code != 0 {
        return Err(format!("regsvr32 注册输入法失败（退出码 {reg_code}）"));
    }

    progress(0.90, "正在注册系统「已安装的应用」与开机自启…");
    write_uninstall_registry(&install_dir, (total_bytes / 1024).max(1) as u32)?;
    configure_autostart(&install_dir, auto_start);

    progress(0.96, "正在以标准用户权限启动 鹿鸣 Luming…");
    let exe_path = install_dir.join("Luming.exe");
    launch_deelevated(&exe_path, "--background");

    progress(1.0, "安装完成！按 Win + Space 选择「鹿鸣 Luming」即可开始打字。");
    Ok(())
}

pub fn perform_uninstall<F>(purge_user_data: bool, mut progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    progress(0.15, "正在停止 鹿鸣 Luming 服务…");
    stop_running_servers();

    let install_dir = PathBuf::from(INSTALL_DIR);
    progress(0.35, "正在从 Windows TSF 注销输入法（64 位 / 32 位）…");
    let dll32_path = install_dir.join("luming_tsf32.dll");
    if dll32_path.is_file() {
        let regsvr32_32 = syswow64_regsvr32();
        if regsvr32_32.is_file() {
            let _ = run_hidden(
                &regsvr32_32.to_string_lossy(),
                &["/u", "/s", &dll32_path.to_string_lossy()],
            );
        }
    }
    let dll_path = install_dir.join("luming_tsf.dll");
    if dll_path.is_file() {
        let _ = run_hidden("regsvr32.exe", &["/u", "/s", &dll_path.to_string_lossy()]);
    }
    cleanup_legacy_zenime();

    progress(0.55, "正在清理开机自启与系统应用列表…");
    delete_reg_value(HKEY_CURRENT_USER, RUN_REG_KEY, "LumingIME");
    delete_reg_value(HKEY_CURRENT_USER, RUN_REG_KEY, "ZenIME");
    delete_reg_tree(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY);

    progress(0.75, "正在删除程序文件…");
    for name in ["Luming.exe", "base.dict", "luming_tsf.dll", "luming_tsf32.dll"] {
        let p = install_dir.join(name);
        if p.exists() && fs::remove_file(&p).is_err() {
            schedule_delete_on_reboot(&p);
        }
    }
    // Schedule any old renamed DLLs and Uninstall.exe itself for cleanup
    if let Ok(rd) = fs::read_dir(&install_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if fs::remove_file(&p).is_err() {
                schedule_delete_on_reboot(&p);
            }
        }
    }
    if fs::remove_dir(&install_dir).is_err() {
        schedule_delete_on_reboot(&install_dir);
    }

    if purge_user_data {
        progress(0.90, "正在清除个人词库与配置…");
        if let Ok(appdata) = env::var("APPDATA") {
            let _ = fs::remove_dir_all(PathBuf::from(appdata).join("Luming"));
        }
    }

    // Spawn a tiny detached delayed self-delete if running from inside C:\Program Files\Luming
    if let Ok(self_exe) = env::current_exe() {
        if self_exe.starts_with(&install_dir) {
            let cmd = format!(
                "ping 127.0.0.1 -n 3 >nul & del /f /q \"{}\" >nul 2>&1 & rmdir /q \"{}\" >nul 2>&1",
                self_exe.display(),
                install_dir.display()
            );
            let _ = Command::new("cmd.exe")
                .args(["/C", &cmd])
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn();
        }
    }

    progress(1.0, "鹿鸣 Luming 已卸载完成。");
    Ok(())
}

/// Launch `Luming.exe` without `--background` so the user immediately sees the offline pad.
pub fn open_luming_pad_deelevated() {
    let exe_path = PathBuf::from(INSTALL_DIR).join("Luming.exe");
    if exe_path.is_file() {
        launch_deelevated(&exe_path, "");
    }
}

fn write_file_with_locked_fallback(dst: &Path, bytes: &[u8]) -> Result<(), String> {
    match fs::write(dst, bytes) {
        Ok(()) => Ok(()),
        Err(_) if dst.exists() => {
            // File is locked by a host process (typical for luming_tsf.dll):
            // Windows permits renaming a loaded DLL in-place, then writing the new file!
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup = dst.with_extension(format!("dll.old.{ts}"));
            fs::rename(dst, &backup)
                .map_err(|e| format!("无法替换被占用的文件 {}：{e}", dst.display()))?;
            schedule_delete_on_reboot(&backup);
            fs::write(dst, bytes)
                .map_err(|e| format!("写入新文件 {} 失败：{e}", dst.display()))?;
            Ok(())
        }
        Err(e) => Err(format!("写入文件 {} 失败：{e}", dst.display())),
    }
}

fn schedule_delete_on_reboot(path: &Path) {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let _ = MoveFileExW(PCWSTR(wide.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
    }
}

fn stop_running_servers() {
    let _ = run_hidden("taskkill.exe", &["/F", "/IM", "Luming.exe"]);
    let _ = run_hidden("taskkill.exe", &["/F", "/IM", "ime_server.exe"]);
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn cleanup_legacy_zenime() {
    let legacy = PathBuf::from(LEGACY_DIR);
    let legacy_dll = legacy.join("ime_tsf.dll");
    if legacy_dll.is_file() {
        let _ = run_hidden("regsvr32.exe", &["/u", "/s", &legacy_dll.to_string_lossy()]);
    }
    if legacy.exists() {
        let _ = fs::remove_dir_all(&legacy);
    }
}

/// Absolute path to the 32-bit `regsvr32.exe` (SysWOW64), used to write the 32-bit COM view.
fn syswow64_regsvr32() -> PathBuf {
    let sysroot = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(sysroot).join("SysWOW64").join("regsvr32.exe")
}

fn run_hidden(program: &str, args: &[&str]) -> Result<i32, String> {
    let status = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()
        .map_err(|e| format!("启动 {program} 失败：{e}"))?;
    Ok(status.code().unwrap_or(-1))
}

fn configure_autostart(install_dir: &Path, enabled: bool) {
    delete_reg_value(HKEY_CURRENT_USER, RUN_REG_KEY, "ZenIME");
    if enabled {
        let cmd = format!("\"{}\" --background", install_dir.join("Luming.exe").display());
        let _ = set_reg_sz(HKEY_CURRENT_USER, RUN_REG_KEY, "LumingIME", &cmd);
    } else {
        delete_reg_value(HKEY_CURRENT_USER, RUN_REG_KEY, "LumingIME");
    }
}

fn write_uninstall_registry(install_dir: &Path, size_kb: u32) -> Result<(), String> {
    let exe = install_dir.join("Luming.exe");
    let uninst = install_dir.join("Uninstall.exe");
    let uninst_cmd = format!("\"{}\" --uninstall", uninst.display());
    let icon_val = format!("{},0", exe.display());

    set_reg_sz(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "DisplayName", "鹿鸣 Luming 输入法")?;
    set_reg_sz(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "DisplayVersion", APP_VERSION)?;
    set_reg_sz(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "Publisher", "stohox")?;
    set_reg_sz(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "DisplayIcon", &icon_val)?;
    set_reg_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_REG_KEY,
        "InstallLocation",
        &install_dir.to_string_lossy(),
    )?;
    set_reg_sz(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "UninstallString", &uninst_cmd)?;
    set_reg_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_REG_KEY,
        "URLInfoAbout",
        "https://github.com/stohox/Luming",
    )?;
    set_reg_dword(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "EstimatedSize", size_kb)?;
    set_reg_dword(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "NoModify", 1)?;
    set_reg_dword(HKEY_LOCAL_MACHINE, UNINSTALL_REG_KEY, "NoRepair", 1)?;
    Ok(())
}

/// Launch `exe` with the desktop shell's non-elevated token (Medium Integrity) so `Luming.exe`
/// runs in the normal user session even though `Luming-Setup.exe` is elevated.
fn launch_deelevated(exe: &Path, args: &str) {
    let cmd_line = if args.is_empty() {
        format!("\"{}\"", exe.display())
    } else {
        format!("\"{}\" {}", exe.display(), args)
    };
    let mut cmd_wide = to_wide_null(&cmd_line);

    unsafe {
        let shell_hwnd = GetShellWindow();
        if !shell_hwnd.is_invalid() {
            let mut shell_pid: u32 = 0;
            GetWindowThreadProcessId(shell_hwnd, Some(&mut shell_pid));
            if shell_pid != 0 {
                if let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, shell_pid) {
                    let mut htok = HANDLE::default();
                    if OpenProcessToken(hproc, TOKEN_DUPLICATE, &mut htok).is_ok() {
                        let mut dup_tok = HANDLE::default();
                        let access =
                            TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT;
                        if DuplicateTokenEx(
                            htok,
                            access,
                            None,
                            SecurityImpersonation,
                            TokenPrimary,
                            &mut dup_tok,
                        )
                        .is_ok()
                        {
                            let si = STARTUPINFOW {
                                cb: std::mem::size_of::<STARTUPINFOW>() as u32,
                                ..Default::default()
                            };
                            let mut pi = PROCESS_INFORMATION::default();
                            let ok = CreateProcessWithTokenW(
                                dup_tok,
                                LOGON_WITH_PROFILE,
                                PCWSTR::null(),
                                PWSTR(cmd_wide.as_mut_ptr()),
                                Default::default(),
                                None,
                                PCWSTR::null(),
                                &si,
                                &mut pi,
                            )
                            .is_ok();
                            if ok {
                                let _ = CloseHandle(pi.hThread);
                                let _ = CloseHandle(pi.hProcess);
                                let _ = CloseHandle(dup_tok);
                                let _ = CloseHandle(htok);
                                let _ = CloseHandle(hproc);
                                return;
                            }
                            let _ = CloseHandle(dup_tok);
                        }
                        let _ = CloseHandle(htok);
                    }
                    let _ = CloseHandle(hproc);
                }
            }
        }
    }

    // Fallback if shell token unavailable
    let mut cmd = Command::new(exe);
    if !args.is_empty() {
        cmd.arg(args);
    }
    let _ = cmd.spawn();
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_reg_sz(root: HKEY, subkey: &str, name: &str, value: &str) -> Result<(), String> {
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
        .ok()
        .map_err(|e| format!("打开注册表 {subkey} 失败：{e}"))?;

        let name_w = to_wide_null(name);
        let val_w = to_wide_null(value);
        let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
        let res = RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| format!("写入注册表 {name} 失败：{e}"));
        let _ = RegCloseKey(hkey);
        res
    }
}

fn set_reg_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> Result<(), String> {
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
        .ok()
        .map_err(|e| format!("打开注册表 {subkey} 失败：{e}"))?;

        let name_w = to_wide_null(name);
        let bytes = value.to_le_bytes();
        let res = RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes))
            .ok()
            .map_err(|e| format!("写入注册表 {name} 失败：{e}"));
        let _ = RegCloseKey(hkey);
        res
    }
}

fn delete_reg_value(root: HKEY, subkey: &str, name: &str) {
    let sub_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    unsafe {
        if RegCreateKeyExW(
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
        .is_ok()
        {
            let name_w = to_wide_null(name);
            let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn delete_reg_tree(root: HKEY, subkey: &str) {
    let sub_w = to_wide_null(subkey);
    unsafe {
        let _ = RegDeleteTreeW(root, PCWSTR(sub_w.as_ptr()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_payload_unpacks_valid_bundle() {
        let entries = unpack_payload().expect("payload header should be valid");
        if !entries.is_empty() {
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert!(names.contains(&"Luming.exe"));
            assert!(names.contains(&"luming_tsf.dll"));
            assert!(names.contains(&"base.dict"));
            assert!(names.contains(&"luming_tsf32.dll"));
            for e in &entries {
                assert!(e.data.len() > 100_000, "{} unexpectedly small", e.name);
            }
        }
    }
}
