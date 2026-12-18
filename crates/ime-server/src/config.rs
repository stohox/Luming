//! Minimal TOML config & path resolution for ZenIME (`%APPDATA%\ZenIme\config.toml`).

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
    pub font_name: String,
    pub font_size: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scheme: InputScheme::FullPinyin,
            page_size: 5,
            default_chinese: true,
            theme: ThemeMode::Auto,
            font_name: "Microsoft YaHei UI".to_string(),
            font_size: 16.0,
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = env::var("APPDATA") {
        PathBuf::from(appdata).join("ZenIme")
    } else {
        PathBuf::from(".zen-ime")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn user_dict_path() -> PathBuf {
    app_data_dir().join("user_dict.tsv")
}

/// Search order for `base.dict`:
/// 1. `<exe_dir>\base.dict`
/// 2. `<exe_dir>\data\base.dict`
/// 3. `%APPDATA%\ZenIme\base.dict`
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

    pub fn save(&self) -> std::io::Result<()> {
        let dir = app_data_dir();
        fs::create_dir_all(&dir)?;
        let theme_str = match self.theme {
            ThemeMode::Auto => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let content = format!(
            "# ZenIME 配置文件（修改后可在任务栏托盘右键“重新加载配置”立即生效）\n\
             # scheme 可选: \"full_pinyin\" (全拼) | \"xiaohe\" (小鹤双拼) | \"ziranma\" (自然码双拼)\n\
             scheme = \"{}\"\n\
             page_size = {}\n\
             default_chinese = {}\n\
             # theme 可选: \"auto\" | \"light\" | \"dark\"\n\
             theme = \"{}\"\n\
             font_name = \"{}\"\n\
             font_size = {}\n",
            self.scheme.config_name(),
            self.page_size,
            self.default_chinese,
            theme_str,
            self.font_name,
            self.font_size as i32
        );
        fs::write(config_path(), content)
    }
}
