//! 单实例：命名管道 `\\.\pipe\kurisucad-<会话ID>-<随机后缀>`，握手 nonce 与随机后缀写在用户目录 token 文件。
//!
//! - 首次启动：建管道并在后台线程监听，收到第二实例发来的文件路径就转给窗口。
//! - 二次启动：把命令行文件路径写进已有实例的管道后退出（由调用方决定退出）。

use std::sync::mpsc::Receiver;

/// 单实例结果。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub enum Outcome {
    /// 本进程成为唯一实例；后台线程收到文件路径时通过 Receiver 通知 UI。
    Server(Receiver<String>),
    /// 已有实例在运行，路径已转交；本进程应直接退出。
    Forwarded,
    /// 平台不支持或管道不可用（照常启动）。
    Unavailable,
}

/// 退出时清理握手 token 文件（仅服务端调用）。
pub fn cleanup_token() {
    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(imp::token_path_for_cleanup());
    }
}

/// 尝试建立单实例；`forward_path` 是二次启动时转交给已有实例的文件路径。
pub fn acquire(forward_path: Option<&str>) -> Outcome {
    #[cfg(windows)]
    {
        imp::acquire(forward_path)
    }
    #[cfg(not(windows))]
    {
        let _ = forward_path;
        Outcome::Unavailable
    }
}

#[cfg(windows)]
mod imp {
    use super::Outcome;
    use std::ffi::c_void;
    use std::sync::mpsc::channel;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buf_size: u32,
            in_buf_size: u32,
            default_timeout: u32,
            security: *mut c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h: Handle, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(h: Handle) -> i32;
        fn ReadFile(
            h: Handle,
            buf: *mut u8,
            n: u32,
            read: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h: Handle,
            buf: *const u8,
            n: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(h: Handle) -> i32;
        fn WaitNamedPipeW(name: *const u16, timeout: u32) -> i32;
        fn ProcessIdToSessionId(pid: u32, sid: *mut u32) -> i32;
        fn LocalFree(h: *mut c_void) -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sec: *mut c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
    }

    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;

    fn session_id() -> u32 {
        let mut sid: u32 = 0;
        unsafe {
            let pid = GetCurrentProcessId();
            if ProcessIdToSessionId(pid, &mut sid) == 0 {
                sid = 0;
            }
        }
        sid
    }

    fn pipe_name(suffix: &str) -> Vec<u16> {
        let sid = session_id();
        let s = if suffix.is_empty() {
            format!("\\\\.\\pipe\\kurisucad-{sid}")
        } else {
            format!("\\\\.\\pipe\\kurisucad-{sid}-{suffix}")
        };
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// token 文件格式：第一行随机 nonce，第二行管道名随机后缀（旧版单行文件向后兼容）。
    fn parse_token_file(raw: &str) -> Option<(String, String)> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let (token, suffix) = match raw.split_once('\n') {
            Some((t, s)) => (t.trim(), s.trim()),
            None => (raw, ""),
        };
        if token.is_empty() {
            None
        } else {
            Some((token.to_string(), suffix.to_string()))
        }
    }

    fn token_path() -> std::path::PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("KURISUcad").join("instance.token")
    }

    pub(super) fn token_path_for_cleanup() -> std::path::PathBuf {
        token_path()
    }

    fn random_token() -> String {
        // 无 rand 依赖：时间纳秒 + 进程号 + 地址熵混合，足够作管道握手的随机 nonce。
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = unsafe { GetCurrentProcessId() } as u128;
        let mix = t ^ (pid << 32) ^ 0x9E37_79B9_7F4A_7C15u128;
        format!("{mix:032x}")
    }

    fn write_to_existing(name: &[u16], data: &str) -> bool {
        let wide: Vec<u16> = data.encode_utf16().chain(std::iter::once(0)).collect();
        // 已有实例可能刚建好管道还没 ConnectNamedPipe，重试几次。
        for _ in 0..5 {
            let h = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE && !h.is_null() {
                let mut written: u32 = 0;
                let ok = unsafe {
                    WriteFile(
                        h,
                        wide.as_ptr() as *const u8,
                        (wide.len() * 2) as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    )
                };
                unsafe { CloseHandle(h) };
                return ok != 0;
            }
            unsafe { WaitNamedPipeW(name.as_ptr(), 200) };
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        false
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl: *const u16,
            revision: u32,
            sd: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    /// 构造只允许当前用户（Owner Rights）、SYSTEM 与管理员访问的管道路由 DACL。
    fn pipe_security_descriptor() -> *mut c_void {
        // "OW" = Owner Rights（管道属主即当前用户）；限制其它同会话进程写入/连接。
        let sddl: Vec<u16> = "D:P(A;;GA;;;OW)(A;;GA;;;SY)(A;;GA;;;BA)"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut sd: *mut c_void = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            std::ptr::null_mut()
        } else {
            sd
        }
    }

    pub fn acquire(forward_path: Option<&str>) -> Outcome {
        // 先尝试作为客户端连接已有实例（没有文件参数也探测：避免开出第二个空窗口）。
        let probe = forward_path.unwrap_or("");
        if let Ok(raw) = std::fs::read_to_string(token_path()) {
            if let Some((tok, suffix)) = parse_token_file(&raw) {
                let name = pipe_name(&suffix);
                let msg = format!("{tok}\n{probe}");
                if write_to_existing(&name, &msg) {
                    return Outcome::Forwarded;
                }
            }
        }

        // 没有已有实例：生成随机 nonce 与随机管道后缀写进 token 文件，再建管道服务端（仅限当前用户 DACL）。
        let token = random_token();
        let suffix_full = random_token();
        let suffix = &suffix_full[..16];
        let name = pipe_name(suffix);
        if let Some(dir) = token_path().parent() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(token_path(), format!("{token}\n{suffix}"));
        }
        let sd = pipe_security_descriptor();
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                4096,
                4096,
                0,
                sd,
            )
        };
        if !sd.is_null() {
            unsafe {
                LocalFree(sd);
            }
        }
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Outcome::Unavailable;
        }
        let h_addr = h as usize;
        let server_token = token;
        let (tx, rx) = channel::<String>();
        std::thread::Builder::new()
            .name("instance-pipe".into())
            .spawn(move || loop {
                let h = h_addr as Handle;
                let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
                if connected == 0 {
                    // ERROR_PIPE_CONNECTED (535) 也算已连接；其它错误稍后重试。
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                let mut buf = vec![0u8; 8192];
                let mut read: u32 = 0;
                let ok = unsafe {
                    ReadFile(
                        h,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut read,
                        std::ptr::null_mut(),
                    )
                };
                if ok != 0 && read > 0 {
                    let n = (read as usize / 2).min(buf.len() / 2);
                    let u16s: Vec<u16> = buf[..n * 2]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    let s = String::from_utf16_lossy(&u16s)
                        .trim_matches('\0')
                        .to_string();
                    // 校验 nonce：不是本实例 token 开的消息（同会话其它进程伪造）直接忽略
                    if let Some((got, payload)) = s.split_once('\n') {
                        if got == server_token {
                            let _ = tx.send(payload.to_string());
                        }
                    }
                }
                unsafe {
                    DisconnectNamedPipe(h);
                }
            })
            .ok();
        Outcome::Server(rx)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn token_file_parsing_supports_new_and_legacy_format() {
            assert_eq!(
                parse_token_file("abc123\ndef456\n"),
                Some(("abc123".into(), "def456".into()))
            );
            assert_eq!(
                parse_token_file("legacy\r\n"),
                Some(("legacy".into(), "".into()))
            );
            assert_eq!(parse_token_file("   "), None);
            assert_eq!(parse_token_file("\n"), None);
        }

        #[test]
        fn pipe_name_contains_random_suffix() {
            let a = pipe_name("deadbeef");
            let b = pipe_name("cafebabe");
            assert_ne!(a, b);
            let s = String::from_utf16(&a[..a.len() - 1]).unwrap();
            assert!(s.starts_with("\\\\.\\pipe\\kurisucad-"));
            assert!(s.ends_with("-deadbeef"));
        }
    }
}
