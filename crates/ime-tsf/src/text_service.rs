//! Core TSF Text Input Processor (`ITfTextInputProcessorEx`, `ITfKeyEventSink`,
//! `ITfThreadMgrEventSink`, `ITfCompositionSink`) and EditSession implementation.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use ime_protocol::{KeyResponse, Request, Response, MOD_ALT, MOD_CAPS, MOD_CTRL, MOD_SHIFT};
use windows::core::{implement, Interface, Result};
use windows::Win32::Foundation::{BOOL, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardState, MapVirtualKeyW, ToUnicode, MAPVK_VK_TO_VSC, VK_CAPITAL,
    VK_CONTROL, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext,
    ITfContextComposition, ITfDocumentMgr, ITfEditSession, ITfEditSession_Impl,
    ITfInsertAtSelection, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfRange,
    ITfSource, ITfTextInputProcessor, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl,
    ITfTextInputProcessor_Impl, ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl,
    INSERT_TEXT_AT_SELECTION_FLAGS, TF_AE_NONE, TF_ES_ASYNCDONTCARE, TF_ES_READWRITE, TF_ES_SYNC,
    TF_IAS_QUERYONLY, TF_INVALID_COOKIE, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO};

use crate::pipe_client::PipeClient;
use crate::{dec_object_count, inc_object_count};

static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

fn new_session_id() -> u64 {
    let pid = unsafe { GetCurrentProcessId() } as u64;
    let seq = NEXT_SESSION_SEQ.fetch_add(1, Ordering::Relaxed) & 0xFFFF_FFFF;
    (pid << 32) | seq
}

fn is_shift_vk(vk: u16) -> bool {
    vk == VK_SHIFT.0 || vk == VK_LSHIFT.0 || vk == VK_RSHIFT.0
}

fn current_modifiers() -> u8 {
    let mut mods = 0u8;
    unsafe {
        if (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 {
            mods |= MOD_SHIFT;
        }
        if (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 {
            mods |= MOD_CTRL;
        }
        if (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 {
            mods |= MOD_ALT;
        }
        if (GetKeyState(VK_CAPITAL.0 as i32) as u16 & 0x0001) != 0 {
            mods |= MOD_CAPS;
        }
    }
    mods
}

fn vk_to_char(vk: u16, lparam: LPARAM) -> u32 {
    let mut kb_state = [0u8; 256];
    unsafe {
        if GetKeyboardState(&mut kb_state).is_err() {
            return 0;
        }
        // Clear Ctrl/Alt bits? No, let ToUnicode see actual Shift/Caps state.
        let mut scancode = ((lparam.0 as u32) >> 16) & 0xFF;
        if scancode == 0 {
            scancode = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC);
        }
        let mut buf = [0u16; 8];
        // Flag 0x4 (Win10 1607+) avoids mutating dead-key keyboard buffer state.
        let n = ToUnicode(vk as u32, scancode, Some(&kb_state), &mut buf, 0x4);
        if n == 1 {
            buf[0] as u32
        } else {
            0
        }
    }
}

struct InnerState {
    thread_mgr: Option<ITfThreadMgr>,
    client_id: u32,
    thread_mgr_cookie: u32,
    composition: Option<ITfComposition>,
    shift_pending: bool,
    session_id: u64,
    pipe: PipeClient,
}

#[implement(
    ITfTextInputProcessorEx,
    ITfTextInputProcessor,
    ITfThreadMgrEventSink,
    ITfKeyEventSink,
    ITfCompositionSink
)]
pub struct LumingTextService {
    inner: Rc<RefCell<InnerState>>,
}

impl LumingTextService {
    pub fn new() -> Self {
        inc_object_count();
        Self {
            inner: Rc::new(RefCell::new(InnerState {
                thread_mgr: None,
                client_id: 0,
                thread_mgr_cookie: TF_INVALID_COOKIE,
                composition: None,
                shift_pending: false,
                session_id: new_session_id(),
                pipe: PipeClient::new(),
            })),
        }
    }
}

impl LumingTextService_Impl {
    fn apply_response(&self, context: &ITfContext, resp: KeyResponse) {
        let client_id = self.inner.borrow().client_id;
        let sink: ITfCompositionSink = match unsafe { self.cast() } {
            Ok(s) => s,
            Err(_) => return,
        };
        let session: ITfEditSession = ApplyEditSession {
            context: context.clone(),
            inner: Rc::clone(&self.inner),
            sink,
            resp,
        }
        .into();

        unsafe {
            let _ = context.RequestEditSession(
                client_id,
                &session,
                TF_ES_SYNC | TF_ES_READWRITE,
            );
        }
    }

    fn get_focused_context(&self) -> Option<ITfContext> {
        let tm = self.inner.borrow().thread_mgr.clone()?;
        unsafe {
            let doc = tm.GetFocus().ok()?;
            doc.GetTop().ok()
        }
    }
}

impl Drop for LumingTextService {
    fn drop(&mut self) {
        dec_object_count();
    }
}

impl ITfTextInputProcessor_Impl for LumingTextService_Impl {
    fn Activate(&self, ptim: Option<&ITfThreadMgr>, tid: u32) -> Result<()> {
        self.ActivateEx(ptim, tid, 0)
    }

    fn Deactivate(&self) -> Result<()> {
        let (tm, tid, cookie, session_id) = {
            let mut st = self.inner.borrow_mut();
            st.composition = None;
            let tm = st.thread_mgr.take();
            let tid = st.client_id;
            let cookie = st.thread_mgr_cookie;
            st.thread_mgr_cookie = TF_INVALID_COOKIE;
            st.client_id = 0;
            (tm, tid, cookie, st.session_id)
        };

        if let Some(tm) = tm {
            unsafe {
                if let Ok(ks) = tm.cast::<ITfKeystrokeMgr>() {
                    let _ = ks.UnadviseKeyEventSink(tid);
                }
                if cookie != TF_INVALID_COOKIE {
                    if let Ok(src) = tm.cast::<ITfSource>() {
                        let _ = src.UnadviseSink(cookie);
                    }
                }
            }
        }

        let _ = self.inner.borrow_mut().pipe.send(&Request::FocusChange {
            session_id,
            focused: false,
        });
        Ok(())
    }
}

impl ITfTextInputProcessorEx_Impl for LumingTextService_Impl {
    fn ActivateEx(&self, ptim: Option<&ITfThreadMgr>, tid: u32, _dwflags: u32) -> Result<()> {
        let Some(tm) = ptim else {
            return Ok(());
        };
        {
            let mut st = self.inner.borrow_mut();
            st.thread_mgr = Some(tm.clone());
            st.client_id = tid;
        }

        unsafe {
            if let Ok(src) = tm.cast::<ITfSource>() {
                let sink: ITfThreadMgrEventSink = self.cast()?;
                if let Ok(cookie) = src.AdviseSink(&ITfThreadMgrEventSink::IID, &sink) {
                    self.inner.borrow_mut().thread_mgr_cookie = cookie;
                }
            }
            if let Ok(ks) = tm.cast::<ITfKeystrokeMgr>() {
                let key_sink: ITfKeyEventSink = self.cast()?;
                let _ = ks.AdviseKeyEventSink(tid, &key_sink, true);
            }
        }
        let session_id = self.inner.borrow().session_id;
        let _ = self.inner.borrow_mut().pipe.send(&Request::FocusChange {
            session_id,
            focused: true,
        });
        Ok(())
    }
}

impl ITfThreadMgrEventSink_Impl for LumingTextService_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Option<&ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, _pdim: Option<&ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnSetFocus(
        &self,
        pdimfocus: Option<&ITfDocumentMgr>,
        _pdimprevfocus: Option<&ITfDocumentMgr>,
    ) -> Result<()> {
        let focused = pdimfocus.is_some();
        let session_id = self.inner.borrow().session_id;
        if !focused {
            self.inner.borrow_mut().shift_pending = false;
            self.inner.borrow_mut().composition = None;
        }
        let _ = self.inner.borrow_mut().pipe.send(&Request::FocusChange {
            session_id,
            focused,
        });
        Ok(())
    }

    fn OnPushContext(&self, _pic: Option<&ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, _pic: Option<&ITfContext>) -> Result<()> {
        Ok(())
    }
}

impl ITfKeyEventSink_Impl for LumingTextService_Impl {
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        let session_id = self.inner.borrow().session_id;
        if !fforeground.as_bool() {
            self.inner.borrow_mut().shift_pending = false;
            let _ = self.inner.borrow_mut().pipe.send(&Request::FocusChange {
                session_id,
                focused: false,
            });
        }
        Ok(())
    }

    fn OnTestKeyDown(
        &self,
        _pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        let vk = (wparam.0 & 0xFFFF) as u16;
        let mods = current_modifiers();

        if is_shift_vk(vk) {
            let win_down = unsafe {
                ((GetKeyState(VK_LWIN.0 as i32) as u16) & 0x8000) != 0
                    || ((GetKeyState(VK_RWIN.0 as i32) as u16) & 0x8000) != 0
            };
            let is_repeat = (lparam.0 & (1 << 30)) != 0;
            if (mods & (MOD_CTRL | MOD_ALT)) == 0 && !win_down {
                if !is_repeat {
                    self.inner.borrow_mut().shift_pending = true;
                }
            } else {
                self.inner.borrow_mut().shift_pending = false;
            }
            return Ok(BOOL(0));
        }

        // Ctrl+Space backup toggle hotkey
        if vk == VK_SPACE.0 && (mods & MOD_CTRL) != 0 && (mods & MOD_ALT) == 0 {
            self.inner.borrow_mut().shift_pending = false;
            return Ok(BOOL(1));
        }

        // Any non-shift key cancels pending Shift tap.
        self.inner.borrow_mut().shift_pending = false;

        let ch = vk_to_char(vk, lparam);
        let session_id = self.inner.borrow().session_id;
        let resp = self.inner.borrow_mut().pipe.send(&Request::KeyEvent {
            session_id,
            vk,
            ch,
            modifiers: mods,
            is_down: true,
            is_test: true,
        });

        let eaten = matches!(resp, Some(Response::State(s)) if s.eaten);
        Ok(BOOL(if eaten { 1 } else { 0 }))
    }

    fn OnTestKeyUp(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        let vk = (wparam.0 & 0xFFFF) as u16;
        if is_shift_vk(vk) {
            let pending = {
                let mut st = self.inner.borrow_mut();
                let p = st.shift_pending;
                st.shift_pending = false;
                p
            };
            if pending {
                let session_id = self.inner.borrow().session_id;
                let resp = self
                    .inner
                    .borrow_mut()
                    .pipe
                    .send(&Request::ToggleMode { session_id });
                if let Some(Response::State(state)) = resp {
                    if state.commit_text.is_some() || !state.preedit.is_empty() {
                        if let Some(ctx) = pic.cloned().or_else(|| self.get_focused_context()) {
                            self.apply_response(&ctx, state);
                        }
                    }
                }
            }
        }
        Ok(BOOL(0))
    }

    fn OnKeyDown(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        let Some(context) = pic else {
            return Ok(BOOL(0));
        };
        let vk = (wparam.0 & 0xFFFF) as u16;
        if is_shift_vk(vk) {
            return Ok(BOOL(0));
        }
        self.inner.borrow_mut().shift_pending = false;

        let mods = current_modifiers();
        if vk == VK_SPACE.0 && (mods & MOD_CTRL) != 0 && (mods & MOD_ALT) == 0 {
            let session_id = self.inner.borrow().session_id;
            let resp = self
                .inner
                .borrow_mut()
                .pipe
                .send(&Request::ToggleMode { session_id });
            if let Some(Response::State(state)) = resp {
                if state.commit_text.is_some() || !state.preedit.is_empty() {
                    self.apply_response(context, state);
                }
            }
            return Ok(BOOL(1));
        }
        let ch = vk_to_char(vk, lparam);
        let session_id = self.inner.borrow().session_id;

        let resp = self.inner.borrow_mut().pipe.send(&Request::KeyEvent {
            session_id,
            vk,
            ch,
            modifiers: mods,
            is_down: true,
            is_test: false,
        });

        let Some(Response::State(state)) = resp else {
            return Ok(BOOL(0));
        };
        let eaten = state.eaten;
        if eaten {
            self.apply_response(context, state);
        }
        Ok(BOOL(if eaten { 1 } else { 0 }))
    }

    fn OnKeyUp(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        let vk = (wparam.0 & 0xFFFF) as u16;
        if is_shift_vk(vk) {
            let pending = {
                let mut st = self.inner.borrow_mut();
                let p = st.shift_pending;
                st.shift_pending = false;
                p
            };
            if pending {
                let session_id = self.inner.borrow().session_id;
                let resp = self
                    .inner
                    .borrow_mut()
                    .pipe
                    .send(&Request::ToggleMode { session_id });
                if let Some(Response::State(state)) = resp {
                    if state.commit_text.is_some() || !state.preedit.is_empty() {
                        if let Some(ctx) = pic.cloned().or_else(|| self.get_focused_context()) {
                            self.apply_response(&ctx, state);
                        }
                    }
                }
            }
        }
        Ok(BOOL(0))
    }

    fn OnPreservedKey(
        &self,
        _pic: Option<&ITfContext>,
        _rguid: *const windows::core::GUID,
    ) -> Result<BOOL> {
        Ok(BOOL(0))
    }
}

impl ITfCompositionSink_Impl for LumingTextService_Impl {
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        _pcomposition: Option<&ITfComposition>,
    ) -> Result<()> {
        let session_id = self.inner.borrow().session_id;
        self.inner.borrow_mut().composition = None;
        let _ = self.inner.borrow_mut().pipe.send(&Request::FocusChange {
            session_id,
            focused: false,
        });
        Ok(())
    }
}

#[implement(ITfEditSession)]
struct ApplyEditSession {
    context: ITfContext,
    inner: Rc<RefCell<InnerState>>,
    sink: ITfCompositionSink,
    resp: KeyResponse,
}

impl ITfEditSession_Impl for ApplyEditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        unsafe {
            // 1. Handle commit_text (if any)
            if let Some(ref commit) = self.resp.commit_text {
                let wide: Vec<u16> = commit.encode_utf16().collect();
                let existing = self.inner.borrow_mut().composition.take();
                if let Some(comp) = existing {
                    if let Ok(range) = comp.GetRange() {
                        let _ = range.SetText(ec, 0, &wide);
                        collapse_selection_to_end(&self.context, ec, &range);
                    }
                    let _ = comp.EndComposition(ec);
                } else {
                    insert_text_at_selection(&self.context, ec, &wide);
                }
            }

            // 2. Handle active preedit string
            if !self.resp.preedit.is_empty() {
                let wide: Vec<u16> = self.resp.preedit.encode_utf16().collect();
                let has_comp = self.inner.borrow().composition.is_some();
                if !has_comp {
                    if let Some(range) = query_insertion_range(&self.context, ec) {
                        if let Ok(ctx_comp) = self.context.cast::<ITfContextComposition>() {
                            if let Ok(comp) = ctx_comp.StartComposition(ec, &range, &self.sink) {
                                self.inner.borrow_mut().composition = Some(comp);
                            }
                        }
                    }
                }
                let comp_opt = self.inner.borrow().composition.clone();
                if let Some(comp) = comp_opt {
                    if let Ok(range) = comp.GetRange() {
                        let _ = range.SetText(ec, 0, &wide);
                        collapse_selection_to_end(&self.context, ec, &range);
                        self.report_caret_rect(ec, &range);
                    }
                }
            } else if self.resp.commit_text.is_none() {
                // Composition cleared (Esc / Backspace to empty)
                if let Some(comp) = self.inner.borrow_mut().composition.take() {
                    if let Ok(range) = comp.GetRange() {
                        let _ = range.SetText(ec, 0, &[]);
                        collapse_selection_to_end(&self.context, ec, &range);
                    }
                    let _ = comp.EndComposition(ec);
                }
            }
        }
        Ok(())
    }
}

impl ApplyEditSession {
    unsafe fn report_caret_rect(&self, ec: u32, range: &ITfRange) {
        let mut rect = RECT::default();
        let mut got_rect = false;

        if let Ok(view) = self.context.GetActiveView() {
            let mut clipped = BOOL(0);
            if view.GetTextExt(ec, range, &mut rect, &mut clipped).is_ok()
                && (rect.left != 0 || rect.top != 0 || rect.right != 0 || rect.bottom != 0)
            {
                got_rect = true;
            }
        }

        if !got_rect {
            let mut gti = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(0, &mut gti).is_ok() && !gti.hwndCaret.is_invalid() {
                let mut pt = POINT {
                    x: gti.rcCaret.left,
                    y: gti.rcCaret.top,
                };
                if ClientToScreen(gti.hwndCaret, &mut pt).as_bool() {
                    rect = RECT {
                        left: pt.x,
                        top: pt.y,
                        right: pt.x + (gti.rcCaret.right - gti.rcCaret.left).max(2),
                        bottom: pt.y + (gti.rcCaret.bottom - gti.rcCaret.top).max(20),
                    };
                    got_rect = true;
                }
            }
        }

        if got_rect {
            let session_id = self.inner.borrow().session_id;
            let _ = self.inner.borrow_mut().pipe.send(&Request::UpdateCaret {
                session_id,
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left).max(2),
                height: (rect.bottom - rect.top).max(18),
            });
        }
    }
}

unsafe fn query_insertion_range(context: &ITfContext, ec: u32) -> Option<ITfRange> {
    if let Ok(ins) = context.cast::<ITfInsertAtSelection>() {
        if let Ok(range) = ins.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &[]) {
            return Some(range);
        }
    }
    let mut sel = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    if context
        .GetSelection(ec, u32::MAX, &mut sel, &mut fetched)
        .is_ok()
        && fetched > 0
    {
        return std::mem::ManuallyDrop::take(&mut sel[0].range);
    }
    None
}

unsafe fn insert_text_at_selection(context: &ITfContext, ec: u32, wide: &[u16]) {
    if let Ok(ins) = context.cast::<ITfInsertAtSelection>() {
        if let Ok(range) = ins.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), wide) {
            collapse_selection_to_end(context, ec, &range);
            return;
        }
    }
    if let Some(range) = query_insertion_range(context, ec) {
        let _ = range.SetText(ec, 0, wide);
        collapse_selection_to_end(context, ec, &range);
    }
}

unsafe fn collapse_selection_to_end(context: &ITfContext, ec: u32, range: &ITfRange) {
    if let Ok(cloned) = range.Clone() {
        let _ = cloned.Collapse(ec, windows::Win32::UI::TextServices::TF_ANCHOR_END);
        let sel = [TF_SELECTION {
            range: std::mem::ManuallyDrop::new(Some(cloned)),
            style: TF_SELECTIONSTYLE {
                ase: TF_AE_NONE,
                fInterimChar: BOOL(0),
            },
        }];
        let _ = context.SetSelection(ec, &sel);
        // Clean up ManuallyDrop after SetSelection copies the ref
        let mut sel = sel;
        std::mem::ManuallyDrop::drop(&mut sel[0].range);
    }
}

#[allow(dead_code)]
fn _keep_flag_ref() {
    let _ = TF_ES_ASYNCDONTCARE;
}
