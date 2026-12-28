//! `v`-prefixed numeric-tone Pinyin mode: `vbei3jing1` -> `běijīng`.
//!
//! The encoding is the standard "数字标调法": a syllable followed by 1-4 for
//! the four tones, 5/0 for the neutral tone (no mark). `v` stands for `ü`,
//! matching the syllable inventory used by the dictionary. Output prefers NFC
//! precomposed Latin letters and falls back to combining marks for letters that
//! have no precomposed tone form (e.g. `m`, `n`, `ê`).

use crate::syllable::{has_full_syllable_path, is_valid_syllable, normalize_syllable};

/// Mode trigger: `v` + lowercase letters that actually form Pinyin syllables.
/// `v1+2` stays the calculator, and ordinary English/software names starting
/// with `v` (e.g. `vscode`) must NOT be swallowed by tone mode.
pub fn is_tone_input(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'v' || !bytes[1].is_ascii_lowercase() {
        return false;
    }
    // Strip tone digits (and keep apostrophe boundaries); the remaining letters
    // must be decomposable into valid syllables.
    let body: String = raw[1..]
        .chars()
        .filter(|c| c.is_ascii_lowercase() || *c == '\'')
        .collect();
    has_full_syllable_path(&body)
}

/// Keys accepted while in tone mode. Digits are tone numbers here, never
/// candidate-selection keys. `'` is the standard syllable separator (`xi'an`).
pub fn is_tone_char(c: char) -> bool {
    c.is_ascii_lowercase() || matches!(c, '0'..='5' | '\'')
}

/// `(toned, toneless)` for the whole raw input. `toned` is empty for a bare `v`.
pub fn convert(raw: &str) -> (String, String) {
    let body = raw.strip_prefix('v').unwrap_or(raw);
    let mut toned = String::new();
    let mut plain = String::new();
    let mut syllable = String::new();

    for ch in body.chars() {
        match ch {
            '0'..='5' => {
                append_syllable(&syllable, Some(ch as u8 - b'0'), &mut toned, &mut plain);
                syllable.clear();
            }
            '\'' => {
                append_syllable(&syllable, None, &mut toned, &mut plain);
                syllable.clear();
                if !plain.is_empty() && !plain.ends_with('\'') {
                    plain.push('\'');
                    toned.push('\'');
                }
            }
            c if c.is_ascii_lowercase() => syllable.push(c),
            _ => {}
        }
    }
    append_syllable(&syllable, None, &mut toned, &mut plain);
    (toned, plain)
}

fn append_syllable(syllable: &str, tone: Option<u8>, toned: &mut String, plain: &mut String) {
    if syllable.is_empty() {
        return;
    }
    let normalized = normalize_syllable(syllable);
    let display: String = normalized
        .chars()
        .map(|c| if c == 'v' { 'ü' } else { c })
        .collect();
    plain.push_str(&display);

    // Only mark tones on syllables we actually recognize; otherwise echo the
    // letters verbatim instead of producing a garbled half-tone word.
    if is_valid_syllable(normalized) {
        if let Some(t @ 1..=4) = tone {
            if let Some(index) = tone_vowel_index(&display) {
                let base = display[index..].chars().next().unwrap();
                toned.push_str(&display[..index]);
                toned.push_str(&toned_char(base, t));
                toned.push_str(&display[index + base.len_utf8()..]);
                return;
            }
        }
    }
    toned.push_str(&display);
}

/// 有 a 不放过，没 a 找 o、e，i、u 并列标在后. Returns a byte index.
fn tone_vowel_index(display: &str) -> Option<usize> {
    if let Some(i) = display.find('a') {
        return Some(i);
    }
    if let Some((i, _)) = display.char_indices().find(|(_, c)| *c == 'o' || *c == 'e') {
        return Some(i);
    }
    display
        .char_indices()
        .rev()
        .find(|(_, c)| matches!(c, 'i' | 'u' | 'ü'))
        // Syllabic nasals (`m`, `n`, `ng`, `hm`, `hng`) have no vowel; their
        // tone goes on the m/n, as in `ḿ`, `ǹ`, `ǹg`. Combining marks handle it.
        .or_else(|| {
            display
                .char_indices()
                .rev()
                .find(|(_, c)| matches!(c, 'm' | 'n'))
        })
        .map(|(i, _)| i)
}

/// Precomposed NFC letters for the six tone-bearing vowels; combining marks
/// for anything else (ISO 7098 also permits this for `ê`, `m`, `n`).
fn toned_char(base: char, tone: u8) -> String {
    const TABLE: &[char] = &[
        'ā', 'á', 'ǎ', 'à', // a
        'ē', 'é', 'ě', 'è', // e
        'ī', 'í', 'ǐ', 'ì', // i (dot already removed in these codepoints)
        'ō', 'ó', 'ǒ', 'ò', // o
        'ū', 'ú', 'ǔ', 'ù', // u
        'ǖ', 'ǘ', 'ǚ', 'ǜ', // ü
    ];
    let row = match base {
        'a' => 0,
        'e' => 1,
        'i' => 2,
        'o' => 3,
        'u' => 4,
        'ü' => 5,
        _ => {
            const COMBINING: [char; 4] = ['\u{0304}', '\u{0301}', '\u{030C}', '\u{0300}'];
            return format!("{base}{}", COMBINING[(tone - 1) as usize]);
        }
    };
    TABLE[row * 4 + (tone - 1) as usize].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(raw: &str) -> String {
        convert(raw).0
    }

    #[test]
    fn mode_trigger_does_not_hijack_calculator_or_pinyin() {
        assert!(is_tone_input("vbei"));
        assert!(!is_tone_input("v"));
        assert!(!is_tone_input("v1+2"));
        assert!(!is_tone_input("nihao"));
        assert!(is_tone_input("vbei3jing1"));
        assert!(is_tone_input("vnv3"));
        assert!(is_tone_input("vxi1'an1"));
        // English/software names beginning with `v` must pass through intact.
        assert!(!is_tone_input("vscode"));
        assert!(!is_tone_input("vue"));
        assert!(is_tone_char('3'));
        assert!(is_tone_char('\''));
        assert!(!is_tone_char('7'));
        assert!(!is_tone_char('+'));
    }

    #[test]
    fn marks_four_tones_on_the_right_vowel() {
        assert_eq!(tone("vhao3"), "hǎo"); // a wins
        assert_eq!(tone("vbei3"), "běi"); // no a -> e
        assert_eq!(tone("vdou4"), "dòu"); // no a -> o
        assert_eq!(tone("vjiu4"), "jiù"); // iu -> last vowel u
        assert_eq!(tone("vhui4"), "huì"); // ui -> last vowel i
        assert_eq!(tone("vzhong1"), "zhōng");
        assert_eq!(tone("vma1"), "mā");
        assert_eq!(tone("vxi1'an1"), "xī'ān");
    }

    #[test]
    fn v_becomes_u_umlaut_and_all_tones_work() {
        assert_eq!(tone("vnv3"), "nǚ");
        assert_eq!(tone("vlv4"), "lǜ");
        assert_eq!(tone("vlve4"), "lüè"); // lue -> lve, mark the e
        assert_eq!(tone("vnve4"), "nüè");
        assert_eq!(tone("vnv1"), "nǖ");
        assert_eq!(tone("vnv2"), "nǘ");
        assert_eq!(convert("vnv3").1, "nü");
    }

    #[test]
    fn neutral_tone_leaves_letters_unmarked() {
        assert_eq!(tone("vma5"), "ma");
        assert_eq!(tone("vma0"), "ma");
        assert_eq!(tone("vde5"), "de");
        assert_eq!(convert("vma5"), convert("vma"));
    }

    #[test]
    fn combining_marks_cover_letters_without_precomposed_forms() {
        assert_eq!(tone("vm2"), "m\u{0301}");
        assert_eq!(tone("vn3"), "n\u{030C}");
        assert_eq!(tone("vng2"), "n\u{0301}g"); // syllabic nasal: mark the n
        assert_eq!(tone("vhng3"), "hn\u{030C}g");
    }

    #[test]
    fn invalid_syllables_are_echoed_without_tone_marks() {
        assert_eq!(tone("vgithub3"), "github");
        assert_eq!(convert("vgithub3").1, "github");
    }

    #[test]
    fn multi_syllable_input_and_partial_preview() {
        assert_eq!(tone("vbei3jing1"), "běijīng");
        assert_eq!(convert("vbei3jing1").1, "beijing");
        assert_eq!(tone("vbei3jing"), "běijing"); // still typing: no mark yet
        assert_eq!(tone("v"), "");
    }
}
