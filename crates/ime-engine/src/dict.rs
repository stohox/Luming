//! Ultra-fast compact binary dictionary (`base.dict`) with O(log N) binary search
//! for exact pinyin keys, prefix keys, and initial-abbreviation (`简拼`) lookups.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::syllable::initials_key;

pub const DICT_MAGIC: &[u8; 8] = b"ZIME0001";

#[derive(Debug, Clone, Copy)]
pub struct WordEntryRef<'a> {
    pub word: &'a str,
    pub weight: u32,
}

#[derive(Debug, Clone, Copy)]
struct KeyIndex {
    key_off: u32,
    key_len: u16,
    entry_start: u32,
    entry_count: u16,
}

#[derive(Debug, Clone, Copy)]
struct CompactEntry {
    word_off: u32,
    word_len: u16,
    weight: u32,
}

#[derive(Debug, Clone, Copy)]
struct AbbrIndex {
    key_off: u32,
    key_len: u16,
    entry_start: u32,
    entry_count: u16,
}

#[derive(Debug, Clone, Copy)]
struct AbbrEntry {
    word_off: u32,
    word_len: u16,
    pinyin_off: u32,
    pinyin_len: u16,
    weight: u32,
}

/// Read-only compact in-memory dictionary loaded from `base.dict`.
pub struct Dictionary {
    keys_slab: Vec<u8>,
    words_slab: Vec<u8>,
    key_indices: Vec<KeyIndex>,
    entries: Vec<CompactEntry>,
    abbr_keys_slab: Vec<u8>,
    abbr_indices: Vec<AbbrIndex>,
    abbr_entries: Vec<AbbrEntry>,
}

impl Dictionary {
    pub fn load_file(path: &Path) -> io::Result<Self> {
        let data = fs::read(path)?;
        Self::from_bytes(&data)
    }

    pub fn from_bytes(data: &[u8]) -> io::Result<Self> {
        let mut p = 0usize;
        let take = |p: &mut usize, n: usize| -> io::Result<&[u8]> {
            if *p + n > data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated base.dict",
                ));
            }
            let s = &data[*p..*p + n];
            *p += n;
            Ok(s)
        };
        let get_u16 = |p: &mut usize| -> io::Result<u16> {
            Ok(u16::from_le_bytes(take(p, 2)?.try_into().unwrap()))
        };
        let get_u32 = |p: &mut usize| -> io::Result<u32> {
            Ok(u32::from_le_bytes(take(p, 4)?.try_into().unwrap()))
        };

        let magic = take(&mut p, 8)?;
        if magic != DICT_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid base.dict magic",
            ));
        }

        let keys_slab_len = get_u32(&mut p)? as usize;
        let words_slab_len = get_u32(&mut p)? as usize;
        let key_count = get_u32(&mut p)? as usize;
        let entry_count = get_u32(&mut p)? as usize;
        let abbr_keys_slab_len = get_u32(&mut p)? as usize;
        let abbr_key_count = get_u32(&mut p)? as usize;
        let abbr_entry_count = get_u32(&mut p)? as usize;

        let keys_slab = take(&mut p, keys_slab_len)?.to_vec();
        let words_slab = take(&mut p, words_slab_len)?.to_vec();

        let mut key_indices = Vec::with_capacity(key_count);
        for _ in 0..key_count {
            key_indices.push(KeyIndex {
                key_off: get_u32(&mut p)?,
                key_len: get_u16(&mut p)?,
                entry_start: get_u32(&mut p)?,
                entry_count: get_u16(&mut p)?,
            });
        }

        let mut entries = Vec::with_capacity(entry_count);
        for _ in 0..entry_count {
            entries.push(CompactEntry {
                word_off: get_u32(&mut p)?,
                word_len: get_u16(&mut p)?,
                weight: get_u32(&mut p)?,
            });
        }

        let abbr_keys_slab = take(&mut p, abbr_keys_slab_len)?.to_vec();

        let mut abbr_indices = Vec::with_capacity(abbr_key_count);
        for _ in 0..abbr_key_count {
            abbr_indices.push(AbbrIndex {
                key_off: get_u32(&mut p)?,
                key_len: get_u16(&mut p)?,
                entry_start: get_u32(&mut p)?,
                entry_count: get_u16(&mut p)?,
            });
        }

        let mut abbr_entries = Vec::with_capacity(abbr_entry_count);
        for _ in 0..abbr_entry_count {
            abbr_entries.push(AbbrEntry {
                word_off: get_u32(&mut p)?,
                word_len: get_u16(&mut p)?,
                pinyin_off: get_u32(&mut p)?,
                pinyin_len: get_u16(&mut p)?,
                weight: get_u32(&mut p)?,
            });
        }

        Ok(Self {
            keys_slab,
            words_slab,
            key_indices,
            entries,
            abbr_keys_slab,
            abbr_indices,
            abbr_entries,
        })
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn key_count(&self) -> usize {
        self.key_indices.len()
    }

    #[inline]
    fn key_str(&self, idx: KeyIndex) -> &str {
        let s = idx.key_off as usize;
        let e = s + idx.key_len as usize;
        std::str::from_utf8(&self.keys_slab[s..e]).unwrap_or("")
    }

    #[inline]
    fn word_str(&self, off: u32, len: u16) -> &str {
        let s = off as usize;
        let e = s + len as usize;
        std::str::from_utf8(&self.words_slab[s..e]).unwrap_or("")
    }

    #[inline]
    fn abbr_key_str(&self, idx: AbbrIndex) -> &str {
        let s = idx.key_off as usize;
        let e = s + idx.key_len as usize;
        std::str::from_utf8(&self.abbr_keys_slab[s..e]).unwrap_or("")
    }

    /// Exact lookup for space-separated pinyin key (e.g., `"ni hao"` or `"zhong"`).
    pub fn lookup_exact(&self, pinyin_key: &str, limit: usize) -> Vec<WordEntryRef<'_>> {
        let Ok(pos) = self
            .key_indices
            .binary_search_by(|k| self.key_str(*k).cmp(pinyin_key))
        else {
            return Vec::new();
        };
        let ki = self.key_indices[pos];
        let start = ki.entry_start as usize;
        let count = (ki.entry_count as usize).min(limit);
        self.entries[start..start + count]
            .iter()
            .map(|e| WordEntryRef {
                word: self.word_str(e.word_off, e.word_len),
                weight: e.weight,
            })
            .collect()
    }

    /// Prefix lookup for trailing incomplete syllable (e.g. `"ni h"` or `"zhon"`).
    /// Scans a bounded window of sorted keys sharing the prefix and returns highest-weight matches.
    pub fn lookup_prefix(&self, pinyin_prefix: &str, limit: usize) -> Vec<(String, String, u32)> {
        if pinyin_prefix.is_empty() {
            return Vec::new();
        }
        let start_idx = self
            .key_indices
            .partition_point(|k| self.key_str(*k) < pinyin_prefix);
        let mut results: Vec<(String, String, u32)> = Vec::new();
        let target_spaces = pinyin_prefix.bytes().filter(|&b| b == b' ').count();

        for ki in &self.key_indices[start_idx..] {
            let key = self.key_str(*ki);
            if !key.starts_with(pinyin_prefix) {
                break;
            }
            // Only match keys with the same syllable count so `"zhon"` matches `"zhong"` not `"zhong guo"`.
            let key_spaces = key.bytes().filter(|&b| b == b' ').count();
            if key_spaces != target_spaces {
                continue;
            }
            let estart = ki.entry_start as usize;
            let ecount = (ki.entry_count as usize).min(4);
            for e in &self.entries[estart..estart + ecount] {
                results.push((
                    key.to_string(),
                    self.word_str(e.word_off, e.word_len).to_string(),
                    e.weight,
                ));
            }
            if results.len() >= 120 {
                break;
            }
        }
        results.sort_by(|a, b| b.2.cmp(&a.2));
        results.truncate(limit);
        results
    }

    /// Lookup abbreviated initials (`简拼`, e.g., `"zg"` -> 中国, `"srf"` -> 输入法).
    pub fn lookup_abbr(&self, abbr: &str, limit: usize) -> Vec<(&str, &str, u32)> {
        let Ok(pos) = self
            .abbr_indices
            .binary_search_by(|k| self.abbr_key_str(*k).cmp(abbr))
        else {
            return Vec::new();
        };
        let ai = self.abbr_indices[pos];
        let start = ai.entry_start as usize;
        let count = (ai.entry_count as usize).min(limit);
        self.abbr_entries[start..start + count]
            .iter()
            .map(|e| {
                let word = self.word_str(e.word_off, e.word_len);
                let py = std::str::from_utf8(
                    &self.keys_slab[e.pinyin_off as usize..(e.pinyin_off as usize + e.pinyin_len as usize)],
                )
                .unwrap_or("");
                (word, py, e.weight)
            })
            .collect()
    }

    /// Built-in tiny fallback dictionary used in unit tests or if `base.dict` is absent.
    pub fn built_in_fallback() -> Self {
        let rows = vec![
            ("的", "de", 900000),
            ("我", "wo", 500000),
            ("你", "ni", 480000),
            ("好", "hao", 460000),
            ("是", "shi", 450000),
            ("在", "zai", 420000),
            ("中", "zhong", 410000),
            ("国", "guo", 400000),
            ("人", "ren", 390000),
            ("今", "jin", 300000),
            ("天", "tian", 320000),
            ("气", "qi", 280000),
            ("真", "zhen", 270000),
            ("输", "shu", 200000),
            ("入", "ru", 210000),
            ("法", "fa", 220000),
            ("西", "xi", 250000),
            ("安", "an", 250000),
            ("先", "xian", 260000),
            ("你好", "ni hao", 500000),
            ("拟好", "ni hao", 1000),
            ("中国", "zhong guo", 600000),
            ("今天", "jin tian", 450000),
            ("天气", "tian qi", 350000),
            ("真好", "zhen hao", 150000),
            ("输入法", "shu ru fa", 400000),
            ("双拼", "shuang pin", 250000),
            ("西安", "xi an", 300000),
            ("轻量", "qing liang", 180000),
        ];
        let bytes = compile_dictionary_bytes(
            rows.into_iter()
                .map(|(w, p, wt)| (w.to_string(), p.to_string(), wt)),
        );
        Self::from_bytes(&bytes).expect("built-in fallback dict must be valid")
    }
}

/// Compile `(word, space_separated_pinyin, weight)` tuples into compact `base.dict` binary bytes.
pub fn compile_dictionary_bytes<I>(rows: I) -> Vec<u8>
where
    I: IntoIterator<Item = (String, String, u32)>,
{
    let mut grouped: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
    for (word, py, weight) in rows {
        let word = word.trim().to_string();
        let py = py.trim().to_ascii_lowercase();
        if word.is_empty() || py.is_empty() || word.len() > u16::MAX as usize || py.len() > u16::MAX as usize {
            continue;
        }
        grouped.entry(py).or_default().push((word, weight));
    }

    let mut keys_slab: Vec<u8> = Vec::new();
    let mut words_slab: Vec<u8> = Vec::new();
    let mut key_indices: Vec<KeyIndex> = Vec::with_capacity(grouped.len());
    let mut entries: Vec<CompactEntry> = Vec::new();

    // abbr -> Vec<(word_off, word_len, py_off, py_len, weight)>
    let mut abbr_map: BTreeMap<String, Vec<(u32, u16, u32, u16, u32)>> = BTreeMap::new();

    for (py, mut list) in grouped {
        // Deduplicate identical words keeping max weight
        list.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        list.dedup_by(|b, a| {
            if a.0 == b.0 {
                a.1 = a.1.max(b.1);
                true
            } else {
                false
            }
        });
        // Sort by descending weight
        list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let is_single_syl = !py.contains(' ');
        let max_per_key = if is_single_syl { 200 } else { 40 };
        list.truncate(max_per_key);

        let key_off = keys_slab.len() as u32;
        let key_len = py.len() as u16;
        keys_slab.extend_from_slice(py.as_bytes());

        let entry_start = entries.len() as u32;
        let syl_count = py.bytes().filter(|&b| b == b' ').count() + 1;
        let abbr = if (2..=6).contains(&syl_count) {
            Some(initials_key(&py))
        } else {
            None
        };

        for (idx_in_key, (word, weight)) in list.into_iter().enumerate() {
            let word_off = words_slab.len() as u32;
            let word_len = word.len() as u16;
            words_slab.extend_from_slice(word.as_bytes());
            entries.push(CompactEntry {
                word_off,
                word_len,
                weight,
            });

            if let Some(ref ab) = abbr {
                if idx_in_key < 3 && weight >= 500 {
                    abbr_map
                        .entry(ab.clone())
                        .or_default()
                        .push((word_off, word_len, key_off, key_len, weight));
                }
            }
        }

        let entry_count = (entries.len() as u32 - entry_start) as u16;
        key_indices.push(KeyIndex {
            key_off,
            key_len,
            entry_start,
            entry_count,
        });
    }

    let mut abbr_keys_slab: Vec<u8> = Vec::new();
    let mut abbr_indices: Vec<AbbrIndex> = Vec::with_capacity(abbr_map.len());
    let mut abbr_entries: Vec<AbbrEntry> = Vec::new();

    for (ab, mut list) in abbr_map {
        list.sort_by(|a, b| b.4.cmp(&a.4));
        list.truncate(10);
        let key_off = abbr_keys_slab.len() as u32;
        let key_len = ab.len() as u16;
        abbr_keys_slab.extend_from_slice(ab.as_bytes());

        let entry_start = abbr_entries.len() as u32;
        for (word_off, word_len, pinyin_off, pinyin_len, weight) in list {
            abbr_entries.push(AbbrEntry {
                word_off,
                word_len,
                pinyin_off,
                pinyin_len,
                weight,
            });
        }
        let entry_count = (abbr_entries.len() as u32 - entry_start) as u16;
        abbr_indices.push(AbbrIndex {
            key_off,
            key_len,
            entry_start,
            entry_count,
        });
    }

    let mut out = Vec::with_capacity(
        64 + keys_slab.len()
            + words_slab.len()
            + key_indices.len() * 12
            + entries.len() * 10
            + abbr_keys_slab.len()
            + abbr_indices.len() * 12
            + abbr_entries.len() * 16,
    );
    out.extend_from_slice(DICT_MAGIC);
    out.extend_from_slice(&(keys_slab.len() as u32).to_le_bytes());
    out.extend_from_slice(&(words_slab.len() as u32).to_le_bytes());
    out.extend_from_slice(&(key_indices.len() as u32).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(abbr_keys_slab.len() as u32).to_le_bytes());
    out.extend_from_slice(&(abbr_indices.len() as u32).to_le_bytes());
    out.extend_from_slice(&(abbr_entries.len() as u32).to_le_bytes());

    out.extend_from_slice(&keys_slab);
    out.extend_from_slice(&words_slab);

    for k in &key_indices {
        out.extend_from_slice(&k.key_off.to_le_bytes());
        out.extend_from_slice(&k.key_len.to_le_bytes());
        out.extend_from_slice(&k.entry_start.to_le_bytes());
        out.extend_from_slice(&k.entry_count.to_le_bytes());
    }
    for e in &entries {
        out.extend_from_slice(&e.word_off.to_le_bytes());
        out.extend_from_slice(&e.word_len.to_le_bytes());
        out.extend_from_slice(&e.weight.to_le_bytes());
    }

    out.extend_from_slice(&abbr_keys_slab);
    for a in &abbr_indices {
        out.extend_from_slice(&a.key_off.to_le_bytes());
        out.extend_from_slice(&a.key_len.to_le_bytes());
        out.extend_from_slice(&a.entry_start.to_le_bytes());
        out.extend_from_slice(&a.entry_count.to_le_bytes());
    }
    for e in &abbr_entries {
        out.extend_from_slice(&e.word_off.to_le_bytes());
        out.extend_from_slice(&e.word_len.to_le_bytes());
        out.extend_from_slice(&e.pinyin_off.to_le_bytes());
        out.extend_from_slice(&e.pinyin_len.to_le_bytes());
        out.extend_from_slice(&e.weight.to_le_bytes());
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_dict_lookups_work() {
        let dict = Dictionary::built_in_fallback();
        let exact = dict.lookup_exact("ni hao", 5);
        assert_eq!(exact[0].word, "你好");

        let abbr = dict.lookup_abbr("zg", 5);
        assert_eq!(abbr[0].0, "中国");

        let pref = dict.lookup_prefix("zhon", 5);
        assert!(pref.iter().any(|(_, w, _)| w == "中"));
    }
}
