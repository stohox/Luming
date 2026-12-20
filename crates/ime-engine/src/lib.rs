//! Pure-Rust, zero-OS-dependency Pinyin input engine for 鹿鸣 Luming.

pub mod calc;
pub mod decoder;
pub mod dict;
pub mod en_dict;
pub mod phrases;
pub mod pinyin_tone;
pub mod scheme;
pub mod session;
pub mod syllable;
pub mod user_dict;

pub use decoder::{decode, Candidate, DecodeResult};
pub use dict::{compile_dictionary_bytes, Dictionary};
pub use phrases::PhraseBook;
pub use scheme::InputScheme;
pub use session::{CandidateView, Session};
pub use user_dict::UserDict;
