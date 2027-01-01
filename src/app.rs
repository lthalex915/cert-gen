use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use ab_glyph::FontArc;
use anyhow::{Context, Result};
use egui::{
    Color32, ColorImage, FontData, FontDefinitions, FontFamily, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use image::RgbaImage;
use rfd::FileDialog;

use crate::config::{candidate_ui_font_paths, AppConfig, OutputMode};
use crate::io::{parse_participant_lines, read_participants_from_xlsx};
use crate::renderer::{draw_centered_name, export_pdf, export_zip, load_font_arc, RenderOptions};

/// Messages sent from the background export worker thread to the GUI thread.
enum ExportMessage {
    Progress { current: usize, total: usize },
    Done { path: PathBuf, count: usize },
    Error(String),
}

/// Main application state for `cert-gen`.
pub struct CertGenApp {
    config: AppConfig,
    participants_text: String,
    template_image: Option<Arc<RgbaImage>>,
    loaded_font: Option<Arc<FontArc>>,
    preview_texture: Option<TextureHandle>,
    preview_dirty: bool,
    status_message: String,
    error_message: Option<String>,
    last_output_path: Option<PathBuf>,
    export_rx: Option<Receiver<ExportMessage>>,
    export_progress: Option<(usize, usize)>,
}

impl CertGenApp {
    /// Initializes the app, loads `config.json`, configures CJK UI fonts, and preloads saved paths.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppConfig::load();
        setup_cjk_ui_fonts(&cc.egui_ctx, &config.font_path);

        let mut app = Self {
            config,
            participants_text: String::new(),
            template_image: None,
            loaded_font: None,
            preview_texture: None,
            preview_dirty: true,
            status_message: "請選擇證書底圖、匯入或貼上名單，然後在右側預覽圖上拖曳姓名位置。"
                .to_string(),
            error_message: None,
            last_output_path: None,
            export_rx: None,
            export_progress: None,
        };

        if let Some(ref tpl) = app.config.template_path.clone() {
            let path = PathBuf::from(tpl);
            if path.exists() {
                app.load_template(&path);
            }
        }

        let font_path = PathBuf::from(&app.config.font_path);
        if font_path.exists() {
            app.load_render_font(&font_path);
        } else if let Some(fallback) = candidate_ui_font_paths().into_iter().find(|p| p.exists()) {
            app.load_render_font(&fallback);
        }

        app
    }

    fn load_template(&mut self, path: &Path) {
        match image::open(path) {
            Ok(img) => {
                self.template_image = Some(Arc::new(img.to_rgba8()));
                self.config.template_path = Some(path.to_string_lossy().to_string());
                self.preview_dirty = true;
                self.error_message = None;
                self.status_message = format!("已載入證書底圖：{}", path.display());
                let _ = self.config.save();
            }
            Err(err) => {
                self.error_message = Some(format!("無法開啟底圖檔案：{err}"));
            }
        }
    }

    fn load_render_font(&mut self, path: &Path) {
        match load_font_arc(path) {
            Ok(font) => {
                self.loaded_font = Some(Arc::new(font));
                self.config.font_path = path.to_string_lossy().to_string();
                self.preview_dirty = true;
                self.error_message = None;
                self.status_message = format!("已載入字型：{}", path.display());
                let _ = self.config.save();
            }
            Err(err) => {
                self.error_message = Some(format!("字型載入失敗：{err}"));
            }
        }
    }

    fn import_xlsx(&mut self, path: &Path) {
        match read_participants_from_xlsx(path) {
            Ok(names) => {
                if names.is_empty() {
                    self.error_message = Some("Excel 第一欄沒有找到任何姓名資料。".to_string());
                } else {
                    self.participants_text = names.join("\n");
                    self.preview_dirty = true;
                    self.error_message = None;
                    self.status_message =
                        format!("已從 Excel 匯入 {} 筆名單：{}", names.len(), path.display());
                }
            }
            Err(err) => {
                self.error_message = Some(format!("讀取 Excel 失敗：{err}"));
            }
        }
    }

    fn sample_name(&self) -> String {
        parse_participant_lines(&self.participants_text)
            .into_iter()
            .next()
            .unwrap_or_else(|| "王小明".to_string())
    }

    fn render_options(&self) -> RenderOptions {
        RenderOptions {
            pos_x_ratio: self.config.pos_x_ratio,
            pos_y_ratio: self.config.pos_y_ratio,
            font_size_ratio: self.config.font_size_ratio,
            max_text_width_ratio: self.config.max_text_width_ratio,
            text_color: self.config.text_color,
        }
    }

    fn rebuild_preview_texture(&mut self, ctx: &egui::Context) {
        let Some(template) = self.template_image.as_ref() else {
            self.preview_texture = None;
            self.preview_dirty = false;
            return;
        };

        // Downscale large templates for responsive interactive dragging in the preview pane.
        let max_preview_dim = 1280u32;
        let orig_w = template.width();
        let orig_h = template.height();
        let scale = (max_preview_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
        let preview_w = ((orig_w as f32) * scale).round().max(1.0) as u32;
        let preview_h = ((orig_h as f32) * scale).round().max(1.0) as u32;

        let mut preview_img = if scale < 1.0 {
            image::imageops::resize(
                template.as_ref(),
                preview_w,
                preview_h,
                image::imageops::FilterType::Triangle,
            )
        } else {
            template.as_ref().clone()
        };

        if let Some(font) = self.loaded_font.as_ref() {
            let sample = self.sample_name();
            draw_centered_name(&mut preview_img, font, &sample, &self.render_options());
        }

        let size = [preview_img.width() as usize, preview_img.height() as usize];
        let color_image = ColorImage::from_rgba_unmultiplied(size, preview_img.as_raw());
        self.preview_texture =
            Some(ctx.load_texture("certificate_preview", color_image, TextureOptions::LINEAR));
        self.preview_dirty = false;
    }

    fn resolve_output_dir(&self) -> Result<PathBuf> {
        if let Some(ref dir) = self.config.output_dir {
            let p = PathBuf::from(dir);
            if !dir.trim().is_empty() {
                return Ok(p);
            }
        }
        let exe_path = std::env::current_exe().context("無法取得執行檔路徑")?;
        let exe_dir = exe_path.parent().context("無法取得執行檔所在資料夾")?;
        Ok(exe_dir.join("output"))
    }

    fn start_export(&mut self) {
        if self.export_rx.is_some() {
            return;
        }

        let Some(template) = self.template_image.clone() else {
            self.error_message = Some("請先選擇證書底圖。".to_string());
            return;
        };
        let Some(font) = self.loaded_font.clone() else {
            self.error_message = Some("請先選擇可用的字型檔案（.ttf / .otf / .ttc）。".to_string());
            return;
        };

        let names = parse_participant_lines(&self.participants_text);
        if names.is_empty() {
            self.error_message = Some("名單為空，請貼上姓名或匯入 Excel 檔案。".to_string());
            return;
        }

        let out_dir = match self.resolve_output_dir() {
            Ok(d) => d,
            Err(err) => {
                self.error_message = Some(format!("無法決定輸出資料夾：{err}"));
                return;
            }
        };

        if let Err(err) = fs::create_dir_all(&out_dir) {
            self.error_message = Some(format!("無法建立輸出資料夾：{err}"));
            return;
        }

        let mode = self.config.output_mode;
        let out_path = match mode {
            OutputMode::Pdf => out_dir.join("certificates.pdf"),
            OutputMode::Zip => out_dir.join("certificates.zip"),
        };

        let opts = self.render_options();
        let dpi = self.config.dpi;
        let total = names.len();
        let (tx, rx) = mpsc::channel();

        self.export_rx = Some(rx);
        self.export_progress = Some((0, total));
        self.error_message = None;
        self.status_message = format!("正在批次產生證書（0 / {total}）...");
        let _ = self.config.save();

        thread::spawn(move || {
            let mut progress_cb = |current: usize, total: usize| {
                let _ = tx.send(ExportMessage::Progress { current, total });
            };

            let result = match mode {
                OutputMode::Pdf => export_pdf(
                    template.as_ref(),
                    font.as_ref(),
                    &names,
                    &opts,
                    dpi,
                    &out_path,
                    &mut progress_cb,
                ),
                OutputMode::Zip => export_zip(
                    template.as_ref(),
                    font.as_ref(),
                    &names,
                    &opts,
                    &out_path,
                    &mut progress_cb,
                ),
            };

            match result {
                Ok(()) => {
                    let _ = tx.send(ExportMessage::Done {
                        path: out_path,
                        count: total,
                    });
                }
                Err(err) => {
                    let _ = tx.send(ExportMessage::Error(format!("{err:#}")));
                }
            }
        });
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.export_rx.as_ref() else {
            return;
        };

        let mut finished = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ExportMessage::Progress { current, total } => {
                    self.export_progress = Some((current, total));
                    self.status_message = format!("正在批次產生證書（{current} / {total}）...");
                    ctx.request_repaint();
                }
                ExportMessage::Done { path, count } => {
                    self.last_output_path = Some(path.clone());
                    self.status_message =
                        format!("完成！已成功產生 {count} 張證書：{}", path.display());
                    self.error_message = None;
                    finished = true;
                }
                ExportMessage::Error(err) => {
                    self.error_message = Some(format!("匯出失敗：{err}"));
                    self.status_message = "批次產生中斷，請檢查錯誤訊息。".to_string();
                    finished = true;
                }
            }
        }

        if finished {
            self.export_rx = None;
            self.export_progress = None;
        }
    }

    fn open_output_folder(&mut self) {
        let target_dir = self
            .last_output_path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| self.resolve_output_dir().ok());

        let Some(dir) = target_dir else {
            self.error_message = Some("找不到輸出資料夾。".to_string());
            return;
        };

        let _ = fs::create_dir_all(&dir);

        #[cfg(target_os = "windows")]
        let res = Command::new("explorer").arg(&dir).spawn();
        #[cfg(target_os = "macos")]
        let res = Command::new("open").arg(&dir).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let res = Command::new("xdg-open").arg(&dir).spawn();

        if let Err(err) = res {
            self.error_message = Some(format!("無法開啟資料夾：{err}"));
        }
    }
}

impl eframe::App for CertGenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export(ctx);

        if self.preview_dirty {
            self.rebuild_preview_texture(ctx);
        }

        // Left control panel
        egui::SidePanel::left("control_panel")
            .resizable(true)
            .default_width(340.0)
            .min_width(280.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("cert-gen 證書批次產生器");
                    ui.label("免安裝可攜版 · 直接在右側預覽圖拖曳定位");
                    ui.separator();

                    // 1. Template image
                    ui.strong("1. 證書底圖");
                    if ui.button("選擇底圖圖片...").clicked() {
                        if let Some(path) = FileDialog::new()
                            .add_filter("圖片檔案", &["png", "jpg", "jpeg", "bmp", "webp"])
                            .pick_file()
                        {
                            self.load_template(&path);
                        }
                    }
                    let tpl_label = self
                        .config
                        .template_path
                        .as_deref()
                        .unwrap_or("尚未選擇底圖");
                    ui.small(tpl_label);
                    ui.add_space(6.0);

                    // 2. Font file
                    ui.strong("2. 姓名字型");
                    if ui.button("選擇字型檔（.ttf / .otf / .ttc）...").clicked() {
                        if let Some(path) = FileDialog::new()
                            .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                            .pick_file()
                        {
                            self.load_render_font(&path);
                        }
                    }
                    ui.small(&self.config.font_path);
                    ui.add_space(6.0);

                    // 3. Participants
                    ui.strong("3. 參與者名單（每行一個姓名）");
                    ui.horizontal(|ui| {
                        if ui.button("匯入 Excel (.xlsx)...").clicked() {
                            if let Some(path) = FileDialog::new()
                                .add_filter("Excel 活頁簿", &["xlsx"])
                                .pick_file()
                            {
                                self.import_xlsx(&path);
                            }
                        }
                        if ui.button("清空名單").clicked() {
                            self.participants_text.clear();
                            self.preview_dirty = true;
                        }
                    });
                    let prev_sample = self.sample_name();
                    ui.add(
                        egui::TextEdit::multiline(&mut self.participants_text)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text("可直接從 Excel 複製貼上姓名\n王小明\n陳大文\nAlex Lin"),
                    );
                    if self.sample_name() != prev_sample {
                        self.preview_dirty = true;
                    }
                    let count = parse_participant_lines(&self.participants_text).len();
                    ui.small(format!("目前共 {count} 筆有效姓名"));
                    ui.add_space(6.0);

                    // 4. Typography & style
                    ui.strong("4. 文字外觀（自動縮字置中）");
                    let mut size_pct = self.config.font_size_ratio * 100.0;
                    if ui
                        .add(egui::Slider::new(&mut size_pct, 1.5..=20.0).text("字體大小 (%)"))
                        .changed()
                    {
                        self.config.font_size_ratio = size_pct / 100.0;
                        self.preview_dirty = true;
                    }

                    let mut max_w_pct = self.config.max_text_width_ratio * 100.0;
                    if ui
                        .add(egui::Slider::new(&mut max_w_pct, 20.0..=95.0).text("最大寬度 (%)"))
                        .changed()
                    {
                        self.config.max_text_width_ratio = max_w_pct / 100.0;
                        self.preview_dirty = true;
                    }

                    ui.horizontal(|ui| {
                        ui.label("文字顏色：");
                        if ui
                            .color_edit_button_srgb(&mut self.config.text_color)
                            .changed()
                        {
                            self.preview_dirty = true;
                        }
                    });
                    ui.small("提示：直接拖曳右側預覽圖上的姓名即可調整位置，無需輸入座標。");
                    ui.add_space(6.0);

                    // 5. Output settings
                    ui.strong("5. 輸出設定");
                    ui.radio_value(
                        &mut self.config.output_mode,
                        OutputMode::Pdf,
                        OutputMode::Pdf.label_zh(),
                    );
                    ui.radio_value(
                        &mut self.config.output_mode,
                        OutputMode::Zip,
                        OutputMode::Zip.label_zh(),
                    );

                    if ui.button("選擇輸出資料夾...").clicked() {
                        if let Some(dir) = FileDialog::new().pick_folder() {
                            self.config.output_dir = Some(dir.to_string_lossy().to_string());
                            let _ = self.config.save();
                        }
                    }
                    let out_label = self
                        .config
                        .output_dir
                        .as_deref()
                        .unwrap_or("預設：執行檔旁的 output 資料夾");
                    ui.small(out_label);
                    ui.add_space(10.0);

                    // Actions
                    let is_exporting = self.export_rx.is_some();
                    ui.horizontal(|ui| {
                        let gen_btn =
                            ui.add_enabled(!is_exporting, egui::Button::new("開始批次產生"));
                        if gen_btn.clicked() {
                            self.start_export();
                        }
                        if ui.button("開啟輸出資料夾").clicked() {
                            self.open_output_folder();
                        }
                    });

                    if let Some((current, total)) = self.export_progress {
                        let fraction = if total > 0 {
                            current as f32 / total as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .text(format!("{current} / {total}"))
                                .animate(true),
                        );
                    }

                    ui.add_space(6.0);
                    if let Some(ref err) = self.error_message {
                        ui.colored_label(Color32::from_rgb(200, 45, 45), format!("錯誤：{err}"));
                    }
                    ui.label(&self.status_message);
                });
            });

        // Right drag-and-drop preview panel
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("即時預覽（按住滑鼠左鍵拖曳姓名位置）");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.small(format!(
                        "目前位置：{:.1}% , {:.1}%",
                        self.config.pos_x_ratio * 100.0,
                        self.config.pos_y_ratio * 100.0
                    ));
                });
            });
            ui.separator();

            let Some(texture) = self.preview_texture.as_ref() else {
                ui.centered_and_justified(|ui| {
                    ui.label("尚未載入證書底圖，請在左側點選「選擇底圖圖片...」。");
                });
                return;
            };

            let avail = ui.available_size();
            let tex_size = texture.size_vec2();
            if tex_size.x <= 0.0 || tex_size.y <= 0.0 || avail.x <= 0.0 || avail.y <= 0.0 {
                return;
            }

            let fit_scale = (avail.x / tex_size.x).min(avail.y / tex_size.y);
            let display_size = Vec2::new(tex_size.x * fit_scale, tex_size.y * fit_scale);
            let top_left = ui.cursor().min + (avail - display_size) * 0.5;
            let image_rect = Rect::from_min_size(top_left, display_size);

            let response = ui.allocate_rect(image_rect, Sense::click_and_drag());
            ui.painter().image(
                texture.id(),
                image_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );

            // Handle direct drag-and-drop positioning using normalized ratios (0.0..=1.0).
            if response.dragged() || response.clicked() {
                if let Some(pointer) = response.interact_pointer_pos() {
                    let new_x =
                        ((pointer.x - image_rect.min.x) / image_rect.width()).clamp(0.0, 1.0);
                    let new_y =
                        ((pointer.y - image_rect.min.y) / image_rect.height()).clamp(0.0, 1.0);
                    if (new_x - self.config.pos_x_ratio).abs() > 1e-4
                        || (new_y - self.config.pos_y_ratio).abs() > 1e-4
                    {
                        self.config.pos_x_ratio = new_x;
                        self.config.pos_y_ratio = new_y;
                        self.preview_dirty = true;
                    }
                }
            }

            if response.drag_stopped() {
                let _ = self.config.save();
            }

            // Draw subtle alignment guides when hovering or dragging.
            if response.hovered() || response.dragged() {
                let cx = image_rect.min.x + image_rect.width() * self.config.pos_x_ratio;
                let cy = image_rect.min.y + image_rect.height() * self.config.pos_y_ratio;
                let half_max_w = image_rect.width() * self.config.max_text_width_ratio * 0.5;
                let guide_stroke =
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(30, 120, 220, 180));

                ui.painter().line_segment(
                    [
                        Pos2::new(cx - half_max_w, cy),
                        Pos2::new(cx + half_max_w, cy),
                    ],
                    guide_stroke,
                );
                ui.painter().line_segment(
                    [Pos2::new(cx, cy - 16.0), Pos2::new(cx, cy + 16.0)],
                    guide_stroke,
                );
            }
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.config.save();
    }
}

/// Loads a CJK font into `egui` at startup so Traditional Chinese UI text never renders as tofu (`□□□`).
fn setup_cjk_ui_fonts(ctx: &egui::Context, preferred_font_path: &str) {
    let mut candidates = Vec::new();
    if !preferred_font_path.trim().is_empty() {
        candidates.push(PathBuf::from(preferred_font_path));
    }
    candidates.extend(candidate_ui_font_paths());

    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            let mut fonts = FontDefinitions::default();
            let mut data = FontData::from_owned(bytes);
            data.index = 0;
            fonts.font_data.insert("cjk_ui".to_owned(), data);
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk_ui".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk_ui".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}
