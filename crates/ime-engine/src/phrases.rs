//! User-defined quick phrases (`custom_phrases.tsv`, `code<TAB>text`) plus
//! server-provided dynamic phrases (`rq`/`sj`/`xq`) and built-in symbol/emoji
//! codes. Plain text, 100% offline.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Default, Clone)]
pub struct PhraseBook {
    /// Explicit user configuration; always wins over dynamic built-ins.
    user: HashMap<String, Vec<String>>,
    /// Refreshed by the server (local date/time). Never persisted.
    dynamic: HashMap<String, Vec<String>>,
}

impl PhraseBook {
    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn load_or_create(path: PathBuf) -> Self {
        let mut book = Self::default();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                let line = line.trim_end();
                if line.trim().is_empty() || line.trim_start().starts_with('#') {
                    continue;
                }
                let mut parts = line.splitn(2, '\t');
                let (Some(code), Some(phrase)) = (parts.next(), parts.next()) else {
                    continue;
                };
                book.insert(code, phrase);
            }
        } else {
            let sample = concat!(
                "# 鹿鸣自定义短语：每行 `编码<TAB>上屏文本`，修改后托盘「重新加载配置」生效。\n",
                "# 编码只用小写英文字母；同一个编码可写多行，按顺序成为多个候选。\n",
                "# 例：\n",
                "# mail\tme@example.com\n",
                "# addr\t某某市某某区某某路 1 号\n",
                "# 内置动态编码：rq=日期，sj=时间，xq=星期（你的自定义可覆盖它们）。\n",
                "# 内置符号/表情编码：vbd=中文标点, vsx=数学, vdw=单位货币, vjt=箭头, vxh=星标几何,\n",
                "#   vbq=表情总览, vxx=笑脸, vsc=手势, vbh=序号；精确码如 vdh=、, vax=❤️, vdz=👍。\n",
                "#   以上均为 v + 短码，可用本文件的同名编码覆盖或扩展。\n"
            );
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(path, sample);
        }
        book
    }

    pub fn insert(&mut self, code: &str, phrase: &str) {
        let code = code.trim();
        if code.is_empty()
            || code.len() > 32
            || !code.bytes().all(|b| b.is_ascii_lowercase())
            || phrase.is_empty()
        {
            return;
        }
        let list = self.user.entry(code.to_string()).or_default();
        if !list.iter().any(|p| p == phrase) {
            list.push(phrase.to_string());
        }
    }

    pub fn set_dynamic(&mut self, code: &str, phrases: Vec<String>) {
        self.dynamic.insert(code.to_string(), phrases);
    }

    pub fn user_is_empty(&self) -> bool {
        self.user.is_empty()
    }

    pub fn lookup(&self, code: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(list) = self.user.get(code) {
            out.extend(list.iter().cloned());
        }
        if let Some(list) = self.dynamic.get(code) {
            for p in list {
                if !out.contains(p) {
                    out.push(p.clone());
                }
            }
        }
        // Built-in symbol/emoji codes are the lowest-priority layer: the user's
        // own `custom_phrases.tsv` entries (and dynamic phrases) always win.
        for p in crate::symbol_dict::lookup(code) {
            let text = (*p).to_string();
            if !out.contains(&text) {
                out.push(text);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_phrases_come_first_and_dynamic_is_fallback() {
        let mut book = PhraseBook::in_memory();
        book.insert("mail", "me@example.com");
        book.insert("mail", "other@example.com");
        book.insert("Mail", "ignored-uppercase");
        book.set_dynamic("mail", vec!["dynamic@example.com".into()]);
        book.set_dynamic("rq", vec!["2026-12-19".into()]);

        assert_eq!(
            book.lookup("mail"),
            vec!["me@example.com", "other@example.com", "dynamic@example.com"]
        );
        assert_eq!(book.lookup("rq"), vec!["2026-12-19"]);
        assert!(book.lookup("Mail").is_empty());
    }

    #[test]
    fn builtin_symbol_codes_are_last_and_user_can_override() {
        let mut book = PhraseBook::in_memory();
        assert_eq!(book.lookup("vdh"), vec!["、"]);
        assert!(book.lookup("vbq").len() > 20);
        assert!(book.lookup("nihao").is_empty());
        book.insert("vdh", "自定义顿号");
        assert_eq!(book.lookup("vdh"), vec!["自定义顿号", "、"]);
    }
}
