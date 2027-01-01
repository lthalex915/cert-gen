use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{default_font_path, AppConfig, OutputMode};
use crate::io::sanitize_filename;

/// File extension used for saved `cert-gen` project files.
pub const PROJECT_FILE_EXT: &str = "certproj";

/// Built-in layout preset shown in the Templates view and New Project Wizard.
#[derive(Debug, Clone)]
pub struct ProjectTemplate {
    pub id: &'static str,
    pub code: &'static str,
    pub category: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub description: &'static str,
    pub is_portrait: bool,
    pub pos_x_ratio: f32,
    pub pos_y_ratio: f32,
    pub font_size_ratio: f32,
    pub max_text_width_ratio: f32,
    pub text_color: [u8; 3],
    pub output_mode: OutputMode,
}

/// Returns built-in certificate layout templates with non-IT friendly defaults.
pub fn builtin_templates() -> Vec<ProjectTemplate> {
    vec![
        ProjectTemplate {
            id: "event_landscape",
            code: "TPL-01",
            category: "典禮獎狀",
            name: "01 / 活動參與證書",
            subtitle: "297×210mm",
            description: "雙線古典框、置中標準排版，適合講座、論壇與社區活動。",
            is_portrait: false,
            pos_x_ratio: 0.50,
            pos_y_ratio: 0.52,
            font_size_ratio: 0.065,
            max_text_width_ratio: 0.72,
            text_color: [9, 9, 11],
            output_mode: OutputMode::Pdf,
        },
        ProjectTemplate {
            id: "workshop_landscape",
            code: "TPL-02",
            category: "課程結業",
            name: "02 / 工作坊結業證書",
            subtitle: "297×210mm",
            description: "現代網格分隔線、深藍典雅字色，適合課程培訓與工作坊結業。",
            is_portrait: false,
            pos_x_ratio: 0.50,
            pos_y_ratio: 0.48,
            font_size_ratio: 0.060,
            max_text_width_ratio: 0.76,
            text_color: [22, 54, 102],
            output_mode: OutputMode::Pdf,
        },
        ProjectTemplate {
            id: "appreciation_portrait",
            code: "TPL-03",
            category: "典禮獎狀",
            name: "03 / 感謝狀／表揚狀",
            subtitle: "210×297mm",
            description: "建築感幾何角標、寬敞留白，姓名位置偏上方抬頭處。",
            is_portrait: true,
            pos_x_ratio: 0.50,
            pos_y_ratio: 0.36,
            font_size_ratio: 0.055,
            max_text_width_ratio: 0.70,
            text_color: [68, 42, 18],
            output_mode: OutputMode::Pdf,
        },
        ProjectTemplate {
            id: "blank_custom",
            code: "TPL-04",
            category: "自由排版",
            name: "04 / 空白自由排版",
            subtitle: "通用比例",
            description: "極簡壓印徽章預設，進入工作區後可自由拖曳並匯出 PDF 或 ZIP。",
            is_portrait: false,
            pos_x_ratio: 0.50,
            pos_y_ratio: 0.50,
            font_size_ratio: 0.060,
            max_text_width_ratio: 0.75,
            text_color: [9, 9, 11],
            output_mode: OutputMode::Zip,
        },
    ]
}

/// Portable project file (`.certproj` JSON) storing all settings for one certificate batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFile {
    pub project_name: String,
    pub event_name: String,
    pub template_preset_id: Option<String>,
    pub template_path: Option<String>,
    pub font_path: String,
    pub output_dir: Option<String>,
    pub participants_text: String,
    pub pos_x_ratio: f32,
    pub pos_y_ratio: f32,
    pub font_size_ratio: f32,
    pub max_text_width_ratio: f32,
    pub text_color: [u8; 3],
    pub output_mode: OutputMode,
    pub dpi: f32,
}

impl Default for ProjectFile {
    fn default() -> Self {
        Self {
            project_name: "未命名證書專案".to_string(),
            event_name: String::new(),
            template_preset_id: None,
            template_path: None,
            font_path: default_font_path(),
            output_dir: None,
            participants_text: String::new(),
            pos_x_ratio: 0.50,
            pos_y_ratio: 0.50,
            font_size_ratio: 0.06,
            max_text_width_ratio: 0.72,
            text_color: [32, 32, 32],
            output_mode: OutputMode::Pdf,
            dpi: 300.0,
        }
    }
}

impl ProjectFile {
    /// Creates a new project initialized from the user's current `AppConfig` defaults.
    pub fn from_config_defaults(config: &AppConfig) -> Self {
        Self {
            font_path: config.font_path.clone(),
            output_dir: config.output_dir.clone(),
            pos_x_ratio: config.pos_x_ratio,
            pos_y_ratio: config.pos_y_ratio,
            font_size_ratio: config.font_size_ratio,
            max_text_width_ratio: config.max_text_width_ratio,
            text_color: config.text_color,
            output_mode: config.output_mode,
            dpi: config.dpi,
            ..Default::default()
        }
    }

    /// Applies a built-in layout template preset to this project.
    pub fn apply_template(&mut self, tpl: &ProjectTemplate) {
        self.template_preset_id = Some(tpl.id.to_string());
        self.pos_x_ratio = tpl.pos_x_ratio;
        self.pos_y_ratio = tpl.pos_y_ratio;
        self.font_size_ratio = tpl.font_size_ratio;
        self.max_text_width_ratio = tpl.max_text_width_ratio;
        self.text_color = tpl.text_color;
        self.output_mode = tpl.output_mode;
    }

    /// Clamps numeric fields to safe ranges.
    pub fn sanitized(mut self) -> Self {
        if self.project_name.trim().is_empty() {
            self.project_name = "未命名證書專案".to_string();
        }
        self.pos_x_ratio = self.pos_x_ratio.clamp(0.0, 1.0);
        self.pos_y_ratio = self.pos_y_ratio.clamp(0.0, 1.0);
        self.font_size_ratio = self.font_size_ratio.clamp(0.01, 0.30);
        self.max_text_width_ratio = self.max_text_width_ratio.clamp(0.10, 0.98);
        if !self.dpi.is_finite() || self.dpi < 72.0 || self.dpi > 1200.0 {
            self.dpi = 300.0;
        }
        self
    }

    /// Loads a `.certproj` file from disk.
    pub fn load_from_path(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("無法讀取專案檔：{}", path.display()))?;
        let parsed: Self = serde_json::from_str(&content)
            .with_context(|| format!("專案檔格式錯誤：{}", path.display()))?;
        Ok(parsed.sanitized())
    }

    /// Saves this project as a pretty JSON `.certproj` file.
    ///
    /// Paths located inside the project file's directory are written as relative paths
    /// using forward slashes (`/`) so the project folder can be moved freely between
    /// Windows and macOS.
    pub fn save_to_path(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("無法建立專案資料夾：{}", parent.display()))?;
            }
        }
        let mut portable = self.clone();
        if let Some(parent) = path.parent() {
            let base = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            portable.template_path = portable
                .template_path
                .as_deref()
                .map(|p| make_portable_path(base, p));
            portable.output_dir = portable
                .output_dir
                .as_deref()
                .map(|p| make_portable_path(base, p));
            if !portable.font_path.trim().is_empty() {
                portable.font_path = make_portable_path(base, &portable.font_path);
            }
        }
        let json = serde_json::to_string_pretty(&portable).context("無法序列化專案檔")?;
        fs::write(path, json).with_context(|| format!("無法儲存專案檔：{}", path.display()))?;
        Ok(())
    }

    /// Resolves `template_path` relative to `project_path`'s parent directory, handling
    /// cross-platform separators and falling back to a sibling file with the same name.
    pub fn resolve_template_path(&self, project_path: Option<&Path>) -> Option<PathBuf> {
        let raw = self.template_path.as_deref()?;
        resolve_portable_path(project_path.and_then(|p| p.parent()), raw)
    }

    /// Resolves `font_path` relative to `project_path`'s parent directory.
    pub fn resolve_font_path(&self, project_path: Option<&Path>) -> Option<PathBuf> {
        resolve_portable_path(project_path.and_then(|p| p.parent()), &self.font_path)
    }

    /// Resolves `output_dir` relative to `project_path`'s parent directory.
    /// Returns `None` if unset or if it is an absolute path from another operating system.
    pub fn resolve_output_dir(&self, project_path: Option<&Path>) -> Option<PathBuf> {
        let raw = self.output_dir.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        if is_foreign_abs_path(raw) {
            return None;
        }
        let normalized = normalize_separators_for_current_os(raw);
        let p = PathBuf::from(&normalized);
        if p.is_relative() {
            if let Some(dir) = project_path.and_then(|pp| pp.parent()) {
                return Some(dir.join(p));
            }
        }
        Some(p)
    }

    /// Returns a friendly output filename derived from `event_name` (or `certificates`).
    pub fn suggested_output_filename(&self) -> String {
        let base = if !self.event_name.trim().is_empty() {
            sanitize_filename(&self.event_name)
        } else {
            "certificates".to_string()
        };
        let ext = match self.output_mode {
            OutputMode::Pdf => "pdf",
            OutputMode::Zip => "zip",
        };
        format!("{base}.{ext}")
    }
}

/// Returns `true` if `raw` looks like a Windows absolute path (e.g. `C:\...`, `C:/...`, or `\\server\...`).
pub fn is_windows_abs_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    raw.starts_with(r"\\")
}

/// Returns `true` if `raw` looks like a Unix/macOS absolute path (starts with `/`).
pub fn is_unix_abs_path(raw: &str) -> bool {
    raw.starts_with('/')
}

/// Returns `true` if `raw` is an absolute path belonging to a different OS family.
pub fn is_foreign_abs_path(raw: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        is_unix_abs_path(raw)
    }
    #[cfg(not(target_os = "windows"))]
    {
        is_windows_abs_path(raw)
    }
}

/// Extracts the final filename component across both `/` and `\` separators.
pub fn extract_portable_filename(raw: &str) -> Option<&str> {
    raw.rsplit(['/', '\\']).find(|seg| !seg.is_empty())
}

/// Converts backslashes to forward slashes on Unix/macOS so Windows-saved relative paths resolve.
fn normalize_separators_for_current_os(raw: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        raw.to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.replace('\\', "/")
    }
}

/// Formats `target_raw` as a forward-slash relative path if it resides inside `base_dir`.
/// Otherwise returns it normalized (if already relative) or unchanged (if external absolute).
pub fn make_portable_path(base_dir: &Path, target_raw: &str) -> String {
    let trimmed = target_raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let target_path = Path::new(trimmed);
    if target_path.is_relative() && !is_windows_abs_path(trimmed) && !is_unix_abs_path(trimmed) {
        return trimmed.replace('\\', "/");
    }

    if let Ok(rel) = target_path.strip_prefix(base_dir) {
        return rel.to_string_lossy().replace('\\', "/");
    }

    if let (Ok(canon_base), Ok(canon_target)) =
        (fs::canonicalize(base_dir), fs::canonicalize(target_path))
    {
        if let Ok(rel) = canon_target.strip_prefix(&canon_base) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }

    trimmed.to_string()
}

/// Resolves a stored project path across Windows and macOS.
///
/// - If `raw` is a foreign OS absolute path (e.g. `C:\Users\...\bg.png` on macOS),
///   checks whether a file with the same filename exists directly next to the `.certproj`.
/// - If `raw` is a relative path (with `/` or `\`), resolves it relative to `project_dir`.
/// - If `raw` is a native absolute path that does not exist, also checks for a sibling file
///   with the same filename inside `project_dir`.
pub fn resolve_portable_path(project_dir: Option<&Path>, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if is_foreign_abs_path(trimmed) {
        if let (Some(dir), Some(fname)) = (project_dir, extract_portable_filename(trimmed)) {
            let sibling = dir.join(fname);
            if sibling.exists() {
                return Some(sibling);
            }
        }
        return None;
    }

    let normalized = normalize_separators_for_current_os(trimmed);
    let candidate = PathBuf::from(&normalized);

    if candidate.is_absolute() {
        if candidate.exists() {
            return Some(candidate);
        }
        if let (Some(dir), Some(fname)) = (project_dir, extract_portable_filename(trimmed)) {
            let sibling = dir.join(fname);
            if sibling.exists() {
                return Some(sibling);
            }
        }
        return Some(candidate);
    }

    if let Some(dir) = project_dir {
        Some(dir.join(candidate))
    } else {
        Some(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_file_round_trip_and_sanitize() {
        let mut p = ProjectFile {
            project_name: "   ".to_string(),
            event_name: "2027 春季年會 / 工作坊".to_string(),
            pos_x_ratio: 1.5,
            pos_y_ratio: -0.2,
            participants_text: "王小明\n陳大文".to_string(),
            ..Default::default()
        };
        let tpl = &builtin_templates()[1];
        p.apply_template(tpl);

        let json = serde_json::to_string(&p).expect("serialize project");
        let restored = serde_json::from_str::<ProjectFile>(&json)
            .expect("deserialize project")
            .sanitized();

        assert_eq!(restored.project_name, "未命名證書專案");
        assert_eq!(
            restored.template_preset_id.as_deref(),
            Some("workshop_landscape")
        );
        assert_eq!(restored.text_color, [22, 54, 102]);
        assert_eq!(restored.participants_text, "王小明\n陳大文");
    }

    #[test]
    fn suggested_output_filename_uses_sanitized_event_name() {
        let p = ProjectFile {
            event_name: "Annual Summit: 2027/01".to_string(),
            output_mode: OutputMode::Pdf,
            ..Default::default()
        };
        assert_eq!(p.suggested_output_filename(), "Annual Summit_ 2027_01.pdf");

        let empty = ProjectFile {
            event_name: "   ".to_string(),
            output_mode: OutputMode::Zip,
            ..Default::default()
        };
        assert_eq!(empty.suggested_output_filename(), "certificates.zip");
    }

    #[test]
    fn builtin_templates_have_valid_normalized_ratios() {
        let templates = builtin_templates();
        assert!(templates.len() >= 3);
        for t in templates {
            assert!((0.0..=1.0).contains(&t.pos_x_ratio));
            assert!((0.0..=1.0).contains(&t.pos_y_ratio));
            assert!((0.01..=0.30).contains(&t.font_size_ratio));
            assert!((0.10..=0.98).contains(&t.max_text_width_ratio));
        }
    }

    #[test]
    fn detects_windows_and_unix_abs_paths() {
        assert!(is_windows_abs_path(r"C:\Users\Alex\bg.png"));
        assert!(is_windows_abs_path("D:/cert/bg.png"));
        assert!(is_windows_abs_path(r"\\server\share\bg.png"));
        assert!(!is_windows_abs_path("assets/bg.png"));
        assert!(!is_windows_abs_path("/Users/alex/bg.png"));

        assert!(is_unix_abs_path("/Users/alex/bg.png"));
        assert!(!is_unix_abs_path("assets/bg.png"));
        assert!(!is_unix_abs_path(r"C:\Users\Alex\bg.png"));
    }

    #[test]
    fn extract_portable_filename_supports_both_separators() {
        assert_eq!(
            extract_portable_filename(r"C:\Users\Alex\cert\template.png"),
            Some("template.png")
        );
        assert_eq!(
            extract_portable_filename("/Users/alex/cert/template.png"),
            Some("template.png")
        );
        assert_eq!(extract_portable_filename(r"assets\bg.png"), Some("bg.png"));
    }

    #[test]
    fn make_portable_path_relativizes_and_normalizes_separators() {
        let base = Path::new("/tmp/my_cert_project");
        assert_eq!(
            make_portable_path(base, "/tmp/my_cert_project/assets/bg.png"),
            "assets/bg.png"
        );
        assert_eq!(make_portable_path(base, r"assets\bg.png"), "assets/bg.png");
        assert_eq!(
            make_portable_path(base, "/other/dir/font.ttf"),
            "/other/dir/font.ttf"
        );
    }

    #[test]
    fn resolve_portable_path_handles_windows_relative_and_sibling_fallback() {
        let dir = std::env::temp_dir().join("cert_gen_portable_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let sibling_bg = dir.join("bg.png");
        fs::write(&sibling_bg, b"fake").expect("write dummy bg");

        // Foreign Windows absolute path falls back to sibling file inside project dir.
        #[cfg(not(target_os = "windows"))]
        {
            let resolved = resolve_portable_path(Some(&dir), r"C:\Users\Alex\Desktop\bg.png");
            assert_eq!(resolved, Some(sibling_bg.clone()));

            // Windows-style relative path resolves cleanly with forward slashes.
            let rel = resolve_portable_path(Some(&dir), r"sub\bg.png");
            assert_eq!(rel, Some(dir.join("sub/bg.png")));

            // Foreign output_dir returns None so the app falls back to portable output dir.
            let p = ProjectFile {
                output_dir: Some(r"C:\Users\Alex\out".to_string()),
                ..Default::default()
            };
            assert!(p
                .resolve_output_dir(Some(&dir.join("a.certproj")))
                .is_none());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
