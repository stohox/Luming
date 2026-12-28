//! Skin-aware Direct2D + DirectWrite horizontal candidate window & anti-aliased System Tray Icon.
//! Zero floating desktop status bar; Per-Monitor V2 DPI aware; auto Light/Dark theme + multi-skin.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ime_engine::InputScheme;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, GetMonitorInfoW, MonitorFromPoint, SelectObject,
    SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, HBITMAP, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, KillTimer, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowsHookExW, ShowWindow, TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HHOOK, HICON, HWND_TOPMOST, ICONINFO, KBDLLHOOKSTRUCT,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WH_KEYBOARD_LL,
    WM_APP, WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::chat_window;
use crate::config::{app_data_dir, SkinId};
use crate::host::{EngineHost, UiSnapshot};
use crate::skin::{
    apply_window_region, build_shape_geometry, resolve_skin, SkinPalette, TrayShape,
};

pub const WM_LUMING_UI_UPDATE: u32 = WM_APP + 1;
pub const WM_LUMING_SHUTDOWN: u32 = WM_APP + 2;
pub const WM_LUMING_OPEN_CHAT: u32 = WM_APP + 3;
const WM_LUMING_SHIFT_TAP: u32 = WM_APP + 4;
const WM_TRAY_ICON: u32 = WM_APP + 10;

static SHIFT_HOOK_HWND: AtomicUsize = AtomicUsize::new(0);
static SHIFT_TAP_PENDING: AtomicBool = AtomicBool::new(false);
static SHIFT_DOWN_MS: AtomicU64 = AtomicU64::new(0);

const TRAY_ID: u32 = 1;
/// Re-assert `HWND_TOPMOST` while composing. Windows shell surfaces (Start menu,
/// search, taskbar flyouts) live in a higher z-band and repeatedly hoist themselves;
/// our window only re-asserted on key events, so a flyout could bury the candidates
/// with no subsequent `WM_LUMING_UI_UPDATE` to pull them back.
const TIMER_REASSERT_TOPMOST: usize = 1;
const TOPMOST_REASSERT_MS: u32 = 200;
const CMD_OPEN_CHAT: usize = 1000;
const CMD_TOGGLE_MODE: usize = 1001;
const CMD_SCHEME_FULL: usize = 1002;
const CMD_SCHEME_XIAOHE: usize = 1003;
const CMD_SCHEME_ZIRANMA: usize = 1004;
const CMD_OPEN_DIR: usize = 1005;
const CMD_RELOAD: usize = 1006;
const CMD_EXIT: usize = 1007;
const CMD_CHECK_UPDATE: usize = 1008;
const CMD_SKIN_DEFAULT: usize = 1010;
const CMD_SKIN_STAR_RAIL: usize = 1011;
const CMD_SKIN_KNOCK_KNOCK: usize = 1012;
const CMD_SKIN_CYBER_HUD: usize = 1013;

struct UiState {
    hwnd: HWND,
    chat_hwnd: Option<HWND>,
    host: Arc<Mutex<EngineHost>>,
    running: Arc<AtomicBool>,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    fmt_preedit: IDWriteTextFormat,
    fmt_preedit_mono: IDWriteTextFormat,
    fmt_cand: IDWriteTextFormat,
    fmt_cand_active: IDWriteTextFormat,
    fmt_index: IDWriteTextFormat,
    fmt_meta: IDWriteTextFormat,
    icon_cn: HICON,
    icon_en: HICON,
    last_tray_cn: bool,
    last_tray_skin: SkinId,
    last_tray_dark: bool,
    last_region_key: (i32, i32, u8),
    snapshot: UiSnapshot,
    topmost_timer_active: bool,
}

/// Re-assert the topmost band without moving, resizing, activating or repainting
/// the candidate window. `SetWindowPos(HWND_TOPMOST, ...)` also restores the
/// `WS_EX_TOPMOST` style if the shell stripped it.
unsafe fn reassert_topmost(hwnd: HWND) {
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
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

        let (font_name, font_size, pal, snapshot) = {
            let guard = host.lock().unwrap();
            let pal = resolve_skin(guard.config.skin, guard.config.theme);
            (
                guard.config.font_name.clone(),
                guard.config.font_size,
                pal,
                guard.snapshot(),
            )
        };

        let (fmt_preedit, fmt_preedit_mono, fmt_cand, fmt_cand_active, fmt_index, fmt_meta) =
            create_text_formats(&dwrite_factory, &font_name, font_size)?;

        let (icon_cn, icon_en) = build_tray_icons(&pal);

        let st = Self {
            hwnd,
            chat_hwnd: None,
            host,
            running,
            d2d_factory,
            dwrite_factory,
            render_target: None,
            fmt_preedit,
            fmt_preedit_mono,
            fmt_cand,
            fmt_cand_active,
            fmt_index,
            fmt_meta,
            icon_cn,
            icon_en,
            last_tray_cn: snapshot.is_chinese,
            last_tray_skin: pal.skin,
            last_tray_dark: pal.is_dark,
            last_region_key: (0, 0, 255),
            snapshot,
            topmost_timer_active: false,
        };
        st.add_tray_icon();
        Ok(st)
    }

    fn current_palette(&self) -> SkinPalette {
        let guard = self.host.lock().unwrap();
        resolve_skin(guard.config.skin, guard.config.theme)
    }

    fn rebuild_tray_icons(&mut self, pal: &SkinPalette) {
        unsafe {
            if !self.icon_cn.is_invalid() {
                let _ = DestroyIcon(self.icon_cn);
            }
            if !self.icon_en.is_invalid() {
                let _ = DestroyIcon(self.icon_en);
            }
        }
        let (cn, en) = build_tray_icons(pal);
        self.icon_cn = cn;
        self.icon_en = en;
        self.last_tray_skin = pal.skin;
        self.last_tray_dark = pal.is_dark;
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
        let tip = if self.snapshot.skin == SkinId::Default {
            format!(
                "鹿鸣 Luming - {} ({})",
                if self.snapshot.is_chinese {
                    "中文"
                } else {
                    "英文"
                },
                self.snapshot.scheme.display_name()
            )
        } else {
            format!(
                "鹿鸣 Luming - {} ({} · {})",
                if self.snapshot.is_chinese {
                    "中文"
                } else {
                    "英文"
                },
                self.snapshot.scheme.display_name(),
                self.snapshot.skin.display_name()
            )
        };
        let wide: Vec<u16> = tip.encode_utf16().collect();
        let n = wide.len().min(nid.szTip.len() - 1);
        nid.szTip[..n].copy_from_slice(&wide[..n]);
        nid
    }

    fn start_topmost_timer(&mut self) {
        if !self.topmost_timer_active
            && unsafe {
                SetTimer(self.hwnd, TIMER_REASSERT_TOPMOST, TOPMOST_REASSERT_MS, None)
            } != 0
        {
            self.topmost_timer_active = true;
        }
    }

    fn stop_topmost_timer(&mut self) {
        if self.topmost_timer_active {
            let _ = unsafe { KillTimer(self.hwnd, TIMER_REASSERT_TOPMOST) };
            self.topmost_timer_active = false;
        }
    }

    fn refresh_from_host(&mut self) {
        let (snap, pal) = {
            let guard = self.host.lock().unwrap();
            (
                guard.snapshot(),
                resolve_skin(guard.config.skin, guard.config.theme),
            )
        };
        let icons_dirty = pal.skin != self.last_tray_skin || pal.is_dark != self.last_tray_dark;
        let tray_dirty = icons_dirty
            || snap.is_chinese != self.last_tray_cn
            || snap.scheme != self.snapshot.scheme
            || snap.skin != self.snapshot.skin;
        self.snapshot = snap;
        if icons_dirty {
            self.rebuild_tray_icons(&pal);
        }
        if tray_dirty {
            self.update_tray_icon();
        }
        self.layout_and_render();
    }

    fn reload_text_formats(&mut self) {
        let (font_name, font_size) = {
            let guard = self.host.lock().unwrap();
            (guard.config.font_name.clone(), guard.config.font_size)
        };
        if let Ok((p, pm, c, ca, idx, m)) =
            create_text_formats(&self.dwrite_factory, &font_name, font_size)
        {
            self.fmt_preedit = p;
            self.fmt_preedit_mono = pm;
            self.fmt_cand = c;
            self.fmt_cand_active = ca;
            self.fmt_index = idx;
            self.fmt_meta = m;
        }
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
            (
                metrics.widthIncludingTrailingWhitespace.ceil(),
                metrics.height.ceil(),
            )
        } else {
            (text.chars().count() as f32 * 14.0, 20.0)
        }
    }

    fn layout_and_render(&mut self) {
        let Some(view) = self.snapshot.candidates.clone() else {
            self.stop_topmost_timer();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return;
        };

        let pal = self.current_palette();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let dpi_f = if dpi == 0 { 96.0 } else { dpi as f32 };
        let scale = dpi_f / 96.0;

        let pad_left = if pal.accent_bar.is_some() { 15.0 } else { 13.0 };
        let pad_right = 13.0f32;
        let pad_y = 9.0f32;
        let divider_gap = 9.0f32;
        let item_gap = 8.0f32;
        let pill_pad_x = if pal.highlight_is_pill { 10.0 } else { 8.0 };
        let pill_pad_y = 3.0f32;
        let idx_gap = 4.0f32;

        let pre_fmt = if pal.use_mono_preedit {
            &self.fmt_preedit_mono
        } else {
            &self.fmt_preedit
        };
        let pre_display = if pal.preedit_prefix.is_empty() {
            view.preedit.clone()
        } else {
            format!("{}{}", pal.preedit_prefix, view.preedit)
        };
        let (pre_w, pre_h) = self.measure_text(&pre_display, pre_fmt);
        let page_str = if view.total_pages > 1 {
            if pal.skin == SkinId::CyberHud {
                format!("{:02}/{:02}", view.page_index + 1, view.total_pages)
            } else {
                format!("{}/{}", view.page_index + 1, view.total_pages)
            }
        } else {
            String::new()
        };
        let (page_w, _) = if page_str.is_empty() {
            (0.0, 0.0)
        } else {
            self.measure_text(&page_str, &self.fmt_meta)
        };

        let mut item_metrics: Vec<(String, f32, f32)> = Vec::with_capacity(view.page_items.len());
        let mut items_w = 0.0f32;
        let mut row2_h = 22.0f32;
        for (i, item) in view.page_items.iter().enumerate() {
            let idx_str = format!("{}", i + 1);
            let (iw, _) = self.measure_text(&idx_str, &self.fmt_index);
            let cand_fmt = if i == view.highlight_in_page {
                &self.fmt_cand_active
            } else {
                &self.fmt_cand
            };
            let (cw, ch) = self.measure_text(item, cand_fmt);
            let box_w = pill_pad_x * 2.0 + iw + idx_gap + cw;
            items_w += box_w;
            if i + 1 < view.page_items.len() {
                items_w += item_gap;
            }
            if ch > row2_h {
                row2_h = ch;
            }
            item_metrics.push((idx_str, iw, box_w));
        }

        let top_w = pre_w + 8.0 + if page_w > 0.0 { page_w + 18.0 } else { 0.0 };
        let logical_w = top_w.max(items_w).max(132.0) + pad_left + pad_right;
        let pre_row_h = pre_h.max(18.0);
        let logical_h = pad_y + pre_row_h + divider_gap + row2_h + pill_pad_y * 2.0 + pad_y;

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
                win_y = (cy - phys_h - 6).max(work.top + 8);
            }
            if win_y < work.top + 8 {
                win_y = work.top + 8;
            }
        }

        let rkey = (phys_w, phys_h, pal.skin as u8);
        if self.last_region_key != rkey {
            apply_window_region(self.hwnd, phys_w, phys_h, scale, pal.window_shape);
            self.last_region_key = rkey;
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

        // Keep re-asserting the z-order for as long as candidates are visible,
        // otherwise shell flyouts (Start menu / search / taskbar) can bury the
        // window between two key events.
        self.start_topmost_timer();

        self.paint_d2d(
            &pal,
            dpi_f,
            phys_w as u32,
            phys_h as u32,
            logical_w,
            logical_h,
            &view,
            &pre_display,
            pre_w,
            &page_str,
            page_w,
            &item_metrics,
            pad_left,
            pad_right,
            pad_y,
            pre_row_h,
            divider_gap,
            row2_h,
            item_gap,
            pill_pad_x,
            pill_pad_y,
            idx_gap,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_d2d(
        &mut self,
        pal: &SkinPalette,
        dpi_f: f32,
        phys_w: u32,
        phys_h: u32,
        logical_w: f32,
        logical_h: f32,
        view: &ime_engine::CandidateView,
        pre_display: &str,
        pre_w: f32,
        page_str: &str,
        page_w: f32,
        item_metrics: &[(String, f32, f32)],
        pad_left: f32,
        pad_right: f32,
        pad_y: f32,
        pre_h: f32,
        divider_gap: f32,
        row2_h: f32,
        item_gap: f32,
        pill_pad_x: f32,
        pill_pad_y: f32,
        idx_gap: f32,
    ) {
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

        let pre_fmt = if pal.use_mono_preedit {
            &self.fmt_preedit_mono
        } else {
            &self.fmt_preedit
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.bg));

            // Optional left accent stripe (Cyber HUD)
            if let Some(accent) = pal.accent_bar {
                if let Ok(ab) = rt.CreateSolidColorBrush(&accent, None) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: 3.5,
                            bottom: logical_h,
                        },
                        &ab,
                    );
                }
            }

            // Crisp skin-shaped outer border
            if let Ok(border_brush) = rt.CreateSolidColorBrush(&pal.border, None) {
                let half = (pal.border_width * 0.5).max(0.5);
                if let Some(geom) = build_shape_geometry(
                    &self.d2d_factory,
                    half,
                    half,
                    logical_w - half,
                    logical_h - half,
                    pal.window_shape,
                ) {
                    rt.DrawGeometry(&geom, &border_brush, pal.border_width, None);
                }
            }

            // Row 1: Preedit string + live caret bar
            if let Ok(pre_brush) = rt.CreateSolidColorBrush(&pal.preedit, None) {
                let wide: Vec<u16> = pre_display.encode_utf16().collect();
                rt.DrawText(
                    &wide,
                    pre_fmt,
                    &D2D_RECT_F {
                        left: pad_left,
                        top: pad_y,
                        right: logical_w - pad_right,
                        bottom: pad_y + pre_h + 2.0,
                    },
                    &pre_brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    Default::default(),
                );
            }
            if let Ok(caret_brush) = rt.CreateSolidColorBrush(&pal.caret, None) {
                let caret_x = pad_left + pre_w + 2.0;
                let caret_w = if pal.skin == SkinId::CyberHud { 2.5 } else { 1.8 };
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: caret_x,
                        top: pad_y + 2.0,
                        right: caret_x + caret_w,
                        bottom: pad_y + pre_h - 1.0,
                    },
                    &caret_brush,
                );
            }

            // Page indicator (top-right)
            if !page_str.is_empty() {
                if let Ok(page_brush) = rt.CreateSolidColorBrush(&pal.page, None) {
                    let wide: Vec<u16> = page_str.encode_utf16().collect();
                    rt.DrawText(
                        &wide,
                        &self.fmt_meta,
                        &D2D_RECT_F {
                            left: logical_w - pad_right - page_w - 2.0,
                            top: pad_y + 1.5,
                            right: logical_w - pad_right,
                            bottom: pad_y + pre_h + 2.0,
                        },
                        &page_brush,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        Default::default(),
                    );
                }
            }

            // Subtle 1px divider between preedit and candidates
            let div_y = pad_y + pre_h + 4.0;
            if let Ok(div_brush) = rt.CreateSolidColorBrush(&pal.divider, None) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: pad_left,
                        top: div_y,
                        right: logical_w - pad_right,
                        bottom: div_y + 1.0,
                    },
                    &div_brush,
                );
            }

            // Row 2: Horizontal candidates with separated index & word styling
            let row2_y = pad_y + pre_h + divider_gap;
            let box_h = row2_h + pill_pad_y * 2.0;
            let mut x = pad_left;

            let text_brush = rt.CreateSolidColorBrush(&pal.text, None).ok();
            let index_brush = rt.CreateSolidColorBrush(&pal.index, None).ok();
            let active_bg_brush = rt.CreateSolidColorBrush(&pal.active_bg, None).ok();
            let active_border_brush = pal
                .active_border
                .as_ref()
                .and_then(|c| rt.CreateSolidColorBrush(c, None).ok());
            let active_text_brush = rt.CreateSolidColorBrush(&pal.active_text, None).ok();
            let active_index_brush = rt.CreateSolidColorBrush(&pal.active_index, None).ok();

            for (i, cand) in view.page_items.iter().enumerate() {
                let (idx_str, iw, box_w) = &item_metrics[i];
                let is_active = i == view.highlight_in_page;

                if is_active {
                    let r = if pal.highlight_is_pill {
                        box_h * 0.5
                    } else {
                        pal.highlight_radius
                    };
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x,
                            top: row2_y,
                            right: x + *box_w,
                            bottom: row2_y + box_h,
                        },
                        radiusX: r,
                        radiusY: r,
                    };
                    if let Some(ref bg) = active_bg_brush {
                        rt.FillRoundedRectangle(&rr, bg);
                    }
                    if let Some(ref bd) = active_border_brush {
                        rt.DrawRoundedRectangle(&rr, bd, 1.2, None);
                    }
                }

                // Draw index numeral
                let ib = if is_active {
                    active_index_brush.as_ref()
                } else {
                    index_brush.as_ref()
                };
                if let Some(b) = ib {
                    let wide: Vec<u16> = idx_str.encode_utf16().collect();
                    rt.DrawText(
                        &wide,
                        &self.fmt_index,
                        &D2D_RECT_F {
                            left: x + pill_pad_x,
                            top: row2_y + pill_pad_y + 2.0,
                            right: x + pill_pad_x + *iw + 4.0,
                            bottom: row2_y + box_h,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        Default::default(),
                    );
                }

                // Draw candidate text
                let tb = if is_active {
                    active_text_brush.as_ref()
                } else {
                    text_brush.as_ref()
                };
                let cand_fmt = if is_active {
                    &self.fmt_cand_active
                } else {
                    &self.fmt_cand
                };
                if let Some(b) = tb {
                    let wide: Vec<u16> = cand.encode_utf16().collect();
                    rt.DrawText(
                        &wide,
                        cand_fmt,
                        &D2D_RECT_F {
                            left: x + pill_pad_x + *iw + idx_gap,
                            top: row2_y + pill_pad_y,
                            right: x + *box_w,
                            bottom: row2_y + box_h,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        Default::default(),
                    );
                }

                x += *box_w + item_gap;
            }

            if rt.EndDraw(None, None).is_err() {
                self.render_target = None;
            }
        }
    }

    fn show_tray_menu(&self) {
        let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        let (is_cn, scheme, skin) = {
            let g = self.host.lock().unwrap();
            (g.global_is_chinese, g.config.scheme, g.config.skin)
        };

        let mode_label = if is_cn {
            "当前：中文（点击切为英文 / Shift）"
        } else {
            "当前：英文（点击切为中文 / Shift）"
        };

        unsafe {
            append_menu_item(hmenu, CMD_OPEN_CHAT, "打开鹿鸣小窗（试打与常用语）", false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, CMD_TOGGLE_MODE, mode_label, false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(
                hmenu,
                CMD_SCHEME_FULL,
                "方案：全拼（默认）",
                scheme == InputScheme::FullPinyin,
            );
            append_menu_item(
                hmenu,
                CMD_SCHEME_XIAOHE,
                "方案：小鹤双拼",
                scheme == InputScheme::DoubleXiaohe,
            );
            append_menu_item(
                hmenu,
                CMD_SCHEME_ZIRANMA,
                "方案：自然码双拼",
                scheme == InputScheme::DoubleZiranma,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(
                hmenu,
                CMD_SKIN_DEFAULT,
                "皮肤：默认（无皮肤）",
                skin == SkinId::Default,
            );
            append_menu_item(
                hmenu,
                CMD_SKIN_STAR_RAIL,
                "皮肤：星轨短信 · 轻奢幻想",
                skin == SkinId::StarRail,
            );
            append_menu_item(
                hmenu,
                CMD_SKIN_KNOCK_KNOCK,
                "皮肤：潮酷街机 · 敲敲",
                skin == SkinId::KnockKnock,
            );
            append_menu_item(
                hmenu,
                CMD_SKIN_CYBER_HUD,
                "皮肤：全息切角终端 · 边缘行者",
                skin == SkinId::CyberHud,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, CMD_OPEN_DIR, "打开配置与词库目录", false);
            append_menu_item(hmenu, CMD_RELOAD, "重新加载配置", false);
            let update_label = format!("检查更新…（当前 v{}）", crate::updater::CURRENT_VERSION);
            append_menu_item(hmenu, CMD_CHECK_UPDATE, &update_label, false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, CMD_EXIT, "退出 鹿鸣 Luming 服务", false);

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

    fn apply_skin(&mut self, skin: SkinId) {
        self.host.lock().unwrap().set_skin(skin);
        self.last_region_key = (0, 0, 255);
        self.refresh_from_host();
        chat_window::notify_skin_changed(self.chat_hwnd);
    }

    fn handle_command(&mut self, cmd: usize) {
        match cmd {
            CMD_OPEN_CHAT => {
                chat_window::show_or_create(Arc::clone(&self.host), &mut self.chat_hwnd);
            }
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
            CMD_SKIN_DEFAULT => self.apply_skin(SkinId::Default),
            CMD_SKIN_STAR_RAIL => self.apply_skin(SkinId::StarRail),
            CMD_SKIN_KNOCK_KNOCK => self.apply_skin(SkinId::KnockKnock),
            CMD_SKIN_CYBER_HUD => self.apply_skin(SkinId::CyberHud),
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
                self.reload_text_formats();
                self.last_region_key = (0, 0, 255);
                self.refresh_from_host();
                chat_window::notify_skin_changed(self.chat_hwnd);
            }
            CMD_CHECK_UPDATE => {
                crate::updater::spawn_manual_update_check();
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
) -> windows::core::Result<(
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
)> {
    let font_w: Vec<u16> = font_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mono_w: Vec<u16> = "Consolas".encode_utf16().chain(std::iter::once(0)).collect();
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
        let fmt_preedit_mono = factory.CreateTextFormat(
            PCWSTR(mono_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (font_size - 2.5).max(12.0),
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
        let fmt_cand_active = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size,
            locale,
        )?;
        let fmt_index = factory.CreateTextFormat(
            PCWSTR(mono_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (font_size - 3.5).max(11.0),
            locale,
        )?;
        let fmt_meta = factory.CreateTextFormat(
            PCWSTR(mono_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (font_size - 4.0).max(11.0),
            locale,
        )?;
        Ok((
            fmt_preedit,
            fmt_preedit_mono,
            fmt_cand,
            fmt_cand_active,
            fmt_index,
            fmt_meta,
        ))
    }
}

fn build_tray_icons(pal: &SkinPalette) -> (HICON, HICON) {
    let cn = create_tray_icon(
        "中",
        pal.tray_cn_bg,
        pal.tray_cn_border,
        pal.tray_cn_fg,
        pal.tray_shape,
    );
    let en = create_tray_icon(
        "英",
        pal.tray_en_bg,
        pal.tray_en_border,
        pal.tray_en_fg,
        pal.tray_shape,
    );
    (cn, en)
}

fn tray_sdf(x: f32, y: f32, half: f32, shape: TrayShape) -> f32 {
    let cx = x - 16.0;
    let cy = y - 16.0;
    match shape {
        TrayShape::Rounded(r) => sdf_rrect(cx, cy, half, half, r),
        TrayShape::Pill => sdf_rrect(cx, cy, half, half, half),
        TrayShape::ChamferBottomRight(c) => {
            let box_d = cx.abs().max(cy.abs()) - half;
            // Cut bottom-right corner where cx + cy > 2*half - c
            let diag_d = ((cx + cy) - (2.0 * half - c)) * 0.707_106_77;
            box_d.max(diag_d)
        }
    }
}

fn sdf_rrect(cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let dx = cx.abs() - (hw - r);
    let dy = cy.abs() - (hh - r);
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r
}

fn unpack_rgb(rgb: u32) -> (f32, f32, f32) {
    (
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
    )
}

/// Draw a crisp 32x32 anti-aliased transparent-corner tray badge (`"中"` or `"英"`).
fn create_tray_icon(
    glyph: &str,
    bg_rgb: u32,
    border_rgb: u32,
    fg_rgb: u32,
    shape: TrayShape,
) -> HICON {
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

        let hdc = CreateCompatibleDC(None);

        // 1. Render crisp anti-aliased white glyph onto black DIB to sample exact glyph coverage.
        let mut glyph_bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hbm_glyph) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut glyph_bits, None, 0)
        else {
            let _ = DeleteDC(hdc);
            return HICON::default();
        };
        let old_bm = SelectObject(hdc, hbm_glyph);
        if !glyph_bits.is_null() {
            std::ptr::write_bytes(glyph_bits as *mut u8, 0, (size * size * 4) as usize);
        }
        let font = CreateFontW(
            21,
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
            4, // ANTIALIASED_QUALITY (grayscale AA, no ClearType RGB fringing)
            0,
            w!("Microsoft YaHei UI"),
        );
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00FFFFFF));
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: size,
            bottom: size,
        };
        let mut wide: Vec<u16> = glyph.encode_utf16().collect();
        let _ = DrawTextW(hdc, &mut wide, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old_font);
        let _ = DeleteObject(font);
        SelectObject(hdc, old_bm);

        let glyph_alpha: Vec<f32> = if !glyph_bits.is_null() {
            let slice = std::slice::from_raw_parts(glyph_bits as *const u32, (size * size) as usize);
            slice
                .iter()
                .map(|&px| {
                    let r = ((px >> 16) & 0xFF) as f32;
                    let g = ((px >> 8) & 0xFF) as f32;
                    let b = (px & 0xFF) as f32;
                    ((r + g + b) / (3.0 * 255.0)).clamp(0.0, 1.0)
                })
                .collect()
        } else {
            vec![0.0; (size * size) as usize]
        };
        let _ = DeleteObject(hbm_glyph);

        // 2. Composite SDF rounded/chamfered badge + border + glyph into true 32-bit alpha DIB.
        let mut color_bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hbm_color) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut color_bits, None, 0)
        else {
            let _ = DeleteDC(hdc);
            return HICON::default();
        };

        let (bg_r, bg_g, bg_b) = unpack_rgb(bg_rgb);
        let (bd_r, bd_g, bd_b) = unpack_rgb(border_rgb);
        let (fg_r, fg_g, fg_b) = unpack_rgb(fg_rgb);

        let mut mask_bytes = vec![0u8; (size * 4) as usize];
        if !color_bits.is_null() {
            let out = std::slice::from_raw_parts_mut(color_bits as *mut u32, (size * size) as usize);
            for py in 0..size {
                for px in 0..size {
                    let idx = (py * size + px) as usize;
                    let x = px as f32 + 0.5;
                    let y = py as f32 + 0.5;
                    let d_outer = tray_sdf(x, y, 14.5, shape);
                    let cov_outer = (0.5 - d_outer).clamp(0.0, 1.0);
                    let d_inner = tray_sdf(x, y, 12.6, shape);
                    let cov_inner = (0.5 - d_inner).clamp(0.0, 1.0);

                    if cov_outer <= 0.01 {
                        out[idx] = 0;
                        mask_bytes[(py * 4 + px / 8) as usize] |= 0x80 >> (px % 8);
                        continue;
                    }

                    // Mix border color and fill color cleanly
                    let fill_t = cov_inner;
                    let mut r = bd_r * (1.0 - fill_t) + bg_r * fill_t;
                    let mut g = bd_g * (1.0 - fill_t) + bg_g * fill_t;
                    let mut b = bd_b * (1.0 - fill_t) + bg_b * fill_t;

                    // Composite anti-aliased glyph on top
                    let ga = glyph_alpha[idx];
                    if ga > 0.01 {
                        r = r * (1.0 - ga) + fg_r * ga;
                        g = g * (1.0 - ga) + fg_g * ga;
                        b = b * (1.0 - ga) + fg_b * ga;
                    }

                    let a_u8 = (cov_outer * 255.0).round().clamp(0.0, 255.0) as u32;
                    let r_u8 = (r * cov_outer * 255.0).round().clamp(0.0, 255.0) as u32;
                    let g_u8 = (g * cov_outer * 255.0).round().clamp(0.0, 255.0) as u32;
                    let b_u8 = (b * cov_outer * 255.0).round().clamp(0.0, 255.0) as u32;
                    out[idx] = (a_u8 << 24) | (r_u8 << 16) | (g_u8 << 8) | b_u8;
                }
            }
        }

        let hbm_mask: HBITMAP = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const _));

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
            WM_LUMING_UI_UPDATE => {
                state.refresh_from_host();
                return LRESULT(0);
            }
            WM_LUMING_SHUTDOWN => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_LUMING_OPEN_CHAT => {
                state.handle_command(CMD_OPEN_CHAT);
                return LRESULT(0);
            }
            WM_LUMING_SHIFT_TAP => {
                let toggled = state.host.lock().unwrap().toggle_from_shift_hook();
                if toggled {
                    state.refresh_from_host();
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == TIMER_REASSERT_TOPMOST => {
                if state.snapshot.candidates.is_some() {
                    unsafe { reassert_topmost(hwnd) };
                } else {
                    state.stop_topmost_timer();
                }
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
                chat_window::destroy(&mut state.chat_hwnd);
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
        let class_name = w!("LumingCandidateWindow");
        let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hIcon: hicon,
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            w!("鹿鸣 Luming"),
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
    open_chat_on_start: bool,
) -> windows::core::Result<()> {
    let state = Box::new(UiState::new(hwnd, host, running)?);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        SHIFT_HOOK_HWND.store(hwnd.0 as usize, Ordering::SeqCst);
        let hhook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0)
            .unwrap_or(HHOOK::default());

        if open_chat_on_start {
            let _ = PostMessageW(hwnd, WM_LUMING_OPEN_CHAT, WPARAM(0), LPARAM(0));
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SHIFT_HOOK_HWND.store(0, Ordering::SeqCst);
        if !hhook.is_invalid() {
            let _ = UnhookWindowsHookEx(hhook);
        }
    }
    Ok(())
}

unsafe fn is_any_other_modifier_down() -> bool {
    let keys = [
        VK_LCONTROL.0,
        VK_RCONTROL.0,
        VK_LMENU.0,
        VK_RMENU.0,
        VK_LWIN.0,
        VK_RWIN.0,
    ];
    keys.iter()
        .any(|&vk| (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0)
}

/// Non-blocking low-level keyboard observer strictly for reliable single-Shift tap detection
/// across all Windows 10/11 apps (Chrome, Electron, Win11 Notepad, UWP, games).
/// Always calls `CallNextHookEx` immediately — never blocks or modifies any keystroke.
unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode as u16;
        let is_shift = vk == VK_SHIFT.0 || vk == VK_LSHIFT.0 || vk == VK_RSHIFT.0;
        let msg = wparam.0 as u32;

        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            if is_shift {
                if !is_any_other_modifier_down() {
                    if !SHIFT_TAP_PENDING.swap(true, Ordering::SeqCst) {
                        SHIFT_DOWN_MS.store(GetTickCount64(), Ordering::SeqCst);
                    }
                } else {
                    SHIFT_TAP_PENDING.store(false, Ordering::SeqCst);
                }
            } else {
                // Any non-shift key cancels pending Shift tap (e.g. Shift+A, Shift+Tab).
                SHIFT_TAP_PENDING.store(false, Ordering::SeqCst);
            }
        } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && is_shift {
            if SHIFT_TAP_PENDING.swap(false, Ordering::SeqCst) && !is_any_other_modifier_down() {
                let elapsed = GetTickCount64().saturating_sub(SHIFT_DOWN_MS.load(Ordering::SeqCst));
                if elapsed <= 550 {
                    let raw = SHIFT_HOOK_HWND.load(Ordering::SeqCst);
                    if raw != 0 {
                        let _ = PostMessageW(
                            HWND(raw as *mut _),
                            WM_LUMING_SHIFT_TAP,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Find an already running Luming instance and ask it to show the offline chat pad.
pub fn wake_existing_instance() {
    unsafe {
        if let Ok(existing) = FindWindowW(w!("LumingCandidateWindow"), PCWSTR::null()) {
            if !existing.is_invalid() {
                let _ = PostMessageW(existing, WM_LUMING_OPEN_CHAT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn post_ui_update(hwnd_raw: usize) {
    unsafe {
        let _ = PostMessageW(
            HWND(hwnd_raw as *mut _),
            WM_LUMING_UI_UPDATE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub fn post_shutdown(hwnd_raw: usize) {
    unsafe {
        let _ = PostMessageW(
            HWND(hwnd_raw as *mut _),
            WM_LUMING_SHUTDOWN,
            WPARAM(0),
            LPARAM(0),
        );
    }
}
