//! Unique COM CLSID and TSF Language Profile GUIDs for 鹿鸣 Luming.

use windows::core::GUID;

/// COM CLSID for Luming Text Input Processor: `{9E4A2C71-6B3D-4F82-A1C5-7D28E9B34F01}`
pub const CLSID_LUMING_IME: GUID = GUID::from_u128(0x9e4a2c71_6b3d_4f82_a1c5_7d28e9b34f01);

/// TSF Language Profile GUID: `{9E4A2C71-6B3D-4F82-A1C5-7D28E9B34F02}`
pub const GUID_PROFILE_LUMING_IME: GUID = GUID::from_u128(0x9e4a2c71_6b3d_4f82_a1c5_7d28e9b34f02);

/// Simplified Chinese (PRC) LANGID (`zh-CN`).
pub const LANGID_ZH_CN: u16 = 0x0804;

pub const CLSID_STR: &str = "{9E4A2C71-6B3D-4F82-A1C5-7D28E9B34F01}";
pub const PROFILE_STR: &str = "{9E4A2C71-6B3D-4F82-A1C5-7D28E9B34F02}";
pub const DISPLAY_NAME: &str = "鹿鸣 Luming";
