//! User-initiated, on-demand update checker via Windows native WinHTTP.
//!
//! - Zero background traffic: NEVER called automatically on startup or while typing.
//! - Only runs when the user explicitly clicks "检查更新…" in the tray menu.
//! - Uses `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` to respect Windows system proxy settings.
//! - Zero external HTTP/TLS/JSON crate dependencies.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    SW_SHOW,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_API_HOST: &str = "api.github.com";
const GITHUB_RELEASE_PATH: &str = "/repos/stohox/Luming/releases/latest";
const GITHUB_RELEASES_URL: &str = "https://github.com/stohox/Luming/releases/latest";
// Fallback channel: the public releases Atom feed is a normal webpage on
// github.com, not the REST API, so it is not subject to the 60 req/h
// unauthenticated quota (shared proxy exit IPs exhaust that quota easily).
const ATOM_HOST: &str = "github.com";
const ATOM_PATH: &str = "/stohox/Luming/releases.atom";
const DOWNLOAD_BASE: &str = "https://github.com/stohox/Luming/releases/download/";

static UPDATE_CHECK_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub setup_download_url: Option<String>,
    pub setup_asset_name: Option<String>,
}

/// Spawn a detached thread to check GitHub Releases and interact with the user via native dialogs.
pub fn spawn_manual_update_check() {
    if UPDATE_CHECK_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        run_update_check_flow();
        UPDATE_CHECK_RUNNING.store(false, Ordering::SeqCst);
    });
}

fn run_update_check_flow() {
    let info = match fetch_latest_release() {
        Ok(i) => i,
        Err(err) => {
            show_msg(
                "鹿鸣 Luming - 检查更新",
                &format!(
                    "无法连接到 GitHub 检查更新：\n{err}\n\n请检查网络连接或系统代理设置，也可手动访问：\n{GITHUB_RELEASES_URL}"
                ),
                MB_OK.0 | MB_ICONERROR.0 | MB_SETFOREGROUND.0,
            );
            return;
        }
    };

    if !is_newer_version(CURRENT_VERSION, &info.tag_name) {
        show_msg(
            "鹿鸣 Luming - 检查更新",
            &format!("当前已是最新版本（v{CURRENT_VERSION}），无需更新。"),
            MB_OK.0 | MB_ICONINFORMATION.0 | MB_SETFOREGROUND.0,
        );
        return;
    }

    if let (Some(url), Some(name)) = (&info.setup_download_url, &info.setup_asset_name) {
        let prompt = format!(
            "发现新版本：{}（当前版本：v{}）\n\n是否立即下载新版安装程序 ({}) 并启动覆盖升级？\n（升级过程会完整保留你的个人词库、常用语与皮肤配置）",
            info.tag_name, CURRENT_VERSION, name
        );
        let choice = show_msg(
            "鹿鸣 Luming - 发现新版本",
            &prompt,
            MB_YESNO.0 | MB_ICONINFORMATION.0 | MB_SETFOREGROUND.0,
        );
        if choice == IDYES.0 {
            let dest = std::env::temp_dir().join(name);
            match download_https_to_file(url, &dest) {
                Ok(()) => {
                    open_shell_target(&dest.to_string_lossy());
                }
                Err(err) => {
                    let fallback = show_msg(
                        "鹿鸣 Luming - 下载失败",
                        &format!(
                            "自动下载安装程序失败：{err}\n\n是否在浏览器中打开发布页手动下载？"
                        ),
                        MB_YESNO.0 | MB_ICONERROR.0 | MB_SETFOREGROUND.0,
                    );
                    if fallback == IDYES.0 {
                        open_shell_target(&info.html_url);
                    }
                }
            }
        }
    } else {
        let prompt = format!(
            "发现新版本：{}（当前版本：v{}）\n\n是否在浏览器中打开 GitHub 发布页查看并下载？",
            info.tag_name, CURRENT_VERSION
        );
        let choice = show_msg(
            "鹿鸣 Luming - 发现新版本",
            &prompt,
            MB_YESNO.0 | MB_ICONINFORMATION.0 | MB_SETFOREGROUND.0,
        );
        if choice == IDYES.0 {
            open_shell_target(&info.html_url);
        }
    }
}

fn fetch_latest_release() -> Result<ReleaseInfo, String> {
    match winhttp_get(GITHUB_API_HOST, GITHUB_RELEASE_PATH) {
        Ok((200, bytes)) => {
            let json = String::from_utf8(bytes).map_err(|_| "响应非有效 UTF-8".to_string())?;
            parse_release_json(&json).ok_or_else(|| "未能解析最新版本号信息".to_string())
        }
        Ok((status, bytes)) => {
            // 403/429 on the API is almost always the shared exit-IP quota.
            // The Atom feed is a different endpoint with no such quota.
            if matches!(status, 403 | 429) {
                if let Ok(info) = fetch_latest_from_atom() {
                    return Ok(info);
                }
            }
            Err(http_error_text(status, &bytes))
        }
        Err(err) => {
            // Network-level failure: try the other host before giving up.
            if let Ok(info) = fetch_latest_from_atom() {
                return Ok(info);
            }
            Err(err)
        }
    }
}

fn http_error_text(status: u32, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let message = extract_json_string(&text, "message").unwrap_or_default();
    let mut out = format!("HTTP 状态码 {status}");
    if status == 403 || status == 429 {
        out.push_str("（GitHub 未认证接口配额已用完，常因共享代理出口 IP 所致）");
    }
    if !message.is_empty() {
        let short: String = message.chars().take(200).collect();
        out.push_str(&format!("：{short}"));
    }
    out
}

fn fetch_latest_from_atom() -> Result<ReleaseInfo, String> {
    let (status, bytes) = winhttp_get(ATOM_HOST, ATOM_PATH)?;
    if status != 200 {
        return Err(http_error_text(status, &bytes));
    }
    let xml = String::from_utf8(bytes).map_err(|_| "Atom 响应非有效 UTF-8".to_string())?;
    parse_release_atom(&xml).ok_or_else(|| "未能从 Atom 源解析最新版本".to_string())
}

/// Parse the newest `<entry>` of `https://github.com/<owner>/<repo>/releases.atom`.
/// The feed carries the release tag in its alternate link; the setup asset name
/// follows the repo's stable `Luming-Setup-<tag>-x64.exe` convention.
pub fn parse_release_atom(xml: &str) -> Option<ReleaseInfo> {
    let entry_start = xml.find("<entry")?;
    let entry = &xml[entry_start..];
    let entry = &entry[..entry.find("</entry>").unwrap_or(entry.len())];

    let link_pos = entry.find("<link")?;
    let link = &entry[link_pos..];
    let href = link.split("href=\"").nth(1)?.split('"').next()?;
    let tag = href.rsplit("/tag/").next()?;
    // Guard against malformed / hostile feed content being spliced into a URL.
    if tag.is_empty()
        || tag.len() > 32
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return None;
    }
    if !tag.starts_with('v') || !tag[1..].contains('.') {
        return None;
    }

    let name = format!("Luming-Setup-{tag}-x64.exe");
    Some(ReleaseInfo {
        tag_name: tag.to_string(),
        html_url: href.to_string(),
        setup_asset_name: Some(name.clone()),
        setup_download_url: Some(format!("{DOWNLOAD_BASE}{tag}/{name}")),
    })
}

fn download_https_to_file(url: &str, dest: &PathBuf) -> Result<(), String> {
    let (host, path) = split_https_url(url).ok_or_else(|| format!("无效的下载地址：{url}"))?;
    let bytes = winhttp_get_bytes(&host, &path)?;
    if bytes.len() < 64 * 1024 {
        return Err("下载文件过小，可能已损坏".to_string());
    }
    let mut f = File::create(dest).map_err(|e| format!("无法写入临时文件：{e}"))?;
    f.write_all(&bytes)
        .map_err(|e| format!("写入文件失败：{e}"))?;
    Ok(())
}

fn split_https_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let host = rest[..slash].to_string();
    let path = rest[slash..].to_string();
    if host.is_empty() {
        return None;
    }
    Some((host, path))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn winhttp_get_bytes(host: &str, path: &str) -> Result<Vec<u8>, String> {
    let (status, body) = winhttp_get(host, path)?;
    if status != 200 {
        return Err(http_error_text(status, &body));
    }
    Ok(body)
}

/// Returns the HTTP status together with the body, so callers can decide
/// whether to fall back to another endpoint (and show the server message).
fn winhttp_get(host: &str, path: &str) -> Result<(u32, Vec<u8>), String> {
    unsafe {
        let ua = to_wide_null(&format!("LumingIME/{CURRENT_VERSION}"));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("WinHttpOpen 失败".to_string());
        }

        let result = (|| -> Result<(u32, Vec<u8>), String> {
            let host_w = to_wide_null(host);
            let h_conn = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
            if h_conn.is_null() {
                return Err(format!("无法连接主机 {host}"));
            }
            let conn_res = (|| -> Result<(u32, Vec<u8>), String> {
                let path_w = to_wide_null(path);
                let h_req = WinHttpOpenRequest(
                    h_conn,
                    w!("GET"),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                );
                if h_req.is_null() {
                    return Err("WinHttpOpenRequest 失败".to_string());
                }
                let req_res = (|| -> Result<(u32, Vec<u8>), String> {
                    let headers = to_wide_null("Accept: application/vnd.github+json\r\n");
                    WinHttpSendRequest(
                        h_req,
                        Some(&headers[..headers.len() - 1]),
                        None,
                        0,
                        0,
                        0,
                    )
                    .map_err(|e| format!("发送请求失败 ({e})"))?;

                    WinHttpReceiveResponse(h_req, std::ptr::null_mut())
                        .map_err(|e| format!("接收响应失败 ({e})"))?;

                    let mut status_code: u32 = 0;
                    let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
                    let _ = WinHttpQueryHeaders(
                        h_req,
                        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                        PCWSTR::null(),
                        Some(&mut status_code as *mut u32 as *mut _),
                        &mut status_len,
                        std::ptr::null_mut(),
                    );
                    let mut out = Vec::new();
                    loop {
                        let mut avail: u32 = 0;
                        WinHttpQueryDataAvailable(h_req, &mut avail)
                            .map_err(|e| format!("读取响应长度失败 ({e})"))?;
                        if avail == 0 {
                            break;
                        }
                        let mut chunk = vec![0u8; avail as usize];
                        let mut read: u32 = 0;
                        WinHttpReadData(
                            h_req,
                            chunk.as_mut_ptr() as *mut _,
                            avail,
                            &mut read,
                        )
                        .map_err(|e| format!("读取响应数据失败 ({e})"))?;
                        if read == 0 {
                            break;
                        }
                        out.extend_from_slice(&chunk[..read as usize]);
                        if out.len() > 64 * 1024 * 1024 {
                            return Err("响应体积超过 64 MB 限制".to_string());
                        }
                    }
                    Ok((status_code, out))
                })();
                let _ = WinHttpCloseHandle(h_req);
                req_res
            })();
            let _ = WinHttpCloseHandle(h_conn);
            conn_res
        })();

        let _ = WinHttpCloseHandle(h_session);
        result
    }
}

fn show_msg(title: &str, body: &str, flags: u32) -> i32 {
    let t = to_wide_null(title);
    let b = to_wide_null(body);
    unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(b.as_ptr()),
            PCWSTR(t.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(flags),
        )
        .0
    }
}

fn open_shell_target(target: &str) {
    let wide: Vec<u16> = OsStr::new(target)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
    }
}

/// Compare semantic versions (e.g. `"1.0.0"` vs `"v1.1.0"`). Returns true if `latest > current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let core = s.trim().trim_start_matches(['v', 'V']);
        let core = core.split('-').next().unwrap_or(core);
        let mut parts = core.split('.');
        let a = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let b = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let c = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        (a, b, c)
    };
    parse(latest) > parse(current)
}

/// Minimal zero-dependency parser for GitHub `/releases/latest` JSON.
pub fn parse_release_json(json: &str) -> Option<ReleaseInfo> {
    let tag_name = extract_json_string(json, "tag_name")?;
    let html_url = extract_json_string(json, "html_url")
        .unwrap_or_else(|| GITHUB_RELEASES_URL.to_string());

    // Look for a `browser_download_url` pointing to a Windows Setup `.exe`
    let mut setup_download_url = None;
    let mut setup_asset_name = None;
    let mut cursor = 0usize;
    while let Some((url, next_pos)) = extract_json_string_from(json, "browser_download_url", cursor)
    {
        cursor = next_pos;
        if url.to_ascii_lowercase().ends_with(".exe") {
            let name = url
                .rsplit('/')
                .next()
                .unwrap_or("Luming-Setup.exe")
                .to_string();
            setup_download_url = Some(url);
            setup_asset_name = Some(name);
            break;
        }
    }

    Some(ReleaseInfo {
        tag_name,
        html_url,
        setup_download_url,
        setup_asset_name,
    })
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    extract_json_string_from(json, key, 0).map(|(v, _)| v)
}

fn extract_json_string_from(json: &str, key: &str, start: usize) -> Option<(String, usize)> {
    let needle = format!("\"{key}\"");
    let hay = &json[start..];
    let mut search_off = 0usize;
    while let Some(pos) = hay[search_off..].find(&needle) {
        let after_key = start + search_off + pos + needle.len();
        let rest = &json[after_key..];
        let trimmed = rest.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            let after_colon = after_colon.trim_start();
            if let Some(after_quote) = after_colon.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = after_quote.char_indices();
                while let Some((idx, ch)) = chars.next() {
                    if ch == '\\' {
                        if let Some((_, esc)) = chars.next() {
                            match esc {
                                '"' => out.push('"'),
                                '\\' => out.push('\\'),
                                '/' => out.push('/'),
                                'n' => out.push('\n'),
                                'r' => out.push('\r'),
                                't' => out.push('\t'),
                                other => out.push(other),
                            }
                        }
                    } else if ch == '"' {
                        let consumed_in_rest = rest.len() - after_quote.len() + idx + 1;
                        return Some((out, after_key + consumed_in_rest));
                    } else {
                        out.push(ch);
                    }
                }
            }
        }
        search_off += pos + needle.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works() {
        assert!(is_newer_version("1.0.0", "v1.1.0"));
        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.9.9", "v2.0.0"));
        assert!(!is_newer_version("1.1.0", "v1.1.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
    }

    #[test]
    fn parses_github_release_json_with_setup_exe() {
        let sample = r#"{
            "html_url": "https://github.com/stohox/Luming/releases/tag/v1.1.0",
            "tag_name": "v1.1.0",
            "assets": [
                {"name": "Luming-v1.1.0-win64.zip", "browser_download_url": "https://github.com/stohox/Luming/releases/download/v1.1.0/Luming-v1.1.0-win64.zip"},
                {"name": "Luming-Setup-v1.1.0-x64.exe", "browser_download_url": "https://github.com/stohox/Luming/releases/download/v1.1.0/Luming-Setup-v1.1.0-x64.exe"}
            ]
        }"#;
        let info = parse_release_json(sample).unwrap();
        assert_eq!(info.tag_name, "v1.1.0");
        assert_eq!(
            info.setup_asset_name.as_deref(),
            Some("Luming-Setup-v1.1.0-x64.exe")
        );
        assert!(info
            .setup_download_url
            .as_deref()
            .unwrap()
            .ends_with("Luming-Setup-v1.1.0-x64.exe"));
    }

    #[test]
    fn parses_atom_feed_fallback() {
        let feed = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Release notes from Luming</title>
  <entry>
    <id>tag:github.com,2008:Repository/1501714108/v1.2.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/stohox/Luming/releases/tag/v1.2.1"/>
    <title>鹿鸣 Luming v1.2.1</title>
  </entry>
  <entry>
    <link rel="alternate" type="text/html" href="https://github.com/stohox/Luming/releases/tag/v1.2.0"/>
  </entry>
</feed>"#;
        let info = parse_release_atom(feed).unwrap();
        assert_eq!(info.tag_name, "v1.2.1");
        assert_eq!(
            info.html_url,
            "https://github.com/stohox/Luming/releases/tag/v1.2.1"
        );
        assert_eq!(
            info.setup_asset_name.as_deref(),
            Some("Luming-Setup-v1.2.1-x64.exe")
        );
        assert_eq!(
            info.setup_download_url.as_deref(),
            Some("https://github.com/stohox/Luming/releases/download/v1.2.1/Luming-Setup-v1.2.1-x64.exe")
        );
    }

    #[test]
    fn atom_parser_rejects_malformed_tags() {
        let bad = r#"<entry><link rel="alternate" href="https://github.com/stohox/Luming/releases/tag/v1.2.0/../../evil"/></entry>"#;
        assert!(parse_release_atom(bad).is_none());
        assert!(parse_release_atom("<feed></feed>").is_none());
    }

    #[test]
    fn http_error_explains_rate_limit() {
        let body = br#"{"message":"API rate limit exceeded for 52.197.186.85."}"#;
        let err = http_error_text(403, body);
        assert!(err.contains("403"));
        assert!(err.contains("配额"));
        assert!(err.contains("API rate limit exceeded"));
    }
}
