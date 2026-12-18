//! Minimal zero-dependency binary IPC protocol between `luming_tsf.dll` and `Luming.exe`.

use std::io::{self, Read, Write};

pub const PIPE_NAME: &str = r"\\.\pipe\LumingImePipe";
pub const MAX_FRAME_SIZE: usize = 256 * 1024;

pub const MOD_SHIFT: u8 = 1 << 0;
pub const MOD_CTRL: u8 = 1 << 1;
pub const MOD_ALT: u8 = 1 << 2;
pub const MOD_CAPS: u8 = 1 << 3;

pub const SCHEME_FULL_PINYIN: u8 = 0;
pub const SCHEME_DOUBLE_XIAOHE: u8 = 1;
pub const SCHEME_DOUBLE_ZIRANMA: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Ping,
    KeyEvent {
        session_id: u64,
        vk: u16,
        ch: u32,
        modifiers: u8,
        is_down: bool,
        is_test: bool,
    },
    ToggleMode {
        session_id: u64,
    },
    FocusChange {
        session_id: u64,
        focused: bool,
    },
    UpdateCaret {
        session_id: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    QueryStatus,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyResponse {
    pub eaten: bool,
    pub preedit: String,
    pub commit_text: Option<String>,
    pub is_chinese: bool,
    pub show_candidates: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Pong,
    Ack,
    State(KeyResponse),
    Status { is_chinese: bool, scheme_id: u8 },
}

// ---- Low-level wire helpers ----

fn put_u8(buf: &mut Vec<u8>, v: u8) {
    buf.push(v);
}

fn put_bool(buf: &mut Vec<u8>, v: bool) {
    buf.push(if v { 1 } else { 0 });
}

fn put_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    put_u32(buf, bytes.len() as u32);
    buf.extend_from_slice(bytes);
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated ipc frame",
            ));
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn get_u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn get_bool(&mut self) -> io::Result<bool> {
        Ok(self.get_u8()? != 0)
    }

    fn get_u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn get_u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn get_i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn get_u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn get_str(&mut self) -> io::Result<String> {
        let len = self.get_u32()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf8 in ipc frame"))
    }
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(48);
        match self {
            Request::Ping => put_u8(&mut buf, 1),
            Request::KeyEvent {
                session_id,
                vk,
                ch,
                modifiers,
                is_down,
                is_test,
            } => {
                put_u8(&mut buf, 2);
                put_u64(&mut buf, *session_id);
                put_u16(&mut buf, *vk);
                put_u32(&mut buf, *ch);
                put_u8(&mut buf, *modifiers);
                put_bool(&mut buf, *is_down);
                put_bool(&mut buf, *is_test);
            }
            Request::ToggleMode { session_id } => {
                put_u8(&mut buf, 3);
                put_u64(&mut buf, *session_id);
            }
            Request::FocusChange {
                session_id,
                focused,
            } => {
                put_u8(&mut buf, 4);
                put_u64(&mut buf, *session_id);
                put_bool(&mut buf, *focused);
            }
            Request::UpdateCaret {
                session_id,
                x,
                y,
                width,
                height,
            } => {
                put_u8(&mut buf, 5);
                put_u64(&mut buf, *session_id);
                put_i32(&mut buf, *x);
                put_i32(&mut buf, *y);
                put_i32(&mut buf, *width);
                put_i32(&mut buf, *height);
            }
            Request::QueryStatus => put_u8(&mut buf, 6),
            Request::Shutdown => put_u8(&mut buf, 7),
        }
        buf
    }

    pub fn decode(data: &[u8]) -> io::Result<Self> {
        let mut r = Reader::new(data);
        match r.get_u8()? {
            1 => Ok(Request::Ping),
            2 => Ok(Request::KeyEvent {
                session_id: r.get_u64()?,
                vk: r.get_u16()?,
                ch: r.get_u32()?,
                modifiers: r.get_u8()?,
                is_down: r.get_bool()?,
                is_test: r.get_bool()?,
            }),
            3 => Ok(Request::ToggleMode {
                session_id: r.get_u64()?,
            }),
            4 => Ok(Request::FocusChange {
                session_id: r.get_u64()?,
                focused: r.get_bool()?,
            }),
            5 => Ok(Request::UpdateCaret {
                session_id: r.get_u64()?,
                x: r.get_i32()?,
                y: r.get_i32()?,
                width: r.get_i32()?,
                height: r.get_i32()?,
            }),
            6 => Ok(Request::QueryStatus),
            7 => Ok(Request::Shutdown),
            tag => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown request tag {tag}"),
            )),
        }
    }
}

impl Response {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(64);
        match self {
            Response::Pong => put_u8(&mut buf, 1),
            Response::Ack => put_u8(&mut buf, 2),
            Response::State(s) => {
                put_u8(&mut buf, 3);
                put_bool(&mut buf, s.eaten);
                put_str(&mut buf, &s.preedit);
                match &s.commit_text {
                    Some(text) => {
                        put_bool(&mut buf, true);
                        put_str(&mut buf, text);
                    }
                    None => put_bool(&mut buf, false),
                }
                put_bool(&mut buf, s.is_chinese);
                put_bool(&mut buf, s.show_candidates);
            }
            Response::Status {
                is_chinese,
                scheme_id,
            } => {
                put_u8(&mut buf, 4);
                put_bool(&mut buf, *is_chinese);
                put_u8(&mut buf, *scheme_id);
            }
        }
        buf
    }

    pub fn decode(data: &[u8]) -> io::Result<Self> {
        let mut r = Reader::new(data);
        match r.get_u8()? {
            1 => Ok(Response::Pong),
            2 => Ok(Response::Ack),
            3 => {
                let eaten = r.get_bool()?;
                let preedit = r.get_str()?;
                let has_commit = r.get_bool()?;
                let commit_text = if has_commit {
                    Some(r.get_str()?)
                } else {
                    None
                };
                let is_chinese = r.get_bool()?;
                let show_candidates = r.get_bool()?;
                Ok(Response::State(KeyResponse {
                    eaten,
                    preedit,
                    commit_text,
                    is_chinese,
                    show_candidates,
                }))
            }
            4 => Ok(Response::Status {
                is_chinese: r.get_bool()?,
                scheme_id: r.get_u8()?,
            }),
            tag => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown response tag {tag}"),
            )),
        }
    }
}

pub fn write_frame<W: Write>(w: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ipc frame too large",
        ));
    }
    w.write_all(&(payload.len() as u32).to_le_bytes())?;
    w.write_all(payload)?;
    w.flush()
}

pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ipc frame exceeds limit",
        ));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_requests() {
        let cases = vec![
            Request::Ping,
            Request::KeyEvent {
                session_id: 42,
                vk: 0x41,
                ch: 'a' as u32,
                modifiers: MOD_SHIFT,
                is_down: true,
                is_test: false,
            },
            Request::ToggleMode { session_id: 99 },
            Request::FocusChange {
                session_id: 7,
                focused: false,
            },
            Request::UpdateCaret {
                session_id: 7,
                x: 100,
                y: 250,
                width: 2,
                height: 24,
            },
            Request::QueryStatus,
            Request::Shutdown,
        ];
        for req in cases {
            let enc = req.encode();
            let dec = Request::decode(&enc).unwrap();
            assert_eq!(req, dec);
        }
    }

    #[test]
    fn roundtrip_responses() {
        let cases = vec![
            Response::Pong,
            Response::Ack,
            Response::State(KeyResponse {
                eaten: true,
                preedit: "ni'hao".into(),
                commit_text: Some("你好".into()),
                is_chinese: true,
                show_candidates: false,
            }),
            Response::Status {
                is_chinese: false,
                scheme_id: SCHEME_DOUBLE_XIAOHE,
            },
        ];
        for resp in cases {
            let mut buf = Vec::new();
            write_frame(&mut buf, &resp.encode()).unwrap();
            let raw = read_frame(&mut buf.as_slice()).unwrap();
            assert_eq!(resp, Response::decode(&raw).unwrap());
        }
    }
}
