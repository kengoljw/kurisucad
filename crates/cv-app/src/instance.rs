//! 单实例：命名管道 `\\.\pipe\cadview-<会话ID>`。
//!
//! - 首次启动：建管道并在后台线程监听，收到第二实例发来的文件路径就转给窗口。
//! - 二次启动：把命令行文件路径写进已有实例的管道后退出（由调用方决定退出）。

use std::sync::mpsc::Receiver;

/// 单实例结果。
pub enum Outcome {
    /// 本进程成为唯一实例；后台线程收到文件路径时通过 Receiver 通知 UI。
    Server(Receiver<String>),
    /// 已有实例在运行，路径已转交；本进程应直接退出。
    Forwarded,
    /// 平台不支持或管道不可用（照常启动）。
    Unavailable,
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
        fn ReadFile(h: Handle, buf: *mut u8, n: u32, read: *mut u32, overlapped: *mut c_void) -> i32;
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

    fn pipe_name() -> Vec<u16> {
        let mut sid: u32 = 0;
        unsafe {
            let pid = GetCurrentProcessId();
            if ProcessIdToSessionId(pid, &mut sid) == 0 {
                sid = 0;
            }
        }
        let s = format!("\\\\.\\pipe\\cadview-{sid}");
        s.encode_utf16().chain(std::iter::once(0)).collect()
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

    pub fn acquire(forward_path: Option<&str>) -> Outcome {
        let name = pipe_name();
        // 先尝试作为客户端连接已有实例（没有文件参数也探测：避免开出第二个空窗口）。
        let probe = forward_path.unwrap_or("");
        if write_to_existing(&name, probe) {
            return Outcome::Forwarded;
        }

        // 没有已有实例：创建管道服务端。
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                4096,
                4096,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Outcome::Unavailable;
        }
        let h_addr = h as usize;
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
                    let _ = tx.send(s);
                }
                unsafe {
                    DisconnectNamedPipe(h);
                }
            })
            .ok();
        Outcome::Server(rx)
    }
}
