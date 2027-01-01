use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;

use ab_glyph::{Font, FontArc, FontVec, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{ImageFormat, Rgba, RgbaImage};
use imageproc::drawing::draw_text_mut;
use printpdf::{ColorBits, ColorSpace, Image, ImageTransform, ImageXObject, Mm, PdfDocument, Px};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::io::indexed_png_filename;

/// Parameters controlling how participant names are rendered onto a certificate template.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub pos_x_ratio: f32,
    pub pos_y_ratio: f32,
    pub font_size_ratio: f32,
    pub max_text_width_ratio: f32,
    pub text_color: [u8; 3],
}

/// Metrics returned after laying out a single name on a template.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct RenderMetrics {
    pub applied_font_size: f32,
    pub text_width: f32,
    pub max_width: f32,
    pub was_shrunk: bool,
}

/// Loads a `.ttf`, `.otf`, or `.ttc` (index 0) font file from disk into an `ab_glyph::FontArc`.
pub fn load_font_arc(path: &Path) -> Result<FontArc> {
    let bytes = fs::read(path).with_context(|| format!("無法讀取字型檔案：{}", path.display()))?;
    let font_vec = FontVec::try_from_vec_and_index(bytes, 0).with_context(|| {
        format!(
            "無法解析字型檔案（僅支援 .ttf / .otf / .ttc）：{}",
            path.display()
        )
    })?;
    Ok(FontArc::from(font_vec))
}

/// Measures the horizontal advance width of `text` rendered with `font` at `scale`.
pub fn measure_text_width(font: &FontArc, text: &str, scale: PxScale) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let scaled = font.as_scaled(scale);
    let mut width = 0.0f32;
    let mut prev_glyph = None;

    for ch in text.chars() {
        let glyph_id = scaled.glyph_id(ch);
        if let Some(prev) = prev_glyph {
            width += scaled.kern(prev, glyph_id);
        }
        width += scaled.h_advance(glyph_id);
        prev_glyph = Some(glyph_id);
    }

    width.max(0.0)
}

/// Pure scaling calculation that shrinks `desired_size` so a line measuring `measured_width`
/// fits within `max_width`, without going below `min_size`.
pub fn compute_scaled_font_size(
    measured_width: f32,
    desired_size: f32,
    max_width: f32,
    min_size: f32,
) -> (f32, bool) {
    if desired_size <= 0.0 || max_width <= 0.0 || measured_width <= max_width {
        return (desired_size.max(min_size), false);
    }
    let ratio = max_width / measured_width;
    let shrunk = (desired_size * ratio).max(min_size);
    (shrunk, shrunk < desired_size)
}

/// Computes the final font size and measured width so `text` fits inside `max_width`.
pub fn fit_font_size(
    font: &FontArc,
    text: &str,
    desired_size: f32,
    max_width: f32,
    min_size: f32,
) -> (f32, f32, bool) {
    let initial_width = measure_text_width(font, text, PxScale::from(desired_size));
    let (candidate_size, was_shrunk) =
        compute_scaled_font_size(initial_width, desired_size, max_width, min_size);
    let final_width = measure_text_width(font, text, PxScale::from(candidate_size));

    if final_width > max_width && candidate_size > min_size {
        let (adjusted_size, _) =
            compute_scaled_font_size(final_width, candidate_size, max_width, min_size);
        let adjusted_width = measure_text_width(font, text, PxScale::from(adjusted_size));
        (adjusted_size, adjusted_width, true)
    } else {
        (candidate_size, final_width, was_shrunk)
    }
}

/// Draws `text` centered at `(opts.pos_x_ratio * width, opts.pos_y_ratio * height)` on `img`.
pub fn draw_centered_name(
    img: &mut RgbaImage,
    font: &FontArc,
    text: &str,
    opts: &RenderOptions,
) -> RenderMetrics {
    let img_w = img.width() as f32;
    let img_h = img.height() as f32;
    let desired_size = (img_h * opts.font_size_ratio).max(12.0);
    let max_width = (img_w * opts.max_text_width_ratio).max(16.0);
    let min_size = 10.0;

    let (applied_font_size, text_width, was_shrunk) =
        fit_font_size(font, text, desired_size, max_width, min_size);
    let scale = PxScale::from(applied_font_size);

    let scaled = font.as_scaled(scale);
    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let line_height = (ascent - descent).max(applied_font_size);

    let center_x = img_w * opts.pos_x_ratio.clamp(0.0, 1.0);
    let center_y = img_h * opts.pos_y_ratio.clamp(0.0, 1.0);

    let draw_x = (center_x - text_width * 0.5).round() as i32;
    let draw_y = (center_y - line_height * 0.5).round() as i32;

    let color = Rgba([
        opts.text_color[0],
        opts.text_color[1],
        opts.text_color[2],
        255,
    ]);
    draw_text_mut(img, color, draw_x, draw_y, scale, font, text);

    RenderMetrics {
        applied_font_size,
        text_width,
        max_width,
        was_shrunk,
    }
}

/// Encodes an RGBA image into PNG bytes in memory.
fn encode_png_bytes(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png)
        .context("無法將證書影像編碼為 PNG")?;
    Ok(cursor.into_inner())
}

/// Exports all certificates as indexed PNGs (`001_Name.png`) inside a single ZIP archive.
pub fn export_zip(
    template: &RgbaImage,
    font: &FontArc,
    names: &[String],
    opts: &RenderOptions,
    out_path: &Path,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<()> {
    let file = File::create(out_path)
        .with_context(|| format!("無法建立壓縮檔：{}", out_path.display()))?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let zip_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let total = names.len();
    for (idx, name) in names.iter().enumerate() {
        let mut rendered = template.clone();
        draw_centered_name(&mut rendered, font, name, opts);
        let png_bytes = encode_png_bytes(&rendered)?;
        let entry_name = indexed_png_filename(idx + 1, name);

        zip.start_file(entry_name, zip_opts)
            .context("無法寫入 ZIP 檔案項目")?;
        zip.write_all(&png_bytes)
            .context("無法寫入 PNG 資料至 ZIP")?;
        on_progress(idx + 1, total);
    }

    zip.finish().context("無法完成 ZIP 壓縮檔封裝")?;
    Ok(())
}

/// Flattens an RGBA image onto a solid white RGB background (`width * height * 3` bytes).
///
/// `printpdf` 0.7 has a broken `SMask` serializer for images with an alpha channel: it sets
/// `height: img.width` and embeds the mask stream directly instead of as an indirect object
/// reference, causing PDF viewers to render blank pages. Passing opaque RGB8 data avoids
/// `SMask` entirely and skips an unnecessary PNG encode/decode round-trip.
pub fn rgba_to_rgb_on_white(img: &RgbaImage) -> Vec<u8> {
    let raw = img.as_raw();
    let mut rgb = Vec::with_capacity((img.width() as usize) * (img.height() as usize) * 3);
    for px in raw.as_chunks::<4>().0 {
        let a = u16::from(px[3]);
        if a == 255 {
            rgb.push(px[0]);
            rgb.push(px[1]);
            rgb.push(px[2]);
        } else if a == 0 {
            rgb.push(255);
            rgb.push(255);
            rgb.push(255);
        } else {
            let inv = 255 - a;
            rgb.push(((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8);
            rgb.push(((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8);
            rgb.push(((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8);
        }
    }
    rgb
}

/// Converts pixels at the given DPI into millimeters.
pub fn px_to_mm(px: u32, dpi: f32) -> f32 {
    (px as f32) * 25.4 / dpi.max(1.0)
}

/// Exports all certificates as a single merged multi-page PDF at `dpi` (default 300 DPI).
pub fn export_pdf(
    template: &RgbaImage,
    font: &FontArc,
    names: &[String],
    opts: &RenderOptions,
    dpi: f32,
    out_path: &Path,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<()> {
    anyhow::ensure!(!names.is_empty(), "名單為空，無法匯出 PDF");
    let safe_dpi = if dpi.is_finite() && dpi >= 1.0 {
        dpi
    } else {
        300.0
    };

    let page_w_mm = Mm(px_to_mm(template.width(), safe_dpi));
    let page_h_mm = Mm(px_to_mm(template.height(), safe_dpi));
    let (doc, first_page, first_layer) =
        PdfDocument::new("Certificates", page_w_mm, page_h_mm, "Layer 1");

    let total = names.len();
    for (idx, name) in names.iter().enumerate() {
        let (page_idx, layer_idx) = if idx == 0 {
            (first_page, first_layer)
        } else {
            doc.add_page(page_w_mm, page_h_mm, "Layer 1")
        };

        let mut rendered = template.clone();
        draw_centered_name(&mut rendered, font, name, opts);
        let rgb_data = rgba_to_rgb_on_white(&rendered);
        let pdf_image = Image::from(ImageXObject {
            width: Px(rendered.width() as usize),
            height: Px(rendered.height() as usize),
            color_space: ColorSpace::Rgb,
            bits_per_component: ColorBits::Bit8,
            interpolate: true,
            image_data: rgb_data,
            image_filter: None,
            smask: None,
            clipping_bbox: None,
        });

        let layer = doc.get_page(page_idx).get_layer(layer_idx);
        pdf_image.add_to_layer(
            layer,
            ImageTransform {
                translate_x: Some(Mm(0.0)),
                translate_y: Some(Mm(0.0)),
                rotate: None,
                scale_x: None,
                scale_y: None,
                dpi: Some(safe_dpi),
            },
        );
        on_progress(idx + 1, total);
    }

    let file = File::create(out_path)
        .with_context(|| format!("無法建立 PDF 檔案：{}", out_path.display()))?;
    doc.save(&mut BufWriter::new(file))
        .context("無法儲存合併 PDF 檔案")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_scaled_font_size_keeps_short_names_unchanged() {
        let (size, shrunk) = compute_scaled_font_size(240.0, 60.0, 400.0, 10.0);
        assert_eq!(size, 60.0);
        assert!(!shrunk);
    }

    #[test]
    fn compute_scaled_font_size_shrinks_long_cjk_english_mixed_names() {
        // Simulate a long mixed name (e.g., "王大明 Alexander Christopher Bartholomew")
        let desired = 80.0;
        let max_w = 500.0;
        let measured = 1000.0;
        let (size, shrunk) = compute_scaled_font_size(measured, desired, max_w, 10.0);
        assert!(shrunk);
        assert!((size - 40.0).abs() < 1e-4);
    }

    #[test]
    fn compute_scaled_font_size_respects_min_size_floor() {
        let (size, shrunk) = compute_scaled_font_size(5000.0, 60.0, 100.0, 12.0);
        assert!(shrunk);
        assert_eq!(size, 12.0);
    }

    #[test]
    fn px_to_mm_at_300_dpi_matches_a4_landscape_width() {
        // 3508 px at 300 DPI ≈ 297.01 mm (A4 landscape width)
        let mm = px_to_mm(3508, 300.0);
        assert!((mm - 297.01).abs() < 0.1);
    }

    #[test]
    fn rgba_to_rgb_on_white_composites_alpha_correctly() {
        let mut img = RgbaImage::new(3, 1);
        img.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        img.put_pixel(1, 0, Rgba([10, 20, 30, 0]));
        img.put_pixel(2, 0, Rgba([0, 0, 0, 128]));

        let rgb = rgba_to_rgb_on_white(&img);
        assert_eq!(rgb.len(), 9);
        assert_eq!(&rgb[0..3], &[10, 20, 30]);
        assert_eq!(&rgb[3..6], &[255, 255, 255]);
        // Semi-transparent black over white should be mid-gray (~127).
        assert!((126..=128).contains(&rgb[6]));
        assert!((126..=128).contains(&rgb[7]));
        assert!((126..=128).contains(&rgb[8]));
    }

    #[test]
    fn export_pdf_embeds_opaque_rgb_without_broken_smask() {
        let Some(font_path) = crate::config::candidate_ui_font_paths()
            .into_iter()
            .find(|p| p.exists())
        else {
            return;
        };
        let font = load_font_arc(&font_path).expect("load system font");

        // Non-square RGBA image with semi-transparent pixels reproduces the printpdf 0.7 bug.
        let mut tpl = RgbaImage::from_pixel(240, 120, Rgba([250, 245, 235, 255]));
        for x in 0..40 {
            for y in 0..40 {
                tpl.put_pixel(x, y, Rgba([20, 40, 80, 128]));
            }
        }
        let opts = RenderOptions {
            pos_x_ratio: 0.5,
            pos_y_ratio: 0.5,
            font_size_ratio: 0.25,
            max_text_width_ratio: 0.8,
            text_color: [9, 9, 11],
        };
        let out_path = std::env::temp_dir().join("cert_gen_pdf_regression_test.pdf");
        let names = vec!["陳曉明".to_string(), "Alex Lin".to_string()];
        let mut progress_calls = Vec::new();
        export_pdf(
            &tpl,
            &font,
            &names,
            &opts,
            150.0,
            &out_path,
            &mut |cur, total| progress_calls.push((cur, total)),
        )
        .expect("export pdf");

        let bytes = fs::read(&out_path).expect("read exported pdf");
        let _ = fs::remove_file(&out_path);

        assert_eq!(progress_calls, vec![(1, 2), (2, 2)]);
        assert!(bytes.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&bytes);
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(compact.contains("/Count2"), "expected 2 pages in PDF");
        assert!(
            compact.contains("/Subtype/Image"),
            "expected Image XObject in PDF"
        );
        assert!(
            compact.contains("/ColorSpace/DeviceRGB"),
            "expected opaque DeviceRGB image color space"
        );
        assert!(compact.contains("/Width240"), "expected Width 240");
        assert!(compact.contains("/Height120"), "expected Height 120");
        assert!(
            !compact.contains("/SMask<<"),
            "PDF must not embed a direct SMask stream dictionary"
        );
    }
}
