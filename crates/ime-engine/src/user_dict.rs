//! Pure-Rust local user frequency and self-made phrase store (`user_dict.tsv`).
//! Zero C dependencies, atomic write-and-rename persistence, 100% offline.

use std::collections::{HashMap, HashSet};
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

/// A removal that can be undone while the candidate window is still open.
#[derive(Debug, Clone)]
struct ForgotEntry {
    key: String,
    text: String,
    word: Option<UserWord>,
    newly_blocked: bool,
}

#[derive(Debug, Default)]
pub struct UserDict {
    path: Option<PathBuf>,
    entries: HashMap<String, Vec<UserWord>>,
    dirty: bool,
    /// `pinyin_key -> words` the user explicitly pinned to the top.
    /// Nested maps keep decoder lookups allocation-free on the hot path.
    pinned: HashMap<String, HashSet<String>>,
    /// `pinyin_key -> words` removed with Ctrl+digit; never shown again.
    blocked: HashMap<String, HashSet<String>>,
    last_forgot: Option<ForgotEntry>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A learned word loses half of its ranking influence every 30 days of disuse.
/// This keeps the model adapted to what the user writes *now* instead of
/// letting a few accidental selections dominate forever.
pub const RECENCY_HALF_LIFE_DAYS: f64 = 30.0;

fn decay_factor(last_used: u64, now: u64) -> f64 {
    if last_used == 0 {
        // Entries written by older versions have no timestamp; treat them as
        // stale but not worthless so an upgrade never wipes learned words.
        return 0.15;
    }
    let age_days = now.saturating_sub(last_used) as f64 / 86_400.0;
    0.5_f64.powf(age_days.max(0.0) / RECENCY_HALF_LIFE_DAYS)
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
            pinned: HashMap::new(),
            blocked: HashMap::new(),
            last_forgot: None,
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
        if let Some(dir) = path.parent() {
            dict.pinned = load_pair_set(&dir.join("pinned.tsv"));
            dict.blocked = load_pair_set(&dir.join("blocked.tsv"));
        }
        dict
    }

    pub fn record(&mut self, pinyin_key: &str, word: &str) {
        let py = pinyin_key.trim();
        let word = word.trim();
        if py.is_empty() || word.is_empty() {
            return;
        }
        // An explicit selection means the user wants this word: lift any removal.
        if let Some(words) = self.blocked.get_mut(py) {
            words.remove(word);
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

    /// Recency-weighted frequency used by the decoder. Equivalent to `count`
    /// for a word just selected, and decays toward zero as it falls out of use.
    pub fn effective_count(&self, pinyin_key: &str, word: &str) -> f64 {
        let Some(u) = self.lookup(pinyin_key).iter().find(|u| u.word == word) else {
            return 0.0;
        };
        u.count as f64 * decay_factor(u.last_used, now_secs())
    }

    /// Pure time factor in `(0, 1]`: 1 for a word used right now, halving every
    /// 30 days. Lets the decoder scale the "explicit selection" bonus itself.
    pub fn recency_factor(&self, pinyin_key: &str, word: &str) -> f64 {
        self.lookup(pinyin_key)
            .iter()
            .find(|u| u.word == word)
            .map(|u| decay_factor(u.last_used, now_secs()))
            .unwrap_or(0.0)
    }

    pub fn is_pinned(&self, pinyin_key: &str, word: &str) -> bool {
        self.pinned
            .get(pinyin_key)
            .is_some_and(|words| words.contains(word))
    }

    pub fn is_blocked(&self, pinyin_key: &str, word: &str) -> bool {
        self.blocked
            .get(pinyin_key)
            .is_some_and(|words| words.contains(word))
    }

    /// Pin a candidate to #1, or unpin it when it is already pinned.
    /// Returns the new pinned state.
    pub fn toggle_pin(&mut self, pinyin_key: &str, word: &str) -> bool {
        let key = pinyin_key.trim();
        let word = word.trim();
        if key.is_empty() || word.is_empty() {
            return false;
        }
        if let Some(words) = self.blocked.get_mut(key) {
            words.remove(word);
        }
        let words = self.pinned.entry(key.to_string()).or_default();
        let now_pinned = !words.remove(word);
        if now_pinned {
            words.insert(word.to_string());
        }
        self.dirty = true;
        now_pinned
    }

    /// Remove a candidate: drops the learned user word (if any) and blocks the
    /// pair so dictionary words stay gone too. The removal can be undone once.
    pub fn remove_candidate(&mut self, pinyin_key: &str, word: &str) -> bool {
        let key = pinyin_key.trim();
        let text = word.trim();
        if key.is_empty() || text.is_empty() {
            return false;
        }
        let existing = self.entries.get_mut(key).and_then(|list| {
            list.iter()
                .position(|u| u.word == text)
                .map(|pos| list.remove(pos))
        });
        let newly_blocked = self
            .blocked
            .entry(key.to_string())
            .or_default()
            .insert(text.to_string());
        if existing.is_none() && !newly_blocked {
            return false;
        }
        if let Some(words) = self.pinned.get_mut(key) {
            words.remove(text);
        }
        self.last_forgot = Some(ForgotEntry {
            key: key.to_string(),
            text: text.to_string(),
            word: existing,
            newly_blocked,
        });
        self.dirty = true;
        true
    }

    /// Undo the most recent Ctrl+digit removal (restores the learned count).
    pub fn undo_last_removal(&mut self) -> bool {
        let Some(forgot) = self.last_forgot.take() else {
            return false;
        };
        if forgot.newly_blocked {
            if let Some(words) = self.blocked.get_mut(&forgot.key) {
                words.remove(&forgot.text);
            }
        }
        if let Some(word) = forgot.word {
            let list = self.entries.entry(forgot.key.clone()).or_default();
            if !list.iter().any(|u| u.word == forgot.text) {
                list.push(word);
                list.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_used.cmp(&a.last_used)));
            }
        }
        self.dirty = true;
        true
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
        if let Some(dir) = path.parent() {
            write_pair_set(
                &dir.join("pinned.tsv"),
                &self.pinned,
                "# Luming IME pinned candidates (pinyin\\tword). Ctrl+0 toggles.",
            )?;
            write_pair_set(
                &dir.join("blocked.tsv"),
                &self.blocked,
                "# Luming IME removed candidates (pinyin\\tword). Ctrl+digit removes.",
            )?;
        }
        self.dirty = false;
        Ok(())
    }
}

fn load_pair_set(path: &Path) -> HashMap<String, HashSet<String>> {
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(2, '\t');
            let (Some(key), Some(word)) = (parts.next(), parts.next()) else {
                continue;
            };
            if !key.is_empty() && !word.is_empty() {
                out.entry(key.to_string()).or_default().insert(word.to_string());
            }
        }
    }
    out
}

fn write_pair_set(
    path: &Path,
    set: &HashMap<String, HashSet<String>>,
    header: &str,
) -> io::Result<()> {
    let mut keys: Vec<&String> = set.keys().collect();
    keys.sort();
    let mut out = String::from(header);
    out.push('\n');
    for key in keys {
        let mut words: Vec<&String> = set[key].iter().collect();
        words.sort();
        for word in words {
            out.push_str(&format!("{key}\t{word}\n"));
        }
    }
    let tmp = tmp_path(path);
    fs::write(&tmp, out)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decay_uses_30_day_half_life() {
        let now = 1_000_000_000u64;
        let day = 86_400u64;
        assert!((decay_factor(now, now) - 1.0).abs() < 1e-9);
        assert!((decay_factor(now - 30 * day, now) - 0.5).abs() < 1e-9);
        assert!(decay_factor(now - 365 * day, now) < 0.001);
        assert_eq!(decay_factor(0, now), 0.15);
    }

    #[test]
    fn effective_count_favours_recent_words() {
        let now = now_secs();
        let day = 86_400u64;
        let mut d = UserDict::in_memory();
        d.entries.insert(
            "ni hao".to_string(),
            vec![
                UserWord { word: "拟好".into(), count: 20, last_used: now - 90 * day },
                UserWord { word: "你好".into(), count: 3, last_used: now },
            ],
        );
        assert!(d.effective_count("ni hao", "你好") > d.effective_count("ni hao", "拟好"));
        // 90 days = 3 half-lives: 20 old selections are worth ~2.5 fresh ones.
        assert!(d.effective_count("ni hao", "拟好") < 3.0);
        assert_eq!(d.effective_count("ni hao", "不存在"), 0.0);

        d.entries.get_mut("ni hao").unwrap()[0].last_used = now - 365 * day;
        assert!(d.effective_count("ni hao", "拟好") < 0.01);
    }
}
