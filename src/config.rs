use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Windows default Traditional Chinese bold font (Microsoft JhengHei Bold).
pub const DEFAULT_WINDOWS_FONT_PATH: &str = r"C:\Windows\Fonts\msjhbd.ttc";

/// Output export format selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OutputMode {
    /// Merged multi-page PDF (recommended for bulk printing).
    #[default]
    Pdf,
    /// ZIP archive containing individual indexed PNG files (`001_Name.png`).
    Zip,
}

impl OutputMode {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Pdf => "合併多頁 PDF（適合批次列印）",
            Self::Zip => "個別 PNG 壓縮檔（ZIP）",
        }
    }
}

/// Persistent portable configuration stored in `config.json` next to the executable.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub template_path: Option<String>,
    pub font_path: String,
    pub output_dir: Option<String>,
    /// Normalized horizontal center position (0.0..=1.0).
    pub pos_x_ratio: f32,
    /// Normalized vertical center position (0.0..=1.0).
    pub pos_y_ratio: f32,
    /// Desired font size expressed as a ratio of the template image height.
    pub font_size_ratio: f32,
    /// Maximum allowed text width as a ratio of the template image width.
    pub max_text_width_ratio: f32,
    /// RGB text color.
    pub text_color: [u8; 3],
    /// Selected export mode.
    pub output_mode: OutputMode,
    /// PDF export resolution in DPI.
    pub dpi: f32,
    /// Recently opened `.certproj` project paths (most recent first, max 10).
    pub recent_projects: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            template_path: None,
            font_path: DEFAULT_WINDOWS_FONT_PATH.to_string(),
            output_dir: None,
            pos_x_ratio: 0.5,
            pos_y_ratio: 0.5,
            font_size_ratio: 0.06,
            max_text_width_ratio: 0.72,
            text_color: [32, 32, 32],
            output_mode: OutputMode::Pdf,
            dpi: 300.0,
            recent_projects: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Clamps numeric fields to safe ranges so malformed configs cannot crash rendering.
    pub fn sanitized(mut self) -> Self {
        self.pos_x_ratio = self.pos_x_ratio.clamp(0.0, 1.0);
        self.pos_y_ratio = self.pos_y_ratio.clamp(0.0, 1.0);
        self.font_size_ratio = self.font_size_ratio.clamp(0.01, 0.30);
        self.max_text_width_ratio = self.max_text_width_ratio.clamp(0.10, 0.98);
        if !self.dpi.is_finite() || self.dpi < 72.0 || self.dpi > 1200.0 {
            self.dpi = 300.0;
        }
        self
    }

    /// Returns the absolute path to `config.json` next to the running executable.
    pub fn config_file_path() -> Result<PathBuf> {
        let exe_path = std::env::current_exe().context("無法取得執行檔路徑")?;
        let exe_dir = exe_path.parent().context("無法取得執行檔所在資料夾")?;
        Ok(exe_dir.join("config.json"))
    }

    /// Loads `config.json` next to the executable, falling back to defaults if missing or invalid.
    pub fn load() -> Self {
        let Ok(path) = Self::config_file_path() else {
            return Self::default();
        };
        Self::load_from_path(&path).unwrap_or_default()
    }

    /// Loads configuration from an explicit file path.
    pub fn load_from_path(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path).context("無法讀取設定檔 config.json")?;
        let parsed: Self = serde_json::from_str(&content).context("設定檔 config.json 格式錯誤")?;
        Ok(parsed.sanitized())
    }

    /// Saves configuration to `config.json` next to the executable.
    pub fn save(&self) -> Result<()> {
        let path = Self::config_file_path()?;
        self.save_to_path(&path)
    }

    /// Saves configuration to an explicit file path.
    pub fn save_to_path(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).context("無法序列化設定檔")?;
        fs::write(path, json).context("無法寫入設定檔 config.json")?;
        Ok(())
    }

    /// Moves `path` to the front of `recent_projects` and caps the list at 10 items.
    pub fn add_recent_project(&mut self, path: &Path) {
        let path_str = path.to_string_lossy().to_string();
        self.recent_projects.retain(|p| p != &path_str);
        self.recent_projects.insert(0, path_str);
        self.recent_projects.truncate(10);
    }

    /// Removes `path` from `recent_projects`.
    pub fn remove_recent_project(&mut self, path: &str) {
        self.recent_projects.retain(|p| p != path);
    }
}

/// Candidate system CJK font paths ordered by preference.
pub fn candidate_ui_font_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        vec![
            PathBuf::from(r"C:\Windows\Fonts\msjhbd.ttc"),
            PathBuf::from(r"C:\Windows\Fonts\msjh.ttc"),
            PathBuf::from(r"C:\Windows\Fonts\kaiu.ttf"),
            PathBuf::from(r"C:\Windows\Fonts\mingliu.ttc"),
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"),
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_clamps_out_of_range_values() {
        let cfg = AppConfig {
            pos_x_ratio: -0.5,
            pos_y_ratio: 1.8,
            font_size_ratio: 0.0,
            max_text_width_ratio: 2.0,
            dpi: f32::NAN,
            ..Default::default()
        }
        .sanitized();

        assert_eq!(cfg.pos_x_ratio, 0.0);
        assert_eq!(cfg.pos_y_ratio, 1.0);
        assert_eq!(cfg.font_size_ratio, 0.01);
        assert_eq!(cfg.max_text_width_ratio, 0.98);
        assert_eq!(cfg.dpi, 300.0);
    }

    #[test]
    fn config_round_trip_serialization() {
        let original = AppConfig {
            template_path: Some("template.png".to_string()),
            pos_x_ratio: 0.42,
            pos_y_ratio: 0.61,
            output_mode: OutputMode::Zip,
            ..Default::default()
        };
        let json = serde_json::to_string(&original).expect("serialize");
        let restored: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(restored.template_path.as_deref(), Some("template.png"));
        assert!((restored.pos_x_ratio - 0.42).abs() < 1e-6);
        assert!((restored.pos_y_ratio - 0.61).abs() < 1e-6);
        assert_eq!(restored.output_mode, OutputMode::Zip);
    }
}
