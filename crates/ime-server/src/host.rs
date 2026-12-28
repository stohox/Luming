//! Thread-safe host wrapping Dictionary, UserDict, Config, and per-client Sessions.

use std::collections::HashMap;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

use ime_engine::{CandidateView, ContextModel, Dictionary, InputScheme, PhraseBook, Session, UserDict};
use ime_protocol::{KeyResponse, Request, Response};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

use crate::config::{context_path, custom_phrases_path, find_base_dict, user_dict_path, Config, SkinId};

/// Load the user's local word-association model. Purely offline; a missing or
/// malformed file simply starts with an empty model.
fn load_context() -> ContextModel {
    let mut ctx = ContextModel::default();
    let Ok(text) = fs::read_to_string(context_path()) else {
        return ctx;
    };
    let rows = text.lines().filter_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut parts = line.splitn(3, '\t');
        let prev = parts.next()?;
        let next = parts.next()?;
        let count = parts.next()?.parse::<u32>().ok()?;
        Some((prev.to_string(), next.to_string(), count))
    });
    ctx.import_pairs(rows);
    ctx
}

/// Persist learned associations atomically (replace-in-place, no delete window).
fn save_context(ctx: &mut ContextModel) {
    if !ctx.is_dirty() {
        return;
    }
    let path = context_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut out = String::from(
        "# 鹿鸣 Luming 本地上下文联想（上文词<TAB>下文词<TAB>次数，纯本地不联网）\n",
    );
    for (prev, next, count) in ctx.export_pairs() {
        out.push_str(&format!("{prev}\t{next}\t{count}\n"));
    }
    let tmp = path.with_extension("tsv.tmp");
    if fs::write(&tmp, out).is_err() {
        return;
    }
    let src: Vec<u16> = tmp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let dst: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        if MoveFileExW(
            PCWSTR(src.as_ptr()),
            PCWSTR(dst.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
        .is_ok()
        {
            ctx.mark_saved();
        }
    }
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub candidates: Option<CandidateView>,
    pub caret: (i32, i32, i32, i32),
    pub is_chinese: bool,
    pub scheme: InputScheme,
    pub skin: SkinId,
}

#[derive(Debug, Clone)]
pub enum ServerEvent {
    UiChanged,
    Shutdown,
}

pub struct EngineHost {
    pub config: Config,
    pub dict: Dictionary,
    pub user_dict: UserDict,
    pub phrases: PhraseBook,
    /// Local word-association model learned from the user's own committed text.
    pub context: ContextModel,
    /// Commits since the last context flush; flush every few commits and on shutdown.
    pending_context_commits: u32,
    pub global_is_chinese: bool,
    sessions: HashMap<u64, Session>,
    active_session: u64,
    has_active_focus: bool,
    last_toggle_at: Option<Instant>,
    caret: (i32, i32, i32, i32),
}

impl EngineHost {
    pub fn new() -> Self {
        let config = Config::load_or_create();
        let dict = find_base_dict()
            .and_then(|p| Dictionary::load_file(&p).ok())
            .unwrap_or_else(Dictionary::built_in_fallback);
        let user_dict = UserDict::load_or_create(user_dict_path());
        let phrases = PhraseBook::load_or_create(custom_phrases_path());
        let context = load_context();
        let global_is_chinese = config.default_chinese;

        Self {
            config,
            dict,
            user_dict,
            phrases,
            context,
            pending_context_commits: 0,
            global_is_chinese,
            sessions: HashMap::new(),
            active_session: 0,
            has_active_focus: false,
            last_toggle_at: None,
            caret: (300, 300, 2, 24),
        }
    }

    pub fn reload_config(&mut self) {
        self.config = Config::load_or_create();
        self.phrases = PhraseBook::load_or_create(custom_phrases_path());
        for sess in self.sessions.values_mut() {
            sess.page_size = self.config.page_size;
            sess.phrases = self.phrases.clone();
        }
    }

    pub fn set_scheme(&mut self, scheme: InputScheme) {
        self.config.scheme = scheme;
        let _ = self.config.save();
        for sess in self.sessions.values_mut() {
            sess.clear_composition();
        }
    }

    pub fn set_skin(&mut self, skin: SkinId) {
        self.config.skin = skin;
        let _ = self.config.save();
    }

    pub fn toggle_global_mode(&mut self) {
        self.last_toggle_at = Some(Instant::now());
        self.global_is_chinese = !self.global_is_chinese;
        for sess in self.sessions.values_mut() {
            sess.is_chinese = self.global_is_chinese;
            sess.clear_composition();
        }
    }

    /// Debounced Shift-tap toggle invoked by the non-blocking keyboard observer.
    /// Only toggles when Luming currently owns focus and not already toggled by TSF within 180ms.
    pub fn toggle_from_shift_hook(&mut self) -> bool {
        if !self.has_active_focus {
            return false;
        }
        if let Some(t) = self.last_toggle_at {
            if t.elapsed() < Duration::from_millis(180) {
                return false;
            }
        }
        self.toggle_global_mode();
        true
    }

    pub fn snapshot(&self) -> UiSnapshot {
        let candidates = self
            .sessions
            .get(&self.active_session)
            .and_then(|s| s.candidate_view());
        UiSnapshot {
            candidates,
            caret: self.caret,
            is_chinese: self.global_is_chinese,
            scheme: self.config.scheme,
            skin: self.config.skin,
        }
    }

    pub fn handle_request(&mut self, req: Request) -> (Response, Option<ServerEvent>) {
        match req {
            Request::Ping => (Response::Pong, None),
            Request::QueryStatus => (
                Response::Status {
                    is_chinese: self.global_is_chinese,
                    scheme_id: self.config.scheme.to_id(),
                },
                None,
            ),
            Request::Shutdown => {
                save_context(&mut self.context);
                (Response::Ack, Some(ServerEvent::Shutdown))
            }
            Request::UpdateCaret {
                session_id,
                x,
                y,
                width,
                height,
            } => {
                self.active_session = session_id;
                self.caret = (x, y, width, height);
                let has_cand = self
                    .sessions
                    .get(&session_id)
                    .is_some_and(|s| s.is_composing());
                (
                    Response::Ack,
                    if has_cand {
                        Some(ServerEvent::UiChanged)
                    } else {
                        None
                    },
                )
            }
            Request::FocusChange {
                session_id,
                focused,
            } => {
                if focused {
                    self.active_session = session_id;
                    self.has_active_focus = true;
                } else if self.active_session == session_id {
                    self.has_active_focus = false;
                }
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                if sess.phrases.user_is_empty() {
                    sess.phrases = self.phrases.clone();
                }
                sess.is_chinese = global_cn;
                let state = sess.on_focus_change(focused);
                (Response::State(state), Some(ServerEvent::UiChanged))
            }
            Request::ToggleMode { session_id } => {
                self.active_session = session_id;
                self.has_active_focus = true;
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                if sess.phrases.user_is_empty() {
                    sess.phrases = self.phrases.clone();
                }
                sess.is_chinese = global_cn;

                let already_toggled = self
                    .last_toggle_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180));
                if already_toggled {
                    let resp = KeyResponse {
                        eaten: false,
                        preedit: sess.current_preedit(),
                        commit_text: None,
                        is_chinese: self.global_is_chinese,
                        show_candidates: sess.is_composing(),
                    };
                    return (Response::State(resp), None);
                }

                self.last_toggle_at = Some(Instant::now());
                let state = sess.toggle_mode();
                self.global_is_chinese = state.is_chinese;
                for s in self.sessions.values_mut() {
                    s.is_chinese = self.global_is_chinese;
                }
                (Response::State(state), Some(ServerEvent::UiChanged))
            }
            Request::KeyEvent {
                session_id,
                vk,
                ch,
                modifiers,
                is_down,
                is_test,
            } => {
                if !is_down {
                    return (
                        Response::State(KeyResponse {
                            eaten: false,
                            preedit: String::new(),
                            commit_text: None,
                            is_chinese: self.global_is_chinese,
                            show_candidates: false,
                        }),
                        None,
                    );
                }
                self.active_session = session_id;
                self.has_active_focus = true;
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let scheme = self.config.scheme;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                if sess.phrases.user_is_empty() {
                    sess.phrases = self.phrases.clone();
                }
                sess.is_chinese = global_cn;
                crate::localtime::refresh_time_phrases(&mut sess.phrases);

                if is_test {
                    let eaten = sess.test_key(vk, ch, modifiers);
                    let resp = KeyResponse {
                        eaten,
                        preedit: sess.current_preedit(),
                        commit_text: None,
                        is_chinese: sess.is_chinese,
                        show_candidates: sess.is_composing(),
                    };
                    (Response::State(resp), None)
                } else {
                    let state = sess.handle_key_with_context(
                        vk,
                        ch,
                        modifiers,
                        scheme,
                        &self.dict,
                        &mut self.user_dict,
                        &self.context,
                    );
                    if let Some(text) = &state.commit_text {
                        self.context.observe(text);
                        self.pending_context_commits += 1;
                        if self.pending_context_commits >= 8 {
                            save_context(&mut self.context);
                            self.pending_context_commits = 0;
                        }
                    }
                    (Response::State(state), Some(ServerEvent::UiChanged))
                }
            }
        }
    }
}
