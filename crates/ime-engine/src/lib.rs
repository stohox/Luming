//! Pure-Rust, zero-OS-dependency Pinyin input engine for 鹿鸣 Luming.

pub mod calc;
pub mod context;
pub mod decoder;
pub mod dict;
pub mod en_dict;
pub mod phrases;
pub mod pinyin_tone;
pub mod scheme;
pub mod session;
pub mod symbol_dict;
pub mod syllable;
pub mod user_dict;

pub use context::ContextModel;
pub use decoder::{decode, decode_with_config, decode_with_context, Candidate, DecodeConfig, DecodeResult};
pub use dict::{compile_dictionary_bytes, Dictionary};
pub use phrases::PhraseBook;
pub use scheme::InputScheme;
pub use session::{CandidateView, Session};
pub use user_dict::UserDict;
