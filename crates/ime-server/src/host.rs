//! Thread-safe host wrapping Dictionary, UserDict, Config, and per-client Sessions.

use std::collections::HashMap;

use ime_engine::{CandidateView, Dictionary, InputScheme, Session, UserDict};
use ime_protocol::{KeyResponse, Request, Response};

use crate::config::{find_base_dict, user_dict_path, Config};

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub candidates: Option<CandidateView>,
    pub caret: (i32, i32, i32, i32),
    pub is_chinese: bool,
    pub scheme: InputScheme,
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
    pub global_is_chinese: bool,
    sessions: HashMap<u64, Session>,
    active_session: u64,
    caret: (i32, i32, i32, i32),
}

impl EngineHost {
    pub fn new() -> Self {
        let config = Config::load_or_create();
        let dict = find_base_dict()
            .and_then(|p| Dictionary::load_file(&p).ok())
            .unwrap_or_else(Dictionary::built_in_fallback);
        let user_dict = UserDict::load_or_create(user_dict_path());
        let global_is_chinese = config.default_chinese;

        Self {
            config,
            dict,
            user_dict,
            global_is_chinese,
            sessions: HashMap::new(),
            active_session: 0,
            caret: (300, 300, 2, 24),
        }
    }

    pub fn reload_config(&mut self) {
        self.config = Config::load_or_create();
        for sess in self.sessions.values_mut() {
            sess.page_size = self.config.page_size;
        }
    }

    pub fn set_scheme(&mut self, scheme: InputScheme) {
        self.config.scheme = scheme;
        let _ = self.config.save();
        for sess in self.sessions.values_mut() {
            sess.clear_composition();
        }
    }

    pub fn toggle_global_mode(&mut self) {
        self.global_is_chinese = !self.global_is_chinese;
        for sess in self.sessions.values_mut() {
            sess.is_chinese = self.global_is_chinese;
            if !self.global_is_chinese {
                sess.clear_composition();
            }
        }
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
            Request::Shutdown => (Response::Ack, Some(ServerEvent::Shutdown)),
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
                }
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                sess.is_chinese = global_cn;
                let state = sess.on_focus_change(focused);
                (Response::State(state), Some(ServerEvent::UiChanged))
            }
            Request::ToggleMode { session_id } => {
                self.active_session = session_id;
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                sess.is_chinese = global_cn;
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
                let page_size = self.config.page_size;
                let global_cn = self.global_is_chinese;
                let scheme = self.config.scheme;
                let sess = self
                    .sessions
                    .entry(session_id)
                    .or_insert_with(|| Session::new(global_cn, page_size));
                sess.is_chinese = global_cn;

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
                    let state =
                        sess.handle_key(vk, ch, modifiers, scheme, &self.dict, &mut self.user_dict);
                    (Response::State(state), Some(ServerEvent::UiChanged))
                }
            }
        }
    }
}
