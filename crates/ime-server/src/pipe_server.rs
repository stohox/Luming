//! Windows Named Pipe server (`\\.\pipe\LumingImePipe`) with AppContainer (UWP) ACL support.

use std::io::{self, Read, Write};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use ime_protocol::{read_frame, write_frame, Request, PIPE_NAME};
use windows::core::{PCWSTR, PSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, BOOL, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

use crate::host::{EngineHost, ServerEvent};

struct PipeStream(HANDLE);

impl Drop for PipeStream {
    fn drop(&mut self) {
        unsafe {
            let _ = FlushFileBuffers(self.0);
            let _ = DisconnectNamedPipe(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut read_bytes = 0u32;
        let res = unsafe { ReadFile(self.0, Some(buf), Some(&mut read_bytes), None) };
        match res {
            Ok(()) => Ok(read_bytes as usize),
            Err(e) => Err(io::Error::from_raw_os_error(e.code().0)),
        }
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut written = 0u32;
        let res = unsafe { WriteFile(self.0, Some(buf), Some(&mut written), None) };
        match res {
            Ok(()) => Ok(written as usize),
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

/// Create a named pipe instance granting read/write to Everyone (WD) and UWP AppContainers (AC).
fn create_pipe_instance() -> io::Result<HANDLE> {
    let pipe_name = to_wide_null(PIPE_NAME);
    // Low-integrity / AppContainer accessible DACL + Low Mandatory Label so Medium/Low/UWP apps
    // can always connect even if ime_server.exe is launched elevated.
    let sddl_full = to_wide_null("D:(A;;GRGW;;;WD)(A;;GRGW;;;AC)S:(ML;;NW;;;LW)");
    let sddl_fallback = to_wide_null("D:(A;;GRGW;;;WD)(A;;GRGW;;;AC)");
    let mut sd = PSECURITY_DESCRIPTOR::default();

    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_full.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .or_else(|_| {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_fallback.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        })
    };

    let sa = if ok.is_ok() {
        Some(SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: BOOL(0),
        })
    } else {
        None
    };

    let sa_ptr = sa.as_ref().map(|s| s as *const SECURITY_ATTRIBUTES);

    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(pipe_name.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            50,
            sa_ptr,
        )
    };

    if !sd.0.is_null() {
        unsafe {
            let _ = LocalFree(HLOCAL(sd.0));
        }
    }

    if handle.is_invalid() {
        Err(io::Error::last_os_error())
    } else {
        Ok(handle)
    }
}

// Keep unused import check clean if needed
#[allow(dead_code)]
fn _unused_markers() {
    let _ = ptr::null::<u8>();
    let _ = PSTR::null();
}

pub fn start_pipe_server<F>(
    host: Arc<Mutex<EngineHost>>,
    running: Arc<AtomicBool>,
    notify_ui: F,
) -> thread::JoinHandle<()>
where
    F: Fn(ServerEvent) + Send + Sync + 'static,
{
    let notify = Arc::new(notify_ui);
    thread::spawn(move || {
        while running.load(Ordering::Relaxed) {
            let Ok(handle) = create_pipe_instance() else {
                thread::sleep(std::time::Duration::from_millis(100));
                continue;
            };

            let connected = unsafe { ConnectNamedPipe(handle, None) };
            let ok = match connected {
                Ok(()) => true,
                Err(_) => unsafe { GetLastError() == ERROR_PIPE_CONNECTED },
            };

            if !ok {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                continue;
            }

            if !running.load(Ordering::Relaxed) {
                unsafe {
                    let _ = DisconnectNamedPipe(handle);
                    let _ = CloseHandle(handle);
                }
                break;
            }

            let raw_handle = handle.0 as usize;
            let host_clone = Arc::clone(&host);
            let notify_clone = Arc::clone(&notify);
            let running_clone = Arc::clone(&running);

            thread::spawn(move || {
                let mut stream = PipeStream(HANDLE(raw_handle as *mut _));
                while running_clone.load(Ordering::Relaxed) {
                    let Ok(frame) = read_frame(&mut stream) else {
                        break;
                    };
                    let Ok(req) = Request::decode(&frame) else {
                        break;
                    };
                    let (resp, evt) = {
                        let Ok(mut guard) = host_clone.lock() else {
                            break;
                        };
                        guard.handle_request(req)
                    };
                    let encoded = resp.encode();
                    if write_frame(&mut stream, &encoded).is_err() {
                        break;
                    }
                    if let Some(ev) = evt {
                        if matches!(ev, ServerEvent::Shutdown) {
                            running_clone.store(false, Ordering::SeqCst);
                        }
                        notify_clone(ev);
                    }
                }
            });
        }
    })
}
