use std::path::Path;

use anyhow::{Context, Result};
use calamine::{open_workbook_auto, Data, Reader};

/// Windows forbidden filename characters.
const WINDOWS_ILLEGAL_CHARS: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Windows reserved device names (case-insensitive, without extension).
const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Parses multi-line participant text (e.g., pasted directly from Excel).
/// Trims ASCII and full-width whitespace on each line and skips empty lines.
pub fn parse_participant_lines(input: &str) -> Vec<String> {
    input
        .lines()
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || c == '\u{3000}'))
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Reads participant names from the first worksheet (column A) of an Excel workbook (`.xlsx`).
pub fn read_participants_from_xlsx(path: &Path) -> Result<Vec<String>> {
    let mut workbook = open_workbook_auto(path)
        .with_context(|| format!("無法開啟 Excel 檔案：{}", path.display()))?;

    let first_sheet = workbook
        .sheet_names()
        .first()
        .cloned()
        .context("Excel 檔案內沒有任何工作表")?;

    let range = workbook
        .worksheet_range(&first_sheet)
        .with_context(|| format!("無法讀取工作表：{first_sheet}"))?;

    let mut names = Vec::new();
    for row in range.rows() {
        if let Some(cell) = row.first() {
            let text = match cell {
                Data::String(s) => s.clone(),
                Data::Int(i) => i.to_string(),
                Data::Float(f) => format!("{f}"),
                Data::Bool(b) => b.to_string(),
                _ => String::new(),
            };
            let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{3000}');
            if !trimmed.is_empty() {
                names.push(trimmed.to_string());
            }
        }
    }

    Ok(names)
}

/// Sanitizes a participant name so it is safe to use as part of a Windows filename.
///
/// Replaces `< > : " / \ | ? *` and control characters with `_`, trims trailing dots/spaces,
/// guards against reserved Windows device names, and falls back to `"unnamed"` if empty.
pub fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{3000}')
        .chars()
        .map(|c| {
            if WINDOWS_ILLEGAL_CHARS.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();

    let trimmed = cleaned.trim_end_matches(['.', ' ']).trim();

    if trimmed.is_empty() {
        return "unnamed".to_string();
    }

    let upper = trimmed.to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&upper.as_str()) {
        return format!("_{trimmed}");
    }

    trimmed.to_string()
}

/// Formats an indexed PNG filename such as `001_王小明.png` to avoid duplicate name collisions.
pub fn indexed_png_filename(index_one_based: usize, name: &str) -> String {
    let safe = sanitize_filename(name);
    format!("{index_one_based:03}_{safe}.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_replaces_windows_illegal_chars() {
        assert_eq!(
            sanitize_filename(r#"A<B>C:D"E/F\G|H?I*J"#),
            "A_B_C_D_E_F_G_H_I_J"
        );
        assert_eq!(sanitize_filename("王小明 / 部門"), "王小明 _ 部門");
    }

    #[test]
    fn sanitize_filename_handles_empty_and_dots() {
        assert_eq!(sanitize_filename(""), "unnamed");
        assert_eq!(sanitize_filename("   \u{3000}  "), "unnamed");
        assert_eq!(sanitize_filename("..."), "unnamed");
        assert_eq!(sanitize_filename("張三...  "), "張三");
    }

    #[test]
    fn sanitize_filename_handles_reserved_windows_names() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("LPT1"), "_LPT1");
    }

    #[test]
    fn parse_participant_lines_trims_and_skips_empty() {
        let input = "\r\n  王小明 \t\n\n\u{3000}陳大文\u{3000}\r\n   \nAlex Lin  \n";
        let parsed = parse_participant_lines(input);
        assert_eq!(parsed, vec!["王小明", "陳大文", "Alex Lin"]);
    }

    #[test]
    fn indexed_png_filename_pads_and_sanitizes() {
        assert_eq!(indexed_png_filename(1, "王小明"), "001_王小明.png");
        assert_eq!(indexed_png_filename(42, "A/B:C"), "042_A_B_C.png");
        assert_eq!(indexed_png_filename(1000, "Test"), "1000_Test.png");
    }
}
