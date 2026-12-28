//! End-to-end integration test against the real `Luming.exe` binary over Windows Named Pipe
//! AND real COM DLL loading / `DllGetClassObject` verification of `luming_tsf.dll`.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use ime_protocol::{read_frame, write_frame, Request, Response, PIPE_NAME};
use windows::core::{GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, GENERIC_READ, GENERIC_WRITE, HANDLE, S_OK};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::Interface;

struct TestPipe(HANDLE);

impl Drop for TestPipe {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Read for TestPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        unsafe { ReadFile(self.0, Some(buf), Some(&mut n), None) }
            .map(|_| n as usize)
            .map_err(|e| io::Error::from_raw_os_error(e.code().0))
    }
}

impl Write for TestPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut n = 0u32;
        unsafe { WriteFile(self.0, Some(buf), Some(&mut n), None) }
            .map(|_| n as usize)
            .map_err(|e| io::Error::from_raw_os_error(e.code().0))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn connect_pipe_with_retry() -> TestPipe {
    let wide: Vec<u16> = PIPE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
    for _ in 0..40 {
        let res = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        if let Ok(h) = res {
            if !h.is_invalid() {
                return TestPipe(h);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("failed to connect to {PIPE_NAME}");
}

fn rpc(pipe: &mut TestPipe, req: &Request) -> Response {
    write_frame(pipe, &req.encode()).expect("write request");
    let frame = read_frame(pipe).expect("read response");
    Response::decode(&frame).expect("decode response")
}

fn type_ascii_and_commit(pipe: &mut TestPipe, session_id: u64, text: &str, commit_vk: u16, commit_ch: char) -> String {
    for c in text.chars() {
        let vk = if c == '\'' {
            0xDE
        } else {
            c.to_ascii_uppercase() as u16
        };
        let test = rpc(
            pipe,
            &Request::KeyEvent {
                session_id,
                vk,
                ch: c as u32,
                modifiers: 0,
                is_down: true,
                is_test: true,
            },
        );
        match test {
            Response::State(s) => assert!(s.eaten, "key '{c}' should be eaten"),
            other => panic!("unexpected test resp: {other:?}"),
        }
        let down = rpc(
            pipe,
            &Request::KeyEvent {
                session_id,
                vk,
                ch: c as u32,
                modifiers: 0,
                is_down: true,
                is_test: false,
            },
        );
        match down {
            Response::State(s) => assert!(s.eaten, "key '{c}' down should be eaten"),
            other => panic!("unexpected down resp: {other:?}"),
        }
    }

    let commit = rpc(
        pipe,
        &Request::KeyEvent {
            session_id,
            vk: commit_vk,
            ch: commit_ch as u32,
            modifiers: 0,
            is_down: true,
            is_test: false,
        },
    );
    match commit {
        Response::State(s) => s.commit_text.expect("expected commit_text"),
        other => panic!("unexpected commit resp: {other:?}"),
    }
}

struct ChildGuard(Option<std::process::Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[test]
#[ignore = "runs against built dist/Luming.exe and dist/luming_tsf.dll"]
fn e2e_server_pipe_and_com_dll() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let dist = root.join("dist");
    let server_exe = dist.join("Luming.exe");
    let tsf_dll = dist.join("luming_tsf.dll");
    assert!(server_exe.is_file(), "missing {}", server_exe.display());
    assert!(tsf_dll.is_file(), "missing {}", tsf_dll.display());

    // 1. Verify COM DLL loading & IClassFactory -> LumingTextService instantiation & unload
    unsafe {
        let wide: Vec<u16> = tsf_dll
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let hmod = LoadLibraryW(PCWSTR(wide.as_ptr())).expect("LoadLibraryW ime_tsf.dll");

        let get_cls_fn = GetProcAddress(hmod, windows::core::s!("DllGetClassObject"))
            .expect("DllGetClassObject export missing");
        let can_unload_fn = GetProcAddress(hmod, windows::core::s!("DllCanUnloadNow"))
            .expect("DllCanUnloadNow export missing");
        assert!(
            GetProcAddress(hmod, windows::core::s!("DllRegisterServer")).is_some(),
            "DllRegisterServer export missing"
        );
        assert!(
            GetProcAddress(hmod, windows::core::s!("DllUnregisterServer")).is_some(),
            "DllUnregisterServer export missing"
        );

        type GetClassObjectFn = unsafe extern "system" fn(
            *const GUID,
            *const GUID,
            *mut *mut std::ffi::c_void,
        ) -> HRESULT;
        type CanUnloadFn = unsafe extern "system" fn() -> HRESULT;

        let get_cls: GetClassObjectFn = std::mem::transmute(get_cls_fn);
        let can_unload: CanUnloadFn = std::mem::transmute(can_unload_fn);

        let clsid = GUID::from_u128(0x9e4a2c71_6b3d_4f82_a1c5_7d28e9b34f01);
        let mut raw_factory: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = get_cls(&clsid, &IClassFactory::IID, &mut raw_factory);
        assert_eq!(hr, S_OK, "DllGetClassObject failed: {hr:?}");
        assert!(!raw_factory.is_null());

        let factory: IClassFactory = IClassFactory::from_raw(raw_factory);
        let service: windows::core::IUnknown = factory
            .CreateInstance(None)
            .expect("IClassFactory::CreateInstance failed");

        // While COM objects are alive, DllCanUnloadNow must return S_FALSE
        assert_ne!(can_unload(), S_OK);
        drop(service);
        drop(factory);
        // Once released, DllCanUnloadNow must return S_OK
        assert_eq!(can_unload(), S_OK);

        let _ = FreeLibrary(hmod);
    }

    // 2. Spawn real dist/Luming.exe (--background) with isolated APPDATA so user's personal scheme (e.g. Xiaohe) doesn't affect test
    let iso_appdata = std::env::temp_dir().join("luming_e2e_appdata");
    let _ = std::fs::remove_dir_all(&iso_appdata);
    let _ = std::fs::create_dir_all(&iso_appdata);
    let mut child_guard = ChildGuard(Some(
        Command::new(&server_exe)
            .arg("--background")
            .env("APPDATA", &iso_appdata)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn Luming.exe"),
    ));

    let mut pipe = connect_pipe_with_retry();
    assert_eq!(rpc(&mut pipe, &Request::Ping), Response::Pong);

    let sid = 0x1234_5678u64;
    assert_eq!(
        rpc(
            &mut pipe,
            &Request::UpdateCaret {
                session_id: sid,
                x: 400,
                y: 300,
                width: 2,
                height: 22,
            }
        ),
        Response::Ack
    );

    // Full pinyin exact phrase
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "nihao", 0x20, ' '), "你好");
    // Whole-sentence Viterbi with real 394k rime-ice base.dict
    assert_eq!(
        type_ascii_and_commit(&mut pipe, sid, "jintiantianqizhenhao", 0x20, ' '),
        "今天天气真好"
    );
    assert_eq!(
        type_ascii_and_commit(&mut pipe, sid, "zhongguorenmin", 0x20, ' '),
        "中国人民"
    );
    // Abbreviated initial (`简拼`)
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "srf", 0x20, ' '), "输入法");
    // Apostrophe boundary (`xi'an` -> 西安)
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "xi'an", 0x20, ' '), "西安");
    // Raw ASCII commit via Enter
    assert_eq!(
        type_ascii_and_commit(&mut pipe, sid, "vscode", 0x0D, '\r'),
        "vscode"
    );
    // Built-in symbol / emoji quick codes (v-prefixed, never collide with pinyin)
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "vdh", 0x20, ' '), "、");
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "vax", 0x20, ' '), "❤️");
    // Category browsing: pick the 2nd emoji from `vbq`
    assert_eq!(type_ascii_and_commit(&mut pipe, sid, "vbq", '2' as u16, '2'), "😊");

    // Shift tap mode toggle -> English mode predicts English words while keeping exact typed text as #1!
    match rpc(&mut pipe, &Request::ToggleMode { session_id: sid }) {
        Response::State(s) => assert!(!s.is_chinese),
        other => panic!("unexpected toggle resp: {other:?}"),
    }
    assert_eq!(
        type_ascii_and_commit(&mut pipe, sid, "hel", '2' as u16, '2'),
        "hello"
    );
    assert_eq!(
        type_ascii_and_commit(&mut pipe, sid, "myvar", 0x20, ' '),
        "myvar "
    );
    // Wait past 180ms toggle debounce then toggle back to Chinese
    thread::sleep(Duration::from_millis(200));
    match rpc(&mut pipe, &Request::ToggleMode { session_id: sid }) {
        Response::State(s) => assert!(s.is_chinese),
        other => panic!("unexpected toggle back resp: {other:?}"),
    }

    // Graceful shutdown
    assert_eq!(rpc(&mut pipe, &Request::Shutdown), Response::Ack);
    drop(pipe);

    let mut child = child_guard.0.take().unwrap();
    let status = child.wait().expect("wait ime_server exit");
    assert!(status.success(), "ime_server exited abnormally: {status:?}");
}
