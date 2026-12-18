//! Resilient Named Pipe client inside `ime_tsf.dll`.
//! Designed for zero host-app freezes: short timeouts, auto-spawn server once per cooldown,
//! and graceful raw-key passthrough if server is unavailable.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ime_protocol::{read_frame, write_frame, Request, Response, PIPE_NAME};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
};

use crate::dll_path;

struct PipeHandle(HANDLE);

impl Drop for PipeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

impl Read for PipeHandle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        match unsafe { ReadFile(self.0, Some(buf), Some(&mut n), None) } {
            Ok(()) => Ok(n as usize),
            Err(e) => Err(io::Error::from_raw_os_error(e.code().0)),
        }
    }
}

impl Write for PipeHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut n = 0u32;
        match unsafe { WriteFile(self.0, Some(buf), Some(&mut n), None) } {
            Ok(()) => Ok(n as usize),
            Err(e) => Err(io::Error::from_raw_os_error(e.code().0)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct PipeClient {
    conn: Option<PipeHandle>,
    last_launch_attempt: Option<Instant>,
}

impl PipeClient {
    pub fn new() -> Self {
        Self {
            conn: None,
            last_launch_attempt: None,
        }
    }

    pub fn send(&mut self, req: &Request) -> Option<Response> {
        // Attempt on existing connection first; if broken, reconnect once.
        for attempt in 0..2 {
            if self.conn.is_none() {
                self.conn = self.connect(attempt == 0);
            }
            let Some(ref mut pipe) = self.conn else {
                return None;
            };
            let payload = req.encode();
            if write_frame(pipe, &payload).is_ok() {
                if let Ok(resp_bytes) = read_frame(pipe) {
                    if let Ok(resp) = Response::decode(&resp_bytes) {
                        return Some(resp);
                    }
                }
            }
            // Broken pipe -> drop and retry once.
            self.conn = None;
        }
        None
    }

    fn connect(&mut self, allow_autolaunch: bool) -> Option<PipeHandle> {
        if let Some(h) = open_pipe() {
            return Some(h);
        }
        if allow_autolaunch && self.should_try_launch() {
            self.last_launch_attempt = Some(Instant::now());
            try_launch_server();
            let wide = to_wide_null(PIPE_NAME);
            unsafe {
                let _ = WaitNamedPipeW(PCWSTR(wide.as_ptr()), 80);
            }
            return open_pipe();
        }
        None
    }

    fn should_try_launch(&self) -> bool {
        match self.last_launch_attempt {
            None => true,
            Some(t) => t.elapsed() >= Duration::from_secs(3),
        }
    }
}

fn open_pipe() -> Option<PipeHandle> {
    let wide = to_wide_null(PIPE_NAME);
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    match handle {
        Ok(h) if !h.is_invalid() => Some(PipeHandle(h)),
        _ => None,
    }
}

fn try_launch_server() {
    let Some(dll) = dll_path() else {
        return;
    };
    let Some(dir) = PathBuf::from(dll).parent().map(|p| p.to_path_buf()) else {
        return;
    };
    let server_exe = dir.join("Luming.exe");
    if !server_exe.is_file() {
        return;
    }
    let mut cmd_wide: Vec<u16> = format!("\"{}\" --background", server_exe.display())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        if CreateProcessW(
            PCWSTR::null(),
            PWSTR(cmd_wide.as_mut_ptr()),
            None,
            None,
            false,
            DETACHED_PROCESS | CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
        .is_ok()
        {
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }
    }
}
