//! Stateful input session (keystroke -> candidates / partial commit / punctuation / mode toggle).

use ime_protocol::{KeyResponse, MOD_ALT, MOD_CAPS, MOD_CTRL, MOD_SHIFT};

use crate::context::ContextModel;
use crate::decoder::{decode_with_context, Candidate};
use crate::dict::Dictionary;
use crate::en_dict::suggest_english;
use crate::phrases::PhraseBook;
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
    /// Quick phrases are copied into each session by the host (cheap, user-sized).
    pub phrases: PhraseBook,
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
            phrases: PhraseBook::in_memory(),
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

    fn calc_mode(&self) -> bool {
        self.is_chinese
            && self.locked_segments.is_empty()
            && crate::calc::is_calc_input(&self.raw_remaining)
    }

    /// Numeric-tone Pinyin (`vbei3jing1`). Shares the `v` prefix with the
    /// calculator, but only starts on `v` + letter, so `v1+2` is unaffected.
    fn tone_mode(&self) -> bool {
        self.is_chinese
            && self.locked_segments.is_empty()
            && crate::pinyin_tone::is_tone_input(&self.raw_remaining)
    }

    /// Raw ASCII URL/email/path input: once a separator is accepted, keep the
    /// text verbatim instead of decoding it as pinyin or mapping punctuation.
    fn ascii_passthrough(&self) -> bool {
        self.is_chinese
            && self.locked_segments.is_empty()
            && !self.raw_remaining.is_empty()
            && self.raw_remaining.is_ascii()
            && !crate::calc::is_calc_input(&self.raw_remaining)
            && self
                .raw_remaining
                .bytes()
                .any(|b| matches!(b, b'@' | b'.' | b'/' | b':'))
    }

    fn can_start_ascii_passthrough(&self, trigger: char) -> bool {
        self.is_chinese
            && self.locked_segments.is_empty()
            && !self.raw_remaining.is_empty()
            && self.raw_remaining.bytes().all(|b| b.is_ascii_alphanumeric())
            && (trigger == '@'
                || !crate::syllable::has_full_syllable_path(&self.raw_remaining))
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
        // Never intercept Alt shortcuts, and only take Ctrl for candidate editing.
        if (modifiers & MOD_ALT) != 0 {
            return false;
        }
        if (modifiers & MOD_CTRL) != 0 {
            if self.is_chinese && self.is_composing() {
                if vk == VK_BACK {
                    return true; // undo last candidate removal
                }
                if let Some(d) = ctrl_digit(vk, ch) {
                    return d == 0 || d <= self.page_size;
                }
            }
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
            if self.ascii_passthrough() {
                if matches!(vk, VK_BACK | VK_RETURN | VK_ESCAPE | VK_SPACE) {
                    return true;
                }
                return c.is_some_and(|ch| ch.is_ascii() && !ch.is_control());
            }
            // Calculator: digits and operators extend the expression instead of
            // selecting candidates or turning pages.
            if self.calc_mode() {
                if matches!(vk, VK_BACK | VK_RETURN | VK_ESCAPE | VK_SPACE) {
                    return true;
                }
                return c.is_some_and(crate::calc::is_calc_char);
            }
            // Numeric-tone Pinyin: digits are tone numbers, not candidate picks.
            if self.tone_mode() {
                if matches!(
                    vk,
                    VK_BACK
                        | VK_RETURN
                        | VK_ESCAPE
                        | VK_SPACE
                        | VK_UP
                        | VK_DOWN
                        | VK_LEFT
                        | VK_RIGHT
                        | VK_TAB
                ) {
                    return true;
                }
                if let Some(ch_val) = c {
                    return crate::pinyin_tone::is_tone_char(ch_val)
                        || self.map_punctuation(ch_val).is_some();
                }
                return false;
            }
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
                if matches!(ch_val, '@' | '.' | '/' | ':')
                    && self.can_start_ascii_passthrough(ch_val)
                {
                    return true;
                }
                if ch_val.is_ascii_lowercase() || ch_val == '\'' {
                    return true;
                }
                if self.is_chinese && self.raw_remaining == "v" && ch_val.is_ascii_digit() {
                    return true; // start `v0.5` style calculator input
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
        self.handle_key_with_context(
            vk,
            ch,
            modifiers,
            scheme,
            dict,
            user_dict,
            &ContextModel::default(),
        )
    }

    /// Like `handle_key`, but ranks candidates with the user's local context
    /// model. The host owns the model and passes it in for each keystroke.
    pub fn handle_key_with_context(
        &mut self,
        vk: u16,
        ch: u32,
        modifiers: u8,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &mut UserDict,
        context: &ContextModel,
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

        // --- Candidate editing: Ctrl+digit removes, Ctrl+0 pins, Ctrl+Backspace undoes ---
        if self.is_chinese
            && self.is_composing()
            && (modifiers & MOD_CTRL) != 0
            && (modifiers & MOD_ALT) == 0
        {
            return self.handle_candidate_edit(vk, c, scheme, dict, user_dict, context);
        }

        // --- Not composing yet ---
        if !self.is_composing() {
            if let Some(ch_val) = c {
                if !self.is_chinese && ch_val.is_ascii_alphabetic() {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
                    return self.state_response(true, None);
                }
                if self.is_chinese && ch_val.is_ascii_lowercase() && (modifiers & MOD_SHIFT) == 0 {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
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
        if self.ascii_passthrough() {
            if let Some(ch_val) = c {
                if ch_val.is_ascii()
                    && !ch_val.is_control()
                    && ch_val != ' '
                    && self.raw_remaining.len() < 128
                {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
                    return self.state_response(true, None);
                }
            }
        }
        if self.calc_mode() {
            if let Some(ch_val) = c {
                if crate::calc::is_calc_char(ch_val) && self.raw_remaining.len() < 64 {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
                    return self.state_response(true, None);
                }
            }
        }
        if self.tone_mode() {
            // Space / Enter commit the toned text; digits never select candidates.
            if vk == VK_SPACE || vk == VK_RETURN {
                let text = self
                    .candidates
                    .get(self.selected_idx)
                    .or_else(|| self.candidates.first())
                    .map(|c| c.text.clone())
                    .unwrap_or_default();
                self.clear_composition();
                self.last_committed_char = text.chars().last();
                return self.state_response(true, Some(text));
            }
            // ch = 0 on navigation keys arrives as '\0'; let those fall through.
            if let Some(ch_val) = c.filter(|ch| !ch.is_control()) {
                if crate::pinyin_tone::is_tone_char(ch_val) && self.raw_remaining.len() < 64 {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
                    return self.state_response(true, None);
                }
                // Punctuation commits the toned text plus the Chinese mark.
                if let Some(punc) = self.consume_punctuation(ch_val) {
                    let mut committed = self.candidates.first().map(|c| c.text.clone()).unwrap_or_default();
                    self.clear_composition();
                    committed.push_str(&punc);
                    self.last_committed_char = committed.chars().last();
                    return self.state_response(true, Some(committed));
                }
                // Swallow anything else so URL passthrough cannot hijack the mode.
                return self.state_response(true, None);
            }
            // VK_BACK / ESCAPE / navigation fall through to the normal match.
        }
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
                    self.refresh(scheme, dict, user_dict, context);
                }
                return self.state_response(true, None);
            }
            VK_SPACE => {
                let mut commit = self.select_index(self.selected_idx, scheme, dict, user_dict, context);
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
                    self.refresh(scheme, dict, user_dict, context);
                }
                return self.state_response(true, None);
            }
            if ch_val.is_ascii_digit() {
                // `v` + digit starts the calculator rather than selecting #1.
                if self.is_chinese && self.raw_remaining == "v" {
                    self.raw_remaining.push(ch_val);
                    self.refresh(scheme, dict, user_dict, context);
                    return self.state_response(true, None);
                }
                let d = (ch_val as u8 - b'0') as usize;
                if (1..=self.page_size).contains(&d) {
                    let page_start = (self.selected_idx / self.page_size) * self.page_size;
                    let target = page_start + (d - 1);
                    let commit = self.select_index(target, scheme, dict, user_dict, context);
                    return self.state_response(true, commit);
                }
            }
            if matches!(ch_val, '@' | '.' | '/' | ':')
                && self.can_start_ascii_passthrough(ch_val)
                && self.raw_remaining.len() < 128
            {
                self.raw_remaining.push(ch_val);
                self.refresh(scheme, dict, user_dict, context);
                return self.state_response(true, None);
            }
            // 以词定字: `[` takes the first character of the highlighted word,
            // `]` takes the last one. This is an explicit choice, so it trains.
            if self.is_chinese && matches!(ch_val, '[' | ']') && !self.candidates.is_empty() {
                if let Some(cand) = self.candidates.get(self.selected_idx).cloned() {
                    let picked = if ch_val == '[' {
                        cand.text.chars().next()
                    } else {
                        cand.text.chars().next_back()
                    };
                    if let Some(picked) = picked {
                        let mut committed = String::new();
                        for (_, text, _) in &self.locked_segments {
                            committed.push_str(text);
                        }
                        committed.push(picked);
                        if !cand.pinyin_key.is_empty() {
                            user_dict.record(&cand.pinyin_key, &cand.text);
                            let _ = user_dict.save_if_dirty();
                        }
                        self.clear_composition();
                        self.last_committed_char = Some(picked);
                        return self.state_response(true, Some(committed));
                    }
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
                    let mut committed = self.commit_best_remaining();
                    committed.push_str(&punc);
                    self.last_committed_char = committed.chars().last();
                    return self.state_response(true, Some(committed));
                }
            }
        }

        self.state_response(false, None)
    }

    /// Ctrl+1..9 removes that visible candidate (user word or dictionary word),
    /// Ctrl+0 pins/unpins the highlighted one, Ctrl+Backspace undoes the removal.
    fn handle_candidate_edit(
        &mut self,
        vk: u16,
        ch: Option<char>,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &mut UserDict,
        context: &ContextModel,
    ) -> KeyResponse {
        let mut changed = false;
        if vk == VK_BACK {
            changed = user_dict.undo_last_removal();
        } else if let Some(d) = ctrl_digit(vk, ch.map(|c| c as u32).unwrap_or(0)) {
            let idx = if d == 0 {
                Some(self.selected_idx)
            } else if d <= self.page_size {
                let page_start = (self.selected_idx / self.page_size) * self.page_size;
                Some(page_start + d - 1)
            } else {
                None
            };
            if let Some(cand) = idx.and_then(|i| self.candidates.get(i)).cloned() {
                if d == 0 {
                    if !cand.pinyin_key.is_empty() && !cand.text.is_empty() {
                        user_dict.toggle_pin(&cand.pinyin_key, &cand.text);
                        changed = true;
                    }
                } else {
                    changed = user_dict.remove_candidate(&cand.pinyin_key, &cand.text);
                }
            }
        }
        if changed {
            let _ = user_dict.save_if_dirty();
            self.refresh(scheme, dict, user_dict, context);
        }
        self.state_response(true, None)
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

    fn refresh(
        &mut self,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &UserDict,
        context: &ContextModel,
    ) {
        if !self.is_chinese {
            self.preedit_tail = self.raw_remaining.clone();
            self.candidates = suggest_english(&self.raw_remaining, user_dict, 30);
            self.selected_idx = 0;
            return;
        }
        if self.calc_mode() {
            self.preedit_tail = self.raw_remaining.clone();
            let (result, expr) = crate::calc::evaluate_input(&self.raw_remaining);
            let mut candidates = Vec::new();
            for text in result.into_iter().chain(std::iter::once(expr)) {
                if !text.is_empty() && !candidates.iter().any(|c: &Candidate| c.text == text) {
                    candidates.push(Candidate {
                        text,
                        consumed_raw: self.raw_remaining.len(),
                        pinyin_key: String::new(),
                    });
                }
            }
            self.candidates = candidates;
            self.selected_idx = 0;
            return;
        }
        if self.tone_mode() {
            self.preedit_tail = self.raw_remaining.clone();
            let (toned, toneless) = crate::pinyin_tone::convert(&self.raw_remaining);
            let mut candidates = Vec::new();
            for text in [toned, toneless] {
                if !text.is_empty() && !candidates.iter().any(|c: &Candidate| c.text == text) {
                    candidates.push(Candidate {
                        text,
                        consumed_raw: self.raw_remaining.len(),
                        pinyin_key: String::new(), // never pollutes frequency learning
                    });
                }
            }
            self.candidates = candidates;
            self.selected_idx = 0;
            return;
        }
        if self.ascii_passthrough() {
            self.preedit_tail = self.raw_remaining.clone();
            self.candidates = vec![Candidate {
                text: self.raw_remaining.clone(),
                consumed_raw: self.raw_remaining.len(),
                pinyin_key: String::new(),
            }];
            self.selected_idx = 0;
            return;
        }
        let res = decode_with_context(&self.raw_remaining, scheme, dict, user_dict, 50, context);
        self.preedit_tail = res.preedit_display;
        // Exact quick-phrase codes outrank decoded pinyin candidates. They carry
        // no pinyin key, so accepting one never pollutes frequency learning.
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut candidates = Vec::new();
        for text in self.phrases.lookup(&self.raw_remaining) {
            if seen.insert(text.clone()) {
                candidates.push(Candidate {
                    text,
                    consumed_raw: self.raw_remaining.len(),
                    pinyin_key: String::new(),
                });
            }
        }
        for cand in res.candidates {
            if seen.insert(cand.text.clone()) {
                candidates.push(cand);
            }
        }
        self.candidates = candidates;
        self.selected_idx = 0;
    }

    fn select_index(
        &mut self,
        idx: usize,
        scheme: InputScheme,
        dict: &Dictionary,
        user_dict: &mut UserDict,
        context: &ContextModel,
    ) -> Option<String> {
        let Some(cand) = self.candidates.get(idx).cloned() else {
            let text = self.commit_best_remaining();
            return if text.is_empty() { None } else { Some(text) };
        };

        let consumed = cand.consumed_raw.min(self.raw_remaining.len());
        let raw_chunk = self.raw_remaining[..consumed].to_string();
        let rest = self.raw_remaining[consumed..].trim_start_matches('\'').to_string();

        self.locked_segments
            .push((raw_chunk, cand.text.clone(), cand.pinyin_key.clone()));

        if rest.is_empty() {
            // Frequency learning reflects an EXPLICIT choice only: picking a
            // non-default candidate (digit key, or Space after arrow navigation).
            // Accepting the default #1 is not a preference signal, otherwise a
            // wrong #1 keeps teaching itself and locks out the word the user wants.
            let learn = idx > 0;
            let mut full_text = String::new();
            let mut full_py = Vec::new();
            for (_, text, py) in &self.locked_segments {
                full_text.push_str(text);
                if !py.is_empty() {
                    full_py.push(py.as_str());
                }
            }
            if learn {
                if !cand.pinyin_key.is_empty() {
                    user_dict.record(&cand.pinyin_key, &cand.text);
                }
                if self.locked_segments.len() > 1 && !full_py.is_empty() {
                    let joined_py = full_py.join(" ");
                    user_dict.record(&joined_py, &full_text);
                }
                let _ = user_dict.save_if_dirty();
            }
            self.clear_composition();
            self.last_committed_char = full_text.chars().last();
            Some(full_text)
        } else {
            self.raw_remaining = rest;
            self.refresh(scheme, dict, user_dict, context);
            None
        }
    }

    /// Implicit commit (punctuation, focus change, mode toggle). Deliberately
    /// does NOT touch the user dictionary: no explicit word choice was made.
    fn commit_best_remaining(&mut self) -> String {
        let mut full = String::new();
        for (_, text, _) in &self.locked_segments {
            full.push_str(text);
        }
        if let Some(top) = self.candidates.first() {
            full.push_str(&top.text);
        } else {
            full.push_str(&self.raw_remaining);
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

/// Digit for Ctrl+candidate-editing, tolerant of `ch = 0` under Ctrl on Windows.
fn ctrl_digit(vk: u16, ch: u32) -> Option<usize> {
    if let Some(c) = char::from_u32(ch) {
        if c.is_ascii_digit() {
            return Some(c as usize - '0' as usize);
        }
    }
    match vk {
        0x30..=0x39 => Some((vk - 0x30) as usize),
        0x60..=0x69 => Some((vk - 0x60) as usize), // numpad
        _ => None,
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

    fn type_pinyin(sess: &mut Session, dict: &Dictionary, user: &mut UserDict, raw: &str) {
        for c in raw.chars() {
            sess.handle_key(
                c.to_ascii_uppercase() as u16,
                c as u32,
                0,
                InputScheme::FullPinyin,
                dict,
                user,
            );
        }
    }

    #[test]
    fn only_explicit_candidate_selection_trains_frequency() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        // Accepting the default #1 is not a preference signal.
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好"));
        assert!(user.lookup("ni hao").is_empty(), "default commit must not train");

        // Implicit commit via punctuation must not train either.
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key(VK_OEM_COMMA, ',' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好，"));
        assert!(user.lookup("ni hao").is_empty(), "implicit commit must not train");

        // Explicitly picking #2 trains that word...
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let view = sess.candidate_view().expect("candidates should show");
        let idx = view.page_items.iter().position(|w| w == "拟好").expect("拟好 should be listed");
        let d = (b'1' + idx as u8) as char;
        let r = sess.handle_key(d as u16, d as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("拟好"));
        assert_eq!(user.count_for("ni hao", "拟好"), 1);

        // ...so next time it is the new #1 (until it reaches the top).
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        assert_eq!(sess.candidate_view().expect("candidates").page_items[0], "拟好");

        // Once at #1, accepting it again does not inflate its count.
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("拟好"));
        assert_eq!(user.count_for("ni hao", "拟好"), 1);
    }

    #[test]
    fn ctrl_edits_remove_pin_and_undo_candidates() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        for _ in 0..7 {
            user.record("ni ha o", "你哈哦");
        }
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let view = sess.candidate_view().expect("candidates");
        let pos = view
            .page_items
            .iter()
            .position(|w| w == "你哈哦")
            .expect("mis-learned word should be listed");
        let d = (b'1' + pos as u8) as char;

        // Ordinary application shortcuts still pass through while composing.
        assert!(!sess.test_key('C' as u16, 'c' as u32, MOD_CTRL));
        assert!(sess.test_key(d as u16, d as u32, MOD_CTRL));

        let r = sess.handle_key(d as u16, d as u32, MOD_CTRL, InputScheme::FullPinyin, &dict, &mut user);
        assert!(r.eaten);
        assert!(r.commit_text.is_none());
        assert!(user.lookup("ni ha o").is_empty(), "user word must be deleted");
        assert!(user.is_blocked("ni ha o", "你哈哦"));
        assert!(!sess
            .candidate_view()
            .expect("candidates")
            .page_items
            .iter()
            .any(|w| w == "你哈哦"));

        // Ctrl+Backspace undoes the removal with its learned count intact.
        let r = sess.handle_key(VK_BACK, 0, MOD_CTRL, InputScheme::FullPinyin, &dict, &mut user);
        assert!(r.eaten);
        assert_eq!(user.count_for("ni ha o", "你哈哦"), 7);
        assert!(!user.is_blocked("ni ha o", "你哈哦"));

        // Navigate to 拟好 and pin it with Ctrl+0; it becomes #1 right away.
        let mut fresh = Session::new(true, 5);
        type_pinyin(&mut fresh, &dict, &mut user, "nihao");
        let view = fresh.candidate_view().expect("candidates");
        let pos = view.page_items.iter().position(|w| w == "拟好").unwrap();
        for _ in 0..pos {
            fresh.handle_key(VK_DOWN, 0, 0, InputScheme::FullPinyin, &dict, &mut user);
        }
        fresh.handle_key('0' as u16, '0' as u32, MOD_CTRL, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(fresh.candidate_view().expect("candidates").page_items[0], "拟好");
        assert!(user.is_pinned("ni hao", "拟好"));
    }

    #[test]
    fn quick_phrases_outrank_pinyin_and_never_train() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);
        sess.phrases.insert("nihao", "你好，我是自定义短语");
        sess.phrases.set_dynamic("rq", vec!["2026-12-19".into(), "2026年12月19日".into()]);

        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        assert_eq!(
            sess.candidate_view().expect("candidates").page_items[0],
            "你好，我是自定义短语"
        );
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好，我是自定义短语"));
        assert!(user.lookup("ni hao").is_empty(), "quick phrases must not train");

        type_pinyin(&mut sess, &dict, &mut user, "rq");
        let view = sess.candidate_view().expect("date candidates");
        assert_eq!(view.page_items[0], "2026-12-19");
        assert_eq!(view.page_items[1], "2026年12月19日");
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("2026-12-19"));
    }

    #[test]
    fn v_calculator_commits_result_without_learning() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        type_pinyin(&mut sess, &dict, &mut user, "v1+2*3");
        assert_eq!(sess.current_preedit(), "v1+2*3");
        assert_eq!(sess.candidate_view().expect("calc candidates").page_items[0], "7");
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("7"));
        assert!(!sess.is_composing());

        type_pinyin(&mut sess, &dict, &mut user, "v0.5*2");
        assert_eq!(sess.candidate_view().expect("calc candidates").page_items[0], "1");
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("1"));

        // A normal digit after pinyin still selects a candidate, not arithmetic.
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key('1' as u16, '1' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好"));
    }

    #[test]
    fn brackets_pick_single_char_from_word() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key(0xDB, '[' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你"));
        assert_eq!(user.count_for("ni hao", "你好"), 1, "以词定字是显式选词");

        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key(0xDD, ']' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("好"));

        // Outside composition the keys keep their normal Chinese punctuation.
        let r = sess.handle_key(0xDB, '[' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("【"));
    }

    #[test]
    fn urls_and_emails_pass_through_without_chinese_punctuation() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        // `github` cannot be covered by pinyin syllables, so `.` continues a URL.
        type_pinyin(&mut sess, &dict, &mut user, "github");
        assert!(sess.test_key(VK_OEM_PERIOD, '.' as u32, 0));
        sess.handle_key(VK_OEM_PERIOD, '.' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        type_pinyin(&mut sess, &dict, &mut user, "com");
        assert_eq!(sess.current_preedit(), "github.com");
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("github.com"));

        // `@` always means email after an ASCII local part, even valid pinyin.
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        sess.handle_key('@' as u16, '@' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        type_pinyin(&mut sess, &dict, &mut user, "example");
        sess.handle_key(VK_OEM_PERIOD, '.' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        type_pinyin(&mut sess, &dict, &mut user, "com");
        let r = sess.handle_key(VK_RETURN, '\r' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("nihao@example.com"));

        // Valid pinyin followed by `.` is still a Chinese full stop.
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key(VK_OEM_PERIOD, '.' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好。"));
    }

    #[test]
    fn numeric_tone_pinyin_is_an_isolated_mode() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        let mut sess = Session::new(true, 5);

        type_pinyin(&mut sess, &dict, &mut user, "vbei3jing1");
        assert_eq!(sess.current_preedit(), "vbei3jing1");
        let view = sess.candidate_view().expect("tone candidates");
        assert_eq!(view.page_items[0], "běijīng");
        assert_eq!(view.page_items[1], "beijing");

        // A digit here extends the tone encoding instead of selecting #3.
        let r = sess.handle_key('3' as u16, '3' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert!(r.eaten);
        assert!(r.commit_text.is_none());
        assert_eq!(sess.current_preedit(), "vbei3jing13");
        let r = sess.handle_key(VK_BACK, 0, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert!(r.eaten);
        assert_eq!(sess.current_preedit(), "vbei3jing1");

        // Down + Space picks the toneless candidate; Space/Enter commit.
        sess.handle_key(VK_DOWN, 0, 0, InputScheme::FullPinyin, &dict, &mut user);
        let r = sess.handle_key(VK_SPACE, ' ' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("beijing"));
        assert!(!sess.is_composing());
        assert!(user.lookup("bei jing").is_empty(), "tone mode must never train");

        // Chinese punctuation commits the toned text + punctuation.
        type_pinyin(&mut sess, &dict, &mut user, "vhao3");
        let r = sess.handle_key(VK_OEM_COMMA, ',' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("hǎo，"));

        // Neutral tone (5/0) stays unmarked, ü comes from `v`.
        type_pinyin(&mut sess, &dict, &mut user, "vma5");
        assert_eq!(sess.candidate_view().expect("candidates").page_items, vec!["ma"]);
        sess.handle_key(VK_ESCAPE, 27, 0, InputScheme::FullPinyin, &dict, &mut user);
        type_pinyin(&mut sess, &dict, &mut user, "vnv3");
        let r = sess.handle_key(VK_RETURN, '\r' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("nǚ"));

        // Calculator and ordinary candidate selection are untouched.
        type_pinyin(&mut sess, &dict, &mut user, "v1+2*3");
        assert_eq!(sess.candidate_view().expect("calc").page_items[0], "7");
        sess.handle_key(VK_ESCAPE, 27, 0, InputScheme::FullPinyin, &dict, &mut user);
        type_pinyin(&mut sess, &dict, &mut user, "nihao");
        let r = sess.handle_key('1' as u16, '1' as u32, 0, InputScheme::FullPinyin, &dict, &mut user);
        assert_eq!(r.commit_text.as_deref(), Some("你好"));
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
