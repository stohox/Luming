//! Minimal TOML config & path resolution for 鹿鸣 Luming (`%APPDATA%\Luming\config.toml`).

use std::env;
use std::fs;
use std::path::PathBuf;

use ime_engine::InputScheme;

#[derive(Debug, Clone)]
pub struct Config {
    pub scheme: InputScheme,
    pub page_size: usize,
    pub default_chinese: bool,
    pub theme: ThemeMode,
    pub skin: SkinId,
    pub font_name: String,
    pub font_size: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinId {
    /// 默认（无皮肤，极简原生精修风格）
    Default,
    /// 星轨短信 · 轻奢幻想范式
    StarRail,
    /// 潮酷街机 · 敲敲 / 绳网范式
    KnockKnock,
    /// 全息切角终端 · 边缘行者 HUD 范式
    CyberHud,
}

impl SkinId {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "star_rail" | "starrail" => Self::StarRail,
            "knock_knock" | "knockknock" | "zzz" => Self::KnockKnock,
            "cyber_hud" | "cyberhud" | "edgerunners" => Self::CyberHud,
            _ => Self::Default,
        }
    }

    pub fn config_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::StarRail => "star_rail",
            Self::KnockKnock => "knock_knock",
            Self::CyberHud => "cyber_hud",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Default => "默认（无皮肤）",
            Self::StarRail => "星轨短信 · 轻奢幻想",
            Self::KnockKnock => "潮酷街机 · 敲敲",
            Self::CyberHud => "全息切角终端 · 边缘行者",
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scheme: InputScheme::FullPinyin,
            page_size: 5,
            default_chinese: true,
            theme: ThemeMode::Auto,
            skin: SkinId::Default,
            font_name: "Microsoft YaHei UI".to_string(),
            font_size: 16.0,
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = env::var("APPDATA") {
        PathBuf::from(appdata).join("Luming")
    } else {
        PathBuf::from(".luming-ime")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn user_dict_path() -> PathBuf {
    app_data_dir().join("user_dict.tsv")
}

/// Local word-association data for context-aware candidate ranking.
pub fn context_path() -> PathBuf {
    app_data_dir().join("context.tsv")
}

pub fn phrases_path() -> PathBuf {
    app_data_dir().join("phrases.txt")
}

/// `code<TAB>text` quick phrases used directly by the candidate window.
/// (`phrases.txt` above is the offline pad's chip list, a different feature.)
pub fn custom_phrases_path() -> PathBuf {
    app_data_dir().join("custom_phrases.tsv")
}

/// Search order for `base.dict`:
/// 1. `<exe_dir>\base.dict`
/// 2. `<exe_dir>\data\base.dict`
/// 3. `%APPDATA%\Luming\base.dict`
/// 4. `.\data\base.dict` (dev mode)
pub fn find_base_dict() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("base.dict"));
            candidates.push(dir.join("data").join("base.dict"));
            if let Some(p1) = dir.parent() {
                if let Some(p2) = p1.parent() {
                    candidates.push(p2.join("data").join("base.dict"));
                }
            }
        }
    }
    candidates.push(app_data_dir().join("base.dict"));
    candidates.push(PathBuf::from("data").join("base.dict"));

    candidates.into_iter().find(|p| p.is_file())
}

impl Config {
    pub fn load_or_create() -> Self {
        let path = config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            return Self::parse(&text);
        }
        let cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim().trim_matches('"');
            match k {
                "scheme" => cfg.scheme = InputScheme::from_name(v),
                "page_size" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.page_size = n.clamp(3, 9);
                    }
                }
                "default_chinese" => {
                    cfg.default_chinese = v.eq_ignore_ascii_case("true");
                }
                "theme" => {
                    cfg.theme = match v.to_ascii_lowercase().as_str() {
                        "light" => ThemeMode::Light,
                        "dark" => ThemeMode::Dark,
                        _ => ThemeMode::Auto,
                    };
                }
                "skin" => cfg.skin = SkinId::from_name(v),
                "font_name" if !v.is_empty() => cfg.font_name = v.to_string(),
                "font_size" => {
                    if let Ok(sz) = v.parse::<f32>() {
                        cfg.font_size = sz.clamp(12.0, 28.0);
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn serialize(&self) -> String {
        let theme_str = match self.theme {
            ThemeMode::Auto => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        format!(
            "# 鹿鸣 Luming 配置文件（修改后可在任务栏托盘右键“重新加载配置”立即生效）\n\
             # scheme 可选: \"full_pinyin\" (全拼) | \"xiaohe\" (小鹤双拼) | \"ziranma\" (自然码双拼)\n\
             scheme = \"{}\"\n\
             page_size = {}\n\
             default_chinese = {}\n\
             # theme 可选: \"auto\" | \"light\" | \"dark\"\n\
             theme = \"{}\"\n\
             # skin 可选: \"default\" (默认无皮肤) | \"star_rail\" (星轨短信) | \"knock_knock\" (潮酷街机·敲敲) | \"cyber_hud\" (全息切角终端)\n\
             skin = \"{}\"\n\
             font_name = \"{}\"\n\
             font_size = {}\n",
            self.scheme.config_name(),
            self.page_size,
            self.default_chinese,
            theme_str,
            self.skin.config_name(),
            self.font_name,
            self.font_size as i32
        )
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = app_data_dir();
        fs::create_dir_all(&dir)?;
        fs::write(config_path(), self.serialize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_skin_is_none_default() {
        let cfg = Config::default();
        assert_eq!(cfg.skin, SkinId::Default);
        assert_eq!(cfg.skin.config_name(), "default");
    }

    #[test]
    fn parse_and_serialize_skins_roundtrip() {
        for skin in [
            SkinId::Default,
            SkinId::StarRail,
            SkinId::KnockKnock,
            SkinId::CyberHud,
        ] {
            let mut cfg = Config::default();
            cfg.skin = skin;
            let text = cfg.serialize();
            let parsed = Config::parse(&text);
            assert_eq!(parsed.skin, skin);
        }
    }

    #[test]
    fn unknown_skin_falls_back_to_default() {
        let cfg = Config::parse("skin = \"nonexistent_theme\"\n");
        assert_eq!(cfg.skin, SkinId::Default);
    }
}
