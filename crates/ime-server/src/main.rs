//! 鹿鸣 Luming background engine, multi-skin Direct2D candidate UI & offline pad (`Luming.exe`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chat_window;
mod config;
mod host;
mod localtime;
mod pipe_server;
mod skin;
mod ui;
mod updater;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

use crate::host::{EngineHost, ServerEvent};

fn main() {
    let background = std::env::args().any(|a| a == "--background" || a == "-b");

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    // Enforce single running instance per user session.
    // If the user manually double-clicked Luming.exe while already running, wake its offline pad!
    let _mutex = unsafe { CreateMutexW(None, false, w!("Local\\LumingImeServerSingleton")) };
    if unsafe { GetLastError() == ERROR_ALREADY_EXISTS } {
        if !background {
            ui::wake_existing_instance();
        }
        unsafe {
            CoUninitialize();
        }
        return;
    }

    let host = Arc::new(Mutex::new(EngineHost::new()));
    let running = Arc::new(AtomicBool::new(true));

    let Ok(hwnd) = ui::create_ui_window() else {
        unsafe {
            CoUninitialize();
        }
        return;
    };
    let hwnd_raw = hwnd.0 as usize;

    let _pipe_thread = pipe_server::start_pipe_server(
        Arc::clone(&host),
        Arc::clone(&running),
        move |evt| match evt {
            ServerEvent::UiChanged => ui::post_ui_update(hwnd_raw),
            ServerEvent::Shutdown => ui::post_shutdown(hwnd_raw),
        },
    );

    let _ = ui::attach_and_run_loop(hwnd, host, running, !background);

    unsafe {
        CoUninitialize();
    }
}
