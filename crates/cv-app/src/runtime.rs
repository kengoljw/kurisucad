//! 绿色运行时目录：配置 / 日志落盘，只读目录降级到系统临时目录。
//!
//! 规则（DEV-DESIGN §5.8）：
//!   - 优先 `.\data\logs\cadview-YYYYMMDD.log`；
//!   - 程序目录不可写（只读介质）时改用 `%TEMP%\cadview-<pid>`，退出删除；
//!   - 不写注册表、不联网。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Runtime {
    pub data_dir: PathBuf,
    log_file: PathBuf,
    temp: bool,
    started: std::time::Instant,
}

/// 用户配置（data/cadview.toml）。
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub dark: bool,
    pub show_layers: bool,
    pub show_info: bool,
    pub width: f32,
    pub height: f32,
    /// 左侧图层面板宽度（像素，可拖动边缘调整并记住）。
    pub layers_width: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            dark: false,
            show_layers: true,
            show_info: true,
            width: 1200.0,
            height: 760.0,
            layers_width: 260.0,
        }
    }
}

impl Runtime {
    pub fn init() -> Self {
        let mut temp = false;
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let preferred = exe_dir.join("data");
        let data_dir = if ensure_writable(&preferred) {
            preferred
        } else {
            temp = true;
            let fallback = std::env::temp_dir().join(format!("cadview-{}", std::process::id()));
            ensure_writable(&fallback);
            fallback
        };
        let logs = data_dir.join("logs");
        let _ = fs::create_dir_all(&logs);
        let _ = fs::create_dir_all(data_dir.join("cache"));
        let _ = fs::create_dir_all(data_dir.join("tmp"));
        let log_file = logs.join(format!("cadview-{}.log", date_stamp()));
        let rt = Runtime {
            data_dir,
            log_file,
            temp,
            started: std::time::Instant::now(),
        };
        rt.log(&format!(
            "启动 data_dir={} temp={}",
            rt.data_dir.display(),
            rt.temp
        ));
        rt
    }

    pub fn load_config(&self) -> Config {
        let path = self.data_dir.join("cadview.toml");
        let mut cfg = Config::default();
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let key = k.trim();
                let val = v.trim().eq_ignore_ascii_case("true");
                match key {
                    "dark" => cfg.dark = val,
                    "show_layers" => cfg.show_layers = val,
                    "show_info" => cfg.show_info = val,
                    "width" => {
                        if let Ok(v) = v.trim().parse::<f32>() {
                            if (640.0..=4000.0).contains(&v) {
                                cfg.width = v;
                            }
                        }
                    }
                    "height" => {
                        if let Ok(v) = v.trim().parse::<f32>() {
                            if (480.0..=3000.0).contains(&v) {
                                cfg.height = v;
                            }
                        }
                    }
                    "layers_width" => {
                        if let Ok(v) = v.trim().parse::<f32>() {
                            if (160.0..=640.0).contains(&v) {
                                cfg.layers_width = v;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn save_config(&self, cfg: &Config) -> Result<(), String> {
        let path = self.data_dir.join("cadview.toml");
        let text = format!(
            "dark = {}\nshow_layers = {}\nshow_info = {}\nwidth = {:.0}\nheight = {:.0}\nlayers_width = {:.0}\n",
            cfg.dark, cfg.show_layers, cfg.show_info, cfg.width, cfg.height, cfg.layers_width
        );
        atomic_write(&path, &text).map_err(|e| {
            let msg = format!("保存配置失败：{}: {e}", path.display());
            self.log(&msg);
            msg
        })
    }

    /// 读取最近打开列表（data/recent.txt，一行一个绝对路径）。
    pub fn load_recent(&self) -> Vec<String> {
        let path = self.data_dir.join("recent.txt");
        fs::read_to_string(path)
            .map(|t| {
                t.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .take(10)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 记录最近打开（去重、最多 10 条），写回 data/recent.txt。
    pub fn add_recent(&self, file: &std::path::Path) -> Vec<String> {
        let entry = file.to_string_lossy().to_string();
        let mut list = self.load_recent();
        list.retain(|x| x != &entry);
        list.insert(0, entry);
        list.truncate(10);
        let path = self.data_dir.join("recent.txt");
        if let Err(e) = atomic_write(&path, &list.join("\n")) {
            self.log(&format!("保存最近文件失败：{}: {e}", path.display()));
        }
        list
    }

    /// 自启动起经过的毫秒数（冷启动日志用）。
    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    pub fn log(&self, msg: &str) {
        let line = format!("[{}] {}\n", time_stamp(), msg);
        // 单文件上限 5 MB：超限先轮转为 .old 再重开（按天文件 + 单文件轮转）。
        const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
        if let Ok(meta) = fs::metadata(&self.log_file) {
            if meta.len() > MAX_LOG_BYTES {
                let old = self.log_file.with_extension("log.old");
                if fs::rename(&self.log_file, &old).is_err() {
                    let _ = fs::remove_file(&self.log_file);
                }
            }
        }
        let path = if self.log_file.exists() {
            self.log_file.clone()
        } else {
            self.log_file.clone()
        };
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// 同目录 .tmp + rename 原子写，避免半截文件。
fn atomic_write(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.temp {
            let _ = fs::remove_dir_all(&self.data_dir);
        }
    }
}

fn ensure_writable(dir: &std::path::Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".write-test-{}", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn local_parts() -> Option<(i64, u32, u32, u32)> {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lpSystemTime: *mut SystemTime);
    }
    let mut st = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    if st.year < 1970 {
        return None;
    }
    let rem = st.hour as u32 * 3600 + st.minute as u32 * 60 + st.second as u32;
    Some((st.year as i64, st.month as u32, st.day as u32, rem))
}

fn now_parts() -> (i64, u32, u32, u32) {
    #[cfg(windows)]
    if let Some(p) = local_parts() {
        return p;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    (y as i64, m, d, rem as u32)
}

/// 把 1970-01-01 起的天数转为 (年, 月, 日)（Howard Hinnant 算法）。
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m, d)
}

pub fn date_stamp() -> String {
    let (y, m, d, _) = now_parts();
    format!("{y:04}{m:02}{d:02}")
}

pub fn time_stamp() -> String {
    let (y, m, d, rem) = now_parts();
    let h = rem / 3600;
    let mi = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}
