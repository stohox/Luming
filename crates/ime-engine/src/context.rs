//! Local context model: learns word-to-word associations purely from the
//! user's own committed text, so candidates adapt to what was just written.
//!
//! Zero OS dependencies and zero network access. Persistence (if any) is done
//! by the host through `export_pairs` / `import_pairs`.

use std::collections::{HashMap, VecDeque};

const MAX_RECENT: usize = 8;
const MAX_PAIRS: usize = 2000;
const MAX_WORD_CHARS: usize = 24;

#[derive(Debug, Default)]
pub struct ContextModel {
    /// Recently committed Chinese fragments, oldest first.
    recent: VecDeque<String>,
    /// `previous fragment -> (next fragment -> observed count)`.
    pairs: HashMap<String, HashMap<String, u32>>,
    pair_count: usize,
    dirty: bool,
}

impl ContextModel {
    /// Feed one committed text chunk (usually a word or short phrase).
    /// Non-Chinese text, punctuation and very long pastes are ignored.
    pub fn observe(&mut self, text: &str) {
        let word = clean_fragment(text);
        if word.is_empty() {
            return;
        }
        if self.recent.back().is_some_and(|last| last == &word) {
            return;
        }
        // Learn short-range associations with the previous 1~2 fragments.
        let prevs: Vec<String> = self.recent.iter().rev().take(2).cloned().collect();
        for prev in prevs {
            if let Some(entry) = self.pairs.get_mut(&prev) {
                if let Some(count) = entry.get_mut(&word) {
                    *count += 1;
                    self.dirty = true;
                    continue;
                }
            }
            if self.pair_count < MAX_PAIRS {
                self.pairs.entry(prev).or_default().insert(word.clone(), 1);
                self.pair_count += 1;
                self.dirty = true;
            }
        }
        self.recent.push_back(word);
        if self.recent.len() > MAX_RECENT {
            self.recent.pop_front();
        }
    }

    /// Ranking bonus for a candidate that continues the current context.
    /// Bounded well below the exact-match band so it reorders peers without
    /// ever promoting a prefix/abbreviation match over a real dictionary word.
    pub fn boost(&self, word: &str) -> f64 {
        if word.is_empty() || word.chars().count() > MAX_WORD_CHARS {
            return 0.0;
        }
        if !word.chars().any(|c| !c.is_ascii()) {
            return 0.0;
        }
        let mut best = 0.0f64;
        for (distance, prev) in self.recent.iter().rev().take(2).enumerate() {
            let Some(&count) = self.pairs.get(prev).and_then(|m| m.get(word)) else {
                continue;
            };
            let distance_weight = if distance == 0 { 1.0 } else { 0.6 };
            let score = (6.0 + (count as f64 + 1.0).ln() * 3.0) * distance_weight;
            best = best.max(score);
        }
        best.min(14.0)
    }

    /// Snapshot for host-side persistence. Only called when saving, not on the
    /// keystroke hot path.
    pub fn export_pairs(&self) -> Vec<(String, String, u32)> {
        let mut rows: Vec<(String, String, u32)> = self
            .pairs
            .iter()
            .flat_map(|(a, nexts)| {
                nexts
                    .iter()
                    .map(move |(b, c)| (a.clone(), b.clone(), *c))
            })
            .collect();
        rows.sort();
        rows
    }

    pub fn import_pairs(&mut self, rows: impl IntoIterator<Item = (String, String, u32)>) {
        for (a, b, c) in rows {
            if a.is_empty() || b.is_empty() || c == 0 || self.pair_count >= MAX_PAIRS {
                continue;
            }
            let entry = self.pairs.entry(a).or_default();
            if entry.insert(b, c).is_none() {
                self.pair_count += 1;
            }
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }
}

fn clean_fragment(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        // Keep letters only (CJK ideographs etc.); punctuation such as `，` or
        // `。` must not become part of a learned fragment.
        if ch.is_ascii() || !ch.is_alphabetic() {
            continue;
        }
        if out.chars().count() >= MAX_WORD_CHARS {
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_bigram_from_committed_fragments() {
        let mut ctx = ContextModel::default();
        assert_eq!(ctx.boost("天气"), 0.0);
        ctx.observe("今天");
        ctx.observe("天气");
        assert!(ctx.boost("天气") > 0.0);
        assert_eq!(ctx.boost("完全无关的词"), 0.0);
    }

    #[test]
    fn repeated_association_gets_stronger_but_stays_bounded() {
        let mut ctx = ContextModel::default();
        for _ in 0..50 {
            ctx.observe("鹿鸣");
            ctx.observe("输入法");
        }
        assert!(ctx.boost("输入法") <= 14.0);
        assert!(ctx.boost("输入法") > ctx.boost("天气"));
    }

    #[test]
    fn ignores_ascii_punctuation_and_long_pastes() {
        let mut ctx = ContextModel::default();
        ctx.observe("hello, world!");
        ctx.observe("   ");
        assert_eq!(ctx.export_pairs().len(), 0);
        let long: String = "鹿".repeat(200);
        ctx.observe(&long);
        assert!(ctx.recent.back().unwrap().chars().count() <= MAX_WORD_CHARS);
        ctx.observe("今天，");
        assert_eq!(ctx.recent.back().map(String::as_str), Some("今天"));
    }

    #[test]
    fn pairs_round_trip_through_export_import() {
        let mut ctx = ContextModel::default();
        ctx.observe("今天");
        ctx.observe("天气");
        let rows = ctx.export_pairs();
        assert_eq!(rows, vec![("今天".to_string(), "天气".to_string(), 1)]);
        assert!(ctx.is_dirty());
        ctx.mark_saved();
        assert!(!ctx.is_dirty());
        let mut restored = ContextModel::default();
        restored.import_pairs(rows);
        // The restored model has no recent fragment, so no boost yet...
        assert_eq!(restored.boost("天气"), 0.0);
        // ...but once the user writes 今天 again, the association is remembered.
        restored.observe("今天");
        assert!(restored.boost("天气") > 0.0);
    }

    #[test]
    fn caps_pair_growth() {
        let mut ctx = ContextModel::default();
        for i in 0..MAX_PAIRS + 100 {
            ctx.observe(&format!("词{}", i));
        }
        assert!(ctx.export_pairs().len() <= MAX_PAIRS);
    }
}
