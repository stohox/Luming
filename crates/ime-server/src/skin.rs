//! Skin palette, geometry, and Win32 window region helpers for 鹿鸣 Luming.
//!
//! Default (`SkinId::Default`) is the clean, unskinned minimalist style.
//! Optional built-in skins:
//! - `SkinId::StarRail`   — 星轨短信 · 轻奢幻想
//! - `SkinId::KnockKnock` — 潮酷街机 · 敲敲
//! - `SkinId::CyberHud`   — 全息切角终端 · 边缘行者 HUD

use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_POINT_2F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1PathGeometry, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::Gdi::{
    CreatePolygonRgn, CreateRoundRectRgn, SetWindowRgn, ALTERNATE, HRGN,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

use crate::config::{SkinId, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowShape {
    Rounded(f32),
    /// Asymmetric corners (used by Star Rail: sharp TL/BR, large TR/BL)
    Asymmetric {
        r_tl: f32,
        r_tr: f32,
        r_br: f32,
        r_bl: f32,
    },
    /// 45-degree top-right chamfer (used by Cyber HUD)
    ChamferTopRight(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayShape {
    Rounded(f32),
    Pill,
    ChamferBottomRight(f32),
}

#[derive(Debug, Clone, Copy)]
pub struct SkinPalette {
    pub skin: SkinId,
    pub is_dark: bool,

    // Candidate window tokens
    pub bg: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_width: f32,
    pub accent_bar: Option<D2D1_COLOR_F>,
    pub divider: D2D1_COLOR_F,
    pub preedit: D2D1_COLOR_F,
    pub preedit_prefix: &'static str,
    pub caret: D2D1_COLOR_F,
    pub text: D2D1_COLOR_F,
    pub index: D2D1_COLOR_F,
    pub active_bg: D2D1_COLOR_F,
    pub active_border: Option<D2D1_COLOR_F>,
    pub active_text: D2D1_COLOR_F,
    pub active_index: D2D1_COLOR_F,
    pub page: D2D1_COLOR_F,
    pub window_shape: WindowShape,
    pub highlight_radius: f32,
    pub highlight_is_pill: bool,
    pub use_mono_preedit: bool,

    // Tray icon RGB colors (0xRRGGBB)
    pub tray_cn_bg: u32,
    pub tray_cn_border: u32,
    pub tray_cn_fg: u32,
    pub tray_en_bg: u32,
    pub tray_en_border: u32,
    pub tray_en_fg: u32,
    pub tray_shape: TrayShape,

    // Offline chat / quick-phrase window tokens
    pub chat_bg: D2D1_COLOR_F,
    pub chat_header_bg: D2D1_COLOR_F,
    pub chat_header_fg: D2D1_COLOR_F,
    pub chat_border: D2D1_COLOR_F,
    pub chat_sys_bg: D2D1_COLOR_F,
    pub chat_sys_border: D2D1_COLOR_F,
    pub chat_sys_fg: D2D1_COLOR_F,
    pub chat_self_bg: D2D1_COLOR_F,
    pub chat_self_border: D2D1_COLOR_F,
    pub chat_self_fg: D2D1_COLOR_F,
    pub chat_chip_bg: D2D1_COLOR_F,
    pub chat_chip_border: D2D1_COLOR_F,
    pub chat_chip_fg: D2D1_COLOR_F,
    pub chat_input_bg_rgb: u32,
    pub chat_input_fg_rgb: u32,
    pub chat_btn_bg: D2D1_COLOR_F,
    pub chat_btn_fg: D2D1_COLOR_F,
    pub chat_muted: D2D1_COLOR_F,
    pub chat_title: &'static str,
    pub chat_greeting: &'static str,
    pub chat_send_label: &'static str,
}

pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

pub fn is_system_dark_mode() -> bool {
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

pub fn resolve_skin(skin: SkinId, mode: ThemeMode) -> SkinPalette {
    let dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => is_system_dark_mode(),
    };
    resolve_skin_for_dark(skin, dark)
}

pub fn resolve_skin_for_dark(skin: SkinId, dark: bool) -> SkinPalette {
    match (skin, dark) {
        // =============================================================
        // DEFAULT (无皮肤 · 极简原生精修)
        // =============================================================
        (SkinId::Default, false) => SkinPalette {
            skin,
            is_dark: false,
            bg: rgba(252, 252, 254, 1.0),
            border: rgba(214, 218, 226, 1.0),
            border_width: 1.0,
            accent_bar: None,
            divider: rgba(235, 238, 244, 1.0),
            preedit: rgba(24, 100, 210, 1.0),
            preedit_prefix: "",
            caret: rgba(24, 100, 210, 1.0),
            text: rgba(28, 30, 36, 1.0),
            index: rgba(126, 134, 148, 1.0),
            active_bg: rgba(24, 100, 210, 1.0),
            active_border: None,
            active_text: rgba(255, 255, 255, 1.0),
            active_index: rgba(212, 232, 255, 1.0),
            page: rgba(132, 140, 154, 1.0),
            window_shape: WindowShape::Rounded(8.0),
            highlight_radius: 5.0,
            highlight_is_pill: false,
            use_mono_preedit: false,
            tray_cn_bg: 0x1864D2,
            tray_cn_border: 0x1250AB,
            tray_cn_fg: 0xFFFFFF,
            tray_en_bg: 0x585C64,
            tray_en_border: 0x454950,
            tray_en_fg: 0xFFFFFF,
            tray_shape: TrayShape::Rounded(7.0),
            chat_bg: rgba(250, 251, 253, 1.0),
            chat_header_bg: rgba(242, 244, 248, 1.0),
            chat_header_fg: rgba(28, 32, 40, 1.0),
            chat_border: rgba(214, 218, 226, 1.0),
            chat_sys_bg: rgba(255, 255, 255, 1.0),
            chat_sys_border: rgba(224, 228, 236, 1.0),
            chat_sys_fg: rgba(45, 50, 62, 1.0),
            chat_self_bg: rgba(234, 243, 255, 1.0),
            chat_self_border: rgba(196, 219, 248, 1.0),
            chat_self_fg: rgba(20, 42, 74, 1.0),
            chat_chip_bg: rgba(255, 255, 255, 1.0),
            chat_chip_border: rgba(210, 216, 226, 1.0),
            chat_chip_fg: rgba(42, 50, 64, 1.0),
            chat_input_bg_rgb: 0xFFFFFF,
            chat_input_fg_rgb: 0x1C2028,
            chat_btn_bg: rgba(24, 100, 210, 1.0),
            chat_btn_fg: rgba(255, 255, 255, 1.0),
            chat_muted: rgba(126, 134, 148, 1.0),
            chat_title: "鹿鸣小窗 · 纯本地离线",
            chat_greeting: "纯本地离线试打与常用语便签，点击任意气泡或下方短语即可一键复制到剪贴板。",
            chat_send_label: "发送",
        },
        (SkinId::Default, true) => SkinPalette {
            skin,
            is_dark: true,
            bg: rgba(32, 32, 36, 1.0),
            border: rgba(66, 66, 74, 1.0),
            border_width: 1.0,
            accent_bar: None,
            divider: rgba(48, 50, 58, 1.0),
            preedit: rgba(138, 180, 248, 1.0),
            preedit_prefix: "",
            caret: rgba(138, 180, 248, 1.0),
            text: rgba(242, 242, 245, 1.0),
            index: rgba(154, 160, 166, 1.0),
            active_bg: rgba(56, 114, 214, 1.0),
            active_border: None,
            active_text: rgba(255, 255, 255, 1.0),
            active_index: rgba(216, 234, 255, 1.0),
            page: rgba(146, 152, 164, 1.0),
            window_shape: WindowShape::Rounded(8.0),
            highlight_radius: 5.0,
            highlight_is_pill: false,
            use_mono_preedit: false,
            tray_cn_bg: 0x2F6FE0,
            tray_cn_border: 0x5A92F5,
            tray_cn_fg: 0xFFFFFF,
            tray_en_bg: 0x454852,
            tray_en_border: 0x646875,
            tray_en_fg: 0xE8EAF0,
            tray_shape: TrayShape::Rounded(7.0),
            chat_bg: rgba(26, 27, 31, 1.0),
            chat_header_bg: rgba(34, 36, 42, 1.0),
            chat_header_fg: rgba(240, 242, 247, 1.0),
            chat_border: rgba(66, 68, 78, 1.0),
            chat_sys_bg: rgba(38, 40, 48, 1.0),
            chat_sys_border: rgba(58, 62, 72, 1.0),
            chat_sys_fg: rgba(226, 230, 238, 1.0),
            chat_self_bg: rgba(42, 82, 150, 1.0),
            chat_self_border: rgba(68, 116, 196, 1.0),
            chat_self_fg: rgba(245, 249, 255, 1.0),
            chat_chip_bg: rgba(38, 40, 48, 1.0),
            chat_chip_border: rgba(68, 72, 84, 1.0),
            chat_chip_fg: rgba(220, 225, 235, 1.0),
            chat_input_bg_rgb: 0x1E2026,
            chat_input_fg_rgb: 0xF0F2F7,
            chat_btn_bg: rgba(56, 114, 214, 1.0),
            chat_btn_fg: rgba(255, 255, 255, 1.0),
            chat_muted: rgba(146, 152, 164, 1.0),
            chat_title: "鹿鸣小窗 · 纯本地离线",
            chat_greeting: "纯本地离线试打与常用语便签，点击任意气泡或下方短语即可一键复制到剪贴板。",
            chat_send_label: "发送",
        },

        // =============================================================
        // STAR RAIL (星轨短信 · 轻奢幻想范式)
        // =============================================================
        (SkinId::StarRail, false) => SkinPalette {
            skin,
            is_dark: false,
            bg: rgba(246, 244, 238, 1.0),
            border: rgba(206, 194, 170, 1.0),
            border_width: 1.2,
            accent_bar: None,
            divider: rgba(228, 221, 206, 1.0),
            preedit: rgba(154, 120, 56, 1.0),
            preedit_prefix: "✦ ",
            caret: rgba(184, 147, 74, 1.0),
            text: rgba(36, 38, 46, 1.0),
            index: rgba(154, 146, 130, 1.0),
            active_bg: rgba(35, 40, 54, 1.0),
            active_border: Some(rgba(197, 164, 99, 1.0)),
            active_text: rgba(250, 246, 236, 1.0),
            active_index: rgba(228, 195, 125, 1.0),
            page: rgba(149, 142, 127, 1.0),
            window_shape: WindowShape::Asymmetric {
                r_tl: 4.0,
                r_tr: 14.0,
                r_br: 4.0,
                r_bl: 14.0,
            },
            highlight_radius: 6.0,
            highlight_is_pill: false,
            use_mono_preedit: false,
            tray_cn_bg: 0x242A3A,
            tray_cn_border: 0xC5A463,
            tray_cn_fg: 0xE8CA88,
            tray_en_bg: 0xEAE6DC,
            tray_en_border: 0xB8AF9E,
            tray_en_fg: 0x4E4A42,
            tray_shape: TrayShape::Rounded(6.0),
            chat_bg: rgba(244, 241, 234, 1.0),
            chat_header_bg: rgba(236, 231, 220, 1.0),
            chat_header_fg: rgba(37, 39, 48, 1.0),
            chat_border: rgba(199, 185, 155, 1.0),
            chat_sys_bg: rgba(255, 255, 255, 1.0),
            chat_sys_border: rgba(226, 219, 208, 1.0),
            chat_sys_fg: rgba(45, 48, 59, 1.0),
            chat_self_bg: rgba(216, 193, 148, 1.0),
            chat_self_border: rgba(196, 170, 122, 1.0),
            chat_self_fg: rgba(34, 31, 24, 1.0),
            chat_chip_bg: rgba(255, 255, 255, 1.0),
            chat_chip_border: rgba(212, 202, 184, 1.0),
            chat_chip_fg: rgba(70, 65, 55, 1.0),
            chat_input_bg_rgb: 0xFFFFFF,
            chat_input_fg_rgb: 0x252730,
            chat_btn_bg: rgba(36, 42, 58, 1.0),
            chat_btn_fg: rgba(232, 202, 136, 1.0),
            chat_muted: rgba(138, 130, 114, 1.0),
            chat_title: "✦ 鹿鸣短信 · 离线书笺",
            chat_greeting: "愿此行，终抵群星。此处完全本地离线，可试打测词或一键复制常用回复。",
            chat_send_label: "发送",
        },
        (SkinId::StarRail, true) => SkinPalette {
            skin,
            is_dark: true,
            bg: rgba(27, 32, 45, 1.0),
            border: rgba(88, 84, 76, 1.0),
            border_width: 1.2,
            accent_bar: None,
            divider: rgba(46, 52, 68, 1.0),
            preedit: rgba(228, 195, 125, 1.0),
            preedit_prefix: "✦ ",
            caret: rgba(228, 195, 125, 1.0),
            text: rgba(242, 239, 231, 1.0),
            index: rgba(128, 136, 156, 1.0),
            active_bg: rgba(54, 53, 52, 1.0),
            active_border: Some(rgba(197, 164, 99, 1.0)),
            active_text: rgba(255, 248, 231, 1.0),
            active_index: rgba(232, 202, 136, 1.0),
            page: rgba(138, 144, 163, 1.0),
            window_shape: WindowShape::Asymmetric {
                r_tl: 4.0,
                r_tr: 14.0,
                r_br: 4.0,
                r_bl: 14.0,
            },
            highlight_radius: 6.0,
            highlight_is_pill: false,
            use_mono_preedit: false,
            tray_cn_bg: 0x242A3A,
            tray_cn_border: 0xD8B872,
            tray_cn_fg: 0xF2DCA6,
            tray_en_bg: 0x2E3444,
            tray_en_border: 0x586078,
            tray_en_fg: 0xC6CBD8,
            tray_shape: TrayShape::Rounded(6.0),
            chat_bg: rgba(24, 29, 41, 1.0),
            chat_header_bg: rgba(32, 38, 54, 1.0),
            chat_header_fg: rgba(242, 224, 178, 1.0),
            chat_border: rgba(134, 118, 84, 1.0),
            chat_sys_bg: rgba(35, 42, 59, 1.0),
            chat_sys_border: rgba(66, 74, 96, 1.0),
            chat_sys_fg: rgba(238, 235, 226, 1.0),
            chat_self_bg: rgba(62, 56, 44, 1.0),
            chat_self_border: rgba(197, 164, 99, 1.0),
            chat_self_fg: rgba(255, 246, 224, 1.0),
            chat_chip_bg: rgba(34, 40, 56, 1.0),
            chat_chip_border: rgba(94, 86, 70, 1.0),
            chat_chip_fg: rgba(232, 206, 146, 1.0),
            chat_input_bg_rgb: 0x1A202E,
            chat_input_fg_rgb: 0xF2EFE7,
            chat_btn_bg: rgba(208, 174, 102, 1.0),
            chat_btn_fg: rgba(24, 28, 38, 1.0),
            chat_muted: rgba(138, 144, 163, 1.0),
            chat_title: "✦ 鹿鸣短信 · 离线书笺",
            chat_greeting: "愿此行，终抵群星。此处完全本地离线，可试打测词或一键复制常用回复。",
            chat_send_label: "发送",
        },

        // =============================================================
        // KNOCK KNOCK (潮酷街机 · 敲敲 / 绳网范式)
        // =============================================================
        (SkinId::KnockKnock, false) => SkinPalette {
            skin,
            is_dark: false,
            bg: rgba(250, 250, 250, 1.0),
            border: rgba(22, 22, 22, 1.0),
            border_width: 2.0,
            accent_bar: None,
            divider: rgba(228, 228, 228, 1.0),
            preedit: rgba(22, 22, 22, 1.0),
            preedit_prefix: "⚡ ",
            caret: rgba(255, 87, 34, 1.0),
            text: rgba(22, 22, 22, 1.0),
            index: rgba(118, 118, 118, 1.0),
            active_bg: rgba(210, 248, 1, 1.0),
            active_border: Some(rgba(22, 22, 22, 1.0)),
            active_text: rgba(17, 17, 17, 1.0),
            active_index: rgba(17, 17, 17, 1.0),
            page: rgba(90, 90, 90, 1.0),
            window_shape: WindowShape::Rounded(12.0),
            highlight_radius: 12.0,
            highlight_is_pill: true,
            use_mono_preedit: false,
            tray_cn_bg: 0x161616,
            tray_cn_border: 0xD2F801,
            tray_cn_fg: 0xD2F801,
            tray_en_bg: 0x2B2B2B,
            tray_en_border: 0x6E6E6E,
            tray_en_fg: 0xD8D8D8,
            tray_shape: TrayShape::Pill,
            chat_bg: rgba(248, 248, 248, 1.0),
            chat_header_bg: rgba(22, 22, 22, 1.0),
            chat_header_fg: rgba(210, 248, 1, 1.0),
            chat_border: rgba(22, 22, 22, 1.0),
            chat_sys_bg: rgba(255, 255, 255, 1.0),
            chat_sys_border: rgba(34, 34, 34, 1.0),
            chat_sys_fg: rgba(22, 22, 22, 1.0),
            chat_self_bg: rgba(210, 248, 1, 1.0),
            chat_self_border: rgba(22, 22, 22, 1.0),
            chat_self_fg: rgba(17, 17, 17, 1.0),
            chat_chip_bg: rgba(255, 255, 255, 1.0),
            chat_chip_border: rgba(28, 28, 28, 1.0),
            chat_chip_fg: rgba(22, 22, 22, 1.0),
            chat_input_bg_rgb: 0xFFFFFF,
            chat_input_fg_rgb: 0x161616,
            chat_btn_bg: rgba(210, 248, 1, 1.0),
            chat_btn_fg: rgba(17, 17, 17, 1.0),
            chat_muted: rgba(112, 112, 112, 1.0),
            chat_title: "⚡ 敲敲 · 鹿鸣离线窗",
            chat_greeting: "嗯呢嗯呢！本地离线模式已启动，直接试打测词，点气泡或下方胶囊一键复制～",
            chat_send_label: "GO",
        },
        (SkinId::KnockKnock, true) => SkinPalette {
            skin,
            is_dark: true,
            bg: rgba(23, 23, 23, 1.0),
            border: rgba(68, 68, 68, 1.0),
            border_width: 2.0,
            accent_bar: None,
            divider: rgba(44, 44, 44, 1.0),
            preedit: rgba(210, 248, 1, 1.0),
            preedit_prefix: "⚡ ",
            caret: rgba(255, 87, 34, 1.0),
            text: rgba(245, 245, 245, 1.0),
            index: rgba(136, 136, 136, 1.0),
            active_bg: rgba(210, 248, 1, 1.0),
            active_border: None,
            active_text: rgba(17, 17, 17, 1.0),
            active_index: rgba(17, 17, 17, 1.0),
            page: rgba(146, 146, 146, 1.0),
            window_shape: WindowShape::Rounded(12.0),
            highlight_radius: 12.0,
            highlight_is_pill: true,
            use_mono_preedit: false,
            tray_cn_bg: 0x141414,
            tray_cn_border: 0xD2F801,
            tray_cn_fg: 0xD2F801,
            tray_en_bg: 0x2A2A2A,
            tray_en_border: 0x5E5E5E,
            tray_en_fg: 0xC8C8C8,
            tray_shape: TrayShape::Pill,
            chat_bg: rgba(22, 22, 22, 1.0),
            chat_header_bg: rgba(34, 34, 34, 1.0),
            chat_header_fg: rgba(210, 248, 1, 1.0),
            chat_border: rgba(68, 68, 68, 1.0),
            chat_sys_bg: rgba(38, 38, 38, 1.0),
            chat_sys_border: rgba(66, 66, 66, 1.0),
            chat_sys_fg: rgba(238, 238, 238, 1.0),
            chat_self_bg: rgba(210, 248, 1, 1.0),
            chat_self_border: rgba(210, 248, 1, 1.0),
            chat_self_fg: rgba(17, 17, 17, 1.0),
            chat_chip_bg: rgba(36, 36, 36, 1.0),
            chat_chip_border: rgba(74, 74, 74, 1.0),
            chat_chip_fg: rgba(236, 236, 236, 1.0),
            chat_input_bg_rgb: 0x101010,
            chat_input_fg_rgb: 0xF2F2F2,
            chat_btn_bg: rgba(210, 248, 1, 1.0),
            chat_btn_fg: rgba(17, 17, 17, 1.0),
            chat_muted: rgba(140, 140, 140, 1.0),
            chat_title: "⚡ 敲敲 · 鹿鸣离线窗",
            chat_greeting: "嗯呢嗯呢！本地离线模式已启动，直接试打测词，点气泡或下方胶囊一键复制～",
            chat_send_label: "GO",
        },

        // =============================================================
        // CYBER HUD (全息切角终端 · 边缘行者 HUD 范式)
        // =============================================================
        (SkinId::CyberHud, false) => SkinPalette {
            skin,
            is_dark: false,
            bg: rgba(244, 247, 250, 1.0),
            border: rgba(182, 196, 214, 1.0),
            border_width: 1.2,
            accent_bar: Some(rgba(255, 42, 109, 1.0)),
            divider: rgba(216, 226, 238, 1.0),
            preedit: rgba(2, 132, 199, 1.0),
            preedit_prefix: "// ",
            caret: rgba(255, 42, 109, 1.0),
            text: rgba(17, 24, 39, 1.0),
            index: rgba(124, 140, 163, 1.0),
            active_bg: rgba(17, 24, 39, 1.0),
            active_border: Some(rgba(5, 217, 232, 1.0)),
            active_text: rgba(248, 250, 252, 1.0),
            active_index: rgba(5, 217, 232, 1.0),
            page: rgba(100, 116, 139, 1.0),
            window_shape: WindowShape::ChamferTopRight(12.0),
            highlight_radius: 2.0,
            highlight_is_pill: false,
            use_mono_preedit: true,
            tray_cn_bg: 0x0D1017,
            tray_cn_border: 0x05D9E8,
            tray_cn_fg: 0x05D9E8,
            tray_en_bg: 0x1E2533,
            tray_en_border: 0x4E5C75,
            tray_en_fg: 0x99A8BF,
            tray_shape: TrayShape::ChamferBottomRight(6.0),
            chat_bg: rgba(244, 247, 250, 1.0),
            chat_header_bg: rgba(232, 238, 246, 1.0),
            chat_header_fg: rgba(15, 23, 42, 1.0),
            chat_border: rgba(180, 195, 214, 1.0),
            chat_sys_bg: rgba(255, 255, 255, 1.0),
            chat_sys_border: rgba(2, 132, 199, 1.0),
            chat_sys_fg: rgba(22, 30, 46, 1.0),
            chat_self_bg: rgba(253, 236, 243, 1.0),
            chat_self_border: rgba(255, 42, 109, 1.0),
            chat_self_fg: rgba(54, 14, 30, 1.0),
            chat_chip_bg: rgba(255, 255, 255, 1.0),
            chat_chip_border: rgba(176, 194, 216, 1.0),
            chat_chip_fg: rgba(15, 36, 60, 1.0),
            chat_input_bg_rgb: 0xFFFFFF,
            chat_input_fg_rgb: 0x0F172A,
            chat_btn_bg: rgba(255, 42, 109, 1.0),
            chat_btn_fg: rgba(255, 255, 255, 1.0),
            chat_muted: rgba(100, 116, 139, 1.0),
            chat_title: "// LUMING.LINK · 离线终端",
            chat_greeting: "本地神经链路离线运行中。可直接试打测词，点击任意消息或指令卡复制到剪贴板。",
            chat_send_label: "TX",
        },
        (SkinId::CyberHud, true) => SkinPalette {
            skin,
            is_dark: true,
            bg: rgba(13, 16, 23, 1.0),
            border: rgba(36, 48, 68, 1.0),
            border_width: 1.2,
            accent_bar: Some(rgba(5, 217, 232, 1.0)),
            divider: rgba(28, 38, 56, 1.0),
            preedit: rgba(5, 217, 232, 1.0),
            preedit_prefix: "// ",
            caret: rgba(255, 42, 109, 1.0),
            text: rgba(230, 241, 255, 1.0),
            index: rgba(86, 104, 130, 1.0),
            active_bg: rgba(12, 46, 60, 1.0),
            active_border: Some(rgba(5, 217, 232, 1.0)),
            active_text: rgba(255, 255, 255, 1.0),
            active_index: rgba(255, 42, 109, 1.0),
            page: rgba(96, 114, 140, 1.0),
            window_shape: WindowShape::ChamferTopRight(12.0),
            highlight_radius: 2.0,
            highlight_is_pill: false,
            use_mono_preedit: true,
            tray_cn_bg: 0x0D1017,
            tray_cn_border: 0x05D9E8,
            tray_cn_fg: 0x05D9E8,
            tray_en_bg: 0x1B202C,
            tray_en_border: 0x3D465A,
            tray_en_fg: 0x8A95AA,
            tray_shape: TrayShape::ChamferBottomRight(6.0),
            chat_bg: rgba(14, 18, 27, 1.0),
            chat_header_bg: rgba(20, 26, 38, 1.0),
            chat_header_fg: rgba(5, 217, 232, 1.0),
            chat_border: rgba(34, 48, 71, 1.0),
            chat_sys_bg: rgba(22, 29, 43, 1.0),
            chat_sys_border: rgba(5, 217, 232, 1.0),
            chat_sys_fg: rgba(215, 229, 245, 1.0),
            chat_self_bg: rgba(38, 20, 35, 1.0),
            chat_self_border: rgba(255, 42, 109, 1.0),
            chat_self_fg: rgba(255, 235, 242, 1.0),
            chat_chip_bg: rgba(20, 27, 41, 1.0),
            chat_chip_border: rgba(39, 55, 82, 1.0),
            chat_chip_fg: rgba(158, 216, 245, 1.0),
            chat_input_bg_rgb: 0x090C12,
            chat_input_fg_rgb: 0xE2ECF7,
            chat_btn_bg: rgba(255, 42, 109, 1.0),
            chat_btn_fg: rgba(255, 255, 255, 1.0),
            chat_muted: rgba(103, 123, 150, 1.0),
            chat_title: "// LUMING.LINK · 离线终端",
            chat_greeting: "本地神经链路离线运行中。可直接试打测词，点击任意消息或指令卡复制到剪贴板。",
            chat_send_label: "TX",
        },
    }
}

/// Apply a non-rectangular Win32 clipping region so rounded / asymmetric / chamfered skins
/// have crisp transparent outer corners on both Windows 10 and Windows 11.
pub fn apply_window_region(
    hwnd: HWND,
    phys_w: i32,
    phys_h: i32,
    scale: f32,
    shape: WindowShape,
) {
    if phys_w <= 2 || phys_h <= 2 {
        return;
    }
    unsafe {
        let rgn: HRGN = match shape {
            WindowShape::Rounded(r) => {
                let d = ((r * scale).round() as i32 * 2).max(2);
                CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, d, d)
            }
            WindowShape::ChamferTopRight(c) => {
                let ch = ((c * scale).round() as i32).clamp(2, (phys_w / 3).min(phys_h / 2));
                let pts = [
                    POINT { x: 0, y: 0 },
                    POINT {
                        x: phys_w - ch,
                        y: 0,
                    },
                    POINT { x: phys_w, y: ch },
                    POINT {
                        x: phys_w,
                        y: phys_h,
                    },
                    POINT { x: 0, y: phys_h },
                ];
                CreatePolygonRgn(&pts, ALTERNATE)
            }
            WindowShape::Asymmetric {
                r_tl,
                r_tr,
                r_br,
                r_bl,
            } => {
                let mut pts = Vec::with_capacity(48);
                let wf = phys_w as f32;
                let hf = phys_h as f32;
                let max_r = (wf * 0.45).min(hf * 0.45);
                let rtl = (r_tl * scale).min(max_r);
                let rtr = (r_tr * scale).min(max_r);
                let rbr = (r_br * scale).min(max_r);
                let rbl = (r_bl * scale).min(max_r);
                push_arc_points(&mut pts, rtl, rtl, rtl, std::f32::consts::PI, 1.5 * std::f32::consts::PI, 6);
                push_arc_points(&mut pts, wf - rtr, rtr, rtr, 1.5 * std::f32::consts::PI, 2.0 * std::f32::consts::PI, 8);
                push_arc_points(&mut pts, wf - rbr, hf - rbr, rbr, 0.0, 0.5 * std::f32::consts::PI, 6);
                push_arc_points(&mut pts, rbl, hf - rbl, rbl, 0.5 * std::f32::consts::PI, std::f32::consts::PI, 8);
                CreatePolygonRgn(&pts, ALTERNATE)
            }
        };
        if !rgn.is_invalid() {
            // Ownership of HRGN transfers to Windows when SetWindowRgn succeeds.
            let _ = SetWindowRgn(hwnd, rgn, true);
        }
    }
}

fn push_arc_points(
    out: &mut Vec<POINT>,
    cx: f32,
    cy: f32,
    r: f32,
    start_rad: f32,
    end_rad: f32,
    steps: usize,
) {
    if r <= 0.5 {
        out.push(POINT {
            x: cx.round() as i32,
            y: cy.round() as i32,
        });
        return;
    }
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        out.push(POINT {
            x: (cx + r * a.cos()).round() as i32,
            y: (cy + r * a.sin()).round() as i32,
        });
    }
}

/// Build a Direct2D PathGeometry matching `WindowShape` for crisp stroked borders and fills.
pub fn build_shape_geometry(
    factory: &ID2D1Factory,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    shape: WindowShape,
) -> Option<ID2D1PathGeometry> {
    unsafe {
        let geom = factory.CreatePathGeometry().ok()?;
        let sink = geom.Open().ok()?;
        let w = (right - left).max(1.0);
        let h = (bottom - top).max(1.0);
        let max_r = (w * 0.45).min(h * 0.45);

        match shape {
            WindowShape::Rounded(r) => {
                let r = r.min(max_r);
                add_asymmetric_path(&sink, left, top, right, bottom, r, r, r, r);
            }
            WindowShape::Asymmetric {
                r_tl,
                r_tr,
                r_br,
                r_bl,
            } => {
                add_asymmetric_path(
                    &sink,
                    left,
                    top,
                    right,
                    bottom,
                    r_tl.min(max_r),
                    r_tr.min(max_r),
                    r_br.min(max_r),
                    r_bl.min(max_r),
                );
            }
            WindowShape::ChamferTopRight(c) => {
                let ch = c.min(w * 0.35).min(h * 0.45);
                sink.BeginFigure(D2D_POINT_2F { x: left, y: top }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(D2D_POINT_2F {
                    x: right - ch,
                    y: top,
                });
                sink.AddLine(D2D_POINT_2F {
                    x: right,
                    y: top + ch,
                });
                sink.AddLine(D2D_POINT_2F {
                    x: right,
                    y: bottom,
                });
                sink.AddLine(D2D_POINT_2F { x: left, y: bottom });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        }
        sink.Close().ok()?;
        Some(geom)
    }
}

unsafe fn add_asymmetric_path(
    sink: &windows::Win32::Graphics::Direct2D::ID2D1GeometrySink,
    l: f32,
    t: f32,
    r: f32,
    b: f32,
    rtl: f32,
    rtr: f32,
    rbr: f32,
    rbl: f32,
) {
    sink.BeginFigure(D2D_POINT_2F { x: l + rtl, y: t }, D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(D2D_POINT_2F { x: r - rtr, y: t });
    if rtr > 0.1 {
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: r, y: t + rtr },
            size: D2D_SIZE_F {
                width: rtr,
                height: rtr,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
    }
    sink.AddLine(D2D_POINT_2F { x: r, y: b - rbr });
    if rbr > 0.1 {
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: r - rbr, y: b },
            size: D2D_SIZE_F {
                width: rbr,
                height: rbr,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
    }
    sink.AddLine(D2D_POINT_2F { x: l + rbl, y: b });
    if rbl > 0.1 {
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: l, y: b - rbl },
            size: D2D_SIZE_F {
                width: rbl,
                height: rbl,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
    }
    sink.AddLine(D2D_POINT_2F { x: l, y: t + rtl });
    if rtl > 0.1 {
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: l + rtl, y: t },
            size: D2D_SIZE_F {
                width: rtl,
                height: rtl,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
    }
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_skins_resolve_light_and_dark() {
        let skins = [
            SkinId::Default,
            SkinId::StarRail,
            SkinId::KnockKnock,
            SkinId::CyberHud,
        ];
        for s in skins {
            let light = resolve_skin_for_dark(s, false);
            let dark = resolve_skin_for_dark(s, true);
            assert_eq!(light.skin, s);
            assert_eq!(dark.skin, s);
            assert!(!light.is_dark);
            assert!(dark.is_dark);
            assert!(!light.chat_title.is_empty());
            assert!(!dark.chat_greeting.is_empty());
        }
    }

    #[test]
    fn default_skin_has_no_prefix_and_standard_rounded_corners() {
        let p = resolve_skin_for_dark(SkinId::Default, false);
        assert_eq!(p.preedit_prefix, "");
        assert_eq!(p.window_shape, WindowShape::Rounded(8.0));
        assert!(p.accent_bar.is_none());
    }

    #[test]
    fn cyber_hud_uses_chamfer_and_accent_bar() {
        let p = resolve_skin_for_dark(SkinId::CyberHud, true);
        assert!(matches!(p.window_shape, WindowShape::ChamferTopRight(_)));
        assert!(p.accent_bar.is_some());
        assert!(p.use_mono_preedit);
    }
}
