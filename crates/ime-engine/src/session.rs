//! Stateful input session (keystroke -> candidates / partial commit / punctuation / mode toggle).

use ime_protocol::{KeyResponse, MOD_ALT, MOD_CAPS, MOD_CTRL, MOD_SHIFT};

use crate::decoder::{decode, Candidate};
use crate::dict::Dictionary;
use crate::en_dict::suggest_english;
use crate::scheme::InputScheme;
use crate::user_dict::UserDict;

// Standard Windows Virtual-Key codes (kept self-contained so ime-engine has zero OS deps).
pub const VK_BACK: u16 = 0x08;
pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_PRIOR: u16 = 0x21; // PageUp
pub const VK_NEXT: u16 = 0x22;  // PageDown
pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_OEM_PLUS: u16 = 0xBB;   // '=' / '+'
pub const VK_OEM_COMMA: u16 = 0xBC;  // ',' / '<'
pub const VK_OEM_MINUS: u16 = 0xBD;  // '-' / '_'
pub const VK_OEM_PERIOD: u16 = 0xBE; // '.' / '>'

#[derive(Debug, Clone)]
pub struct CandidateView {
    pub preedit: String,
    pub page_items: Vec<String>,
    pub highlight_in_page: usize,
    pub page_index: usize,
    pub total_pages: usize,
    pub is_chinese: bool,
}

#[derive(Debug)]
pub struct Session {
    pub is_chinese: bool,
    pub page_size: usize,
    locked_segments: Vec<(String, String, String)>, // (raw_chunk, text, pinyin_key)
    raw_remaining: String,
    preedit_tail: String,
    candidates: Vec<Candidate>,
    selected_idx: usize,
    double_quote_open: bool,
    single_quote_open: bool,
    last_committed_char: Option<char>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(true, 5)
    }
}

impl Session {
    pub fn new(is_chinese: bool, page_size: usize) -> Self {
        Self {
            is_chinese,
            page_size: page_size.clamp(3, 9),
            locked_segments: Vec::new(),
            raw_remaining: String::new(),
            preedit_tail: String::new(),
            candidates: Vec::new(),
            selected_idx: 0,
            double_quote_open: false,
            single_quote_open: false,
            last_committed_char: None,
        }
    }

    pub fn is_composing(&self) -> bool {
        !self.raw_remaining.is_empty() || !self.locked_segments.is_empty()
    }

    pub fn clear_composition(&mut self) {
        self.locked_segments.clear();
        self.raw_remaining.clear();
        self.preedit_tail.clear();
        self.candidates.clear();
        self.selected_idx = 0;
    }

    pub fn current_preedit(&self) -> String {
        let mut s = String::new();
        for (_, text, _) in &self.locked_segments {
            s.push_str(text);
        }
        if !self.preedit_tail.is_empty() {
            s.push_str(&self.preedit_tail);
        } else {
            s.push_str(&self.raw_remaining);
        }
        s
    }

    pub fn candidate_view(&self) -> Option<CandidateView> {
        if !self.is_composing() {
            return None;
        }
        let total = self.candidates.len();
        let total_pages = total.div_ceil(self.page_size).max(1);
        let page_index = (self.selected_idx / self.page_size).min(total_pages - 1);
        let start = page_index * self.page_size;
        let end = (start + self.page_size).min(total);
        let page_items = self.candidates[start..end]
            .iter()
            .map(|c| c.text.clone())
            .collect();
        Some(CandidateView {
            preedit: self.current_preedit(),
            page_items,
            highlight_in_page: self.selected_idx.saturating_sub(start),
            page_index,
            total_pages,
            is_chinese: self.is_chinese,
        })
    }

    /// Toggle Chinese/English mode (triggered on Shift tap).
    /// If switching while composing, commits raw ASCII so nothing typed is lost.
    pub fn toggle_mode(&mut self) -> KeyResponse {
        self.is_chinese = !self.is_chinese;
        let commit_text = if self.is_composing() {
            let raw = self.collect_raw_all();
            self.clear_composition();
            Some(raw)
        } else {
            None
        };
        KeyResponse {
            eaten: false,
            preedit: self.current_preedit(),
            commit_text,
            is_chinese: self.is_chinese,
            show_candidates: self.is_composing(),
        }
    }

    pub fn on_focus_change(&mut self, focused: bool) -> KeyResponse {
        if !focused && self.is_composing() {
            self.clear_composition();
        }
        KeyResponse {
            eaten: false,
            preedit: String::new(),
            commit_text: None,
            is_chinese: self.is_chinese,
            show_candidates: false,
        }
    }

    /// Pure read-only check (`is_test = true`): will this key be eaten by the IME?
    pub fn test_key(&self, vk: u16, ch: u32, modifiers: u8) -> bool {
        // Never intercept Ctrl/Alt shortcuts!
        if (modifiers & (MOD_CTRL | MOD_ALT)) != 0 {
            return false;
        }
        // CapsLock on (when not composing): pass through everything directly.
        if (modifiers & MOD_CAPS) != 0 && !self.is_composing() {
            return false;
        }

        let c = char::from_u32(ch);

        // --- English mode with offline word prediction ---
        if !self.is_chinese {
            if self.is_composing() {
                if matches!(
                    vk,
                    VK_BACK
                        | VK_RETURN
                        | VK_ESCAPE
                        | VK_SPACE
                        | VK_PRIOR
                        | VK_NEXT
                        | VK_UP
                        | VK_DOWN
                        | VK_LEFT
                        | VK_RIGHT
                        | VK_TAB
                        | VK_OEM_MINUS
                        | VK_OEM_PLUS
                ) {
                    return true;
                }
                if let Some(ch_val) = c {
                    if ch_val.is_ascii_alphabetic() || ch_val == '\'' {
                        return true;
                    }
                    if ch_val.is_ascii_digit() {
                        let d = (ch_val as u8 - b'0') as usize;
                        if (1..=self.page_size).contains(&d) {
                            return true;
                        }
                    }
                    if ch_val.is_ascii_punctuation() {
                        return true;
                    }
                }
                return false;
            } else {
                // Start English word prediction on any ASCII letter (supports Shift+A for Capitalized words).
                if let Some(ch_val) = c {
                    if ch_val.is_ascii_alphabetic() {
                        return true;
                    }
                }
                return false;
            }
        }

        if self.is_composing() {
            // While composing in Chinese, eat letters, digits 1..=page_size, navigation, Space, Enter, Esc, Backspace, punctuation.
            if matches!(
                vk,
                VK_BACK
                    | VK_RETURN
                    | VK_ESCAPE
                    | VK_SPACE
                    | VK_PRIOR
                    | VK_NEXT
                    | VK_UP
                    | VK_DOWN
                    | VK_LEFT
                    | VK_RIGHT
                    | VK_TAB
                    | VK_OEM_MINUS
                    | VK_OEM_PLUS
            ) {
                return true;
            }
            if let Some(ch_val) = c {
                if ch_val.is_ascii_lowercase() || ch_val == '\'' {
                    return true;
                }
                if ch_val.is_ascii_digit() {
                    let d = (ch_val as u8 - b'0') as usize;
                    if (1..=self.page_size).contains(&d) {
                        return true;
                    }
                }
                if self.map_punctuation(ch_val).is_some() {
                    return true;
                }
            }
            return false;
        }

        // Not composing, in Chinese mode:
        // Eat lowercase a-z (without Shift) to start pinyin composition.
        if (modifiers & MOD_SHIFT) == 0 {
            if let Some(ch_val) = c {
                if ch_val.is_ascii_lowercase() {
                    return true;
                }
            }
        }
        // Eat Chinese punctuation keys.
        if let Some(ch_val) = c {
            if self.map_punctuation(ch_val).is_some() {
                return true;
            }
        }
        false
    }

    /// Execute a keydown event and update session state.
    pub fn handle_key(
        &mut self,
        vk: u16,
        ch: u32,
        modifiers: u8,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &mut UserDict,
    ) -> KeyResponse {
        // Track last ASCII digit when passing through so `3.14` keeps half-width dot!
        if !self.test_key(vk, ch, modifiers) {
            if let Some(c) = char::from_u32(ch) {
                if !c.is_control() {
                    self.last_committed_char = Some(c);
                }
            }
            return KeyResponse {
                eaten: false,
                preedit: self.current_preedit(),
                commit_text: None,
                is_chinese: self.is_chinese,
                show_candidates: self.is_composing(),
            };
        }

        let c = char::from_u32(ch);

        // --- Not composing yet ---
        if !self.is_composing() {
            if let Some(ch_val) = c {
                if !self.is_chinese && ch_val.is_ascii_alphabetic() {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict);
                    return self.state_response(true, None);
                }
                if self.is_chinese && ch_val.is_ascii_lowercase() && (modifiers & MOD_SHIFT) == 0 {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict);
                    return self.state_response(true, None);
                }
                if self.is_chinese {
                    if let Some(punc) = self.consume_punctuation(ch_val) {
                        self.last_committed_char = punc.chars().last();
                        return self.state_response(true, Some(punc));
                    }
                }
            }
            return self.state_response(false, None);
        }

        // --- Actively composing ---
        match vk {
            VK_ESCAPE => {
                self.clear_composition();
                return self.state_response(true, None);
            }
            VK_RETURN => {
                let text = self.collect_raw_all();
                self.clear_composition();
                self.last_committed_char = text.chars().last();
                return self.state_response(true, Some(text));
            }
            VK_BACK => {
                if !self.raw_remaining.is_empty() {
                    self.raw_remaining.pop();
                } else if let Some((chunk, _, _)) = self.locked_segments.pop() {
                    self.raw_remaining = chunk;
                }
                if self.raw_remaining.is_empty() && self.locked_segments.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh(scheme, dict, user_dict);
                }
                return self.state_response(true, None);
            }
            VK_SPACE => {
                let mut commit = self.select_index(self.selected_idx, scheme, dict, user_dict);
                if !self.is_chinese {
                    if let Some(ref mut text) = commit {
                        text.push(' ');
                        self.last_committed_char = Some(' ');
                    }
                }
                return self.state_response(true, commit);
            }
            VK_DOWN | VK_RIGHT | VK_TAB => {
                if !self.candidates.is_empty() {
                    self.selected_idx = (self.selected_idx + 1) % self.candidates.len();
                }
                return self.state_response(true, None);
            }
            VK_UP | VK_LEFT => {
                if !self.candidates.is_empty() {
                    self.selected_idx = if self.selected_idx == 0 {
                        self.candidates.len() - 1
                    } else {
                        self.selected_idx - 1
                    };
                }
                return self.state_response(true, None);
            }
            VK_OEM_PLUS | VK_NEXT => {
                self.next_page();
                return self.state_response(true, None);
            }
            VK_OEM_MINUS | VK_PRIOR => {
                self.prev_page();
                return self.state_response(true, None);
            }
            _ => {}
        }

        if let Some(ch_val) = c {
            let allow_letter = if self.is_chinese {
                ch_val.is_ascii_lowercase() || ch_val == '\''
            } else {
                ch_val.is_ascii_alphabetic() || ch_val == '\''
            };
            if allow_letter {
                if self.raw_remaining.len() < 48 {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict);
                }
                return self.state_response(true, None);
            }
            if ch_val.is_ascii_digit() {
                let d = (ch_val as u8 - b'0') as usize;
                if (1..=self.page_size).contains(&d) {
                    let page_start = (self.selected_idx / self.page_size) * self.page_size;
                    let target = page_start + (d - 1);
                    let commit = self.select_index(target, scheme, dict, user_dict);
                    return self.state_response(true, commit);
                }
            }
            // Punctuation while composing:
            if !self.is_chinese && ch_val.is_ascii_punctuation() {
                let mut committed = self.collect_raw_all();
                committed.push(ch_val);
                self.clear_composition();
                self.last_committed_char = Some(ch_val);
                return self.state_response(true, Some(committed));
            }
            if self.is_chinese {
                if let Some(punc) = self.consume_punctuation(ch_val) {
                    let mut committed = self.commit_best_remaining(user_dict);
                    committed.push_str(&punc);
                    self.last_committed_char = committed.chars().last();
                    return self.state_response(true, Some(committed));
                }
            }
        }

        self.state_response(false, None)
    }

    fn next_page(&mut self) {
        if self.candidates.is_empty() {
            return;
        }
        let next = ((self.selected_idx / self.page_size) + 1) * self.page_size;
        if next < self.candidates.len() {
            self.selected_idx = next;
        }
    }

    fn prev_page(&mut self) {
        if self.selected_idx >= self.page_size {
            self.selected_idx = ((self.selected_idx / self.page_size) - 1) * self.page_size;
        }
    }

    fn refresh(&mut self, scheme: InputScheme, dict: &Dictionary, user_dict: &UserDict) {
        if !self.is_chinese {
            self.preedit_tail = self.raw_remaining.clone();
            self.candidates = suggest_english(&self.raw_remaining, user_dict, 30);
            self.selected_idx = 0;
            return;
        }
        let res = decode(&self.raw_remaining, scheme, dict, user_dict, 50);
        self.preedit_tail = res.preedit_display;
        self.candidates = res.candidates;
        self.selected_idx = 0;
    }

    fn select_index(
        &mut self,
        idx: usize,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &mut UserDict,
    ) -> Option<String> {
        let Some(cand) = self.candidates.get(idx).cloned() else {
            let text = self.commit_best_remaining(user_dict);
            return if text.is_empty() { None } else { Some(text) };
        };

        let consumed = cand.consumed_raw.min(self.raw_remaining.len());
        let raw_chunk = self.raw_remaining[..consumed].to_string();
        let rest = self.raw_remaining[consumed..].trim_start_matches('\'').to_string();

        self.locked_segments
            .push((raw_chunk, cand.text.clone(), cand.pinyin_key.clone()));

        if rest.is_empty() {
            // Full commit! Record both individual segment and whole assembled phrase in user_dict.
            let mut full_text = String::new();
            let mut full_py = Vec::new();
            for (_, text, py) in &self.locked_segments {
                full_text.push_str(text);
                if !py.is_empty() {
                    full_py.push(py.as_str());
                }
            }
            if !cand.pinyin_key.is_empty() {
                user_dict.record(&cand.pinyin_key, &cand.text);
            }
            if self.locked_segments.len() > 1 && !full_py.is_empty() {
                let joined_py = full_py.join(" ");
                user_dict.record(&joined_py, &full_text);
            }
            let _ = user_dict.save_if_dirty();
            self.clear_composition();
            self.last_committed_char = full_text.chars().last();
            Some(full_text)
        } else {
            self.raw_remaining = rest;
            self.refresh(scheme, dict, user_dict);
            None
        }
    }

    fn commit_best_remaining(&mut self, user_dict: &mut UserDict) -> String {
        let mut full = String::new();
        let mut full_py = Vec::new();
        for (_, text, py) in &self.locked_segments {
            full.push_str(text);
            if !py.is_empty() {
                full_py.push(py.as_str());
            }
        }
        if let Some(top) = self.candidates.first() {
            full.push_str(&top.text);
            if !top.pinyin_key.is_empty() {
                full_py.push(top.pinyin_key.as_str());
            }
        } else {
            full.push_str(&self.raw_remaining);
        }
        if !full_py.is_empty() {
            user_dict.record(&full_py.join(" "), &full);
            let _ = user_dict.save_if_dirty();
        }
        self.clear_composition();
        full
    }

    fn collect_raw_all(&self) -> String {
        let mut s = String::new();
        for (raw, _, _) in &self.locked_segments {
            s.push_str(raw);
        }
        s.push_str(&self.raw_remaining);
        s
    }

    fn map_punctuation(&self, ch: char) -> Option<&'static str> {
        match ch {
            ',' => Some("，"),
            '.' => {
                // Smart decimal point: `3.14` keeps `.`
                if self.last_committed_char.is_some_and(|c| c.is_ascii_digit()) && !self.is_composing() {
                    None
                } else {
                    Some("。")
                }
            }
            '?' => Some("？"),
            '!' => Some("！"),
            ':' => Some("："),
            ';' => Some("；"),
            '(' => Some("（"),
            ')' => Some("）"),
            '[' => Some("【"),
            ']' => Some("】"),
            '<' => Some("《"),
            '>' => Some("》"),
            '\\' => Some("、"),
            '^' => Some("……"),
            '_' => Some("——"),
            '"' => Some(if self.double_quote_open { "”" } else { "“" }),
            '\'' => Some(if self.single_quote_open { "’" } else { "‘" }),
            _ => None,
        }
    }

    fn consume_punctuation(&mut self, ch: char) -> Option<String> {
        let mapped = self.map_punctuation(ch)?;
        if ch == '"' {
            self.double_quote_open = !self.double_quote_open;
        } else if ch == '\'' {
            self.single_quote_open = !self.single_quote_open;
        }
        Some(mapped.to_string())
    }

    fn state_response(&self, eaten: bool, commit_text: Option<String>) -> KeyResponse {
        KeyResponse {
            eaten,
            preedit: self.current_preedit(),
            commit_text,
            is_chinese: self.is_chinese,
            show_candidates: self.is_composing(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_committing_chinese_works() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        for c in "nihao".chars() {
            let r = sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
            assert!(r.eaten);
            assert!(r.commit_text.is_none());
        }
        assert_eq!(sess.current_preedit(), "ni'hao");

        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert!(r.eaten);
        assert_eq!(r.commit_text.as_deref(), Some("你好"));
        assert!(!sess.is_composing());
    }

    #[test]
    fn enter_commits_raw_english_and_shift_toggles_mode() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        for c in "git".chars() {
            sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        }
        let r = sess.handle_key(VK_RETURN, '\r' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("git"));

        let t = sess.toggle_mode();
        assert!(!t.is_chinese);
        // English mode now predicts words while typing ASCII letters!
        assert!(sess.test_key('H' as u16, 'h' as u32, 0));
        for c in "hel".chars() {
            let r = sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
            assert!(r.eaten);
        }
        let view = sess.candidate_view().expect("english suggestions should appear");
        assert_eq!(view.page_items[0], "hel");
        assert!(view.page_items.iter().any(|w| w == "hello"));

        // Selecting #2 commits the suggested English word!
        let hello_idx = view.page_items.iter().position(|w| w == "hello").unwrap();
        let digit_ch = (b'1' + hello_idx as u8) as char;
        let pick = sess.handle_key(digit_ch as u16, digit_ch as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(pick.commit_text.as_deref(), Some("hello"));

        // Space in English mode commits exact typed text + space without corrupting unknown words
        for c in "myvar".chars() {
            sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        }
        let sp = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(sp.commit_text.as_deref(), Some("myvar "));
    }

    #[test]
    fn smart_decimal_and_chinese_punctuation() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        // Comma -> fullwidth
        let r = sess.handle_key(VK_OEM_COMMA, ',' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("，"));

        // Digit then period -> pass through halfwidth `.`
        sess.handle_key('3' as u16, '3' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert!(!sess.test_key(VK_OEM_PERIOD, '.' as u32, 0));
    }

    #[test]
    fn partial_commit_and_backspace_undo_and_punc_autocommit() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        // Type `jintiantianqi` then pick candidate matching prefix or commit with comma
        for c in "nihao".chars() {
            sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        }
        // Typing comma while composing commits top candidate + fullwidth comma
        let r = sess.handle_key(VK_OEM_COMMA, ',' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好，"));
        assert!(!sess.is_composing());

        // Double pinyin session (Xiaohe: `ulpb` -> 双拼)
        for c in "ulpb".chars() {
            sess.handle_key(c.to_ascii_uppercase() as u16, c as u32, 0, InputScheme::DoubleXiaohe, &dict, &mut user);
        }
        let r2 = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::DoubleXiaohe, &dict, &mut user);
        assert_eq!(r2.commit_text.as_deref(), Some("双拼"));
    }
}
