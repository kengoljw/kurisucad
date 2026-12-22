//! cv-engine：侧车定位、启动、超时、退出码与错误码映射（DEV-DESIGN §5.4）。
//!
//! 侧车 `gocad.exe` 的契约：
//!   - 参数直接 argv，不经 shell；路径只收绝对路径。
//!   - stdout 只放数据；错误与日志走 stderr，一行一个 JSON。
//!   - 退出码：0 成功；2 参数错；3 不支持；4 解析失败；5 空图；6 写盘失败。
//!   - 超时由主进程判定（默认 120 s），超时杀子进程并返回 Timeout。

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

/// 侧车调用失败的类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// 找不到 gocad.exe。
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
            ExitCode::Ok => ErrorKind::Io,
        };
        let message = if code == 0 || exit_code_message(code).is_empty() {
            "引擎调用失败".to_string()
        } else {
            exit_code_message(code).to_string()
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

/// 定位侧车 gocad.exe：
///   1. 环境变量 `CADVIEW_GOCAD` / `GOCAD_EXE`；
///   2. 主程序所在目录；
///   3. 从主程序目录逐级向上（最多 4 层，兼容 cargo run 的 target/debug）；
///   4. 当前工作目录。
pub fn locate_sidecar() -> Option<PathBuf> {
    for key in ["CADVIEW_GOCAD", "GOCAD_EXE"] {
        if let Some(p) = std::env::var_os(key) {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let name = if cfg!(windows) { "gocad.exe" } else { "gocad" };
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
    if let Ok(cwd) = std::env::current_dir() {
        let cand = cwd.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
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
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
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

/// 带超时等待子进程，返回 `Ok(exit_code)` 或超时错误。
fn wait_with_timeout(child: &mut std::process::Child, timeout: Duration) -> Result<i32, EngineError> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code().unwrap_or(1)),
            Ok(None) => {
                if Instant::now() >= deadline {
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
    cmd.args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped());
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
                "引擎文件 gocad.exe 丢失，请重新解压整包".into()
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

    let code = wait_with_timeout(&mut child, timeout)?;
    let stderr = stderr_reader.join().unwrap_or_default();
    let stdout = stdout_reader.join().unwrap_or_default();
    Ok((code, stdout, stderr))
}

fn absolute(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// 调用 `gocad.exe version --json`，做 engine.json 校验（若清单存在）。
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

/// 调用 `gocad.exe scene <input> --out <scene.ndjson>`。
///
/// `input` 与 `out` 会被规范化为绝对路径；`out` 的父目录需已存在。
pub fn run_scene(
    exe: &Path,
    input: &Path,
    out: &Path,
    timeout: Duration,
) -> Result<(), EngineError> {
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
}

/// 调用 `gocad.exe render <input> --out <file> [--width N] [--sheets]`。
pub fn run_render(
    exe: &Path,
    input: &Path,
    out: &Path,
    opts: &RenderOptions,
    timeout: Duration,
) -> Result<(), EngineError> {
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
        };
        let ok = EngineInfo {
            engine: "go-cad".into(),
            commit: "37ad04765dc304d4db9f28ff5137c4ecd1133e13".into(),
            schema: 1,
            versions: vec!["AC1004".into()],
        };
        assert!(check_engine(&m, &ok).is_ok());

        let bad = EngineInfo { schema: 2, ..ok.clone() };
        assert!(check_engine(&m, &bad).is_err());
    }

    #[test]
    fn missing_exe_is_reported_as_missing() {
        let res = run_scene(
            Path::new("Z:\\no-such-dir\\gocad.exe"),
            Path::new("a.dwg"),
            Path::new("b.ndjson"),
            Duration::from_secs(1),
        );
        assert!(matches!(res, Err(EngineError { kind: ErrorKind::Missing, .. })));
    }
}
