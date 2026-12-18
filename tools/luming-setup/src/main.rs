//! Pure-Rust minimalist Direct2D single-file installer, upgrader & uninstaller (`Luming-Setup.exe`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod installer;

use std::sync::{Arc, Mutex};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, EndPaint, InvalidateRect, SetWindowRgn, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCAPTION, HWND_TOP, IDC_ARROW, MSG, SPI_GETWORKAREA,
    SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP, WM_DESTROY, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT, WNDCLASSW, WS_EX_APPWINDOW,
    WS_POPUP,
};

use crate::installer::{
    detect_installed_version, open_luming_pad_deelevated, perform_install, perform_uninstall,
    unpack_payload, APP_VERSION, INSTALL_DIR,
};

const WM_SETUP_PROGRESS: u32 = WM_APP + 50;
const LOGICAL_W: f32 = 460.0;
const LOGICAL_H: f32 = 340.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
    Uninstall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Working,
    Done,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitAction {
    Close,
    ToggleOption,
    Primary,
    Secondary,
}

#[derive(Debug, Clone, Copy)]
struct HitRect {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
    action: HitAction,
}

impl HitRect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x <= self.r && y >= self.t && y <= self.b
    }
}

struct ProgressShared {
    phase: Phase,
    progress: f32,
    status: String,
    error: Option<String>,
}

struct SetupPalette {
    bg: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    title: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    primary_bg: D2D1_COLOR_F,
    primary_fg: D2D1_COLOR_F,
    secondary_bg: D2D1_COLOR_F,
    secondary_fg: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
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

fn palette() -> SetupPalette {
    if is_system_dark_mode() {
        SetupPalette {
            bg: rgba(20, 22, 26, 1.0),
            card: rgba(28, 30, 36, 1.0),
            border: rgba(58, 62, 72, 1.0),
            title: rgba(245, 247, 250, 1.0),
            text: rgba(220, 224, 232, 1.0),
            muted: rgba(142, 148, 162, 1.0),
            primary_bg: rgba(210, 248, 1, 1.0),
            primary_fg: rgba(18, 18, 18, 1.0),
            secondary_bg: rgba(42, 45, 54, 1.0),
            secondary_fg: rgba(230, 234, 240, 1.0),
            track: rgba(44, 48, 58, 1.0),
            accent: rgba(210, 248, 1, 1.0),
            danger: rgba(244, 78, 92, 1.0),
        }
    } else {
        SetupPalette {
            bg: rgba(250, 251, 253, 1.0),
            card: rgba(255, 255, 255, 1.0),
            border: rgba(216, 220, 228, 1.0),
            title: rgba(20, 22, 28, 1.0),
            text: rgba(42, 46, 56, 1.0),
            muted: rgba(118, 124, 138, 1.0),
            primary_bg: rgba(22, 22, 22, 1.0),
            primary_fg: rgba(210, 248, 1, 1.0),
            secondary_bg: rgba(236, 239, 245, 1.0),
            secondary_fg: rgba(32, 36, 44, 1.0),
            track: rgba(232, 235, 242, 1.0),
            accent: rgba(22, 22, 22, 1.0),
            danger: rgba(212, 48, 62, 1.0),
        }
    }
}

struct SetupState {
    hwnd: HWND,
    mode: Mode,
    existing_version: Option<String>,
    option_checked: bool,
    shared: Arc<Mutex<ProgressShared>>,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    fmt_h1: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_btn: IDWriteTextFormat,
    hits: Vec<HitRect>,
    hover: Option<HitAction>,
}

impl SetupState {
    fn new(hwnd: HWND, mode: Mode) -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let (fmt_h1, fmt_body, fmt_small, fmt_btn) = create_formats(&dwrite_factory)?;
        let existing_version = detect_installed_version();

        let (option_checked, status) = match mode {
            Mode::Install => {
                let s = if let Some(ref v) = existing_version {
                    format!("检测到当前已安装（{v}），升级将完整保留你的个人词库、常用语与皮肤配置。")
                } else {
                    format!("纯本地离线 · 零遥测 · 安装路径：{INSTALL_DIR}")
                };
                (true, s)
            }
            Mode::Uninstall => (
                false,
                "将从系统注销「鹿鸣 Luming」输入法并移除程序文件。默认保留你的个人词库与配置。".to_string(),
            ),
        };

        Ok(Self {
            hwnd,
            mode,
            existing_version,
            option_checked,
            shared: Arc::new(Mutex::new(ProgressShared {
                phase: Phase::Ready,
                progress: 0.0,
                status,
                error: None,
            })),
            d2d_factory,
            dwrite_factory,
            render_target: None,
            fmt_h1,
            fmt_body,
            fmt_small,
            fmt_btn,
            hits: Vec::new(),
            hover: None,
        })
    }

    fn dpi_scale(&self) -> f32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }

    fn request_repaint(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn start_worker(&mut self) {
        {
            let mut g = self.shared.lock().unwrap();
            if g.phase == Phase::Working {
                return;
            }
            g.phase = Phase::Working;
            g.progress = 0.05;
            g.error = None;
        }
        self.request_repaint();

        let shared = Arc::clone(&self.shared);
        let hwnd_raw = self.hwnd.0 as usize;
        let mode = self.mode;
        let opt = self.option_checked;

        std::thread::spawn(move || {
            let notify = |p: f32, msg: &str| {
                {
                    let mut g = shared.lock().unwrap();
                    g.progress = p;
                    g.status = msg.to_string();
                }
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut _),
                        WM_SETUP_PROGRESS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            };

            let res = match mode {
                Mode::Install => perform_install(opt, notify),
                Mode::Uninstall => perform_uninstall(opt, notify),
            };

            {
                let mut g = shared.lock().unwrap();
                match res {
                    Ok(()) => {
                        g.phase = Phase::Done;
                        g.progress = 1.0;
                    }
                    Err(e) => {
                        g.phase = Phase::Error;
                        g.status = e.clone();
                        g.error = Some(e);
                    }
                }
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_SETUP_PROGRESS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn measure_w(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = (unsafe { self.dwrite_factory.CreateTextLayout(&wide, fmt, 400.0, 60.0) })
        else {
            return text.chars().count() as f32 * 12.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut m) }.is_ok() {
            m.widthIncludingTrailingWhitespace.ceil()
        } else {
            80.0
        }
    }

    fn paint(&mut self) {
        let pal = palette();
        let scale = self.dpi_scale();
        let dpi_f = scale * 96.0;

        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let phys_w = (rc.right - rc.left).max(1);
        let phys_h = (rc.bottom - rc.top).max(1);
        let w = phys_w as f32 / scale;
        let h = phys_h as f32 / scale;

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

        let (phase, prog, status_text) = {
            let g = self.shared.lock().unwrap();
            (g.phase, g.progress, g.status.clone())
        };

        // Build hit regions
        self.hits.clear();
        let btn_close = HitRect {
            l: w - 40.0,
            t: 14.0,
            r: w - 14.0,
            b: 40.0,
            action: HitAction::Close,
        };
        self.hits.push(btn_close);

        let opt_rect = HitRect {
            l: 28.0,
            t: 204.0,
            r: w - 28.0,
            b: 234.0,
            action: HitAction::ToggleOption,
        };
        if phase == Phase::Ready {
            self.hits.push(opt_rect);
        }

        let btn_primary = HitRect {
            l: w - 188.0,
            t: h - 66.0,
            r: w - 28.0,
            b: h - 26.0,
            action: HitAction::Primary,
        };
        let btn_secondary = HitRect {
            l: w - 318.0,
            t: h - 66.0,
            r: w - 200.0,
            b: h - 26.0,
            action: HitAction::Secondary,
        };
        if phase != Phase::Working {
            self.hits.push(btn_primary);
        }
        if (phase == Phase::Done && self.mode == Mode::Install) || phase == Phase::Ready {
            self.hits.push(btn_secondary);
        }

        let primary_label = match (self.mode, phase) {
            (Mode::Install, Phase::Ready) => {
                if self.existing_version.is_some() {
                    format!("一键升级 v{APP_VERSION}")
                } else {
                    format!("一键安装 v{APP_VERSION}")
                }
            }
            (Mode::Uninstall, Phase::Ready) => "确认卸载".to_string(),
            (_, Phase::Working) => "处理中…".to_string(),
            (_, Phase::Done) => "完成".to_string(),
            (_, Phase::Error) => "重试".to_string(),
        };
        let secondary_label = match (self.mode, phase) {
            (_, Phase::Ready) => Some("取消"),
            (Mode::Install, Phase::Done) => Some("打开鹿鸣小窗"),
            _ => None,
        };

        let p_w = self.measure_w(&primary_label, &self.fmt_btn);
        let s_w = secondary_label.map(|s| self.measure_w(s, &self.fmt_btn));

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
            rt.Clear(Some(&pal.bg));

            // Outer rounded border
            if let Ok(bd) = rt.CreateSolidColorBrush(&pal.border, None) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.75,
                        top: 0.75,
                        right: w - 0.75,
                        bottom: h - 0.75,
                    },
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                rt.DrawRoundedRectangle(&rr, &bd, 1.5, None);
            }

            // Close button (top-right)
            if self.hover == Some(HitAction::Close) {
                if let Ok(bg) = rt.CreateSolidColorBrush(&pal.secondary_bg, None) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: btn_close.l,
                            top: btn_close.t,
                            right: btn_close.r,
                            bottom: btn_close.b,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    rt.FillRoundedRectangle(&rr, &bg);
                }
            }
            if let Ok(fg) = rt.CreateSolidColorBrush(&pal.muted, None) {
                draw_text(
                    rt,
                    "×",
                    &self.fmt_h1,
                    &D2D_RECT_F {
                        left: btn_close.l + 6.0,
                        top: btn_close.t + 1.0,
                        right: btn_close.r,
                        bottom: btn_close.b,
                    },
                    &fg,
                );
            }

            // Crisp vector Knock-Knock Luming mascot icon at (28, 28, 56x56)
            draw_luming_logo(rt, 28.0, 28.0, 56.0);

            // Title + tagline
            if let (Ok(t_br), Ok(m_br)) = (
                rt.CreateSolidColorBrush(&pal.title, None),
                rt.CreateSolidColorBrush(&pal.muted, None),
            ) {
                let heading = match self.mode {
                    Mode::Install => format!("鹿鸣 Luming  v{APP_VERSION}"),
                    Mode::Uninstall => "卸载 鹿鸣 Luming".to_string(),
                };
                draw_text(
                    rt,
                    &heading,
                    &self.fmt_h1,
                    &D2D_RECT_F {
                        left: 98.0,
                        top: 30.0,
                        right: w - 48.0,
                        bottom: 60.0,
                    },
                    &t_br,
                );
                draw_text(
                    rt,
                    "「呦呦鹿鸣，食野之苹」· 纯本地离线 Windows 拼音输入法",
                    &self.fmt_small,
                    &D2D_RECT_F {
                        left: 98.0,
                        top: 60.0,
                        right: w - 28.0,
                        bottom: 84.0,
                    },
                    &m_br,
                );
            }

            // Info / status card
            let card_rect = D2D_RECT_F {
                left: 28.0,
                top: 106.0,
                right: w - 28.0,
                bottom: 190.0,
            };
            if let (Ok(cb), Ok(bd)) = (
                rt.CreateSolidColorBrush(&pal.card, None),
                rt.CreateSolidColorBrush(&pal.border, None),
            ) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: card_rect,
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                rt.FillRoundedRectangle(&rr, &cb);
                rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
            }

            let status_color = if phase == Phase::Error {
                &pal.danger
            } else {
                &pal.text
            };
            if let Ok(sb) = rt.CreateSolidColorBrush(status_color, None) {
                draw_text(
                    rt,
                    &status_text,
                    &self.fmt_body,
                    &D2D_RECT_F {
                        left: card_rect.left + 14.0,
                        top: card_rect.top + 14.0,
                        right: card_rect.right - 14.0,
                        bottom: card_rect.bottom - 10.0,
                    },
                    &sb,
                );
            }

            // Middle area: Checkbox (Ready) OR Progress bar (Working / Done / Error)
            if phase == Phase::Ready {
                let box_rect = D2D_RECT_F {
                    left: opt_rect.l,
                    top: opt_rect.t + 5.0,
                    right: opt_rect.l + 18.0,
                    bottom: opt_rect.t + 23.0,
                };
                if let (Ok(bd), Ok(ac), Ok(fg)) = (
                    rt.CreateSolidColorBrush(&pal.border, None),
                    rt.CreateSolidColorBrush(&pal.primary_bg, None),
                    rt.CreateSolidColorBrush(&pal.primary_fg, None),
                ) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: box_rect,
                        radiusX: 4.0,
                        radiusY: 4.0,
                    };
                    if self.option_checked {
                        rt.FillRoundedRectangle(&rr, &ac);
                        draw_text(
                            rt,
                            "✓",
                            &self.fmt_small,
                            &D2D_RECT_F {
                                left: box_rect.left + 3.0,
                                top: box_rect.top + 1.0,
                                right: box_rect.right,
                                bottom: box_rect.bottom,
                            },
                            &fg,
                        );
                    } else {
                        rt.DrawRoundedRectangle(&rr, &bd, 1.5, None);
                    }
                }
                if let Ok(tb) = rt.CreateSolidColorBrush(&pal.text, None) {
                    let opt_label = match self.mode {
                        Mode::Install => "开机自动静默启动鹿鸣服务（推荐）",
                        Mode::Uninstall => "同时清除个人词库、常用语与配置（%APPDATA%\\Luming）",
                    };
                    draw_text(
                        rt,
                        opt_label,
                        &self.fmt_body,
                        &D2D_RECT_F {
                            left: opt_rect.l + 26.0,
                            top: opt_rect.t + 4.0,
                            right: opt_rect.r,
                            bottom: opt_rect.b,
                        },
                        &tb,
                    );
                }
            } else {
                // Progress track + fill
                let tr = D2D_RECT_F {
                    left: 28.0,
                    top: 214.0,
                    right: w - 28.0,
                    bottom: 224.0,
                };
                if let Ok(tb) = rt.CreateSolidColorBrush(&pal.track, None) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: tr,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    rt.FillRoundedRectangle(&rr, &tb);
                }
                let fill_w = ((tr.right - tr.left) * prog.clamp(0.0, 1.0)).max(10.0);
                let bar_color = if phase == Phase::Error {
                    &pal.danger
                } else {
                    &pal.accent
                };
                if let Ok(ab) = rt.CreateSolidColorBrush(bar_color, None) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: tr.left,
                            top: tr.top,
                            right: tr.left + fill_w,
                            bottom: tr.bottom,
                        },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    rt.FillRoundedRectangle(&rr, &ab);
                }
            }

            // Secondary button
            if let (Some(label), Some(sw)) = (secondary_label, s_w) {
                if let (Ok(bg), Ok(fg)) = (
                    rt.CreateSolidColorBrush(&pal.secondary_bg, None),
                    rt.CreateSolidColorBrush(&pal.secondary_fg, None),
                ) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: btn_secondary.l,
                            top: btn_secondary.t,
                            right: btn_secondary.r,
                            bottom: btn_secondary.b,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    rt.FillRoundedRectangle(&rr, &bg);
                    let lx = btn_secondary.l + ((btn_secondary.r - btn_secondary.l) - sw) * 0.5;
                    draw_text(
                        rt,
                        label,
                        &self.fmt_btn,
                        &D2D_RECT_F {
                            left: lx,
                            top: btn_secondary.t + 10.0,
                            right: btn_secondary.r,
                            bottom: btn_secondary.b,
                        },
                        &fg,
                    );
                }
            }

            // Primary button
            let p_bg_col = if self.mode == Mode::Uninstall && phase == Phase::Ready {
                &pal.danger
            } else if phase == Phase::Working {
                &pal.secondary_bg
            } else {
                &pal.primary_bg
            };
            let p_fg_col = if self.mode == Mode::Uninstall && phase == Phase::Ready {
                rgba(255, 255, 255, 1.0)
            } else if phase == Phase::Working {
                pal.muted
            } else {
                pal.primary_fg
            };
            if let (Ok(bg), Ok(fg)) = (
                rt.CreateSolidColorBrush(p_bg_col, None),
                rt.CreateSolidColorBrush(&p_fg_col, None),
            ) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: btn_primary.l,
                        top: btn_primary.t,
                        right: btn_primary.r,
                        bottom: btn_primary.b,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                rt.FillRoundedRectangle(&rr, &bg);
                let lx = btn_primary.l + ((btn_primary.r - btn_primary.l) - p_w) * 0.5;
                draw_text(
                    rt,
                    &primary_label,
                    &self.fmt_btn,
                    &D2D_RECT_F {
                        left: lx,
                        top: btn_primary.t + 10.0,
                        right: btn_primary.r,
                        bottom: btn_primary.b,
                    },
                    &fg,
                );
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
        self.hits.iter().find(|h| h.contains(x, y)).map(|h| h.action)
    }

    fn on_click(&mut self, px: i32, py: i32) {
        let phase = self.shared.lock().unwrap().phase;
        if let Some(act) = self.hit_test(px, py) {
            match act {
                HitAction::Close => {
                    if phase != Phase::Working {
                        unsafe {
                            let _ = DestroyWindow(self.hwnd);
                        }
                    }
                }
                HitAction::ToggleOption => {
                    if phase == Phase::Ready {
                        self.option_checked = !self.option_checked;
                        self.request_repaint();
                    }
                }
                HitAction::Primary => match phase {
                    Phase::Ready | Phase::Error => self.start_worker(),
                    Phase::Done => unsafe {
                        let _ = DestroyWindow(self.hwnd);
                    },
                    Phase::Working => {}
                },
                HitAction::Secondary => match phase {
                    Phase::Ready => unsafe {
                        let _ = DestroyWindow(self.hwnd);
                    },
                    Phase::Done if self.mode == Mode::Install => {
                        open_luming_pad_deelevated();
                        unsafe {
                            let _ = DestroyWindow(self.hwnd);
                        }
                    }
                    _ => {}
                },
            }
            return;
        }

        // Allow dragging window anywhere outside interactive buttons
        let y_dip = py as f32 / self.dpi_scale();
        if y_dip < 100.0 {
            unsafe {
                let _ = ReleaseCapture();
                let _ = SendMessageW(
                    self.hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
        }
    }
}

unsafe fn draw_luming_logo(rt: &ID2D1HwndRenderTarget, x: f32, y: f32, s: f32) {
    let k = s / 256.0;
    let Ok(dark) = rt.CreateSolidColorBrush(&rgba(22, 22, 22, 1.0), None) else {
        return;
    };
    let Ok(lime) = rt.CreateSolidColorBrush(&rgba(210, 248, 1, 1.0), None) else {
        return;
    };
    let Ok(white) = rt.CreateSolidColorBrush(&rgba(250, 250, 250, 1.0), None) else {
        return;
    };
    let Ok(orange) = rt.CreateSolidColorBrush(&rgba(255, 87, 34, 1.0), None) else {
        return;
    };

    let rrect = |l: f32, t: f32, w: f32, h: f32, r: f32| D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x + l * k,
            top: y + t * k,
            right: x + (l + w) * k,
            bottom: y + (t + h) * k,
        },
        radiusX: r * k,
        radiusY: r * k,
    };

    rt.FillRoundedRectangle(&rrect(10.0, 10.0, 236.0, 236.0, 56.0), &dark);
    rt.DrawRoundedRectangle(&rrect(16.0, 16.0, 224.0, 224.0, 52.0), &lime, 9.0 * k, None);
    rt.FillRoundedRectangle(&rrect(74.0, 42.0, 32.0, 68.0, 16.0), &lime);
    rt.FillRoundedRectangle(&rrect(150.0, 42.0, 32.0, 68.0, 16.0), &lime);
    rt.FillRoundedRectangle(&rrect(56.0, 88.0, 144.0, 114.0, 50.0), &white);
    rt.FillRoundedRectangle(&rrect(74.0, 110.0, 108.0, 64.0, 32.0), &dark);
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: x + 106.0 * k,
                y: y + 142.0 * k,
            },
            radiusX: 13.0 * k,
            radiusY: 13.0 * k,
        },
        &lime,
    );
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: x + 150.0 * k,
                y: y + 142.0 * k,
            },
            radiusX: 13.0 * k,
            radiusY: 13.0 * k,
        },
        &lime,
    );
    rt.FillRoundedRectangle(&rrect(119.0, 154.0, 18.0, 8.0, 4.0), &orange);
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

fn create_formats(
    factory: &IDWriteFactory,
) -> windows::core::Result<(
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
)> {
    let font = w!("Microsoft YaHei UI");
    let locale = w!("zh-CN");
    unsafe {
        let h1 = factory.CreateTextFormat(
            font,
            None,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            18.0,
            locale,
        )?;
        let body = factory.CreateTextFormat(
            font,
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.0,
            locale,
        )?;
        let _ = body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let small = factory.CreateTextFormat(
            font,
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.5,
            locale,
        )?;
        let btn = factory.CreateTextFormat(
            font,
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.5,
            locale,
        )?;
        Ok((h1, body, small, btn))
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupState;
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
            WM_SETUP_PROGRESS => {
                st.request_repaint();
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                st.on_click(x, y);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let next = st.hit_test(x, y);
                if next != st.hover {
                    st.hover = next;
                    st.request_repaint();
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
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

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Non-destructive self-check for build verification
    if args.iter().any(|a| a == "--check-self") {
        match unpack_payload() {
            Ok(entries) if entries.len() == 3 => {
                std::process::exit(0);
            }
            _ => std::process::exit(2),
        }
    }

    let is_uninstall = args.iter().any(|a| a == "--uninstall" || a == "/uninstall");
    let is_silent = args.iter().any(|a| a == "--silent" || a == "/S");
    let purge_data = args.iter().any(|a| a == "--purge");

    if is_silent {
        let res = if is_uninstall {
            perform_uninstall(purge_data, |_, _| {})
        } else {
            perform_install(true, |_, _| {})
        };
        std::process::exit(if res.is_ok() { 0 } else { 1 });
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let Ok(hinstance) = GetModuleHandleW(None) else {
            CoUninitialize();
            return;
        };
        let class_name = w!("LumingSetupWindow");
        let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
        let hcursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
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

        let title = if is_uninstall {
            w!("卸载 鹿鸣 Luming")
        } else {
            w!("安装 鹿鸣 Luming")
        };

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            title,
            WS_POPUP,
            100,
            100,
            LOGICAL_W as i32,
            LOGICAL_H as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        ) else {
            CoUninitialize();
            return;
        };

        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let phys_w = (LOGICAL_W * scale).round() as i32;
        let phys_h = (LOGICAL_H * scale).round() as i32;
        let cx = work.left + ((work.right - work.left) - phys_w).max(0) / 2;
        let cy = work.top + ((work.bottom - work.top) - phys_h).max(0) / 2;

        let rgn = CreateRoundRectRgn(
            0,
            0,
            phys_w + 1,
            phys_h + 1,
            (28.0 * scale).round() as i32,
            (28.0 * scale).round() as i32,
        );
        if !rgn.is_invalid() {
            let _ = SetWindowRgn(hwnd, rgn, true);
        }

        let mode = if is_uninstall {
            Mode::Uninstall
        } else {
            Mode::Install
        };
        let Ok(state) = SetupState::new(hwnd, mode) else {
            let _ = DestroyWindow(hwnd);
            CoUninitialize();
            return;
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(state)) as isize);

        let _ = SetWindowPos(hwnd, HWND_TOP, cx, cy, phys_w, phys_h, SWP_SHOWWINDOW);
        let _ = InvalidateRect(hwnd, None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        CoUninitialize();
    }
}
