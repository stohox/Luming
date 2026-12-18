//! Pure-Rust local user frequency and self-made phrase store (`user_dict.tsv`).
//! Zero C dependencies, atomic write-and-rename persistence, 100% offline.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct UserWord {
    pub word: String,
    pub count: u32,
    pub last_used: u64,
}

#[derive(Debug, Default)]
pub struct UserDict {
    path: Option<PathBuf>,
    entries: HashMap<String, Vec<UserWord>>,
    dirty: bool,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl UserDict {
    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn load_or_create(path: PathBuf) -> Self {
        let mut dict = Self {
            path: Some(path.clone()),
            entries: HashMap::new(),
            dirty: false,
        };
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let mut parts = line.split('\t');
                let Some(py) = parts.next() else { continue };
                let Some(word) = parts.next() else { continue };
                let count = parts
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(1);
                let last_used = parts
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                dict.entries
                    .entry(py.to_string())
                    .or_default()
                    .push(UserWord {
                        word: word.to_string(),
                        count,
                        last_used,
                    });
            }
        }
        dict
    }

    pub fn record(&mut self, pinyin_key: &str, word: &str) {
        let py = pinyin_key.trim();
        let word = word.trim();
        if py.is_empty() || word.is_empty() {
            return;
        }
        let ts = now_secs();
        let list = self.entries.entry(py.to_string()).or_default();
        if let Some(existing) = list.iter_mut().find(|e| e.word == word) {
            existing.count = existing.count.saturating_add(1);
            existing.last_used = ts;
        } else {
            list.push(UserWord {
                word: word.to_string(),
                count: 1,
                last_used: ts,
            });
        }
        list.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_used.cmp(&a.last_used)));
        self.dirty = true;
    }

    pub fn lookup(&self, pinyin_key: &str) -> &[UserWord] {
        self.entries
            .get(pinyin_key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn count_for(&self, pinyin_key: &str, word: &str) -> u32 {
        self.lookup(pinyin_key)
            .iter()
            .find(|u| u.word == word)
            .map(|u| u.count)
            .unwrap_or(0)
    }

    pub fn save_if_dirty(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let Some(ref path) = self.path else {
            self.dirty = false;
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = String::from("# Luming IME local user dictionary (pinyin\\tword\\tcount\\tlast_used)\n");
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort();
        for key in keys {
            if let Some(list) = self.entries.get(key) {
                for u in list {
                    out.push_str(&format!("{}\t{}\t{}\t{}\n", key, u.word, u.count, u.last_used));
                }
            }
        }
        let tmp = tmp_path(path);
        fs::write(&tmp, out)?;
        // On Windows, rename fails if target exists in some older environments; remove then rename.
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp, path)?;
        self.dirty = false;
        Ok(())
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}
