//! Pure-local offline "Luming" chat-testing & quick-phrase window (`chat_window.rs`).
//!
//! - 100% offline, zero network calls, zero global hotkeys.
//! - Opened exclusively from the system tray menu; closing hides the window.
//! - Shares the active `SkinId` + `ThemeMode` with the candidate window & tray icons.
//! - Embeds a native Win32 `EDIT` box so Luming IME can be tested directly inside the panel.
//! - Clicking any message bubble or quick-phrase chip copies it to the Windows clipboard.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect,
    SetBkColor, SetTextColor, HBRUSH, HDC, HFONT, PAINTSTRUCT,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetFocus, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, KillTimer, LoadCursorW, LoadIconW,
    MoveWindow, PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, GWLP_USERDATA, GWLP_WNDPROC, HTCAPTION,
    HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, SPI_GETWORKAREA, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP, WM_CHAR,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_TIMER, WNDCLASSW,
    WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::phrases_path;
use crate::host::EngineHost;
use crate::skin::{apply_window_region, build_shape_geometry, resolve_skin, SkinPalette};

const WM_CHAT_SKIN_REFRESH: u32 = WM_APP + 40;
const WM_CHAT_SEND: u32 = WM_APP + 41;
const TIMER_TOAST: usize = 901;
const CF_UNICODETEXT_FMT: u32 = 13;

const LOGICAL_W: f32 = 420.0;
const LOGICAL_H: f32 = 540.0;
const HEADER_H: f32 = 44.0;
const PHRASE_BAR_H: f32 = 68.0;
const FOOTER_H: f32 = 56.0;

#[derive(Debug, Clone)]
struct ChatMessage {
    is_self: bool,
    text: String,
}

#[derive(Debug, Clone)]
struct HitRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    action: HitAction,
}

impl HitRect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HitAction {
    TogglePin,
    ClearMessages,
    Close,
    CopyMessage(usize),
    CopyPhrase(usize),
    AddPhrase,
    Send,
}

pub fn default_phrases() -> Vec<String> {
    vec![
        "收到，马上处理".to_string(),
        "麻烦发一下文件".to_string(),
        "好的没问题".to_string(),
        "稍等一下".to_string(),
    ]
}

pub fn load_phrases_from(path: &Path) -> Vec<String> {
    if let Ok(content) = fs::read_to_string(path) {
        let list: Vec<String> = content
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    let defs = default_phrases();
    let _ = save_phrases_to(path, &defs);
    defs
}

pub fn save_phrases_to(path: &Path, phrases: &[String]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = phrases.join("\n");
    fs::write(path, body)
}

pub fn add_unique_phrase(phrases: &mut Vec<String>, candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return false;
    }
    if phrases.iter().any(|p| p == trimmed) {
        return false;
    }
    phrases.push(trimmed.to_string());
    true
}

struct ChatState {
    hwnd: HWND,
    edit_hwnd: HWND,
    host: Arc<Mutex<EngineHost>>,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    edit_font: HFONT,
    edit_bg_brush: HBRUSH,
    edit_bg_rgb: u32,
    edit_fg_rgb: u32,
    pinned: bool,
    messages: Vec<ChatMessage>,
    phrases: Vec<String>,
    scroll_y: f32,
    max_scroll: f32,
    hits: Vec<HitRect>,
    hover_action: Option<HitAction>,
    toast: Option<String>,
    last_region_key: (i32, i32, u8),
}

impl ChatState {
    fn new(hwnd: HWND, edit_hwnd: HWND, host: Arc<Mutex<EngineHost>>) -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let (font_name, pal) = {
            let g = host.lock().unwrap();
            (
                g.config.font_name.clone(),
                resolve_skin(g.config.skin, g.config.theme),
            )
        };

        let (fmt_title, fmt_body, fmt_small) = create_chat_formats(&dwrite_factory, &font_name)?;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };

        let edit_font = create_edit_font(&font_name, scale);
        unsafe {
            let _ = SendMessageW(
                edit_hwnd,
                WM_SETFONT,
                WPARAM(edit_font.0 as usize),
                LPARAM(1),
            );
        }
        let edit_bg_brush = unsafe { CreateSolidBrush(rgb_to_colorref(pal.chat_input_bg_rgb)) };

        let phrases = load_phrases_from(&phrases_path());
        let messages = vec![ChatMessage {
            is_self: false,
            text: pal.chat_greeting.to_string(),
        }];

        let mut st = Self {
            hwnd,
            edit_hwnd,
            host,
            d2d_factory,
            dwrite_factory,
            render_target: None,
            fmt_title,
            fmt_body,
            fmt_small,
            edit_font,
            edit_bg_brush,
            edit_bg_rgb: pal.chat_input_bg_rgb,
            edit_fg_rgb: pal.chat_input_fg_rgb,
            pinned: false,
            messages,
            phrases,
            scroll_y: 0.0,
            max_scroll: 0.0,
            hits: Vec::new(),
            hover_action: None,
            toast: None,
            last_region_key: (0, 0, 255),
        };
        st.sync_edit_layout_and_colors(&pal, scale);
        Ok(st)
    }

    fn current_palette(&self) -> SkinPalette {
        let g = self.host.lock().unwrap();
        resolve_skin(g.config.skin, g.config.theme)
    }

    fn dpi_scale(&self) -> f32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }

    fn sync_edit_layout_and_colors(&mut self, pal: &SkinPalette, scale: f32) {
        if self.edit_bg_rgb != pal.chat_input_bg_rgb || self.edit_fg_rgb != pal.chat_input_fg_rgb {
            unsafe {
                if !self.edit_bg_brush.is_invalid() {
                    let _ = DeleteObject(self.edit_bg_brush);
                }
                self.edit_bg_brush = CreateSolidBrush(rgb_to_colorref(pal.chat_input_bg_rgb));
            }
            self.edit_bg_rgb = pal.chat_input_bg_rgb;
            self.edit_fg_rgb = pal.chat_input_fg_rgb;
        }

        let input_x = (22.0 * scale).round() as i32;
        let input_y = ((LOGICAL_H - FOOTER_H + 17.0) * scale).round() as i32;
        let input_w = ((LOGICAL_W - 116.0) * scale).round() as i32;
        let input_h = (22.0 * scale).round() as i32;
        unsafe {
            let _ = MoveWindow(self.edit_hwnd, input_x, input_y, input_w, input_h, true);
            let _ = InvalidateRect(self.edit_hwnd, None, true);
        }
    }

    fn on_skin_refresh(&mut self) {
        let pal = self.current_palette();
        if let Some(first) = self.messages.first_mut() {
            if !first.is_self {
                first.text = pal.chat_greeting.to_string();
            }
        }
        let scale = self.dpi_scale();
        self.sync_edit_layout_and_colors(&pal, scale);
        self.last_region_key = (0, 0, 255);
        self.request_repaint();
    }

    fn request_repaint(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast = Some(msg.to_string());
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_TOAST, 1800, None);
        }
        self.request_repaint();
    }

    fn read_edit_text(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.edit_hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let got = GetWindowTextW(self.edit_hwnd, &mut buf);
            String::from_utf16_lossy(&buf[..got as usize])
        }
    }

    fn clear_edit_text(&self) {
        unsafe {
            let _ = SetWindowTextW(self.edit_hwnd, w!(""));
        }
    }

    fn send_current_input(&mut self) {
        let text = self.read_edit_text();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.messages.push(ChatMessage {
            is_self: true,
            text: trimmed.to_string(),
        });
        if self.messages.len() > 80 {
            self.messages.remove(1);
        }
        self.clear_edit_text();
        // Scroll to bottom on next paint
        self.scroll_y = f32::MAX;
        self.request_repaint();
    }

    fn handle_add_phrase(&mut self) {
        let input = self.read_edit_text();
        let candidate = if !input.trim().is_empty() {
            input
        } else if let Some(last) = self.messages.iter().rev().find(|m| m.is_self) {
            last.text.clone()
        } else {
            self.show_toast("请先在下方输入短语文本");
            return;
        };

        if add_unique_phrase(&mut self.phrases, &candidate) {
            let _ = save_phrases_to(&phrases_path(), &self.phrases);
            self.clear_edit_text();
            self.show_toast("✓ 已加入本地常用语");
        } else {
            self.show_toast("短语已存在或超出 64 字");
        }
    }

    fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                if self.pinned {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        self.show_toast(if self.pinned {
            "窗口已置顶"
        } else {
            "已取消置顶"
        });
    }

    fn clear_messages(&mut self) {
        let pal = self.current_palette();
        self.messages.clear();
        self.messages.push(ChatMessage {
            is_self: false,
            text: pal.chat_greeting.to_string(),
        });
        self.scroll_y = 0.0;
        self.show_toast("已清空试打记录");
    }

    fn measure_wrapped(&self, text: &str, fmt: &IDWriteTextFormat, max_w: f32) -> (f32, f32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) =
            (unsafe { self.dwrite_factory.CreateTextLayout(&wide, fmt, max_w, 2000.0) })
        else {
            return (max_w.min(text.chars().count() as f32 * 13.0), 20.0);
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut m) }.is_ok() {
            (m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil())
        } else {
            (100.0, 20.0)
        }
    }

    fn paint(&mut self) {
        let pal = self.current_palette();
        let scale = self.dpi_scale();
        let dpi_f = scale * 96.0;

        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let phys_w = (rc.right - rc.left).max(1);
        let phys_h = (rc.bottom - rc.top).max(1);
        let logical_w = phys_w as f32 / scale;
        let logical_h = phys_h as f32 / scale;

        let rkey = (phys_w, phys_h, pal.skin as u8);
        if self.last_region_key != rkey {
            apply_window_region(self.hwnd, phys_w, phys_h, scale, pal.window_shape);
            self.last_region_key = rkey;
        }
        self.sync_edit_layout_and_colors(&pal, scale);

        if self.render_target.is_none() {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES::default();
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: phys_w as u32,
                    height: phys_h as u32,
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

        // Pre-measure message layout & phrase chips so we can populate hit rects cleanly
        let stream_top = HEADER_H;
        let stream_bottom = logical_h - PHRASE_BAR_H - FOOTER_H;
        let stream_h = (stream_bottom - stream_top).max(40.0);
        let max_bubble_w = logical_w - 64.0;

        let mut msg_layouts: Vec<(f32, f32, f32)> = Vec::with_capacity(self.messages.len());
        let mut total_stream_h = 12.0f32;
        for msg in &self.messages {
            let (tw, th) = self.measure_wrapped(&msg.text, &self.fmt_body, max_bubble_w - 22.0);
            let bw = (tw + 22.0).clamp(48.0, max_bubble_w);
            let bh = th + 16.0;
            msg_layouts.push((total_stream_h, bw, bh));
            total_stream_h += bh + 10.0;
        }
        total_stream_h += 8.0;
        self.max_scroll = (total_stream_h - stream_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll);

        // Compute phrase chip rectangles (2 rows max)
        let phrase_top = stream_bottom;
        let mut chip_rects: Vec<(f32, f32, f32, f32, String, HitAction)> = Vec::new();
        let mut cx = 14.0f32;
        let mut cy = phrase_top + 8.0;
        let chip_h = 24.0f32;
        let right_limit = logical_w - 14.0;

        for (i, p) in self.phrases.iter().enumerate() {
            let label = truncate_chars(p, 12);
            let (tw, _) = self.measure_wrapped(&label, &self.fmt_small, 220.0);
            let cw = (tw + 16.0).min(170.0);
            if cx + cw > right_limit && cx > 15.0 {
                cx = 14.0;
                cy += chip_h + 6.0;
            }
            if cy + chip_h > phrase_top + PHRASE_BAR_H - 2.0 {
                break;
            }
            chip_rects.push((cx, cy, cx + cw, cy + chip_h, label, HitAction::CopyPhrase(i)));
            cx += cw + 6.0;
        }
        // "+ 短语" button
        let add_w = 56.0f32;
        if cx + add_w > right_limit && cy + chip_h + 6.0 + chip_h <= phrase_top + PHRASE_BAR_H {
            cx = 14.0;
            cy += chip_h + 6.0;
        }
        if cx + add_w <= right_limit {
            chip_rects.push((
                cx,
                cy,
                cx + add_w,
                cy + chip_h,
                "+ 短语".to_string(),
                HitAction::AddPhrase,
            ));
        }

        // Rebuild interactive hit regions
        self.hits.clear();
        let btn_close = HitRect {
            left: logical_w - 36.0,
            top: 10.0,
            right: logical_w - 12.0,
            bottom: 34.0,
            action: HitAction::Close,
        };
        let btn_clear = HitRect {
            left: logical_w - 82.0,
            top: 10.0,
            right: logical_w - 42.0,
            bottom: 34.0,
            action: HitAction::ClearMessages,
        };
        let btn_pin = HitRect {
            left: logical_w - 128.0,
            top: 10.0,
            right: logical_w - 88.0,
            bottom: 34.0,
            action: HitAction::TogglePin,
        };
        let btn_send = HitRect {
            left: logical_w - 78.0,
            top: logical_h - FOOTER_H + 11.0,
            right: logical_w - 14.0,
            bottom: logical_h - 11.0,
            action: HitAction::Send,
        };

        self.hits.push(btn_close.clone());
        self.hits.push(btn_clear.clone());
        self.hits.push(btn_pin.clone());
        self.hits.push(btn_send.clone());

        for (i, msg) in self.messages.iter().enumerate() {
            let (y_rel, bw, bh) = msg_layouts[i];
            let y = stream_top + y_rel - self.scroll_y;
            if y + bh < stream_top || y > stream_bottom {
                continue;
            }
            let x = if msg.is_self {
                logical_w - 14.0 - bw
            } else {
                14.0
            };
            self.hits.push(HitRect {
                left: x,
                top: y.max(stream_top),
                right: x + bw,
                bottom: (y + bh).min(stream_bottom),
                action: HitAction::CopyMessage(i),
            });
        }
        for (l, t, r, b, _, act) in &chip_rects {
            self.hits.push(HitRect {
                left: *l,
                top: *t,
                right: *r,
                bottom: *b,
                action: act.clone(),
            });
        }

        let Some(ref rt) = self.render_target else {
            return;
        };
        let _ = unsafe {
            rt.SetDpi(dpi_f, dpi_f);
            rt.Resize(&D2D_SIZE_U {
                width: phys_w as u32,
                height: phys_h as u32,
            })
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.chat_bg));

            // Header bar background
            if let Ok(hdr_br) = rt.CreateSolidColorBrush(&pal.chat_header_bg, None) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: logical_w,
                        bottom: HEADER_H,
                    },
                    &hdr_br,
                );
            }
            // Header divider
            if let Ok(div_br) = rt.CreateSolidColorBrush(&pal.divider, None) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: HEADER_H - 1.0,
                        right: logical_w,
                        bottom: HEADER_H,
                    },
                    &div_br,
                );
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 12.0,
                        top: phrase_top,
                        right: logical_w - 12.0,
                        bottom: phrase_top + 1.0,
                    },
                    &div_br,
                );
            }

            // Header title
            if let Ok(tfg) = rt.CreateSolidColorBrush(&pal.chat_header_fg, None) {
                draw_text(
                    rt,
                    pal.chat_title,
                    &self.fmt_title,
                    &D2D_RECT_F {
                        left: 16.0,
                        top: 12.0,
                        right: logical_w - 134.0,
                        bottom: HEADER_H - 6.0,
                    },
                    &tfg,
                );
            }

            // Header control buttons (置顶 / 清空 / ×)
            draw_header_btn(
                rt,
                &self.fmt_small,
                &btn_pin,
                if self.pinned { "已顶" } else { "置顶" },
                self.pinned || self.hover_action == Some(HitAction::TogglePin),
                &pal,
            );
            draw_header_btn(
                rt,
                &self.fmt_small,
                &btn_clear,
                "清空",
                self.hover_action == Some(HitAction::ClearMessages),
                &pal,
            );
            draw_header_btn(
                rt,
                &self.fmt_small,
                &btn_close,
                "×",
                self.hover_action == Some(HitAction::Close),
                &pal,
            );

            // Clipped message stream
            rt.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: 0.0,
                    top: stream_top,
                    right: logical_w,
                    bottom: stream_bottom,
                },
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            let sys_bg_br = rt.CreateSolidColorBrush(&pal.chat_sys_bg, None).ok();
            let sys_bd_br = rt.CreateSolidColorBrush(&pal.chat_sys_border, None).ok();
            let sys_fg_br = rt.CreateSolidColorBrush(&pal.chat_sys_fg, None).ok();
            let self_bg_br = rt.CreateSolidColorBrush(&pal.chat_self_bg, None).ok();
            let self_bd_br = rt.CreateSolidColorBrush(&pal.chat_self_border, None).ok();
            let self_fg_br = rt.CreateSolidColorBrush(&pal.chat_self_fg, None).ok();

            let bubble_r = if pal.highlight_is_pill { 11.0 } else { 7.0 };
            for (i, msg) in self.messages.iter().enumerate() {
                let (y_rel, bw, bh) = msg_layouts[i];
                let y = stream_top + y_rel - self.scroll_y;
                if y + bh < stream_top || y > stream_bottom {
                    continue;
                }
                let x = if msg.is_self {
                    logical_w - 14.0 - bw
                } else {
                    14.0
                };
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + bw,
                        bottom: y + bh,
                    },
                    radiusX: bubble_r,
                    radiusY: bubble_r,
                };
                let (bg_b, bd_b, fg_b) = if msg.is_self {
                    (self_bg_br.as_ref(), self_bd_br.as_ref(), self_fg_br.as_ref())
                } else {
                    (sys_bg_br.as_ref(), sys_bd_br.as_ref(), sys_fg_br.as_ref())
                };
                if let Some(b) = bg_b {
                    rt.FillRoundedRectangle(&rr, b);
                }
                if let Some(b) = bd_b {
                    rt.DrawRoundedRectangle(&rr, b, 1.0, None);
                }
                if let Some(b) = fg_b {
                    draw_text(
                        rt,
                        &msg.text,
                        &self.fmt_body,
                        &D2D_RECT_F {
                            left: x + 11.0,
                            top: y + 8.0,
                            right: x + bw - 11.0,
                            bottom: y + bh - 6.0,
                        },
                        b,
                    );
                }
            }

            // Toast notification pill (bottom center of stream)
            if let Some(ref toast_msg) = self.toast {
                let (tw, _) = self.measure_wrapped(toast_msg, &self.fmt_small, 260.0);
                let pw = tw + 22.0;
                let px = (logical_w - pw) * 0.5;
                let py = stream_bottom - 32.0;
                if let (Ok(bg), Ok(fg)) = (
                    rt.CreateSolidColorBrush(&pal.chat_btn_bg, None),
                    rt.CreateSolidColorBrush(&pal.chat_btn_fg, None),
                ) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: px,
                            top: py,
                            right: px + pw,
                            bottom: py + 24.0,
                        },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    rt.FillRoundedRectangle(&rr, &bg);
                    draw_text(
                        rt,
                        toast_msg,
                        &self.fmt_small,
                        &D2D_RECT_F {
                            left: px + 11.0,
                            top: py + 4.0,
                            right: px + pw - 8.0,
                            bottom: py + 22.0,
                        },
                        &fg,
                    );
                }
            }
            rt.PopAxisAlignedClip();

            // Quick-phrase chips
            let chip_bg = rt.CreateSolidColorBrush(&pal.chat_chip_bg, None).ok();
            let chip_bd = rt.CreateSolidColorBrush(&pal.chat_chip_border, None).ok();
            let chip_fg = rt.CreateSolidColorBrush(&pal.chat_chip_fg, None).ok();
            let chip_r = if pal.highlight_is_pill { 12.0 } else { 5.0 };

            for (l, t, r, b, label, act) in &chip_rects {
                let hovered = self.hover_action.as_ref() == Some(act);
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: *l,
                        top: *t,
                        right: *r,
                        bottom: *b,
                    },
                    radiusX: chip_r,
                    radiusY: chip_r,
                };
                if let Some(ref br) = chip_bg {
                    rt.FillRoundedRectangle(&rr, br);
                }
                if let Some(ref br) = chip_bd {
                    rt.DrawRoundedRectangle(&rr, br, if hovered { 1.8 } else { 1.0 }, None);
                }
                if let Some(ref br) = chip_fg {
                    draw_text(
                        rt,
                        label,
                        &self.fmt_small,
                        &D2D_RECT_F {
                            left: *l + 8.0,
                            top: *t + 4.0,
                            right: *r - 4.0,
                            bottom: *b - 2.0,
                        },
                        br,
                    );
                }
            }

            // Input box visual frame (around native EDIT)
            let input_frame_rect = D2D_RECT_F {
                left: 14.0,
                top: logical_h - FOOTER_H + 11.0,
                right: logical_w - 86.0,
                bottom: logical_h - 11.0,
            };
            let input_bg_color = rgb_to_d2d(pal.chat_input_bg_rgb);
            if let (Ok(ib), Ok(bd)) = (
                rt.CreateSolidColorBrush(&input_bg_color, None),
                rt.CreateSolidColorBrush(&pal.chat_chip_border, None),
            ) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: input_frame_rect,
                    radiusX: chip_r,
                    radiusY: chip_r,
                };
                rt.FillRoundedRectangle(&rr, &ib);
                rt.DrawRoundedRectangle(&rr, &bd, 1.2, None);
            }

            // Send button
            if let (Ok(bg), Ok(fg)) = (
                rt.CreateSolidColorBrush(&pal.chat_btn_bg, None),
                rt.CreateSolidColorBrush(&pal.chat_btn_fg, None),
            ) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: btn_send.left,
                        top: btn_send.top,
                        right: btn_send.right,
                        bottom: btn_send.bottom,
                    },
                    radiusX: chip_r,
                    radiusY: chip_r,
                };
                rt.FillRoundedRectangle(&rr, &bg);
                let (sw, _) = self.measure_wrapped(pal.chat_send_label, &self.fmt_small, 60.0);
                let sx = btn_send.left + ((btn_send.right - btn_send.left) - sw) * 0.5;
                draw_text(
                    rt,
                    pal.chat_send_label,
                    &self.fmt_small,
                    &D2D_RECT_F {
                        left: sx,
                        top: btn_send.top + 9.0,
                        right: btn_send.right,
                        bottom: btn_send.bottom,
                    },
                    &fg,
                );
            }

            // Outer skin-shaped border
            if let Ok(border_br) = rt.CreateSolidColorBrush(&pal.chat_border, None) {
                let half = (pal.border_width * 0.5).max(0.5);
                if let Some(geom) = build_shape_geometry(
                    &self.d2d_factory,
                    half,
                    half,
                    logical_w - half,
                    logical_h - half,
                    pal.window_shape,
                ) {
                    rt.DrawGeometry(&geom, &border_br, pal.border_width, None);
                }
            }

            // Optional CyberHUD top accent line
            if let Some(accent) = pal.accent_bar {
                if let Ok(ab) = rt.CreateSolidColorBrush(&accent, None) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: logical_w - 14.0,
                            bottom: 2.5,
                        },
                        &ab,
                    );
                }
            }

            if rt.EndDraw(None, None).is_err() {
                self.render_target = None;
            }
        }
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<HitAction> {
        let scale = self.dpi_scale();
        let x = px as f32 / scale;
        let y = py as f32 / scale;
        for h in &self.hits {
            if h.contains(x, y) {
                return Some(h.action.clone());
            }
        }
        None
    }

    fn on_lbutton_down(&mut self, px: i32, py: i32) {
        let scale = self.dpi_scale();
        let y_dip = py as f32 / scale;
        if let Some(act) = self.hit_test(px, py) {
            match act {
                HitAction::TogglePin => self.toggle_pin(),
                HitAction::ClearMessages => self.clear_messages(),
                HitAction::Close => unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                },
                HitAction::CopyMessage(idx) => {
                    if let Some(msg) = self.messages.get(idx) {
                        if copy_to_clipboard(self.hwnd, &msg.text) {
                            self.show_toast("✓ 已复制到剪贴板");
                        }
                    }
                }
                HitAction::CopyPhrase(idx) => {
                    if let Some(phrase) = self.phrases.get(idx).cloned() {
                        if copy_to_clipboard(self.hwnd, &phrase) {
                            self.show_toast("✓ 已复制短语到剪贴板");
                        }
                    }
                }
                HitAction::AddPhrase => self.handle_add_phrase(),
                HitAction::Send => self.send_current_input(),
            }
            return;
        }

        // Drag window by header area
        if y_dip <= HEADER_H {
            unsafe {
                let _ = ReleaseCapture();
                let _ = SendMessageW(
                    self.hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
        } else {
            unsafe {
                let _ = SetFocus(self.edit_hwnd);
            }
        }
    }

    fn on_rbutton_up(&mut self, px: i32, py: i32) {
        if let Some(HitAction::CopyPhrase(idx)) = self.hit_test(px, py) {
            if idx < self.phrases.len() {
                self.phrases.remove(idx);
                let _ = save_phrases_to(&phrases_path(), &self.phrases);
                self.show_toast("已删除该常用语");
            }
        }
    }
}

impl Drop for ChatState {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_font.is_invalid() {
                let _ = DeleteObject(self.edit_font);
            }
            if !self.edit_bg_brush.is_invalid() {
                let _ = DeleteObject(self.edit_bg_brush);
            }
        }
    }
}

unsafe fn draw_header_btn(
    rt: &ID2D1HwndRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: &HitRect,
    label: &str,
    active: bool,
    pal: &SkinPalette,
) {
    if active {
        if let Ok(bg) = rt.CreateSolidColorBrush(&pal.chat_chip_bg, None) {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            };
            rt.FillRoundedRectangle(&rr, &bg);
        }
    }
    let color = if active {
        &pal.chat_header_fg
    } else {
        &pal.chat_muted
    };
    if let Ok(fg) = rt.CreateSolidColorBrush(color, None) {
        let pad_x = if label.len() <= 2 { 8.0 } else { 6.0 };
        draw_text(
            rt,
            label,
            fmt,
            &D2D_RECT_F {
                left: rect.left + pad_x,
                top: rect.top + 4.0,
                right: rect.right,
                bottom: rect.bottom,
            },
            &fg,
        );
    }
}

unsafe fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: &D2D_RECT_F,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    rt.DrawText(
        &wide,
        fmt,
        rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        Default::default(),
    );
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn rgb_to_colorref(rgb: u32) -> COLORREF {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    COLORREF((b << 16) | (g << 8) | r)
}

fn rgb_to_d2d(rgb: u32) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    crate::skin::rgba(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
        1.0,
    )
}

fn create_chat_formats(
    factory: &IDWriteFactory,
    font_name: &str,
) -> windows::core::Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)> {
    let font_w: Vec<u16> = font_name.encode_utf16().chain(std::iter::once(0)).collect();
    let locale = w!("zh-CN");
    unsafe {
        let fmt_title = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.5,
            locale,
        )?;
        let fmt_body = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.0,
            locale,
        )?;
        let _ = fmt_body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let fmt_small = factory.CreateTextFormat(
            PCWSTR(font_w.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.5,
            locale,
        )?;
        Ok((fmt_title, fmt_body, fmt_small))
    }
}

fn create_edit_font(font_name: &str, scale: f32) -> HFONT {
    let font_w: Vec<u16> = font_name.encode_utf16().chain(std::iter::once(0)).collect();
    let height = -((13.5 * scale).round() as i32);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            PCWSTR(font_w.as_ptr()),
        )
    }
}

fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            let _ = SetClipboardData(CF_UNICODETEXT_FMT, windows::Win32::Foundation::HANDLE(hmem.0));
        }
        let _ = HGLOBAL::default();
        let _ = CloseClipboard();
    }
    true
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let orig_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let orig: WNDPROC = std::mem::transmute(orig_ptr);

    if msg == WM_KEYDOWN && wparam.0 == VK_RETURN.0 as usize {
        if let Ok(parent) = windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd) {
            let _ = PostMessageW(parent, WM_CHAT_SEND, WPARAM(0), LPARAM(0));
        }
        return LRESULT(0);
    }
    if msg == WM_CHAR && wparam.0 == '\r' as usize {
        return LRESULT(0);
    }

    CallWindowProcW(orig, hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn chat_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if !ptr.is_null() {
        let st = &mut *ptr;
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                st.paint();
                return LRESULT(0);
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wparam.0 as *mut _);
                SetTextColor(hdc, rgb_to_colorref(st.edit_fg_rgb));
                SetBkColor(hdc, rgb_to_colorref(st.edit_bg_rgb));
                return LRESULT(st.edit_bg_brush.0 as isize);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                st.on_lbutton_down(x, y);
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                st.on_rbutton_up(x, y);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let next = st.hit_test(x, y);
                if next != st.hover_action {
                    st.hover_action = next;
                    st.request_repaint();
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                st.scroll_y = (st.scroll_y - delta * 0.35).clamp(0.0, st.max_scroll);
                st.request_repaint();
                return LRESULT(0);
            }
            WM_CHAT_SEND => {
                st.send_current_input();
                return LRESULT(0);
            }
            WM_CHAT_SKIN_REFRESH => {
                st.on_skin_refresh();
                return LRESULT(0);
            }
            WM_TIMER => {
                if wparam.0 == TIMER_TOAST {
                    let _ = KillTimer(hwnd, TIMER_TOAST);
                    st.toast = None;
                    st.request_repaint();
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Open (or create on first use) the offline chat & quick-phrase window.
pub fn show_or_create(host: Arc<Mutex<EngineHost>>, slot: &mut Option<HWND>) {
    if let Some(hwnd) = *slot {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = PostMessageW(hwnd, WM_CHAT_SKIN_REFRESH, WPARAM(0), LPARAM(0));
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ChatState;
            if !ptr.is_null() {
                let _ = SetFocus((*ptr).edit_hwnd);
            }
        }
        return;
    }

    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let class_name = w!("LumingOfflineChatWindow");
        let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
        let hcursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(chat_wnd_proc),
            hInstance: hinstance.into(),
            hIcon: hicon,
            hCursor: hcursor,
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let mut work = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            w!("鹿鸣 Luming · 离线小窗"),
            WS_POPUP | WS_CLIPCHILDREN,
            work.left + 120,
            work.top + 80,
            LOGICAL_W as i32,
            LOGICAL_H as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let phys_w = (LOGICAL_W * scale).round() as i32;
        let phys_h = (LOGICAL_H * scale).round() as i32;
        let cx = work.left + ((work.right - work.left) - phys_w).max(0) / 2;
        let cy = work.top + ((work.bottom - work.top) - phys_h).max(0) / 2;

        let Ok(edit_hwnd) = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            20,
            400,
            280,
            24,
            hwnd,
            None,
            hinstance,
            None,
        ) else {
            let _ = DestroyWindow(hwnd);
            return;
        };

        let orig_proc = SetWindowLongPtrW(
            edit_hwnd,
            GWLP_WNDPROC,
            edit_subclass_proc as *const () as isize,
        );
        SetWindowLongPtrW(edit_hwnd, GWLP_USERDATA, orig_proc);

        let Ok(state) = ChatState::new(hwnd, edit_hwnd, host) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(state)) as isize);

        let _ = SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            cx,
            cy,
            phys_w,
            phys_h,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(edit_hwnd);
        let _ = InvalidateRect(hwnd, None, false);
        *slot = Some(hwnd);
    }
}

pub fn notify_skin_changed(slot: Option<HWND>) {
    if let Some(hwnd) = slot {
        unsafe {
            let _ = PostMessageW(hwnd, WM_CHAT_SKIN_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn destroy(slot: &mut Option<HWND>) {
    if let Some(hwnd) = slot.take() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_add_dedups_and_trims() {
        let mut list = default_phrases();
        let before = list.len();
        assert!(!add_unique_phrase(&mut list, "   "));
        assert!(!add_unique_phrase(&mut list, "收到，马上处理"));
        assert!(add_unique_phrase(&mut list, "  下午三点开会  "));
        assert_eq!(list.len(), before + 1);
        assert_eq!(list.last().unwrap(), "下午三点开会");
    }

    #[test]
    fn phrase_file_roundtrip() {
        let tmp = std::env::temp_dir().join("luming_test_phrases.txt");
        let _ = fs::remove_file(&tmp);
        let list = vec!["测试短语一".to_string(), "测试短语二".to_string()];
        save_phrases_to(&tmp, &list).unwrap();
        let loaded = load_phrases_from(&tmp);
        assert_eq!(loaded, list);
        let _ = fs::remove_file(&tmp);
    }
}
