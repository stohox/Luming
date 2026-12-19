//! Local date/time quick phrases (`rq` / `sj` / `xq`).
//! The engine stays OS-free; the server injects already-formatted candidates.

use ime_engine::PhraseBook;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub fn refresh_time_phrases(book: &mut PhraseBook) {
    let t = unsafe { GetLocalTime() };
    let (y, mo, d) = (t.wYear, t.wMonth, t.wDay);
    let (h, mi, s) = (t.wHour, t.wMinute, t.wSecond);
    book.set_dynamic(
        "rq",
        vec![
            format!("{y:04}-{mo:02}-{d:02}"),
            format!("{y}年{mo}月{d}日"),
            format!("{y:04}/{mo:02}/{d:02}"),
        ],
    );
    book.set_dynamic(
        "sj",
        vec![
            format!("{h:02}:{mi:02}"),
            format!("{h:02}:{mi:02}:{s:02}"),
            format!("{h}时{mi}分"),
        ],
    );
    const FULL: [&str; 7] = ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"];
    const SHORT: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    let w = (t.wDayOfWeek as usize).min(6);
    book.set_dynamic("xq", vec![FULL[w].to_string(), SHORT[w].to_string()]);
}
