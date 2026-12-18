//! Minimalist Direct2D + DirectWrite horizontal candidate window & System Tray Icon.
//! Zero floating desktop status bar; Per-Monitor V2 DPI aware; auto Light/Dark theme.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ime_engine::InputScheme;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW, MonitorFromPoint,
    RoundRect, SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HICON, HWND_TOPMOST, ICONINFO, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP,
    WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{app_data_dir, ThemeMode};
use crate::host::{EngineHost, UiSnapshot};

pub const WM_ZEN_UI_UPDATE: u32 = WM_APP + 1;
pub const WM_ZEN_SHUTDOWN: u32 = WM_APP + 2;
const WM_TRAY_ICON: u32 = WM_APP + 10;

const TRAY_ID: u32 = 1;
const CMD_TOGGLE_MODE: usize = 1001;
const CMD_SCHEME_FULL: usize = 1002;
const CMD_SCHEME_XIAOHE: usize = 1003;
const CMD_SCHEME_ZIRANMA: usize = 1004;
const CMD_OPEN_DIR: usize = 1005;
const CMD_RELOAD: usize = 1006;
const CMD_EXIT: usize = 1007;

struct Palette {
    bg: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    preedit: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    index: D2D1_COLOR_F,
    pill: D2D1_COLOR_F,
    pill_text: D2D1_COLOR_F,
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn is_system_dark_mode() -> bool {
    let mut val: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    res.is_ok() && val == 0
}

fn palette_for(mode: ThemeMode) -> Palette {
    let dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => is_system_dark_mode(),
    };
    if dark {
        Palette {
            bg: rgba(32, 32, 36, 1.0),
            border: rgba(66, 66, 74, 1.0),
            preedit: rgba(138, 180, 248, 1.0),
            text: rgba(242, 242, 245, 1.0),
            index: rgba(154, 160, 166, 1.0),
            pill: rgba(56, 114, 214, 1.0),
            pill_text: rgba(255, 255, 255, 1.0),
        }
    } else {
        Palette {
            bg: rgba(252, 252, 254, 1.0),
            border: rgba(214, 218, 226, 1.0),
            preedit: rgba(24, 100, 210, 1.0),
            text: rgba(28, 30, 36, 1.0),
            index: rgba(120, 126, 138, 1.0),
            pill: rgba(24, 100, 210, 1.0),
            pill_text: rgba(255, 255, 255, 1.0),
        }
    }
}

struct UiState {
    hwnd: HWND,
    host: Arc<Mutex<EngineHost>>,
    running: Arc<AtomicBool>,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    fmt_preedit: IDWriteTextFormat,
    fmt_cand: IDWriteTextFormat,
    fmt_meta: IDWriteTextFormat,
    icon_cn: HICON,
    icon_en: HICON,
    last_tray_cn: bool,
    snapshot: UiSnapshot,
}

impl UiState {
    fn new(
        hwnd: HWND,
        host: Arc<Mutex<EngineHost>>,
        running: Arc<AtomicBool>,
    ) -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let (font_name, font_size, snapshot) = {
            let guard = host.lock().unwrap();
            (
                guard.config.font_name.clone(),
                guard.config.font_size,
                guard.snapshot(),
            )
        };

        let (fmt_preedit, fmt_cand, fmt_meta) =
            create_text_formats(&dwrite_factory, &font_name, font_size)?;

        let icon_cn = create_tray_icon("中", 0xD26418); // BGR blue accent
        let icon_en = create_tray_icon("英", 0x585450); // BGR neutral slate

        let st = Self {
            hwnd,
            host,
            running,
            d2d_factory,
            dwrite_factory,
            render_target: None,
            fmt_preedit,
            fmt_cand,
            fmt_meta,
            icon_cn,
            icon_en,
            last_tray_cn: snapshot.is_chinese,
            snapshot,
        };
        st.add_tray_icon();
        Ok(st)
    }

    fn add_tray_icon(&self) {
        let mut nid = self.build_nid();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &mut nid);
        }
    }

    fn update_tray_icon(&mut self) {
        let mut nid = self.build_nid();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &mut nid);
        }
        self.last_tray_cn = self.snapshot.is_chinese;
    }

    fn remove_tray_icon(&self) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if !self.icon_cn.is_invalid() {
                let _ = DestroyIcon(self.icon_cn);
            }
            if !self.icon_en.is_invalid() {
                let _ = DestroyIcon(self.icon_en);
            }
        }
    }

    fn build_nid(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: if self.snapshot.is_chinese {
                self.icon_cn
            } else {
                self.icon_en
            },
            ..Default::default()
        };
        let tip = format!(
            "ZenIME - {} ({})",
            if self.snapshot.is_chinese {
                "中文"
            } else {
                "英文"
            },
            self.snapshot.scheme.display_name()
        );
        let wide: Vec<u16> = tip.encode_utf16().collect();
        let n = wide.len().min(nid.szTip.len() - 1);
        nid.szTip[..n].copy_from_slice(&wide[..n]);
        nid
    }

    fn refresh_from_host(&mut self) {
        let snap = {
            let guard = self.host.lock().unwrap();
            guard.snapshot()
        };
        let tray_dirty =
            snap.is_chinese != self.last_tray_cn || snap.scheme != self.snapshot.scheme;
        self.snapshot = snap;
        if tray_dirty {
            self.update_tray_icon();
        }
        self.layout_and_render();
    }

    fn measure_text(&self, text: &str, fmt: &IDWriteTextFormat) -> (f32, f32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) =
            (unsafe { self.dwrite_factory.CreateTextLayout(&wide, fmt, 2000.0, 200.0) })
        else {
            return (text.chars().count() as f32 * 14.0, 20.0);
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            (metrics.widthIncludingTrailingWhitespace.ceil(), metrics.height.ceil())
        } else {
            (text.chars().count() as f32 * 14.0, 20.0)
        }
    }

    fn layout_and_render(&mut self) {
        let Some(view) = self.snapshot.candidates.clone() else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return;
        };

        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let dpi_f = if dpi == 0 { 96.0 } else { dpi as f32 };
        let scale = dpi_f / 96.0;

        let pad_x = 12.0f32;
        let pad_y = 8.0f32;
        let item_gap = 12.0f32;
        let pill_pad_x = 7.0f32;
        let pill_pad_y = 3.0f32;

        let (pre_w, pre_h) = self.measure_text(&view.preedit, &self.fmt_preedit);
        let page_str = if view.total_pages > 1 {
            format!("{}/{}", view.page_index + 1, view.total_pages)
        } else {
            String::new()
        };
        let (page_w, _) = if page_str.is_empty() {
            (0.0, 0.0)
        } else {
            self.measure_text(&page_str, &self.fmt_meta)
        };

        let mut items_w = 0.0f32;
        let mut row2_h = 22.0f32;
        for (i, item) in view.page_items.iter().enumerate() {
            let label = format!("{}.{}", i + 1, item);
            let (w, h) = self.measure_text(&label, &self.fmt_cand);
            items_w += w + pill_pad_x * 2.0;
            if i + 1 < view.page_items.len() {
                items_w += item_gap;
            }
            if h > row2_h {
                row2_h = h;
            }
        }

        let top_w = pre_w + if page_w > 0.0 { page_w + 18.0 } else { 0.0 };
        let logical_w = top_w.max(items_w).max(120.0) + pad_x * 2.0;
        let logical_h = pad_y + pre_h.max(18.0) + 6.0 + row2_h + pill_pad_y * 2.0 + pad_y;

        let phys_w = (logical_w * scale).ceil() as i32;
        let phys_h = (logical_h * scale).ceil() as i32;

        // Position near caret, clamped to current monitor work area
        let (cx, cy, _cw, ch) = self.snapshot.caret;
        let mut win_x = cx;
        let mut win_y = cy + ch.max(18) + 6;

        let hmon = unsafe { MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
            let work = mi.rcWork;
            if win_x + phys_w > work.right - 8 {
                win_x = (work.right - phys_w - 8).max(work.left + 8);
            }
            if win_x < work.left + 8 {
                win_x = work.left + 8;
            }
            if win_y + phys_h > work.bottom - 8 {
                // Flip neatly above caret
                win_y = (cy - phys_h - 6).max(work.top + 8);
            }
            if win_y < work.top + 8 {
                win_y = work.top + 8;
            }
        }

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                win_x,
                win_y,
                phys_w,
                phys_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        self.paint_d2d(
            dpi_f,
            phys_w as u32,
            phys_h as u32,
            logical_w,
            logical_h,
            &view,
            &page_str,
            pad_x,
            pad_y,
            pre_h.max(18.0),
            row2_h,
            item_gap,
            pill_pad_x,
            pill_pad_y,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_d2d(
        &mut self,
        dpi_f: f32,
        phys_w: u32,
        phys_h: u32,
        logical_w: f32,
        logical_h: f32,
        view: &ime_engine::CandidateView,
        page_str: &str,
        pad_x: f32,
        pad_y: f32,
        pre_h: f32,
        row2_h: f32,
        item_gap: f32,
        pill_pad_x: f32,
        pill_pad_y: f32,
    ) {
        let theme = self.host.lock().unwrap().config.theme;
        let pal = palette_for(theme);

        if self.render_target.is_none() {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES::default();
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: phys_w.max(1),
                    height: phys_h.max(1),
                },
                ..Default::default()
            };
            if let Ok(rt) = unsafe {
                self.d2d_factory
                    .CreateHwndRenderTarget(&rt_props, &hwnd_props)
            } {
                self.render_target = Some(rt);
            } else {
                return;
            }
        }

        let Some(ref rt) = self.render_target else {
            return;
        };

        let _ = unsafe {
            rt.SetDpi(dpi_f, dpi_f);
            rt.Resize(&D2D_SIZE_U {
                width: phys_w.max(1),
                height: phys_h.max(1),
            })
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.bg));

            if let Ok(border_brush) = rt.CreateSolidColorBrush(&pal.border, None) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: logical_w - 0.5,
                        bottom: logical_h - 0.5,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                rt.DrawRoundedRectangle(&rr, &border_brush, 1.0, None);
            }

            // Row 1: Preedit string
            if let Ok(pre_brush) = rt.CreateSolidColorBrush(&pal.preedit, None) {
                let wide: Vec<u16> = view.preedit.encode_utf16().collect();
                rt.DrawText(
                    &wide,
                    &self.fmt_preedit,
                    &D2D_RECT_F {
                        left: pad_x,
                        top: pad_y,
                        right: logical_w - pad_x,
                        bottom: pad_y + pre_h + 2.0,
                    },
                    &pre_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    Default::default(),
                );
            }

            // Page indicator (top-right)
            if !page_str.is_empty() {
                if let Ok(idx_brush) = rt.CreateSolidColorBrush(&pal.index, None) {
                    let (pw, _) = self.measure_text(page_str, &self.fmt_meta);
                    let wide: Vec<u16> = page_str.encode_utf16().collect();
                    rt.DrawText(
                        &wide,
                        &self.fmt_meta,
                        &D2D_RECT_F {
                            left: logical_w - pad_x - pw - 2.0,
                            top: pad_y + 1.0,
                            right: logical_w - pad_x,
                            bottom: pad_y + pre_h + 2.0,
                        },
                        &idx_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        Default::default(),
                    );
                }
            }

            // Row 2: Horizontal candidates
            let row2_y = pad_y + pre_h + 6.0;
            let mut x = pad_x;

            let text_brush = rt.CreateSolidColorBrush(&pal.text, None).ok();
            let pill_brush = rt.CreateSolidColorBrush(&pal.pill, None).ok();
            let pill_text_brush = rt.CreateSolidColorBrush(&pal.pill_text, None).ok();

            for (i, cand) in view.page_items.iter().enumerate() {
                let label = format!("{}.{}", i + 1, cand);
                let (tw, _) = self.measure_text(&label, &self.fmt_cand);
                let box_w = tw + pill_pad_x * 2.0;
                let box_h = row2_h + pill_pad_y * 2.0;
                let is_active = i == view.highlight_in_page;

                if is_active {
                    if let Some(ref pb) = pill_brush {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x,
                                top: row2_y,
                                right: x + box_w,
                                bottom: row2_y + box_h,
                            },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        rt.FillRoundedRectangle(&rr, pb);
                    }
                }

                let brush = if is_active {
                    pill_text_brush.as_ref()
                } else {
                    text_brush.as_ref()
                };
                if let Some(b) = brush {
                    let wide: Vec<u16> = label.encode_utf16().collect();
                    rt.DrawText(
                        &wide,
                        &self.fmt_cand,
                        &D2D_RECT_F {
                            left: x + pill_pad_x,
                            top: row2_y + pill_pad_y,
                            right: x + box_w,
                            bottom: row2_y + box_h,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        Default::default(),
                    );
                }
                x += box_w + item_gap;
            }

            let _ = D2D_POINT_2F::default();
            if rt.EndDraw(None, None).is_err() {
                // Device lost -> recreate render target on next frame
                self.render_target = None;
            }
        }
    }

    fn show_tray_menu(&self) {
        let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        let (is_cn, scheme) = {
            let g = self.host.lock().unwrap();
            (g.global_is_chinese, g.config.scheme)
        };

        let mode_label = if is_cn {
            "当前：中文（点击切为英文 / Shift）"
        } else {
            "当前：英文（点击切为中文 / Shift）"
        };

        unsafe {
            append_menu_item(hmenu, CMD_TOGGLE_MODE, mode_label, false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(
                hmenu,
                CMD_SCHEME_FULL,
                "全拼（默认）",
                scheme == InputScheme::FullPinyin,
            );
            append_menu_item(
                hmenu,
                CMD_SCHEME_XIAOHE,
                "小鹤双拼",
                scheme == InputScheme::DoubleXiaohe,
            );
            append_menu_item(
                hmenu,
                CMD_SCHEME_ZIRANMA,
                "自然码双拼",
                scheme == InputScheme::DoubleZiranma,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, CMD_OPEN_DIR, "打开配置与词库目录", false);
            append_menu_item(hmenu, CMD_RELOAD, "重新加载配置", false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, CMD_EXIT, "退出 ZenIME 服务", false);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);
        }
    }

    fn handle_command(&mut self, cmd: usize) {
        match cmd {
            CMD_TOGGLE_MODE => {
                self.host.lock().unwrap().toggle_global_mode();
                self.refresh_from_host();
            }
            CMD_SCHEME_FULL => {
                self.host
                    .lock()
                    .unwrap()
                    .set_scheme(InputScheme::FullPinyin);
                self.refresh_from_host();
            }
            CMD_SCHEME_XIAOHE => {
                self.host
                    .lock()
                    .unwrap()
                    .set_scheme(InputScheme::DoubleXiaohe);
                self.refresh_from_host();
            }
            CMD_SCHEME_ZIRANMA => {
                self.host
                    .lock()
                    .unwrap()
                    .set_scheme(InputScheme::DoubleZiranma);
                self.refresh_from_host();
            }
            CMD_OPEN_DIR => {
                let dir = app_data_dir();
                let _ = std::fs::create_dir_all(&dir);
                let wide: Vec<u16> = OsStr::new(&dir)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                unsafe {
                    ShellExecuteW(
                        HWND::default(),
                        w!("open"),
                        PCWSTR(wide.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOW,
                    );
                }
            }
            CMD_RELOAD => {
                self.host.lock().unwrap().reload_config();
                self.refresh_from_host();
            }
            CMD_EXIT => {
                self.running.store(false, Ordering::SeqCst);
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            _ => {}
        }
    }
}

unsafe fn append_menu_item(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: usize,
    text: &str,
    checked: bool,
) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    let _ = AppendMenuW(hmenu, flags, id, PCWSTR(wide.as_ptr()));
}

fn create_text_formats(
    factory: &IDWriteFactory,
    font_name: &str,
    font_size: f32,
) -> windows::core::Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)> {
    let font_w: Vec<u16> = font_name.encode_utf16().chain(std::iter::once(0)).collect();
    let locale = w!("zh-CN");
    unsafe {
        let fmt_preedit = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (font_size - 2.0).max(12.0),
            locale,
        )?;
        let fmt_cand = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size,
            locale,
        )?;
        let fmt_meta = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (font_size - 4.0).max(11.0),
            locale,
        )?;
        Ok((fmt_preedit, fmt_cand, fmt_meta))
    }
}

/// Draw a crisp 32x32 rounded badge tray icon showing `"中"` or `"英"` dynamically via GDI.
fn create_tray_icon(glyph: &str, bg_bgr: u32) -> HICON {
    unsafe {
        let size = 32i32;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hdc = CreateCompatibleDC(None);
        let Ok(hbm_color) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return HICON::default();
        };
        let old_bm = SelectObject(hdc, hbm_color);

        // Transparent clear + rounded rect
        let bg_brush = CreateSolidBrush(COLORREF(bg_bgr));
        let mut rc = RECT {
            left: 1,
            top: 1,
            right: size - 1,
            bottom: size - 1,
        };
        let _ = FillRect(hdc, &rc, bg_brush);
        let old_br = SelectObject(hdc, bg_brush);
        let _ = RoundRect(hdc, 1, 1, size - 1, size - 1, 8, 8);
        SelectObject(hdc, old_br);
        let _ = DeleteObject(bg_brush);

        let font = CreateFontW(
            22,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00FFFFFF));
        let mut wide: Vec<u16> = glyph.encode_utf16().collect();
        let _ = DrawTextW(hdc, &mut wide, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old_font);
        let _ = DeleteObject(font);

        // Ensure alpha channel is 0xFF for visible pixels
        if !bits.is_null() {
            let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
            for px in slice.iter_mut() {
                *px |= 0xFF00_0000;
            }
        }

        SelectObject(hdc, old_bm);

        let mut mask_bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_mask = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut mask_bits, None, 0)
            .unwrap_or(HBITMAP::default());

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();

        let _ = DeleteObject(hbm_color);
        if !hbm_mask.is_invalid() {
            let _ = DeleteObject(hbm_mask);
        }
        let _ = DeleteDC(hdc);
        let _ = HBRUSH::default();
        icon
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut UiState;
    if !ptr.is_null() {
        let state = &mut *ptr;
        match msg {
            WM_ZEN_UI_UPDATE => {
                state.refresh_from_host();
                return LRESULT(0);
            }
            WM_ZEN_SHUTDOWN => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_TRAY_ICON => {
                let mouse_msg = lparam.0 as u32;
                if mouse_msg == WM_RBUTTONUP {
                    state.show_tray_menu();
                } else if mouse_msg == WM_LBUTTONUP {
                    state.handle_command(CMD_TOGGLE_MODE);
                }
                return LRESULT(0);
            }
            WM_COMMAND => {
                state.handle_command(wparam.0 & 0xFFFF);
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                state.layout_and_render();
                return LRESULT(0);
            }
            WM_DESTROY => {
                state.remove_tray_icon();
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn create_ui_window() -> windows::core::Result<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("ZenImeCandidateWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            w!("ZenIME"),
            WS_POPUP,
            0,
            0,
            240,
            64,
            HWND::default(),
            None,
            hinstance,
            None,
        )?;
        Ok(hwnd)
    }
}

pub fn attach_and_run_loop(
    hwnd: HWND,
    host: Arc<Mutex<EngineHost>>,
    running: Arc<AtomicBool>,
) -> windows::core::Result<()> {
    let state = Box::new(UiState::new(hwnd, host, running)?);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

pub fn post_ui_update(hwnd_raw: usize) {
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_ZEN_UI_UPDATE, WPARAM(0), LPARAM(0));
    }
}

pub fn post_shutdown(hwnd_raw: usize) {
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_ZEN_SHUTDOWN, WPARAM(0), LPARAM(0));
    }
}
