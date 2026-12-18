//! Pluggable input schemes: Full Pinyin (default) + Double Pinyin (Xiaohe & Ziranma).

use ime_protocol::{SCHEME_DOUBLE_XIAOHE, SCHEME_DOUBLE_ZIRANMA, SCHEME_FULL_PINYIN};

use crate::syllable::is_valid_syllable;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputScheme {
    #[default]
    FullPinyin,
    DoubleXiaohe,
    DoubleZiranma,
}

impl InputScheme {
    pub fn from_id(id: u8) -> Self {
        match id {
            SCHEME_DOUBLE_XIAOHE => Self::DoubleXiaohe,
            SCHEME_DOUBLE_ZIRANMA => Self::DoubleZiranma,
            _ => Self::FullPinyin,
        }
    }

    pub fn to_id(self) -> u8 {
        match self {
            Self::FullPinyin => SCHEME_FULL_PINYIN,
            Self::DoubleXiaohe => SCHEME_DOUBLE_XIAOHE,
            Self::DoubleZiranma => SCHEME_DOUBLE_ZIRANMA,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "xiaohe" | "double_xiaohe" | "小鹤双拼" => Self::DoubleXiaohe,
            "ziranma" | "double_ziranma" | "自然码" => Self::DoubleZiranma,
            _ => Self::FullPinyin,
        }
    }

    pub fn config_name(self) -> &'static str {
        match self {
            Self::FullPinyin => "full_pinyin",
            Self::DoubleXiaohe => "xiaohe",
            Self::DoubleZiranma => "ziranma",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::FullPinyin => "全拼",
            Self::DoubleXiaohe => "小鹤双拼",
            Self::DoubleZiranma => "自然码双拼",
        }
    }

    /// Expand raw keystrokes into canonical full-pinyin string (with `'` separators for double pinyin)
    /// along with a mapping from expanded byte indices back to raw keystroke byte indices.
    pub fn expand(&self, raw: &str) -> ExpandedInput {
        match self {
            Self::FullPinyin => ExpandedInput {
                pinyin: raw.to_string(),
                byte_map: (0..=raw.len()).collect(),
            },
            Self::DoubleXiaohe => expand_double_pinyin(raw, DoubleLayout::Xiaohe),
            Self::DoubleZiranma => expand_double_pinyin(raw, DoubleLayout::Ziranma),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExpandedInput {
    /// Expanded full-pinyin string (e.g., `"shuang'pin"` for Xiaohe `"ulpb"`).
    pub pinyin: String,
    /// `byte_map[expanded_byte_idx]` gives the corresponding byte offset in `raw`.
    pub byte_map: Vec<usize>,
}

impl ExpandedInput {
    pub fn raw_offset_for(&self, expanded_pos: usize) -> usize {
        self.byte_map
            .get(expanded_pos)
            .copied()
            .unwrap_or_else(|| *self.byte_map.last().unwrap_or(&0))
    }
}

#[derive(Clone, Copy)]
enum DoubleLayout {
    Xiaohe,
    Ziranma,
}

fn decode_pair(layout: DoubleLayout, k1: u8, k2: u8) -> Option<&'static str> {
    // Zero-initial handling
    match layout {
        DoubleLayout::Xiaohe => {
            if let Some(s) = xiaohe_zero_initial(k1, k2) {
                return Some(s);
            }
        }
        DoubleLayout::Ziranma => {
            if let Some(s) = ziranma_zero_initial(k1, k2) {
                return Some(s);
            }
        }
    }

    let initial: &str = match k1 {
        b'u' => "sh",
        b'i' => "ch",
        b'v' => "zh",
        b'a' | b'e' | b'o' => "",
        c if c.is_ascii_lowercase() => std::str::from_utf8(std::slice::from_ref(&k1)).ok()?,
        _ => return None,
    };

    let finals: &[&str] = match layout {
        DoubleLayout::Xiaohe => xiaohe_finals(k2),
        DoubleLayout::Ziranma => ziranma_finals(k2),
    };

    for &fin in finals {
        let candidate = format!("{initial}{fin}");
        if is_valid_syllable(&candidate) {
            // Return static slice by matching VALID_SYLLABLES
            if let Some(&s) = crate::syllable::VALID_SYLLABLES
                .iter()
                .find(|&&v| v == candidate)
            {
                return Some(s);
            }
        }
    }
    None
}

fn xiaohe_zero_initial(k1: u8, k2: u8) -> Option<&'static str> {
    match (k1, k2) {
        (b'a', b'a') => Some("a"),
        (b'a', b'i') => Some("ai"),
        (b'a', b'n') => Some("an"),
        (b'a', b'h') => Some("ang"),
        (b'a', b'o') => Some("ao"),
        (b'e', b'e') => Some("e"),
        (b'e', b'i') => Some("ei"),
        (b'e', b'n') => Some("en"),
        (b'e', b'g') => Some("eng"),
        (b'e', b'r') => Some("er"),
        (b'o', b'o') => Some("o"),
        (b'o', b'u') => Some("ou"),
        _ => None,
    }
}

fn xiaohe_finals(k: u8) -> &'static [&'static str] {
    match k {
        b'q' => &["iu"],
        b'w' => &["ei"],
        b'e' => &["e"],
        b'r' => &["uan"],
        b't' => &["ue", "ve"],
        b'y' => &["un"],
        b'u' => &["u"],
        b'i' => &["i"],
        b'o' => &["uo", "o"],
        b'p' => &["ie"],
        b'a' => &["a"],
        b's' => &["iong", "ong"],
        b'd' => &["ai"],
        b'f' => &["en"],
        b'g' => &["eng"],
        b'h' => &["ang"],
        b'j' => &["an"],
        b'k' => &["uai", "ing"],
        b'l' => &["uang", "iang"],
        b'z' => &["ou"],
        b'x' => &["ia", "ua"],
        b'c' => &["ao"],
        b'v' => &["ui", "v"],
        b'b' => &["in"],
        b'n' => &["iao"],
        b'm' => &["ian"],
        _ => &[],
    }
}

fn ziranma_zero_initial(k1: u8, k2: u8) -> Option<&'static str> {
    match (k1, k2) {
        (b'a', b'a') => Some("a"),
        (b'a', b'i') | (b'a', b'l') => Some("ai"),
        (b'a', b'n') | (b'a', b'j') => Some("an"),
        (b'a', b'h') => Some("ang"),
        (b'a', b'o') | (b'a', b'k') => Some("ao"),
        (b'e', b'e') => Some("e"),
        (b'e', b'i') | (b'e', b'z') => Some("ei"),
        (b'e', b'n') | (b'e', b'f') => Some("en"),
        (b'e', b'g') => Some("eng"),
        (b'e', b'r') => Some("er"),
        (b'o', b'o') => Some("o"),
        (b'o', b'u') | (b'o', b'b') => Some("ou"),
        _ => None,
    }
}

fn ziranma_finals(k: u8) -> &'static [&'static str] {
    match k {
        b'q' => &["iu"],
        b'w' => &["ia", "ua"],
        b'e' => &["e"],
        b'r' => &["uan"],
        b't' => &["ue", "ve"],
        b'y' => &["uai", "ing"],
        b'u' => &["u"],
        b'i' => &["i"],
        b'o' => &["uo", "o"],
        b'p' => &["un"],
        b'a' => &["a"],
        b's' => &["iong", "ong"],
        b'd' => &["uang", "iang"],
        b'f' => &["en"],
        b'g' => &["eng"],
        b'h' => &["ang"],
        b'j' => &["an"],
        b'k' => &["ao"],
        b'l' => &["ai"],
        b'z' => &["ei"],
        b'x' => &["ie"],
        b'c' => &["iao"],
        b'v' => &["ui", "v"],
        b'b' => &["ou"],
        b'n' => &["in"],
        b'm' => &["ian"],
        _ => &[],
    }
}

fn expand_double_pinyin(raw: &str, layout: DoubleLayout) -> ExpandedInput {
    let bytes = raw.as_bytes();
    let mut pinyin = String::with_capacity(raw.len() * 3);
    let mut byte_map = vec![0usize];
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\'' {
            i += 1;
            continue;
        }
        if !pinyin.is_empty() {
            pinyin.push('\'');
            byte_map.push(i);
        }
        if i + 1 < bytes.len() && bytes[i + 1] != b'\'' {
            if let Some(syl) = decode_pair(layout, bytes[i], bytes[i + 1]) {
                for b in syl.bytes() {
                    pinyin.push(b as char);
                    byte_map.push(i + 2);
                }
                i += 2;
                continue;
            }
        }
        // Trailing single key or unmapped key -> pass initial as prefix
        let piece: &str = match bytes[i] {
            b'u' => "sh",
            b'i' => "ch",
            b'v' => "zh",
            c => {
                pinyin.push(c as char);
                byte_map.push(i + 1);
                i += 1;
                continue;
            }
        };
        for b in piece.bytes() {
            pinyin.push(b as char);
            byte_map.push(i + 1);
        }
        i += 1;
    }

    ExpandedInput { pinyin, byte_map }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xiaohe_decodes_shuangpin_and_zhongguo() {
        let exp = InputScheme::DoubleXiaohe.expand("ulpb");
        assert_eq!(exp.pinyin, "shuang'pin");
        assert_eq!(exp.raw_offset_for(exp.pinyin.len()), 4);

        let exp2 = InputScheme::DoubleXiaohe.expand("vsgo");
        assert_eq!(exp2.pinyin, "zhong'guo");
    }

    #[test]
    fn ziranma_decodes_shuangpin() {
        let exp = InputScheme::DoubleZiranma.expand("udpn");
        assert_eq!(exp.pinyin, "shuang'pin");
    }
}
