//! Built-in symbol & emoji quick codes (100% offline, zero dependencies).
//!
//! Every code starts with `v` and uses a short consonant abbreviation whose
//! remainder is NOT a valid Pinyin syllable string. That keeps them clear of
//! the calculator (`v` + digit) and numeric-tone Pinyin (`v` + pinyin) modes,
//! and means they can never shadow ordinary Chinese typing.
//!
//! Users can override or extend any code via `%APPDATA%\Luming\custom_phrases.tsv`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// `code -> candidates`. Category codes return a browsable list (page up/down),
/// precision codes return one or two symbols for the most common needs.
const SYMBOL_CODES: &[(&str, &[&str])] = &[
    // ---- Category browsing ----
    ("vbd", &[
        "、", "。", "，", "；", "：", "！", "？", "《", "》", "【", "】", "「", "」",
        "『", "』", "“", "”", "‘", "’", "……", "——", "·", "〜", "〃", "々",
    ]),
    ("vsx", &[
        "≈", "≠", "≤", "≥", "±", "×", "÷", "√", "∞", "∑", "∫", "∈", "∉", "⊂", "⊃",
        "∅", "∠", "⊥", "∥", "∵", "∴", "π", "≡", "≌", "∽", "≦", "≧",
    ]),
    ("vdw", &[
        "¥", "€", "£", "¢", "$", "°", "℃", "℉", "%", "‰", "§", "¶", "©", "®", "™",
        "№", "㎡", "㎏", "㎞", "µ", "Ω", "㏄", "㏑",
    ]),
    ("vjt", &[
        "→", "←", "↑", "↓", "↔", "⇒", "⇐", "⇑", "⇓", "⇔", "↗", "↘", "↙", "↖",
        "⟶", "⟵", "↺", "↻", "⇄", "⇅",
    ]),
    ("vxh", &[
        "★", "☆", "●", "○", "◆", "◇", "□", "■", "▲", "△", "▼", "▽", "✦", "✧",
        "✓", "✗", "✔", "✘", "♠", "♥", "♣", "♦", "✱", "✲", "✳", "✴",
    ]),
    ("vbq", &[
        "😂", "😊", "😍", "🥰", "😭", "😎", "🤔", "😴", "😱", "👍", "👎", "👏",
        "🙏", "💪", "👀", "🎉", "✨", "🔥", "💡", "❤️", "💔", "🌟", "🌈", "🚀",
        "🐛", "✅", "❌", "🥳", "😇", "🤝", "👌", "💯",
    ]),
    ("vxx", &[
        "😂", "😊", "😍", "🥰", "😎", "😭", "😡", "😱", "🤔", "😴", "🥳", "😇",
        "😅", "😉", "🙂", "😌", "😔", "😳", "🤯", "🥺",
    ]),
    ("vsc", &[
        "👍", "👎", "👏", "🙏", "💪", "👀", "🤝", "✌️", "🤞", "👌", "🤙", "🫶",
        "👋", "🤟", "✍️", "👐", "🙌", "👊",
    ]),
    ("vbh", &[
        "①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩", "Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ",
        "Ⅴ", "Ⅵ", "Ⅶ", "Ⅷ", "Ⅸ", "Ⅹ",
    ]),

    // ---- Precision codes (most frequently needed) ----
    ("vdh", &["、"]),
    ("vsh", &["……"]),
    ("vhh", &["——"]),
    ("vsg", &["《》"]),
    ("vkh", &["【】"]),
    ("vdg", &["✓", "✔"]),
    ("vcg", &["✗", "✘"]),
    ("vax", &["❤️", "♥"]),
    ("vxl", &["😂", "🤣"]),
    ("vkk", &["😭", "😢"]),
    ("vdz", &["👍", "👏"]),
    ("vwx", &["🤝", "🙏"]),
    ("vhx", &["🔥", "✨"]),
    ("vok", &["✅", "☑️"]),
    ("vjj", &["❌", "⛔"]),
    ("vstar", &["⭐", "🌟"]),
    ("vfire", &["🔥"]),
    ("vbug", &["🐛", "🪲"]),
    ("vrocket", &["🚀"]),
    ("vbulb", &["💡"]),
    ("vheart", &["❤️", "💖"]),
    ("vyb", &["¥", "￥"]),
    ("vwd", &["°", "℃"]),
    ("vsm", &["©", "®", "™"]),
];

fn table() -> &'static HashMap<&'static str, &'static [&'static str]> {
    static TABLE: OnceLock<HashMap<&'static str, &'static [&'static str]>> = OnceLock::new();
    TABLE.get_or_init(|| SYMBOL_CODES.iter().copied().collect())
}

/// Candidates for a symbol code; empty slice for any other input.
pub fn lookup(code: &str) -> &'static [&'static str] {
    table().get(code).copied().unwrap_or(&[])
}

pub fn code_count() -> usize {
    table().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_codes_are_v_prefixed_ascii_lowercase() {
        assert!(code_count() > 30);
        for &(code, words) in SYMBOL_CODES {
            assert!(code.starts_with('v'), "{code}");
            assert!(code.len() > 1);
            assert!(code.bytes().all(|b| b.is_ascii_lowercase()), "{code}");
            assert!(!words.is_empty(), "{code} has no candidates");
        }
    }

    #[test]
    fn codes_never_collide_with_calculator_or_tone_pinyin() {
        for &(code, _) in SYMBOL_CODES {
            assert!(!crate::calc::is_calc_input(code), "{code}");
            assert!(!crate::pinyin_tone::is_tone_input(code), "{code}");
        }
    }

    #[test]
    fn lookup_returns_candidates_and_empty_for_normal_pinyin() {
        assert_eq!(lookup("vdh"), ["、"]);
        assert!(lookup("vbq").len() > 20);
        assert!(lookup("nihao").is_empty());
        assert!(lookup("v").is_empty());
    }
}
