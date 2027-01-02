//! kurisucad-engine：侧车定位、启动、超时、退出码与错误码映射（DEV-DESIGN §5.4）。
//!
//! 侧车 `kurisuengine.exe` 的契约：
//!   - 参数直接 argv，不经 shell；路径只收绝对路径。
//!   - stdout 只放数据；错误与日志走 stderr，一行一个 JSON。
//!   - 退出码：0 成功；2 参数错；3 不支持；4 解析失败；5 空图；6 写盘失败。
//!   - 超时由主进程判定（默认 120 s），超时杀子进程并返回 Timeout。

mod mesh_render;

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 大图解析默认超时（DEV-DESIGN §5.1）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// 侧车退出码契约（写死，与 Go 侧 `cmd/cadscene` 对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ExitCode {
    Ok = 0,
    /// 参数错误。
    BadArgs = 2,
    /// 不支持的格式或版本。
    Unsupported = 3,
    /// 解析失败（可能加密或损坏）。
    ParseFailed = 4,
    /// 空图（0 实体）。
    Empty = 5,
    /// 写盘失败。
    WriteFailed = 6,
    /// 超时（主进程侧判定，非侧车返回）。
    Timeout = 124,
    /// 侧车内部 panic/崩溃（Go 侧 recover 后专用退出码）。
    EngineCrashed = 70,
}

impl ExitCode {
    pub fn from_raw(code: i32) -> Self {
        match code {
            0 => ExitCode::Ok,
            2 => ExitCode::BadArgs,
            3 => ExitCode::Unsupported,
            4 => ExitCode::ParseFailed,
            5 => ExitCode::Empty,
            6 => ExitCode::WriteFailed,
            70 => ExitCode::EngineCrashed,
            _ => ExitCode::ParseFailed,
        }
    }
}

/// 退出码 → 用户可见中文文案（DEV-DESIGN §7 铁律：任何失败都要有显式提示）。
pub fn exit_code_message(code: i32) -> &'static str {
    match ExitCode::from_raw(code) {
        ExitCode::Unsupported => "不支持这个文件类型或版本",
        ExitCode::ParseFailed => "这张图纸解析失败，可能加密或损坏",
        ExitCode::Empty => "这张图纸没有可显示的实体",
        ExitCode::WriteFailed => "写盘失败，请检查磁盘空间与权限",
        ExitCode::BadArgs => "内部调用参数错误，请反馈日志",
        ExitCode::Timeout => "解析超过 120 秒，请拆图或另存低版本",
        ExitCode::EngineCrashed => "引擎内部错误，请反馈日志",
        ExitCode::Ok => "",
    }
}

/// 侧车 `version --json` 的返回值。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub engine: String,
    pub commit: String,
    pub schema: u32,
    pub versions: Vec<String>,
}

/// `engine.json`：锁定的侧车版本，Rust 启动时校验。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineManifest {
    pub commit: String,
    pub schema: u32,
    /// 可选：侧车 kurisuengine.exe 的 SHA-256（十六进制小写）；存在时执行前校验文件完整性。
    #[serde(default)]
    pub sha256: Option<String>,
}

/// 校验侧车实际信息是否匹配锁定清单。
pub fn check_engine(manifest: &EngineManifest, info: &EngineInfo) -> Result<(), String> {
    if manifest.schema != info.schema {
        return Err(format!(
            "引擎 schema 不匹配：清单 {}，实际 {}",
            manifest.schema, info.schema
        ));
    }
    if !info.commit.starts_with(&manifest.commit) {
        return Err(format!(
            "引擎版本不匹配：清单 {}，实际 {}",
            manifest.commit, info.commit
        ));
    }
    Ok(())
}

pub use mesh_render::{
    fit_camera as mesh_fit_camera, run_mesh_render, MeshCamera, MeshRenderMode, MeshRenderOptions,
};

/// 侧车调用失败的类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// 找不到 kurisuengine.exe。
    Missing,
    BadArgs,
    Unsupported,
    ParseFailed,
    Empty,
    WriteFailed,
    Timeout,
    /// 其它 IO 错误（读文件失败等）。
    Io,
}

/// 侧车调用错误：带用户可见文案与原始细节。
#[derive(Debug, Clone)]
pub struct EngineError {
    pub kind: ErrorKind,
    /// 用户可见的中文提示（DEV-DESIGN §7）。
    pub message: String,
    /// 侧车 stderr 原始 JSON 或 IO 错误文本，写日志用。
    pub detail: String,
}

impl EngineError {
    /// 构造自定义错误（不走侧车退出码路径）。
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: String::new(),
        }
    }
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}（{}）", self.message, self.detail)
        }
    }
}

impl std::error::Error for EngineError {}

impl EngineError {
    fn from_exit(code: i32, detail: String) -> Self {
        let kind = match ExitCode::from_raw(code) {
            ExitCode::BadArgs => ErrorKind::BadArgs,
            ExitCode::Unsupported => ErrorKind::Unsupported,
            ExitCode::ParseFailed => ErrorKind::ParseFailed,
            ExitCode::Empty => ErrorKind::Empty,
            ExitCode::WriteFailed => ErrorKind::WriteFailed,
            ExitCode::Timeout => ErrorKind::Timeout,
            ExitCode::EngineCrashed => ErrorKind::Io,
            ExitCode::Ok => ErrorKind::Io,
        };
        let known = matches!(code, 0 | 2 | 3 | 4 | 5 | 6 | 70 | 124);
        let message = if code == 0 || exit_code_message(code).is_empty() {
            "引擎调用失败".into()
        } else if !known {
            format!("引擎异常退出（码 {code}），请反馈日志")
        } else {
            exit_code_message(code).into()
        };
        EngineError {
            kind,
            message,
            detail,
        }
    }

    /// 该错误是否应视为「没有可显示内容」。
    pub fn is_empty(&self) -> bool {
        self.kind == ErrorKind::Empty
    }
}

/// stderr 一行 JSON：`{"code":...,"message":...,"detail":...}`。
#[derive(Debug, Deserialize)]
struct StderrLine {
    #[allow(dead_code)]
    code: Option<String>,
    message: Option<String>,
    detail: Option<String>,
}

fn summarize_stderr(stderr: &str) -> String {
    let mut picked: Option<String> = None;
    for line in stderr.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<StderrLine>(line) {
            let held = serde_json::to_string(&serde_json::json!({
                "message": v.message.unwrap_or_default(),
                "detail": v.detail.unwrap_or_default(),
            }))
            .unwrap_or_default();
            picked = Some(held);
            break;
        }
    }
    picked.unwrap_or_else(|| stderr.trim().to_string())
}

/// 定位侧车 kurisuengine.exe：
///   1. 环境变量 `KURISUCAD_ENGINE` / `KURISUENGINE_EXE`；
///   2. 主程序所在目录；
///   3. 从主程序目录逐级向上（最多 4 层，兼容 cargo run 的 target/debug）；
///   4. 当前工作目录。
pub fn locate_sidecar() -> Option<PathBuf> {
    for key in ["KURISUCAD_ENGINE", "KURISUENGINE_EXE"] {
        if let Some(p) = std::env::var_os(key) {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let name = if cfg!(windows) {
        "kurisuengine.exe"
    } else {
        "kurisuengine"
    };
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..5 {
            let d = match dir {
                Some(d) => d,
                None => break,
            };
            let cand = d.join(name);
            if cand.is_file() {
                return Some(cand);
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    // 不再回退当前工作目录：避免从下载目录等被第三方启动器带起时，
    // cwd 下的同名 kurisuengine.exe 被优先执行。
    None
}

/// 读取 `engine.json` 锁定清单（找不到返回 None）。
pub fn locate_manifest() -> Option<EngineManifest> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(mut d) = exe.parent().map(Path::to_path_buf) {
            for _ in 0..5 {
                dirs.push(d.clone());
                match d.parent() {
                    Some(p) => d = p.to_path_buf(),
                    None => break,
                }
            }
        }
    }
    // 同样不回退当前工作目录（防止 cwd 被投放伪造的 engine.json）。
    for d in dirs {
        let cand = d.join("engine.json");
        if cand.is_file() {
            if let Ok(text) = std::fs::read_to_string(&cand) {
                if let Ok(m) = serde_json::from_str::<EngineManifest>(&text) {
                    return Some(m);
                }
            }
        }
    }
    None
}

/// 纯 Rust SHA-256（避免为校验单个文件引入依赖）。
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

/// 执行前校验侧车文件哈希（engine.json 提供 sha256 时）。
fn verify_sidecar_hash(exe: &Path) -> Result<(), EngineError> {
    let Some(m) = locate_manifest() else {
        return Ok(());
    };
    let Some(expected) = m.sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let bytes = std::fs::read(exe).map_err(|e| EngineError {
        kind: ErrorKind::Io,
        message: "读取引擎文件失败".into(),
        detail: e.to_string(),
    })?;
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(EngineError {
            kind: ErrorKind::Missing,
            message: "引擎文件校验失败，可能已损坏或被替换，请重新下载完整包".into(),
            detail: format!("sha256 期望 {expected} 实际 {actual}"),
        });
    }
    Ok(())
}

/// 带超时等待子进程，返回 `Ok(exit_code)` 或超时错误。
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<i32, EngineError> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code().unwrap_or(1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    // 先杀进程树（Windows 用 taskkill /T），再兜底 kill 直接子进程
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        let _ = std::process::Command::new("taskkill")
                            .args(["/PID", &child.id().to_string(), "/T", "/F"])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .creation_flags(CREATE_NO_WINDOW)
                            .status();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(EngineError {
                        kind: ErrorKind::Timeout,
                        message: exit_code_message(ExitCode::Timeout as i32).to_string(),
                        detail: format!("pid={} 超时 {:?}", child.id(), timeout),
                    });
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                return Err(EngineError {
                    kind: ErrorKind::Io,
                    message: "等待引擎进程失败".into(),
                    detail: e.to_string(),
                })
            }
        }
    }
}

/// 启动子进程并收集 stderr（独立线程排空，避免管道阻塞）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn run_status(
    exe: &Path,
    args: &[String],
    timeout: Duration,
    collect_stdout: bool,
) -> Result<(i32, String, String), EngineError> {
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    if collect_stdout {
        cmd.stdout(Stdio::piped());
    } else {
        cmd.stdout(Stdio::null());
    }
    // Windows：不弹控制台窗口（CREATE_NO_WINDOW）
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| {
        let missing = e.kind() == std::io::ErrorKind::NotFound;
        EngineError {
            kind: if missing {
                ErrorKind::Missing
            } else {
                ErrorKind::Io
            },
            message: if missing {
                "引擎文件 kurisuengine.exe 丢失，请重新解压整包".into()
            } else {
                "启动引擎失败".into()
            },
            detail: format!("{}: {e}", exe.display()),
        }
    })?;

    let stderr_pipe = child.stderr.take();
    let stdout_pipe = child.stdout.take();
    let stderr_reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_string(&mut s);
        }
        s
    });
    let stdout_reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_string(&mut s);
        }
        s
    });

    let wait_res = wait_with_timeout(&mut child, timeout);
    // 无论正常退出还是超时（进程树已杀、管道关闭）都等 reader 线程收尾，避免悬挂
    let stderr = stderr_reader.join().unwrap_or_default();
    let stdout = stdout_reader.join().unwrap_or_default();
    let code = wait_res?;
    Ok((code, stdout, stderr))
}

fn absolute(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// 调用 `kurisuengine.exe version --json`，做 engine.json 校验（若清单存在）。
pub fn run_version(exe: &Path) -> Result<EngineInfo, EngineError> {
    let args = vec!["version".to_string(), "--json".to_string()];
    let (code, stdout, stderr) = run_status(exe, &args, Duration::from_secs(10), true)?;
    if code != 0 {
        return Err(EngineError::from_exit(code, summarize_stderr(&stderr)));
    }
    let info: EngineInfo = serde_json::from_str(stdout.trim()).map_err(|e| EngineError {
        kind: ErrorKind::Io,
        message: "引擎版本信息解析失败".into(),
        detail: format!("{e}: {stdout}"),
    })?;
    if let Some(manifest) = locate_manifest() {
        check_engine(&manifest, &info).map_err(|msg| EngineError {
            kind: ErrorKind::Io,
            message: msg,
            detail: String::new(),
        })?;
    }
    Ok(info)
}

/// 调用 `kurisuengine.exe scene <input> --out <scene.ndjson>`。
///
/// `input` 与 `out` 会被规范化为绝对路径；`out` 的父目录需已存在。
pub fn run_scene(
    exe: &Path,
    input: &Path,
    out: &Path,
    timeout: Duration,
) -> Result<(), EngineError> {
    verify_sidecar_hash(exe)?;
    let args = vec![
        "scene".to_string(),
        absolute(input),
        "--out".to_string(),
        absolute(out),
    ];
    let (code, _stdout, stderr) = run_status(exe, &args, timeout, false)?;
    if code != 0 {
        return Err(EngineError::from_exit(code, summarize_stderr(&stderr)));
    }
    Ok(())
}

/// 侧车 render 参数。
#[derive(Debug, Clone, Default)]
pub struct RenderOptions {
    /// 输出宽度像素；None 用侧车默认。
    pub width: Option<u32>,
    /// 按图框拆图。
    pub sheets: bool,
    /// 图纸空间布局名；None 渲染模型空间。
    pub layout: Option<String>,
    /// PDF 单页渲染世界窗口 [minx,miny,maxx,maxy]（当前视图/框选窗口导出）。
    pub window: Option<[f64; 4]>,
    /// PDF 输出图幅（已按横竖向排好的宽、高，单位毫米）。
    pub paper_mm: Option<(f32, f32)>,
    /// PDF 比例尺分母（1:N，图纸单位按毫米）；None 自动适配图幅。
    pub scale_denom: Option<f64>,
}

/// 调用 `kurisuengine.exe render <input> --out <file> [--width N] [--sheets]`。
pub fn run_render(
    exe: &Path,
    input: &Path,
    out: &Path,
    opts: &RenderOptions,
    timeout: Duration,
) -> Result<(), EngineError> {
    verify_sidecar_hash(exe)?;
    let mut args = vec![
        "render".to_string(),
        absolute(input),
        "--out".to_string(),
        absolute(out),
    ];
    if let Some(w) = opts.width {
        args.push("--width".to_string());
        args.push(w.to_string());
    }
    if opts.sheets {
        args.push("--sheets".to_string());
    }
    if let Some(layout) = opts
        .layout
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--layout".to_string());
        args.push(layout.to_string());
    }
    if let Some(w) = opts.window {
        args.push("--window".to_string());
        args.push(format!("{:.6},{:.6},{:.6},{:.6}", w[0], w[1], w[2], w[3]));
    }
    if let Some((pw, ph)) = opts.paper_mm {
        if pw > 0.0 && ph > 0.0 {
            args.push("--paper".to_string());
            args.push(format!("{pw:.3}x{ph:.3}"));
        }
    }
    if let Some(denom) = opts.scale_denom {
        if denom > 0.0 {
            args.push("--scale".to_string());
            args.push(format!("{denom:.6}"));
        }
    }
    let (code, _stdout, stderr) = run_status(exe, &args, timeout, false)?;
    if code != 0 {
        return Err(EngineError::from_exit(code, summarize_stderr(&stderr)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_exit_codes() {
        assert_eq!(exit_code_message(5), "这张图纸没有可显示的实体");
        assert_eq!(exit_code_message(4), "这张图纸解析失败，可能加密或损坏");
        assert_eq!(exit_code_message(0), "");
    }

    #[test]
    fn checks_engine_manifest() {
        let m = EngineManifest {
            commit: "37ad047".into(),
            schema: 1,
            sha256: None,
        };
        let ok = EngineInfo {
            engine: "go-cad".into(),
            commit: "37ad04765dc304d4db9f28ff5137c4ecd1133e13".into(),
            schema: 1,
            versions: vec!["AC1004".into()],
        };
        assert!(check_engine(&m, &ok).is_ok());

        let bad = EngineInfo {
            schema: 2,
            ..ok.clone()
        };
        assert!(check_engine(&m, &bad).is_err());
    }

    #[test]
    fn missing_exe_is_reported_as_missing() {
        let res = run_scene(
            Path::new("Z:\\no-such-dir\\kurisuengine.exe"),
            Path::new("a.dwg"),
            Path::new("b.ndjson"),
            Duration::from_secs(1),
        );
        assert!(matches!(
            res,
            Err(EngineError {
                kind: ErrorKind::Missing,
                ..
            })
        ));
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}

/// 调用 `kurisuengine.exe diag --json`。输出包括版本、引擎 SHA、实体数、最近错误等。
///
/// 退出码 0 时，输出 JSON 结构：
/// {{
///   "ok": true,
///   "engine": "<engine_name>",
///   "commit": "<git-commit>",
///   "schema": 1,
///   "versions": ["..."],
///   "entities_total": <u32>,
///   "memory_peak_bytes": <u64>,
///   "last_error": "<string or null>",
/// }}
/// 退出码非 0 时返回 Err。
pub fn run_diag(exe: &Path) -> Result<DiagInfo, EngineError> {
    let args = vec!["diag".to_string(), "--json".to_string()];
    let (code, stdout, stderr) = run_status(exe, &args, Duration::from_secs(30), true)?;
    if code != 0 {
        return Err(EngineError::from_exit(code, summarize_stderr(&stderr)));
    }
    let info: DiagInfo = serde_json::from_str(stdout.trim()).map_err(|e| EngineError {
        kind: ErrorKind::Io,
        message: "引擎诊断信息解析失败".into(),
        detail: format!("{e}: {stdout}"),
    })?;
    Ok(info)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagInfo {
    pub ok: bool,
    pub engine: String,
    pub commit: String,
    pub schema: u32,
    pub versions: Vec<String>,
    pub entities_total: u32,
    pub memory_peak_bytes: u64,
    pub last_error: String,
}
