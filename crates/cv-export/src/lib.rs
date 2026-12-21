//! cv-export：视图 PNG（自绘）、整图 SVG/PDF（侧车）（DEV-DESIGN §5.7）。
//!
//! 首轮骨架：导出任务描述与侧车命令拼装。实际 PNG 写出接入 `image`，
//! SVG/PDF 走 `gocad.exe render`，在 v1 实现阶段补齐。

/// 导出目标格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Svg,
    Pdf,
}

impl ExportFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ExportFormat::Png => "png",
            ExportFormat::Svg => "svg",
            ExportFormat::Pdf => "pdf",
        }
    }
}

/// 侧车 render 命令参数（DEV-DESIGN §5.4）。
pub struct RenderRequest {
    pub input: String,
    pub output: String,
    pub format: ExportFormat,
    pub width: Option<u32>,
    pub sheets: bool,
}

impl RenderRequest {
    /// 拼装 argv（不经 shell，路径只收绝对路径）。
    pub fn to_argv(&self) -> Vec<String> {
        let mut args = vec!["render".to_string(), self.input.clone(), "--out".to_string(), self.output.clone()];
        if let Some(w) = self.width {
            args.push("--width".to_string());
            args.push(w.to_string());
        }
        if self.sheets {
            args.push("--sheets".to_string());
        }
        args
    }
}
