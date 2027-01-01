use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Windows default Traditional Chinese bold font (Microsoft JhengHei Bold).
#[allow(dead_code)]
pub const DEFAULT_WINDOWS_FONT_PATH: &str = r"C:\Windows\Fonts\msjhbd.ttc";

/// Returns the preferred default CJK font path for the current operating system.
pub fn default_font_path() -> String {
    #[cfg(target_os = "windows")]
    {
        DEFAULT_WINDOWS_FONT_PATH.to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        candidate_ui_font_paths()
            .into_iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| {
                #[cfg(target_os = "macos")]
                {
                    "/System/Library/Fonts/PingFang.ttc".to_string()
                }
                #[cfg(not(target_os = "macos"))]
                {
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc".to_string()
                }
            })
    }
}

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

/// Persistent portable configuration stored in `config.json` next to the executable
/// (or next to the `.app` bundle on macOS).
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
    /// Show 10mm safe margin dashed guide on the workspace canvas.
    #[serde(default = "default_true")]
    pub show_safe_guides: bool,
    /// Show corner crop marks outside the paper on the workspace canvas.
    #[serde(default = "default_true")]
    pub show_crop_marks: bool,
    /// Show subtle dot grid mat on the workspace canvas background.
    #[serde(default = "default_true")]
    pub show_grid_mat: bool,
    /// Show alignment crosshair and max text width guide while editing.
    #[serde(default = "default_true")]
    pub show_align_box: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            template_path: None,
            font_path: default_font_path(),
            output_dir: None,
            pos_x_ratio: 0.5,
            pos_y_ratio: 0.5,
            font_size_ratio: 0.06,
            max_text_width_ratio: 0.72,
            text_color: [9, 9, 11],
            output_mode: OutputMode::Pdf,
            dpi: 300.0,
            recent_projects: Vec::new(),
            show_safe_guides: true,
            show_crop_marks: true,
            show_grid_mat: true,
            show_align_box: true,
        }
    }
}

/// Resolves the portable data root directory for the running executable.
///
/// On Windows and Linux this is the folder containing the executable.
/// On macOS, if running inside a `.app` bundle (`.../App.app/Contents/MacOS/app`),
/// this returns the folder containing `App.app` so `config.json` and `output/`
/// remain visible in Finder and portable alongside the bundle.
pub fn portable_root_from_exe_path(exe_path: &Path) -> Result<PathBuf> {
    let exe_dir = exe_path.parent().context("無法取得執行檔所在資料夾")?;

    if exe_dir.file_name().and_then(|s| s.to_str()) == Some("MacOS") {
        if let Some(contents_dir) = exe_dir.parent() {
            if contents_dir.file_name().and_then(|s| s.to_str()) == Some("Contents") {
                if let Some(app_bundle) = contents_dir.parent() {
                    if app_bundle.extension().and_then(|s| s.to_str()) == Some("app") {
                        if let Some(bundle_parent) = app_bundle.parent() {
                            if !bundle_parent.as_os_str().is_empty() {
                                return Ok(bundle_parent.to_path_buf());
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(exe_dir.to_path_buf())
}

/// Returns the portable root directory for the currently running binary.
pub fn portable_root_dir() -> Result<PathBuf> {
    let exe_path = std::env::current_exe().context("無法取得執行檔路徑")?;
    portable_root_from_exe_path(&exe_path)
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

    /// Returns the absolute path to `config.json` in the portable root directory.
    pub fn config_file_path() -> Result<PathBuf> {
        Ok(portable_root_dir()?.join("config.json"))
    }

    /// Loads `config.json` next to the executable (or `.app` bundle), falling back to defaults if missing or invalid.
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

    /// Saves configuration to `config.json` in the portable root directory.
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
    #[cfg(target_os = "macos")]
    {
        vec![
            PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
            PathBuf::from("/System/Library/Fonts/STHeiti Medium.ttc"),
            PathBuf::from("/System/Library/Fonts/STHeiti Light.ttc"),
            PathBuf::from("/System/Library/Fonts/Hiragino Sans GB.ttc"),
            PathBuf::from("/System/Library/Fonts/Supplemental/Songti.ttc"),
            PathBuf::from("/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
            PathBuf::from("/Library/Fonts/Arial Unicode.ttf"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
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

    #[test]
    fn portable_root_detects_macos_app_bundle() {
        let exe = Path::new("/Volumes/USB/CertTool/cert-gen.app/Contents/MacOS/cert-gen");
        let root = portable_root_from_exe_path(exe).expect("resolve app bundle root");
        assert_eq!(root, PathBuf::from("/Volumes/USB/CertTool"));
    }

    #[test]
    fn portable_root_uses_exe_dir_for_standalone_binary() {
        let exe = Path::new("/opt/cert-gen/cert-gen");
        let root = portable_root_from_exe_path(exe).expect("resolve binary root");
        assert_eq!(root, PathBuf::from("/opt/cert-gen"));
    }
}
