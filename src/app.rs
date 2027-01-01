use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use ab_glyph::{FontArc, FontVec};
use anyhow::Result;
use egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Layout, Margin, Pos2, Rect, RichText, Rounding, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use image::RgbaImage;
use rfd::FileDialog;

use crate::config::{candidate_ui_font_paths, portable_root_dir, AppConfig, OutputMode};
use crate::io::{parse_participant_lines, read_participants_from_xlsx};
use crate::project::{builtin_templates, ProjectFile, ProjectTemplate, PROJECT_FILE_EXT};
use crate::renderer::{draw_centered_name, export_pdf, export_zip, load_font_arc, RenderOptions};
use crate::theme::{
    self, colors, draw_brand_mark, draw_certificate_mockup, draw_crop_marks, draw_dot_grid,
    draw_paper_shadow, draw_safe_guide, filter_chip, guides_icon_button, nav_tab, primary_button,
    rail_sub_tab, secondary_button, secondary_button_sized, studio_switch, INK_SWATCHES,
    LEFT_RAIL_WIDTH, RADIUS_CARD, RADIUS_CONTROL, RIGHT_INSPECTOR_WIDTH, RULER_HEIGHT,
    TOP_BAR_HEIGHT,
};

/// Active top-level screen matching the `CERT.STUDIO` tab structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    Menu,
    Workspace,
    Settings,
    NewProjectWizard,
}

/// Active left rail sub-tab inside the Workspace screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailTab {
    Recipients,
    Templates,
}

/// Wizard step index (0..=3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Details = 0,
    Background = 1,
    Participants = 2,
    Output = 3,
}

impl WizardStep {
    const ALL: [Self; 4] = [
        Self::Details,
        Self::Background,
        Self::Participants,
        Self::Output,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Details => "1. 基本資料",
            Self::Background => "2. 證書底圖",
            Self::Participants => "3. 參與者名單",
            Self::Output => "4. 字型與輸出",
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Details => Some(Self::Background),
            Self::Background => Some(Self::Participants),
            Self::Participants => Some(Self::Output),
            Self::Output => None,
        }
    }

    fn prev(self) -> Option<Self> {
        match self {
            Self::Details => None,
            Self::Background => Some(Self::Details),
            Self::Participants => Some(Self::Background),
            Self::Output => Some(Self::Participants),
        }
    }
}

/// Messages sent from the background export worker thread to the GUI thread.
enum ExportMessage {
    Progress { current: usize, total: usize },
    Done { path: PathBuf, count: usize },
    Error(String),
}

/// Main application state for `cert-gen`.
pub struct CertGenApp {
    config: AppConfig,
    screen: AppScreen,
    rail_tab: RailTab,
    menu_filter_cat: String,
    menu_search: String,
    active_recipient_idx: usize,
    zoom: f32,
    paper_tone: Color32,
    wizard_step: WizardStep,
    wizard_project: ProjectFile,
    wizard_bg_texture: Option<TextureHandle>,
    wizard_bg_size: Option<(u32, u32)>,
    wizard_save_on_finish: bool,
    project: ProjectFile,
    current_project_path: Option<PathBuf>,
    templates: Vec<ProjectTemplate>,
    template_image: Option<Arc<RgbaImage>>,
    loaded_font: Option<Arc<FontArc>>,
    preview_texture: Option<TextureHandle>,
    preview_dirty: bool,
    status_message: String,
    error_message: Option<String>,
    last_output_path: Option<PathBuf>,
    export_rx: Option<Receiver<ExportMessage>>,
    export_progress: Option<(usize, usize)>,
    show_batch_modal: bool,
    batch_paste_buffer: String,
    show_reset_modal: bool,
    toast: Option<(String, Instant)>,
    settings_dirty: bool,
}

impl CertGenApp {
    /// Initializes the app, loads `config.json`, applies the studio theme, configures CJK UI fonts,
    /// and opens on the Menu index screen.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppConfig::load();
        setup_cjk_ui_fonts(&cc.egui_ctx, &config.font_path);
        theme::apply_studio_theme(&cc.egui_ctx);

        let mut default_project = ProjectFile::from_config_defaults(&config);
        default_project.template_preset_id = Some("event_landscape".to_string());

        let mut app = Self {
            config,
            screen: AppScreen::Menu,
            rail_tab: RailTab::Recipients,
            menu_filter_cat: "all".to_string(),
            menu_search: String::new(),
            active_recipient_idx: 0,
            zoom: 0.95,
            paper_tone: colors::PAPER_WHITE,
            wizard_step: WizardStep::Details,
            wizard_project: default_project.clone(),
            wizard_bg_texture: None,
            wizard_bg_size: None,
            wizard_save_on_finish: true,
            project: default_project,
            current_project_path: None,
            templates: builtin_templates(),
            template_image: None,
            loaded_font: None,
            preview_texture: None,
            preview_dirty: true,
            status_message: "就緒".to_string(),
            error_message: None,
            last_output_path: None,
            export_rx: None,
            export_progress: None,
            show_batch_modal: false,
            batch_paste_buffer: String::new(),
            show_reset_modal: false,
            toast: None,
            settings_dirty: false,
        };

        // Preload default render font silently so wizard & workspace are ready immediately.
        let font_path = PathBuf::from(&app.config.font_path);
        if font_path.exists() {
            if let Ok(font) = load_font_arc(&font_path) {
                app.loaded_font = Some(Arc::new(font));
            }
        }
        if app.loaded_font.is_none() {
            for fallback in candidate_ui_font_paths() {
                if fallback.exists() {
                    if let Ok(font) = load_font_arc(&fallback) {
                        app.loaded_font = Some(Arc::new(font));
                        app.config.font_path = fallback.to_string_lossy().to_string();
                        app.project.font_path = app.config.font_path.clone();
                        app.wizard_project.font_path = app.config.font_path.clone();
                        break;
                    }
                }
            }
        }

        // Allow opening a .certproj file directly via command-line argument (Windows & macOS).
        if let Some(arg_path) = std::env::args_os().nth(1).map(PathBuf::from) {
            if arg_path.is_file() {
                app.open_project_path(&arg_path);
            }
        }

        app
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn recipients(&self) -> Vec<String> {
        parse_participant_lines(&self.project.participants_text)
    }

    fn set_recipients(&mut self, list: &[String]) {
        self.project.participants_text = list.join("\n");
        if list.is_empty() {
            self.active_recipient_idx = 0;
        } else if self.active_recipient_idx >= list.len() {
            self.active_recipient_idx = list.len() - 1;
        }
        self.preview_dirty = true;
    }

    fn active_template(&self) -> &ProjectTemplate {
        let target_id = self.project.template_preset_id.as_deref();
        self.templates
            .iter()
            .find(|t| Some(t.id) == target_id)
            .unwrap_or(&self.templates[0])
    }

    fn start_wizard(&mut self, preset: Option<ProjectTemplate>) {
        let mut draft = ProjectFile::from_config_defaults(&self.config);
        if let Some(tpl) = preset {
            draft.apply_template(&tpl);
            draft.project_name = format!("{}專案", tpl.name);
        }
        self.wizard_project = draft;
        self.wizard_step = WizardStep::Details;
        self.wizard_bg_texture = None;
        self.wizard_bg_size = None;
        self.error_message = None;
        self.screen = AppScreen::NewProjectWizard;
    }

    fn apply_template_and_open_workspace(&mut self, tpl: &ProjectTemplate) {
        self.project.apply_template(tpl);
        self.preview_dirty = true;
        self.screen = AppScreen::Workspace;
        self.status_message = format!("已套用版型 {}", tpl.code);
        self.show_toast(format!("已開啟版型 {}", tpl.code));
    }

    fn open_project_dialog(&mut self) {
        if let Some(path) = FileDialog::new()
            .add_filter("cert-gen 專案檔", &[PROJECT_FILE_EXT, "json"])
            .pick_file()
        {
            self.open_project_path(&path);
        }
    }

    fn open_project_path(&mut self, path: &Path) {
        match ProjectFile::load_from_path(path) {
            Ok(proj) => {
                self.apply_active_project(proj, Some(path.to_path_buf()));
                self.config.add_recent_project(path);
                let _ = self.config.save();
                self.error_message = None;
                self.status_message = format!("已開啟專案：{}", path.display());
                self.show_toast("已開啟專案檔案");
                self.screen = AppScreen::Workspace;
            }
            Err(err) => {
                self.error_message = Some(format!("開啟專案失敗：{err}"));
            }
        }
    }

    fn apply_active_project(&mut self, project: ProjectFile, project_path: Option<PathBuf>) {
        self.project = project;
        self.current_project_path = project_path;
        self.active_recipient_idx = 0;
        self.template_image = None;
        self.preview_texture = None;
        self.preview_dirty = true;

        let proj_path_ref = self.current_project_path.as_deref();
        let resolved_tpl = self.project.resolve_template_path(proj_path_ref);
        let resolved_font = self.project.resolve_font_path(proj_path_ref);

        if let Some(resolved_tpl) = resolved_tpl {
            if resolved_tpl.exists() {
                self.load_template(&resolved_tpl);
            } else {
                self.error_message = Some(format!(
                    "找不到證書底圖：{}（若此專案從其他平台移轉，請重新選擇底圖）",
                    resolved_tpl.display()
                ));
            }
        } else if self.project.template_path.is_some() {
            self.error_message = Some(
                "找不到原本的證書底圖（此專案檔來自其他作業系統），請重新指定底圖圖片。"
                    .to_string(),
            );
        }

        let mut font_loaded = false;
        if let Some(resolved_font) = resolved_font {
            if resolved_font.exists() && load_font_arc(&resolved_font).is_ok() {
                self.load_render_font(&resolved_font);
                font_loaded = true;
            }
        }
        if !font_loaded {
            for fallback in candidate_ui_font_paths() {
                if fallback.exists() {
                    if let Ok(font) = load_font_arc(&fallback) {
                        self.loaded_font = Some(Arc::new(font));
                        self.project.font_path = fallback.to_string_lossy().to_string();
                        self.preview_dirty = true;
                        break;
                    }
                }
            }
        }
    }

    fn save_current_project(&mut self, force_save_as: bool) {
        let target_path = if force_save_as || self.current_project_path.is_none() {
            let default_name = format!(
                "{}.{}",
                crate::io::sanitize_filename(&self.project.project_name),
                PROJECT_FILE_EXT
            );
            FileDialog::new()
                .set_file_name(default_name)
                .add_filter("cert-gen 專案檔", &[PROJECT_FILE_EXT])
                .save_file()
        } else {
            self.current_project_path.clone()
        };

        let Some(path) = target_path else {
            return;
        };

        match self.project.save_to_path(&path) {
            Ok(()) => {
                self.current_project_path = Some(path.clone());
                self.config.add_recent_project(&path);
                let _ = self.config.save();
                self.error_message = None;
                self.status_message = format!("已儲存專案：{}", path.display());
                self.show_toast("已儲存專案檔 (.certproj)");
            }
            Err(err) => {
                self.error_message = Some(format!("儲存專案失敗：{err}"));
            }
        }
    }

    fn finish_wizard(&mut self) {
        let draft = self.wizard_project.clone().sanitized();
        let should_save = self.wizard_save_on_finish;
        self.apply_active_project(draft, None);
        self.screen = AppScreen::Workspace;
        self.status_message = "專案建立完成，可直接拖曳畫布調整姓名位置。".to_string();
        self.show_toast("已建立專案並切換至 Workspace");

        if should_save {
            self.save_current_project(true);
        }
    }

    fn load_template(&mut self, path: &Path) {
        match image::open(path) {
            Ok(img) => {
                self.template_image = Some(Arc::new(img.to_rgba8()));
                self.project.template_path = Some(path.to_string_lossy().to_string());
                self.config.template_path = self.project.template_path.clone();
                self.preview_dirty = true;
                self.error_message = None;
                self.status_message = format!("已載入證書底圖：{}", path.display());
                self.show_toast("已載入證書底圖");
                let _ = self.config.save();
            }
            Err(err) => {
                self.error_message = Some(format!("無法開啟底圖檔案：{err}"));
            }
        }
    }

    fn load_wizard_background(&mut self, ctx: &egui::Context, path: &Path) {
        match image::open(path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let orig_w = rgba.width();
                let orig_h = rgba.height();
                let max_dim = 640u32;
                let scale = (max_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
                let thumb = if scale < 1.0 {
                    image::imageops::resize(
                        &rgba,
                        ((orig_w as f32) * scale).round().max(1.0) as u32,
                        ((orig_h as f32) * scale).round().max(1.0) as u32,
                        image::imageops::FilterType::Triangle,
                    )
                } else {
                    rgba
                };
                let size = [thumb.width() as usize, thumb.height() as usize];
                let color_image = ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                self.wizard_bg_texture = Some(ctx.load_texture(
                    "wizard_bg_preview",
                    color_image,
                    TextureOptions::LINEAR,
                ));
                self.wizard_bg_size = Some((orig_w, orig_h));
                self.wizard_project.template_path = Some(path.to_string_lossy().to_string());
                self.error_message = None;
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
                self.project.font_path = path.to_string_lossy().to_string();
                self.config.font_path = self.project.font_path.clone();
                self.preview_dirty = true;
                self.error_message = None;
                self.status_message = format!("已載入字型：{}", path.display());
                self.show_toast("已切換姓名字型");
                let _ = self.config.save();
            }
            Err(err) => {
                self.error_message = Some(format!("字型載入失敗：{err}"));
            }
        }
    }

    fn import_xlsx_into(target_text: &mut String, path: &Path) -> Result<usize> {
        let names = read_participants_from_xlsx(path)?;
        if names.is_empty() {
            anyhow::bail!("Excel 第一欄沒有找到任何姓名資料。");
        }
        *target_text = names.join("\n");
        Ok(names.len())
    }

    fn sample_name(&self) -> String {
        let list = self.recipients();
        if list.is_empty() {
            "陳曉明".to_string()
        } else {
            let idx = self.active_recipient_idx.min(list.len() - 1);
            list[idx].clone()
        }
    }

    fn render_options(&self) -> RenderOptions {
        RenderOptions {
            pos_x_ratio: self.project.pos_x_ratio,
            pos_y_ratio: self.project.pos_y_ratio,
            font_size_ratio: self.project.font_size_ratio,
            max_text_width_ratio: self.project.max_text_width_ratio,
            text_color: self.project.text_color,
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
        if let Some(dir) = self
            .project
            .resolve_output_dir(self.current_project_path.as_deref())
        {
            return Ok(dir);
        }
        Ok(portable_root_dir()?.join("output"))
    }

    fn start_export(&mut self) {
        if self.export_rx.is_some() {
            return;
        }

        let Some(template) = self.template_image.clone() else {
            self.screen = AppScreen::Workspace;
            self.error_message = Some("請先載入證書底圖，再執行批次匯出。".to_string());
            self.show_toast("請先選擇證書底圖");
            return;
        };
        let Some(font) = self.loaded_font.clone() else {
            self.screen = AppScreen::Workspace;
            self.error_message = Some("請先選擇可用的字型檔案（.ttf / .otf / .ttc）。".to_string());
            self.show_toast("請先選擇字型檔");
            return;
        };

        let names = self.recipients();
        if names.is_empty() {
            self.screen = AppScreen::Workspace;
            self.error_message = Some("名單為空，請新增收件人或匯入 Excel 名單。".to_string());
            self.show_toast("名單為空，無法匯出");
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

        let mode = self.project.output_mode;
        let out_path = out_dir.join(self.project.suggested_output_filename());

        let opts = self.render_options();
        let dpi = self.project.dpi;
        let total = names.len();
        let (tx, rx) = mpsc::channel();

        self.export_rx = Some(rx);
        self.export_progress = Some((0, total));
        self.error_message = None;
        self.status_message = format!("正在匯出（0 / {total}）...");

        // Persist style defaults to config.json for future projects.
        self.config.font_path = self.project.font_path.clone();
        self.config.output_dir = self.project.output_dir.clone();
        self.config.output_mode = self.project.output_mode;
        self.config.dpi = self.project.dpi;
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
        let mut toast_msg = None;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ExportMessage::Progress { current, total } => {
                    self.export_progress = Some((current, total));
                    self.status_message = format!("正在匯出（{current} / {total}）...");
                    ctx.request_repaint();
                }
                ExportMessage::Done { path, count } => {
                    self.last_output_path = Some(path.clone());
                    self.status_message = format!("完成！已產生 {count} 張證書");
                    toast_msg = Some(format!("已成功匯出 {count} 張證書"));
                    self.error_message = None;
                    finished = true;
                }
                ExportMessage::Error(err) => {
                    self.error_message = Some(format!("匯出失敗：{err}"));
                    self.status_message = "批次產生中斷".to_string();
                    toast_msg = Some("匯出失敗，請檢查錯誤訊息".to_string());
                    finished = true;
                }
            }
        }

        if finished {
            self.export_rx = None;
            self.export_progress = None;
        }
        if let Some(msg) = toast_msg {
            self.show_toast(msg);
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

    // -------------------------------------------------------------------------
    // Shared Top Navigation Bar (52px, CERT.STUDIO style)
    // -------------------------------------------------------------------------
    fn show_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("studio_topbar")
            .exact_height(TOP_BAR_HEIGHT)
            .frame(
                Frame::none()
                    .fill(colors::BG_SURFACE)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(20.0, 0.0)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                // Crisp bottom hairline border across full viewport width.
                ui.painter().line_segment(
                    [
                        Pos2::new(bar_rect.min.x - 20.0, bar_rect.max.y - 0.5),
                        Pos2::new(bar_rect.max.x + 20.0, bar_rect.max.y - 0.5),
                    ],
                    Stroke::new(1.0_f32, colors::LINE),
                );

                // Centered underline tabs painted accurately across the bar width.
                let tabs = [
                    ("Menu", AppScreen::Menu),
                    ("Workspace", AppScreen::Workspace),
                    ("Settings", AppScreen::Settings),
                ];
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        // Left: Brand mark + wordmark + version badge.
                        let (mark_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        draw_brand_mark(ui.painter(), mark_rect);
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("CERT.GEN")
                                .font(FontId::monospace(13.0))
                                .color(colors::INK)
                                .strong(),
                        );
                        let ver_txt = format!("V{}", env!("CARGO_PKG_VERSION"));
                        let ver_font = FontId::monospace(10.0);
                        let ver_galley =
                            ui.painter()
                                .layout_no_wrap(ver_txt, ver_font, colors::TXT_MUTED);
                        let (ver_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ver_galley.size().x + 12.0, 20.0),
                            Sense::hover(),
                        );
                        ui.painter().rect(
                            ver_rect,
                            Rounding::same(3.0),
                            colors::BG_SURFACE,
                            Stroke::new(1.0_f32, colors::LINE),
                        );
                        ui.painter().galley(
                            ver_rect.center() - ver_galley.size() * 0.5,
                            ver_galley,
                            colors::TXT_MUTED,
                        );
                    });
                });

                // Center tabs.
                let tabs_total_w = 240.0;
                let tabs_rect = Rect::from_center_size(
                    bar_rect.center(),
                    Vec2::new(tabs_total_w, TOP_BAR_HEIGHT),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tabs_rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (label, target) in tabs {
                            let active = self.screen == target
                                || (self.screen == AppScreen::NewProjectWizard
                                    && target == AppScreen::Menu);
                            if nav_tab(ui, label, active).clicked() {
                                self.screen = target;
                                self.error_message = None;
                            }
                        }
                    });
                });

                // Right context-sensitive actions.
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let is_exporting = self.export_rx.is_some();
                        let export_label = if is_exporting {
                            "匯出中..."
                        } else {
                            match self.project.output_mode {
                                OutputMode::Pdf => "Export PDF",
                                OutputMode::Zip => "Export ZIP",
                            }
                        };
                        if primary_button(ui, export_label, 30.0, !is_exporting).clicked() {
                            self.start_export();
                        }

                        if self.screen == AppScreen::Workspace {
                            ui.add_space(4.0);
                            if secondary_button(ui, "儲存", 30.0, true).clicked() {
                                self.save_current_project(false);
                            }

                            // Hairline vertical divider.
                            let (sep_rect, _) =
                                ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
                            ui.painter()
                                .rect_filled(sep_rect, Rounding::ZERO, colors::LINE);

                            // Guides toggle button.
                            if guides_icon_button(ui, 30.0, self.config.show_safe_guides)
                                .on_hover_text("切換安全邊距與裁切線")
                                .clicked()
                            {
                                self.config.show_safe_guides = !self.config.show_safe_guides;
                                let _ = self.config.save();
                            }

                            // Zoom control group (fixed width so it never expands inside right_to_left).
                            let (zoom_rect, _) =
                                ui.allocate_exact_size(Vec2::new(98.0, 30.0), Sense::hover());
                            ui.painter().rect(
                                zoom_rect,
                                Rounding::same(RADIUS_CONTROL),
                                colors::BG_SURFACE,
                                Stroke::new(1.0_f32, colors::LINE),
                            );
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(zoom_rect), |ui| {
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    if ui
                                        .add_sized(
                                            Vec2::new(26.0, 28.0),
                                            egui::Button::new(
                                                RichText::new("-")
                                                    .font(FontId::monospace(12.0))
                                                    .color(colors::TXT_SECONDARY),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("縮小")
                                        .clicked()
                                    {
                                        self.zoom = (self.zoom - 0.05).max(0.6);
                                    }
                                    let (v1, _) = ui
                                        .allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover());
                                    ui.painter().rect_filled(v1, Rounding::ZERO, colors::LINE);
                                    ui.add_sized(
                                        Vec2::new(44.0, 28.0),
                                        egui::Label::new(
                                            RichText::new(format!("{:.0}%", self.zoom * 100.0))
                                                .font(FontId::monospace(11.0))
                                                .color(colors::INK),
                                        ),
                                    );
                                    let (v2, _) = ui
                                        .allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover());
                                    ui.painter().rect_filled(v2, Rounding::ZERO, colors::LINE);
                                    if ui
                                        .add_sized(
                                            Vec2::new(26.0, 28.0),
                                            egui::Button::new(
                                                RichText::new("+")
                                                    .font(FontId::monospace(12.0))
                                                    .color(colors::TXT_SECONDARY),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("放大")
                                        .clicked()
                                    {
                                        self.zoom = (self.zoom + 0.05).min(1.5);
                                    }
                                });
                            });
                        }
                    });
                });
            });
    }

    // -------------------------------------------------------------------------
    // Tab 1: Menu (Template Index & Recent Projects)
    // -------------------------------------------------------------------------
    fn show_menu(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(Frame::none().fill(colors::BG_MAT))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        let content_w = avail_w.min(1140.0) - 64.0;
                        let side_pad = ((avail_w - content_w) * 0.5).max(24.0);

                        let w = content_w.max(320.0);
                        Frame::none()
                            .inner_margin(Margin {
                                left: side_pad,
                                right: side_pad,
                                top: 32.0,
                                bottom: 48.0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(w);
                                ui.vertical(|ui| {
                                    self.draw_menu_header(ui);
                                    ui.add_space(20.0);

                                    if let Some(err) = self.error_message.clone() {
                                        draw_error_banner(ui, &err);
                                        ui.add_space(14.0);
                                    }

                                    self.draw_menu_filters(ui);
                                    ui.add_space(20.0);
                                    self.draw_menu_template_grid(ui, w);
                                    ui.add_space(24.0);
                                    self.draw_menu_recent_table(ui, w);
                                });
                            });
                    });
            });
    }

    fn draw_menu_header(&self, ui: &mut egui::Ui) {
        let recipient_count = self.recipients().len();
        let project_count = self.config.recent_projects.len();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("INDEX   /   A4 LANDSCAPE · 297×210MM · PORTABLE")
                        .font(FontId::monospace(11.0))
                        .color(colors::TXT_MUTED),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new("證書版型索引")
                        .font(FontId::proportional(24.0))
                        .color(colors::INK)
                        .strong(),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::BOTTOM), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.label(
                        RichText::new(format!("{project_count:02}"))
                            .font(FontId::monospace(12.0))
                            .color(colors::INK)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("PROJECTS")
                            .font(FontId::monospace(11.0))
                            .color(colors::TXT_MUTED),
                    );
                    let (sep1, _) = ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(sep1, Rounding::ZERO, colors::LINE);
                    ui.label(
                        RichText::new(format!("{recipient_count:02}"))
                            .font(FontId::monospace(12.0))
                            .color(colors::INK)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("RECIPIENTS")
                            .font(FontId::monospace(11.0))
                            .color(colors::TXT_MUTED),
                    );
                    let (sep2, _) = ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(sep2, Rounding::ZERO, colors::LINE);
                    ui.label(
                        RichText::new(format!("{:02}", self.templates.len()))
                            .font(FontId::monospace(12.0))
                            .color(colors::INK)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("TEMPLATES")
                            .font(FontId::monospace(11.0))
                            .color(colors::TXT_MUTED),
                    );
                });
            });
        });

        ui.add_space(16.0);
        let rect = ui.available_rect_before_wrap();
        ui.painter().line_segment(
            [
                Pos2::new(rect.min.x, rect.min.y),
                Pos2::new(rect.max.x, rect.min.y),
            ],
            Stroke::new(1.0_f32, colors::LINE),
        );
    }

    fn draw_menu_filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let categories = [
                ("all", "全部"),
                ("典禮獎狀", "典禮獎狀"),
                ("課程結業", "課程結業"),
                ("自由排版", "自由排版"),
            ];
            for (id, label) in categories {
                let active = self.menu_filter_cat == id;
                if filter_chip(ui, label, active).clicked() {
                    self.menu_filter_cat = id.to_string();
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "+ 新增專案精靈", 30.0, true).clicked() {
                    self.start_wizard(None);
                }
                if secondary_button(ui, "開啟 .certproj", 30.0, true).clicked() {
                    self.open_project_dialog();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.menu_search)
                        .desired_width(210.0)
                        .margin(Margin::symmetric(10.0, 6.0))
                        .hint_text("搜尋版型代碼或名稱..."),
                );
            });
        });
    }

    fn draw_menu_template_grid(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let query = self.menu_search.trim().to_lowercase();
        let filtered: Vec<ProjectTemplate> = self
            .templates
            .iter()
            .filter(|t| {
                let cat_ok = self.menu_filter_cat == "all" || t.category == self.menu_filter_cat;
                let q_ok = query.is_empty()
                    || t.name.to_lowercase().contains(&query)
                    || t.code.to_lowercase().contains(&query)
                    || t.description.to_lowercase().contains(&query);
                cat_ok && q_ok
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            Frame::none()
                .fill(colors::BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, colors::LINE))
                .rounding(Rounding::same(RADIUS_CARD))
                .inner_margin(Margin::same(28.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("找不到符合條件的版型，請調整篩選關鍵字。")
                            .font(FontId::proportional(13.0))
                            .color(colors::TXT_MUTED),
                    );
                });
            return;
        }

        let sample_name = self.sample_name();
        let gap = 20.0;
        let cols = if content_w >= 680.0 { 2 } else { 1 };
        let card_w = if cols == 2 {
            (content_w - gap) * 0.5
        } else {
            content_w
        };
        let preview_h = card_w / 1.414;
        let footer_h = 62.0;
        let mut clicked_tpl: Option<ProjectTemplate> = None;

        for row in filtered.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for tpl in row {
                    let is_selected = self
                        .project
                        .template_preset_id
                        .as_deref()
                        .is_some_and(|id| id == tpl.id);
                    let total_h = preview_h + footer_h;
                    let (card_rect, resp) =
                        ui.allocate_exact_size(Vec2::new(card_w, total_h), Sense::click());

                    let border = if is_selected {
                        colors::INK
                    } else if resp.hovered() {
                        colors::LINE_STRONG
                    } else {
                        colors::LINE
                    };

                    // Card container.
                    ui.painter().rect(
                        card_rect,
                        Rounding::same(RADIUS_CARD),
                        colors::BG_SURFACE,
                        Stroke::new(1.0_f32, border),
                    );

                    // Top miniature A4 preview frame.
                    let preview_rect = Rect::from_min_size(
                        card_rect.min + Vec2::splat(1.0),
                        Vec2::new(card_w - 2.0, preview_h - 1.0),
                    );
                    let inner_paper = if tpl.is_portrait {
                        let ph = preview_rect.height() * 0.88;
                        let pw = ph / 1.414;
                        Rect::from_center_size(preview_rect.center(), Vec2::new(pw, ph))
                    } else {
                        preview_rect.shrink2(Vec2::new(12.0, 10.0))
                    };
                    ui.painter()
                        .rect_filled(preview_rect, Rounding::ZERO, colors::BG_SUBTLE);
                    if tpl.is_portrait {
                        draw_paper_shadow(ui.painter(), inner_paper);
                    }
                    let ink =
                        Color32::from_rgb(tpl.text_color[0], tpl.text_color[1], tpl.text_color[2]);
                    draw_certificate_mockup(
                        ui.painter(),
                        inner_paper,
                        tpl.id,
                        ink,
                        colors::PAPER_WHITE,
                        &sample_name,
                        tpl.pos_x_ratio,
                        tpl.pos_y_ratio,
                        tpl.font_size_ratio,
                    );
                    if tpl.is_portrait {
                        ui.painter().rect_stroke(
                            inner_paper,
                            Rounding::ZERO,
                            Stroke::new(1.0_f32, colors::LINE),
                        );
                    }

                    // Hairline divider between preview and metadata row.
                    let divider_y = card_rect.min.y + preview_h;
                    ui.painter().line_segment(
                        [
                            Pos2::new(card_rect.min.x, divider_y),
                            Pos2::new(card_rect.max.x, divider_y),
                        ],
                        Stroke::new(1.0_f32, colors::LINE),
                    );

                    // Bottom metadata row.
                    let meta_rect = Rect::from_min_max(
                        Pos2::new(card_rect.min.x + 16.0, divider_y + 10.0),
                        Pos2::new(card_rect.max.x - 16.0, card_rect.max.y - 10.0),
                    );
                    ui.painter().text(
                        Pos2::new(meta_rect.min.x, meta_rect.min.y + 4.0),
                        Align2::LEFT_TOP,
                        tpl.name,
                        FontId::proportional(13.0),
                        colors::INK,
                    );
                    ui.painter().text(
                        Pos2::new(meta_rect.min.x, meta_rect.min.y + 24.0),
                        Align2::LEFT_TOP,
                        tpl.description,
                        FontId::proportional(11.5),
                        colors::TXT_MUTED,
                    );
                    ui.painter().text(
                        Pos2::new(meta_rect.max.x, meta_rect.min.y + 5.0),
                        Align2::RIGHT_TOP,
                        tpl.code,
                        FontId::monospace(11.0),
                        colors::INK,
                    );
                    ui.painter().text(
                        Pos2::new(meta_rect.max.x, meta_rect.min.y + 24.0),
                        Align2::RIGHT_TOP,
                        tpl.subtitle,
                        FontId::monospace(10.0),
                        colors::TXT_MUTED,
                    );

                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        clicked_tpl = Some(tpl.clone());
                    }
                }
            });
            ui.add_space(gap);
        }

        if let Some(tpl) = clicked_tpl {
            self.apply_template_and_open_workspace(&tpl);
        }
    }

    fn draw_menu_recent_table(&mut self, ui: &mut egui::Ui, content_w: f32) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("近期專案 (.certproj)")
                    .font(FontId::proportional(13.0))
                    .color(colors::INK)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, "+ 新增收件人", 28.0, true).clicked() {
                    let mut list = self.recipients();
                    list.push(format!("新收件人 {}", list.len() + 1));
                    self.set_recipients(&list);
                    self.active_recipient_idx = list.len() - 1;
                    self.screen = AppScreen::Workspace;
                    self.show_toast("已新增收件人並切換至 Workspace");
                }
            });
        });
        ui.add_space(10.0);

        let recent_list = self.config.recent_projects.clone();
        let mut to_open: Option<PathBuf> = None;
        let mut to_remove: Option<String> = None;

        Frame::none()
            .fill(colors::BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, colors::LINE))
            .rounding(Rounding::same(RADIUS_CARD))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(content_w);

                // Header strip (#FAFAFA).
                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(content_w, 34.0), Sense::hover());
                ui.painter()
                    .rect_filled(hdr_rect, Rounding::same(RADIUS_CARD), colors::BG_SUBTLE);
                // Flatten bottom corners of header strip.
                let hdr_bottom = Rect::from_min_max(
                    Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 6.0),
                    hdr_rect.max,
                );
                ui.painter()
                    .rect_filled(hdr_bottom, Rounding::ZERO, colors::BG_SUBTLE);
                ui.painter().line_segment(
                    [hdr_rect.left_bottom(), hdr_rect.right_bottom()],
                    Stroke::new(1.0_f32, colors::LINE),
                );

                let c_no = hdr_rect.min.x + 16.0;
                let c_name = hdr_rect.min.x + 68.0;
                let c_path = hdr_rect.min.x + 280.0;
                let c_action = hdr_rect.max.x - 16.0;
                let hy = hdr_rect.center().y;
                ui.painter().text(
                    Pos2::new(c_no, hy),
                    Align2::LEFT_CENTER,
                    "NO.",
                    FontId::monospace(10.5),
                    colors::TXT_MUTED,
                );
                ui.painter().text(
                    Pos2::new(c_name, hy),
                    Align2::LEFT_CENTER,
                    "專案名稱 (PROJECT)",
                    FontId::monospace(10.5),
                    colors::TXT_MUTED,
                );
                ui.painter().text(
                    Pos2::new(c_path, hy),
                    Align2::LEFT_CENTER,
                    "檔案路徑 (PATH)",
                    FontId::monospace(10.5),
                    colors::TXT_MUTED,
                );
                ui.painter().text(
                    Pos2::new(c_action, hy),
                    Align2::RIGHT_CENTER,
                    "操作",
                    FontId::monospace(10.5),
                    colors::TXT_MUTED,
                );

                if recent_list.is_empty() {
                    let (empty_rect, _) =
                        ui.allocate_exact_size(Vec2::new(content_w, 56.0), Sense::hover());
                    ui.painter().text(
                        empty_rect.center(),
                        Align2::CENTER_CENTER,
                        "尚無最近開啟的專案。點擊上方版型卡片或「+ 新增專案精靈」即可開始。",
                        FontId::proportional(12.5),
                        colors::TXT_MUTED,
                    );
                    return;
                }

                for (i, path_str) in recent_list.iter().enumerate() {
                    let path = PathBuf::from(path_str);
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(path_str);
                    let exists = path.exists();

                    let (row_rect, row_resp) =
                        ui.allocate_exact_size(Vec2::new(content_w, 42.0), Sense::hover());
                    if row_resp.hovered() {
                        ui.painter()
                            .rect_filled(row_rect, Rounding::ZERO, colors::BG_SUBTLE);
                    }
                    if i + 1 < recent_list.len() {
                        ui.painter().line_segment(
                            [row_rect.left_bottom(), row_rect.right_bottom()],
                            Stroke::new(1.0_f32, colors::LINE),
                        );
                    }

                    let ry = row_rect.center().y;
                    ui.painter().text(
                        Pos2::new(c_no, ry),
                        Align2::LEFT_CENTER,
                        format!("{:02}", i + 1),
                        FontId::monospace(11.5),
                        colors::TXT_MUTED,
                    );
                    let display_name = if exists {
                        file_name.to_string()
                    } else {
                        format!("{file_name}（找不到）")
                    };
                    ui.painter().text(
                        Pos2::new(c_name, ry),
                        Align2::LEFT_CENTER,
                        display_name,
                        FontId::proportional(12.5),
                        if exists {
                            colors::INK
                        } else {
                            colors::TXT_MUTED
                        },
                    );
                    let max_path_chars = 52;
                    let truncated_path = if path_str.chars().count() > max_path_chars {
                        let tail: String = path_str
                            .chars()
                            .rev()
                            .take(max_path_chars - 1)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        format!("…{tail}")
                    } else {
                        path_str.clone()
                    };
                    ui.painter().text(
                        Pos2::new(c_path, ry),
                        Align2::LEFT_CENTER,
                        truncated_path,
                        FontId::monospace(11.0),
                        colors::TXT_SECONDARY,
                    );

                    // Action buttons on right side of row.
                    let actions_rect = Rect::from_min_max(
                        Pos2::new(row_rect.max.x - 128.0, row_rect.min.y),
                        Pos2::new(row_rect.max.x - 12.0, row_rect.max.y),
                    );
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(actions_rect), |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let rem_btn = ui.add(
                                egui::Button::new(
                                    RichText::new("移除")
                                        .font(FontId::proportional(12.0))
                                        .color(colors::TXT_MUTED),
                                )
                                .frame(false),
                            );
                            if rem_btn.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if rem_btn.clicked() {
                                to_remove = Some(path_str.clone());
                            }
                            if exists {
                                let open_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("開啟")
                                            .font(FontId::proportional(12.0))
                                            .color(colors::INK)
                                            .strong(),
                                    )
                                    .frame(false),
                                );
                                if open_btn.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if open_btn.clicked() {
                                    to_open = Some(path.clone());
                                }
                            }
                        });
                    });
                }
            });

        if let Some(p) = to_open {
            self.open_project_path(&p);
        }
        if let Some(rem) = to_remove {
            self.config.remove_recent_project(&rem);
            let _ = self.config.save();
            self.show_toast("已從最近紀錄移除");
        }
    }

    // -------------------------------------------------------------------------
    // Tab 2: Workspace (Primary 3-Column Studio Editor)
    // -------------------------------------------------------------------------
    fn show_workspace(&mut self, ctx: &egui::Context) {
        if self.preview_dirty {
            self.rebuild_preview_texture(ctx);
        }

        // Left Rail (248px)
        egui::SidePanel::left("workspace_left_rail")
            .resizable(false)
            .exact_width(LEFT_RAIL_WIDTH)
            .frame(Frame::none().fill(colors::BG_SURFACE))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [r.right_top(), r.right_bottom()],
                    Stroke::new(1.0_f32, colors::LINE),
                );
                self.draw_left_rail(ui);
            });

        // Right Inspector (288px)
        egui::SidePanel::right("workspace_inspector")
            .resizable(false)
            .exact_width(RIGHT_INSPECTOR_WIDTH)
            .frame(Frame::none().fill(colors::BG_SURFACE))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [r.left_top(), r.left_bottom()],
                    Stroke::new(1.0_f32, colors::LINE),
                );
                self.draw_right_inspector(ui);
            });

        // Center Dot-Grid Canvas Stage
        egui::CentralPanel::default()
            .frame(Frame::none().fill(colors::BG_MAT))
            .show(ctx, |ui| {
                self.draw_canvas_stage(ui);
            });
    }

    fn draw_left_rail(&mut self, ui: &mut egui::Ui) {
        let half_w = (LEFT_RAIL_WIDTH - 1.0) * 0.5;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if rail_sub_tab(
                ui,
                "收件人名單",
                self.rail_tab == RailTab::Recipients,
                half_w,
            )
            .clicked()
            {
                self.rail_tab = RailTab::Recipients;
            }
            if rail_sub_tab(ui, "版型", self.rail_tab == RailTab::Templates, half_w).clicked() {
                self.rail_tab = RailTab::Templates;
            }
        });

        let sep_y = ui.cursor().min.y;
        ui.painter().line_segment(
            [
                Pos2::new(ui.max_rect().min.x, sep_y),
                Pos2::new(ui.max_rect().max.x - 1.0, sep_y),
            ],
            Stroke::new(1.0_f32, colors::LINE),
        );

        match self.rail_tab {
            RailTab::Recipients => self.draw_rail_recipients(ui),
            RailTab::Templates => self.draw_rail_templates(ui),
        }
    }

    fn draw_rail_recipients(&mut self, ui: &mut egui::Ui) {
        // Top action strip: + 新增收件人 | Excel / 貼上
        Frame::none()
            .fill(colors::BG_SURFACE)
            .inner_margin(Margin::symmetric(10.0, 10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if primary_button(ui, "+ 新增收件人", 30.0, true).clicked() {
                        let mut list = self.recipients();
                        list.push(format!("新收件人 {}", list.len() + 1));
                        self.set_recipients(&list);
                        self.active_recipient_idx = list.len() - 1;
                        self.show_toast("已新增一筆收件人");
                    }
                    if secondary_button(ui, "匯入", 30.0, true)
                        .on_hover_text("匯入 Excel (.xlsx) 或批次貼上姓名")
                        .clicked()
                    {
                        self.show_batch_modal = true;
                    }
                });
            });

        let line_y = ui.cursor().min.y;
        ui.painter().line_segment(
            [
                Pos2::new(ui.max_rect().min.x, line_y),
                Pos2::new(ui.max_rect().max.x - 1.0, line_y),
            ],
            Stroke::new(1.0_f32, colors::LINE),
        );

        let list = self.recipients();
        let mut clicked_idx = None;
        let mut delete_idx = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if list.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("尚未新增名單")
                                .font(FontId::proportional(12.0))
                                .color(colors::TXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("點擊上方「+ 新增收件人」\n或「匯入」貼上 Excel 名單")
                                .font(FontId::proportional(11.0))
                                .color(colors::TXT_MUTED),
                        );
                    });
                    return;
                }

                for (i, name) in list.iter().enumerate() {
                    let active = i == self.active_recipient_idx;
                    let row_w = LEFT_RAIL_WIDTH - 1.0;
                    let (row_rect, resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 46.0), Sense::click());

                    let bg = if active {
                        colors::BG_MAT
                    } else if resp.hovered() {
                        colors::BG_SUBTLE
                    } else {
                        colors::BG_SURFACE
                    };
                    ui.painter().rect_filled(row_rect, Rounding::ZERO, bg);
                    if active {
                        let accent =
                            Rect::from_min_size(row_rect.min, Vec2::new(2.0, row_rect.height()));
                        ui.painter()
                            .rect_filled(accent, Rounding::ZERO, colors::INK);
                    }
                    ui.painter().line_segment(
                        [row_rect.left_bottom(), row_rect.right_bottom()],
                        Stroke::new(1.0_f32, colors::LINE),
                    );

                    ui.painter().text(
                        Pos2::new(row_rect.min.x + 12.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{:02}", i + 1),
                        FontId::monospace(11.0),
                        colors::TXT_MUTED,
                    );
                    let display_name = truncate_chars(name, 14);
                    ui.painter().text(
                        Pos2::new(row_rect.min.x + 36.0, row_rect.center().y - 6.0),
                        Align2::LEFT_CENTER,
                        display_name,
                        FontId::proportional(12.5),
                        colors::INK,
                    );
                    ui.painter().text(
                        Pos2::new(row_rect.min.x + 36.0, row_rect.center().y + 9.0),
                        Align2::LEFT_CENTER,
                        format!("CERT-{:03}", i + 1),
                        FontId::monospace(9.5),
                        colors::TXT_MUTED,
                    );

                    // Delete button on hover or active row.
                    let del_rect = Rect::from_center_size(
                        Pos2::new(row_rect.max.x - 18.0, row_rect.center().y),
                        Vec2::splat(20.0),
                    );
                    let del_resp =
                        ui.interact(del_rect, ui.id().with(("del_rec", i)), Sense::click());
                    if resp.hovered() || del_resp.hovered() || active {
                        let x_color = if del_resp.hovered() {
                            colors::BORDEAUX
                        } else {
                            colors::TXT_MUTED
                        };
                        ui.painter().text(
                            del_rect.center(),
                            Align2::CENTER_CENTER,
                            "×",
                            FontId::proportional(14.0),
                            x_color,
                        );
                    }
                    if del_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if del_resp.clicked() {
                        delete_idx = Some(i);
                    } else if resp.clicked() {
                        clicked_idx = Some(i);
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
            });

        if let Some(i) = delete_idx {
            let mut updated = list;
            updated.remove(i);
            self.set_recipients(&updated);
            self.show_toast("已刪除收件人");
        } else if let Some(i) = clicked_idx {
            self.active_recipient_idx = i;
            self.preview_dirty = true;
        }
    }

    fn draw_rail_templates(&mut self, ui: &mut egui::Ui) {
        let templates = self.templates.clone();
        let mut chosen = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::none()
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for tpl in &templates {
                            let active = self
                                .project
                                .template_preset_id
                                .as_deref()
                                .is_some_and(|id| id == tpl.id);
                            let card_w = LEFT_RAIL_WIDTH - 25.0;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(card_w, 56.0), Sense::click());
                            let bg = if active {
                                colors::BG_MAT
                            } else {
                                colors::BG_SURFACE
                            };
                            let border = if active {
                                colors::INK
                            } else if resp.hovered() {
                                colors::LINE_STRONG
                            } else {
                                colors::LINE
                            };
                            ui.painter().rect(
                                rect,
                                Rounding::same(RADIUS_CONTROL),
                                bg,
                                Stroke::new(1.0_f32, border),
                            );
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.min.y + 16.0),
                                Align2::LEFT_CENTER,
                                tpl.name,
                                FontId::proportional(12.0),
                                colors::INK,
                            );
                            ui.painter().text(
                                Pos2::new(rect.max.x - 10.0, rect.min.y + 16.0),
                                Align2::RIGHT_CENTER,
                                tpl.code,
                                FontId::monospace(10.0),
                                colors::TXT_MUTED,
                            );
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.min.y + 37.0),
                                Align2::LEFT_CENTER,
                                truncate_chars(tpl.description, 17),
                                FontId::proportional(10.5),
                                colors::TXT_MUTED,
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                chosen = Some(tpl.clone());
                            }
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("自訂底圖與字型")
                                .font(FontId::proportional(11.0))
                                .color(colors::TXT_MUTED),
                        );
                        if secondary_button_sized(
                            ui,
                            "載入底圖圖片...",
                            Some(LEFT_RAIL_WIDTH - 25.0),
                            30.0,
                            true,
                        )
                        .clicked()
                        {
                            if let Some(path) = FileDialog::new()
                                .add_filter("圖片檔案", &["png", "jpg", "jpeg", "bmp", "webp"])
                                .pick_file()
                            {
                                self.load_template(&path);
                            }
                        }
                        if secondary_button_sized(
                            ui,
                            "選擇字型檔...",
                            Some(LEFT_RAIL_WIDTH - 25.0),
                            30.0,
                            true,
                        )
                        .clicked()
                        {
                            if let Some(path) = FileDialog::new()
                                .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                                .pick_file()
                            {
                                self.load_render_font(&path);
                            }
                        }
                    });
            });

        if let Some(tpl) = chosen {
            self.project.apply_template(&tpl);
            self.preview_dirty = true;
            self.show_toast(format!("已切換版型 {}", tpl.code));
        }
    }

    fn draw_canvas_stage(&mut self, ui: &mut egui::Ui) {
        let stage_rect = ui.max_rect();

        // Top minimal ruler status strip (36px).
        let ruler_rect =
            Rect::from_min_size(stage_rect.min, Vec2::new(stage_rect.width(), RULER_HEIGHT));
        ui.painter().rect_filled(
            ruler_rect,
            Rounding::ZERO,
            Color32::from_rgba_unmultiplied(255, 255, 255, 224),
        );
        ui.painter().line_segment(
            [ruler_rect.left_bottom(), ruler_rect.right_bottom()],
            Stroke::new(1.0_f32, colors::LINE),
        );

        let dim_label = if let Some(img) = self.template_image.as_ref() {
            format!(
                "{} × {} px  @ {:.0} DPI",
                img.width(),
                img.height(),
                self.project.dpi
            )
        } else {
            format!(
                "{}  @ {:.0} DPI",
                if self.active_template().is_portrait {
                    "210 × 297 mm"
                } else {
                    "297 × 210 mm"
                },
                self.project.dpi
            )
        };
        let tpl_code = self.active_template().code;
        let rec_count = self.recipients().len();
        let rec_idx = if rec_count == 0 {
            0
        } else {
            self.active_recipient_idx.min(rec_count - 1) + 1
        };
        ui.painter().text(
            Pos2::new(ruler_rect.min.x + 16.0, ruler_rect.center().y),
            Align2::LEFT_CENTER,
            format!(
                "{dim_label}   |   {tpl_code}   |   {}",
                self.project.project_name
            ),
            FontId::monospace(11.0),
            colors::TXT_SECONDARY,
        );
        ui.painter().text(
            Pos2::new(ruler_rect.max.x - 16.0, ruler_rect.center().y),
            Align2::RIGHT_CENTER,
            format!(
                "POS {:.1}%, {:.1}%   ·   #{:02}",
                self.project.pos_x_ratio * 100.0,
                self.project.pos_y_ratio * 100.0,
                rec_idx
            ),
            FontId::monospace(11.0),
            colors::INK,
        );

        // Main viewport below ruler.
        let viewport_rect = Rect::from_min_max(
            Pos2::new(stage_rect.min.x, ruler_rect.max.y),
            stage_rect.max,
        );
        let painter = ui.painter_at(viewport_rect);
        if self.config.show_grid_mat {
            draw_dot_grid(&painter, viewport_rect);
        } else {
            painter.rect_filled(viewport_rect, Rounding::ZERO, colors::BG_MAT);
        }

        // Compute paper aspect ratio from loaded template image or active preset.
        let aspect = if let Some(tex) = self.preview_texture.as_ref() {
            let s = tex.size_vec2();
            if s.y > 0.0 {
                s.x / s.y
            } else {
                1.414
            }
        } else if self.active_template().is_portrait {
            1.0 / 1.414
        } else {
            1.414
        };

        let pad = 48.0;
        let max_w = (viewport_rect.width() - pad * 2.0).max(120.0);
        let max_h = (viewport_rect.height() - pad * 2.0 - 30.0).max(120.0);
        let base_w = max_w.min(max_h * aspect);
        let base_h = base_w / aspect;
        let display_size = Vec2::new(base_w * self.zoom, base_h * self.zoom);
        let center_y_offset = if self.template_image.is_none() {
            -12.0
        } else {
            0.0
        };
        let paper_rect = Rect::from_center_size(
            viewport_rect.center() + Vec2::new(0.0, center_y_offset),
            display_size,
        );

        // Paper shadow + crop marks.
        draw_paper_shadow(&painter, paper_rect);
        if self.config.show_safe_guides && self.config.show_crop_marks {
            draw_crop_marks(&painter, paper_rect);
        }

        // Allocate interactive drag area over paper.
        let response = ui.interact(
            paper_rect,
            ui.id().with("cert_canvas_drag"),
            Sense::click_and_drag(),
        );

        if let Some(tex) = self.preview_texture.as_ref() {
            painter.image(
                tex.id(),
                paper_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let ink = Color32::from_rgb(
                self.project.text_color[0],
                self.project.text_color[1],
                self.project.text_color[2],
            );
            let sample = self.sample_name();
            let tpl_id = self.active_template().id.to_string();
            draw_certificate_mockup(
                &painter,
                paper_rect,
                &tpl_id,
                ink,
                self.paper_tone,
                &sample,
                self.project.pos_x_ratio,
                self.project.pos_y_ratio,
                self.project.font_size_ratio,
            );
        }

        // Safe margin dashed guide inside the paper.
        if self.config.show_safe_guides {
            draw_safe_guide(&painter, paper_rect);
        }

        // Direct drag-and-drop positioning using normalized ratios (0.0..=1.0).
        if response.dragged() || response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let new_x = ((pointer.x - paper_rect.min.x) / paper_rect.width()).clamp(0.0, 1.0);
                let new_y = ((pointer.y - paper_rect.min.y) / paper_rect.height()).clamp(0.0, 1.0);
                if (new_x - self.project.pos_x_ratio).abs() > 1e-4
                    || (new_y - self.project.pos_y_ratio).abs() > 1e-4
                {
                    self.project.pos_x_ratio = new_x;
                    self.project.pos_y_ratio = new_y;
                    self.preview_dirty = true;
                }
            }
        }

        // Subtle alignment guides when hovering/dragging (or when toggle is active while hovering).
        if self.config.show_align_box && (response.hovered() || response.dragged()) {
            let cx = paper_rect.min.x + paper_rect.width() * self.project.pos_x_ratio;
            let cy = paper_rect.min.y + paper_rect.height() * self.project.pos_y_ratio;
            let half_max_w = paper_rect.width() * self.project.max_text_width_ratio * 0.5;
            let guide_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(9, 9, 11, 140));
            theme::draw_dashed_line(
                &painter,
                Pos2::new(cx - half_max_w, cy),
                Pos2::new(cx + half_max_w, cy),
                guide_stroke,
                4.0,
                3.0,
            );
            painter.line_segment(
                [Pos2::new(cx, cy - 18.0), Pos2::new(cx, cy + 18.0)],
                guide_stroke,
            );
            painter.circle_stroke(Pos2::new(cx, cy), 3.0, Stroke::new(1.0_f32, colors::INK));
        }

        if response.hovered() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
        }

        // Compact floating hint pill when no custom background image is loaded yet.
        if self.template_image.is_none() {
            let pill_rect = Rect::from_center_size(
                Pos2::new(
                    viewport_rect.center().x,
                    (paper_rect.max.y + 34.0).min(viewport_rect.max.y - 24.0),
                ),
                Vec2::new(264.0, 30.0),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(pill_rect), |ui| {
                ui.vertical_centered(|ui| {
                    Frame::none()
                        .fill(colors::BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, colors::LINE))
                        .rounding(Rounding::same(RADIUS_CONTROL))
                        .inner_margin(Margin::symmetric(12.0, 5.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("目前顯示版型示意  ·")
                                        .font(FontId::proportional(11.0))
                                        .color(colors::TXT_MUTED),
                                );
                                let load_link = ui.add(
                                    egui::Button::new(
                                        RichText::new("載入底圖圖片...")
                                            .font(FontId::proportional(11.0))
                                            .color(colors::INK)
                                            .strong(),
                                    )
                                    .frame(false),
                                );
                                if load_link.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if load_link.clicked() {
                                    if let Some(path) = FileDialog::new()
                                        .add_filter(
                                            "圖片檔案",
                                            &["png", "jpg", "jpeg", "bmp", "webp"],
                                        )
                                        .pick_file()
                                    {
                                        self.load_template(&path);
                                    }
                                }
                            });
                        });
                });
            });
        }
    }

    fn draw_right_inspector(&mut self, ui: &mut egui::Ui) {
        let recipients = self.recipients();
        let active_idx_display = if recipients.is_empty() {
            0
        } else {
            self.active_recipient_idx.min(recipients.len() - 1) + 1
        };

        // Top Inspector header (40px).
        let (hdr_rect, _) =
            ui.allocate_exact_size(Vec2::new(RIGHT_INSPECTOR_WIDTH, 40.0), Sense::hover());
        ui.painter().text(
            Pos2::new(hdr_rect.min.x + 16.0, hdr_rect.center().y),
            Align2::LEFT_CENTER,
            "INSPECTOR",
            FontId::monospace(11.0),
            colors::TXT_SECONDARY,
        );
        ui.painter().text(
            Pos2::new(hdr_rect.max.x - 16.0, hdr_rect.center().y),
            Align2::RIGHT_CENTER,
            format!("#{active_idx_display:02}"),
            FontId::monospace(11.0),
            colors::TXT_MUTED,
        );
        ui.painter().line_segment(
            [hdr_rect.left_bottom(), hdr_rect.right_bottom()],
            Stroke::new(1.0_f32, colors::LINE),
        );

        // Reserve bottom sticky footer anchored to panel bottom so scroll content never bleeds over it.
        let panel_rect = ui.max_rect();
        let footer_h = if self.export_progress.is_some() {
            108.0
        } else {
            82.0
        };
        let footer_rect = Rect::from_min_max(
            Pos2::new(panel_rect.min.x + 1.0, panel_rect.max.y - footer_h),
            panel_rect.max,
        );
        let scroll_rect = Rect::from_min_max(
            Pos2::new(panel_rect.min.x + 1.0, hdr_rect.max.y),
            Pos2::new(panel_rect.max.x, footer_rect.min.y),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
            ui.set_clip_rect(scroll_rect);
            ui.style_mut().spacing.slider_width = RIGHT_INSPECTOR_WIDTH - 40.0;
            ui.style_mut().spacing.slider_rail_height = 4.0;
            ui.style_mut().visuals.widgets.inactive.bg_fill = colors::LINE;
            ui.style_mut().visuals.widgets.hovered.bg_fill = colors::LINE_STRONG;
            ui.style_mut().visuals.widgets.active.bg_fill = colors::INK;
            egui::ScrollArea::vertical()
                .id_salt("inspector_scroll")
                .max_height(scroll_rect.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Section 1: Content & Active Recipient
                    inspector_section(ui, "內容欄位 (Content)", |ui| {
                        field_label(ui, "專案名稱");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.project.project_name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8.0, 5.0)),
                        );

                        field_label(ui, "活動名稱（預設輸出檔名）");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.project.event_name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8.0, 5.0))
                                .hint_text("例如：2027 年度研討會"),
                        );

                        field_label(ui, "目前收件人姓名");
                        let mut current_name = if recipients.is_empty() {
                            String::new()
                        } else {
                            recipients[self.active_recipient_idx.min(recipients.len() - 1)].clone()
                        };
                        let name_edit = ui.add(
                            egui::TextEdit::singleline(&mut current_name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8.0, 5.0))
                                .hint_text("輸入收件人姓名..."),
                        );
                        if name_edit.changed() {
                            let mut updated = recipients.clone();
                            let trimmed = current_name.trim().to_string();
                            if updated.is_empty() {
                                if !trimmed.is_empty() {
                                    updated.push(trimmed);
                                    self.set_recipients(&updated);
                                }
                            } else {
                                let idx = self.active_recipient_idx.min(updated.len() - 1);
                                updated[idx] = current_name;
                                self.project.participants_text = updated.join("\n");
                                self.preview_dirty = true;
                            }
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, "選擇底圖...", 28.0, true).clicked() {
                                if let Some(path) = FileDialog::new()
                                    .add_filter("圖片檔案", &["png", "jpg", "jpeg", "bmp", "webp"])
                                    .pick_file()
                                {
                                    self.load_template(&path);
                                }
                            }
                            if secondary_button(ui, "選擇字型...", 28.0, true).clicked() {
                                if let Some(path) = FileDialog::new()
                                    .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                                    .pick_file()
                                {
                                    self.load_render_font(&path);
                                }
                            }
                        });
                        let tpl_name = self
                            .project
                            .template_path
                            .as_deref()
                            .and_then(|p| Path::new(p).file_name())
                            .and_then(|s| s.to_str())
                            .unwrap_or("尚未載入自訂底圖");
                        let font_name = Path::new(&self.project.font_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&self.project.font_path);
                        ui.label(
                            RichText::new(format!("底圖：{tpl_name}\n字型：{font_name}"))
                                .font(FontId::monospace(10.0))
                                .color(colors::TXT_MUTED),
                        );
                    });

                    // Section 2: Style & Paper
                    inspector_section(ui, "紙張與色調 (Style & Paper)", |ui| {
                        let [r, g, b] = self.project.text_color;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("證書墨色 (Accent Ink)")
                                    .font(FontId::proportional(11.0))
                                    .color(colors::TXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                                        .font(FontId::monospace(10.0))
                                        .color(colors::TXT_MUTED),
                                );
                            });
                        });

                        // 4 monochrome/ceremonial ink swatches matching prototype.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let swatch_w = 50.0;
                            for (label, rgb) in INK_SWATCHES {
                                let (sw_rect, sw_resp) = ui
                                    .allocate_exact_size(Vec2::new(swatch_w, 26.0), Sense::click());
                                let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                let active = self.project.text_color == rgb;
                                ui.painter().rect_filled(
                                    sw_rect,
                                    Rounding::same(RADIUS_CONTROL),
                                    c,
                                );
                                if active {
                                    ui.painter().rect_stroke(
                                        sw_rect.expand(2.0),
                                        Rounding::same(RADIUS_CONTROL + 1.0),
                                        Stroke::new(2.0_f32, colors::INK),
                                    );
                                }
                                if sw_resp.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if sw_resp.on_hover_text(label).clicked() {
                                    self.project.text_color = rgb;
                                    self.preview_dirty = true;
                                }
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("自訂顏色")
                                    .font(FontId::proportional(11.0))
                                    .color(colors::TXT_SECONDARY),
                            );
                            if ui
                                .color_edit_button_srgb(&mut self.project.text_color)
                                .changed()
                            {
                                self.preview_dirty = true;
                            }
                        });

                        field_label(ui, "示意紙張底色 (Paper Tone)");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let btn_w = (RIGHT_INSPECTOR_WIDTH - 40.0) * 0.5;
                            if tone_button(
                                ui,
                                "Pure White",
                                colors::PAPER_WHITE,
                                self.paper_tone == colors::PAPER_WHITE,
                                btn_w,
                            )
                            .clicked()
                            {
                                self.paper_tone = colors::PAPER_WHITE;
                            }
                            if tone_button(
                                ui,
                                "Warm Cotton",
                                colors::PAPER_COTTON,
                                self.paper_tone == colors::PAPER_COTTON,
                                btn_w,
                            )
                            .clicked()
                            {
                                self.paper_tone = colors::PAPER_COTTON;
                            }
                        });

                        ui.add_space(4.0);
                        let mut size_pct = self.project.font_size_ratio * 100.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("字體大小")
                                    .font(FontId::proportional(11.0))
                                    .color(colors::TXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{size_pct:.1}%"))
                                        .font(FontId::monospace(10.5))
                                        .color(colors::INK),
                                );
                            });
                        });
                        if ui
                            .add(egui::Slider::new(&mut size_pct, 1.5..=20.0).show_value(false))
                            .changed()
                        {
                            self.project.font_size_ratio = size_pct / 100.0;
                            self.preview_dirty = true;
                        }

                        let mut max_w_pct = self.project.max_text_width_ratio * 100.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("自動縮字最大寬度")
                                    .font(FontId::proportional(11.0))
                                    .color(colors::TXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{max_w_pct:.0}%"))
                                        .font(FontId::monospace(10.5))
                                        .color(colors::INK),
                                );
                            });
                        });
                        if ui
                            .add(egui::Slider::new(&mut max_w_pct, 20.0..=95.0).show_value(false))
                            .changed()
                        {
                            self.project.max_text_width_ratio = max_w_pct / 100.0;
                            self.preview_dirty = true;
                        }
                        ui.label(
                            RichText::new("提示：直接拖曳左側畫布姓名即可微調位置。")
                                .font(FontId::proportional(10.5))
                                .color(colors::TXT_MUTED),
                        );
                    });

                    // Section 3: Elements (Monochrome Switches)
                    inspector_section(ui, "顯示元素 (Elements)", |ui| {
                        let mut changed = false;
                        changed |=
                            switch_row(ui, "顯示安全邊距框", &mut self.config.show_safe_guides);
                        changed |= switch_row(ui, "顯示裁切標記", &mut self.config.show_crop_marks);
                        changed |= switch_row(ui, "顯示點陣底墊", &mut self.config.show_grid_mat);
                        changed |=
                            switch_row(ui, "顯示文字對齊線", &mut self.config.show_align_box);
                        if changed {
                            let _ = self.config.save();
                        }
                    });

                    // Section 4: Export Settings
                    inspector_section(ui, "匯出設定 (Export)", |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let btn_w = (RIGHT_INSPECTOR_WIDTH - 40.0) * 0.5;
                            let pdf_active = self.project.output_mode == OutputMode::Pdf;
                            if filter_chip_sized(ui, "合併 PDF", pdf_active, btn_w).clicked() {
                                self.project.output_mode = OutputMode::Pdf;
                            }
                            if filter_chip_sized(ui, "PNG ZIP", !pdf_active, btn_w).clicked() {
                                self.project.output_mode = OutputMode::Zip;
                            }
                        });
                        ui.label(
                            RichText::new(format!(
                                "檔名：{}",
                                self.project.suggested_output_filename()
                            ))
                            .font(FontId::monospace(10.0))
                            .color(colors::TXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            if secondary_button(ui, "輸出資料夾...", 28.0, true).clicked() {
                                if let Some(dir) = FileDialog::new().pick_folder() {
                                    self.project.output_dir =
                                        Some(dir.to_string_lossy().to_string());
                                    self.config.output_dir = self.project.output_dir.clone();
                                    let _ = self.config.save();
                                    self.show_toast("已更新輸出資料夾");
                                }
                            }
                            if secondary_button(ui, "開啟資料夾", 28.0, true).clicked() {
                                self.open_output_folder();
                            }
                        });
                        if let Some(ref err) = self.error_message {
                            draw_error_banner(ui, err);
                        }
                    });
                });
        });

        // Bottom sticky Inspector Footer (#FAFAFA).
        let remaining = footer_rect;
        ui.painter()
            .rect_filled(remaining, Rounding::ZERO, colors::BG_SUBTLE);
        ui.painter().line_segment(
            [remaining.left_top(), remaining.right_top()],
            Stroke::new(1.0_f32, colors::LINE),
        );
        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(remaining.shrink2(Vec2::new(12.0, 10.0))),
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let can_nav = !recipients.is_empty();
                        let w = (RIGHT_INSPECTOR_WIDTH - 36.0) / 3.0;
                        if secondary_button_sized(ui, "上一位", Some(w), 28.0, can_nav).clicked()
                        {
                            let len = recipients.len();
                            self.active_recipient_idx = (self.active_recipient_idx + len - 1) % len;
                            self.preview_dirty = true;
                        }
                        if secondary_button_sized(ui, "下一位", Some(w), 28.0, can_nav).clicked()
                        {
                            let len = recipients.len();
                            self.active_recipient_idx = (self.active_recipient_idx + 1) % len;
                            self.preview_dirty = true;
                        }
                        if secondary_button_sized(ui, "複製", Some(w), 28.0, can_nav).clicked() {
                            let mut updated = recipients.clone();
                            let idx = self.active_recipient_idx.min(updated.len() - 1);
                            let copy_name = format!("{} (副本)", updated[idx]);
                            updated.push(copy_name);
                            self.set_recipients(&updated);
                            self.active_recipient_idx = updated.len() - 1;
                            self.show_toast("已複製收件人");
                        }
                    });

                    if let Some((current, total)) = self.export_progress {
                        let frac = if total > 0 {
                            current as f32 / total as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_height(14.0)
                                .text(format!("{current} / {total}")),
                        );
                    }

                    ui.horizontal(|ui| {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.0,
                            if self.error_message.is_some() {
                                colors::BORDEAUX
                            } else {
                                colors::INK
                            },
                        );
                        ui.label(
                            RichText::new(truncate_chars(&self.status_message, 18))
                                .font(FontId::monospace(10.0))
                                .color(colors::TXT_MUTED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} 位", recipients.len()))
                                    .font(FontId::monospace(10.0))
                                    .color(colors::TXT_MUTED),
                            );
                        });
                    });
                });
            },
        );
    }

    // -------------------------------------------------------------------------
    // Tab 3: Settings (Studio Preferences, max-width 720px)
    // -------------------------------------------------------------------------
    fn show_settings(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(Frame::none().fill(colors::BG_MAT))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        let content_w = avail_w.min(720.0) - 48.0;
                        let side_pad = ((avail_w - content_w) * 0.5).max(24.0);

                        let w = content_w.max(320.0);
                        Frame::none()
                            .inner_margin(Margin {
                                left: side_pad,
                                right: side_pad,
                                top: 36.0,
                                bottom: 56.0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(w);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("PREFERENCES")
                                            .font(FontId::monospace(11.0))
                                            .color(colors::TXT_MUTED),
                                    );
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new("工作室設定")
                                            .font(FontId::proportional(22.0))
                                            .color(colors::INK)
                                            .strong(),
                                    );
                                    ui.add_space(16.0);
                                    ui.separator();
                                    ui.add_space(24.0);

                                    // Section 1: General
                                    settings_section_title(ui, "一般設定 (General)");
                                    settings_row(
                                        ui,
                                        "預設字型檔",
                                        "套用至新建立專案與傳統中文介面顯示。",
                                        |ui| {
                                            if secondary_button(ui, "瀏覽字型...", 30.0, true)
                                                .clicked()
                                            {
                                                if let Some(path) = FileDialog::new()
                                                    .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                                                    .pick_file()
                                                {
                                                    self.load_render_font(&path);
                                                    self.settings_dirty = true;
                                                }
                                            }
                                            let fname = Path::new(&self.config.font_path)
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or(&self.config.font_path);
                                            badge_label(ui, &truncate_chars(fname, 18));
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "預設輸出資料夾",
                                        "未指定專案資料夾時使用的匯出位置。",
                                        |ui| {
                                            if secondary_button(ui, "選擇...", 30.0, true).clicked()
                                            {
                                                if let Some(dir) = FileDialog::new().pick_folder() {
                                                    self.config.output_dir =
                                                        Some(dir.to_string_lossy().to_string());
                                                    self.settings_dirty = true;
                                                }
                                            }
                                            let out_txt = self
                                                .config
                                                .output_dir
                                                .as_deref()
                                                .and_then(|p| Path::new(p).file_name())
                                                .and_then(|n| n.to_str())
                                                .unwrap_or("./output");
                                            badge_label(ui, &truncate_chars(out_txt, 16));
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "設定檔儲存模式",
                                        "偏好設定即時儲存於執行檔旁的 config.json。",
                                        |ui| {
                                            badge_label(ui, "PORTABLE: ON");
                                        },
                                    );

                                    ui.add_space(28.0);
                                    // Section 2: Print & Export
                                    settings_section_title(ui, "匯出與紙張 (Print & Export)");
                                    settings_row(
                                        ui,
                                        "預設輸出格式",
                                        "批次列印推薦 PDF；單張傳送推薦 PNG ZIP。",
                                        |ui| {
                                            let is_pdf = self.config.output_mode == OutputMode::Pdf;
                                            if filter_chip(ui, "ZIP", !is_pdf).clicked() {
                                                self.config.output_mode = OutputMode::Zip;
                                                self.project.output_mode = OutputMode::Zip;
                                                self.settings_dirty = true;
                                            }
                                            if filter_chip(ui, "PDF", is_pdf).clicked() {
                                                self.config.output_mode = OutputMode::Pdf;
                                                self.project.output_mode = OutputMode::Pdf;
                                                self.settings_dirty = true;
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "PDF 輸出解析度 (DPI)",
                                        "標準印刷建議使用 300 DPI。",
                                        |ui| {
                                            for dpi in [600.0_f32, 300.0_f32, 150.0_f32] {
                                                let active = (self.config.dpi - dpi).abs() < 1.0;
                                                if filter_chip(ui, &format!("{dpi:.0}"), active)
                                                    .clicked()
                                                {
                                                    self.config.dpi = dpi;
                                                    self.project.dpi = dpi;
                                                    self.settings_dirty = true;
                                                }
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "預設顯示裁切標記",
                                        "在工作區畫布四角顯示 1px 裁切參考線。",
                                        |ui| {
                                            if studio_switch(ui, &mut self.config.show_crop_marks)
                                                .changed()
                                            {
                                                self.settings_dirty = true;
                                            }
                                        },
                                    );

                                    ui.add_space(28.0);
                                    // Section 3: Typography & Canvas
                                    settings_section_title(ui, "介面與排版 (Typography & Canvas)");
                                    settings_row(
                                        ui,
                                        "介面中文字體",
                                        "已自動偵測系統繁體中文字型避免缺字方框。",
                                        |ui| {
                                            badge_label(ui, "CJK Font — Active");
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "預設顯示安全邊距參考線",
                                        "開啟時於證書內緣標示 10mm 安全排版區。",
                                        |ui| {
                                            if studio_switch(ui, &mut self.config.show_safe_guides)
                                                .changed()
                                            {
                                                self.settings_dirty = true;
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "顯示工作墊點陣背景",
                                        "關閉後工作區背景將顯示純色 #F4F4F5。",
                                        |ui| {
                                            if studio_switch(ui, &mut self.config.show_grid_mat)
                                                .changed()
                                            {
                                                self.settings_dirty = true;
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "顯示文字對齊輔助線",
                                        "懸停或拖曳姓名時顯示置中十字與最大寬度線。",
                                        |ui| {
                                            if studio_switch(ui, &mut self.config.show_align_box)
                                                .changed()
                                            {
                                                self.settings_dirty = true;
                                            }
                                        },
                                    );

                                    ui.add_space(16.0);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if primary_button(ui, "儲存變更", 32.0, true).clicked()
                                        {
                                            let _ = self.config.save();
                                            self.settings_dirty = false;
                                            self.show_toast("已儲存工作室設定");
                                        }
                                        if self.settings_dirty {
                                            ui.label(
                                                RichText::new("有尚未儲存的變更")
                                                    .font(FontId::proportional(11.0))
                                                    .color(colors::TXT_MUTED),
                                            );
                                        }
                                    });

                                    ui.add_space(28.0);
                                    // Section 4: Data Management
                                    settings_section_title(ui, "資料管理 (Data)");
                                    settings_row(
                                        ui,
                                        "清除最近專案紀錄",
                                        "僅清空首頁表格紀錄，不會刪除實際 .certproj 檔案。",
                                        |ui| {
                                            if secondary_button(ui, "清除紀錄", 32.0, true)
                                                .clicked()
                                            {
                                                self.config.recent_projects.clear();
                                                let _ = self.config.save();
                                                self.show_toast("已清除最近專案紀錄");
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        "重置工作室設定",
                                        "還原預設排版比例、導線與匯出偏好設定。",
                                        |ui| {
                                            if theme::danger_outline_button(ui, "重置設定", 32.0)
                                                .clicked()
                                            {
                                                self.show_reset_modal = true;
                                            }
                                        },
                                    );

                                    ui.add_space(56.0);
                                });
                            });
                    });
            });
    }

    // -------------------------------------------------------------------------
    // New Project Wizard (Restyled in Studio Monochrome Aesthetic)
    // -------------------------------------------------------------------------
    fn show_wizard(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("wizard_footer")
            .exact_height(56.0)
            .frame(
                Frame::none()
                    .fill(colors::BG_SURFACE)
                    .inner_margin(Margin::symmetric(24.0, 12.0)),
            )
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(r.min.x - 24.0, r.min.y - 12.0),
                        Pos2::new(r.max.x + 24.0, r.min.y - 12.0),
                    ],
                    Stroke::new(1.0_f32, colors::LINE),
                );
                ui.horizontal(|ui| {
                    if secondary_button(ui, "取消並返回 Menu", 32.0, true).clicked() {
                        self.screen = AppScreen::Menu;
                        self.error_message = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(next) = self.wizard_step.next() {
                            if primary_button(ui, "下一步 →", 32.0, true).clicked() {
                                self.wizard_step = next;
                            }
                        } else if primary_button(ui, "完成並進入 Workspace", 32.0, true).clicked()
                        {
                            self.finish_wizard();
                        }
                        if let Some(prev) = self.wizard_step.prev() {
                            if secondary_button(ui, "← 上一步", 32.0, true).clicked() {
                                self.wizard_step = prev;
                            }
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::none().fill(colors::BG_MAT))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        let card_w = avail_w.min(760.0) - 48.0;
                        let side_pad = ((avail_w - card_w) * 0.5).max(24.0);

                        let w = card_w.max(320.0);
                        Frame::none()
                            .inner_margin(Margin {
                                left: side_pad,
                                right: side_pad,
                                top: 32.0,
                                bottom: 32.0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(w);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("NEW PROJECT WIZARD")
                                            .font(FontId::monospace(11.0))
                                            .color(colors::TXT_MUTED),
                                    );
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new("新增證書專案精靈")
                                            .font(FontId::proportional(22.0))
                                            .color(colors::INK)
                                            .strong(),
                                    );
                                    ui.add_space(14.0);

                                    // Minimal stepper bar.
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for (idx, step) in WizardStep::ALL.iter().enumerate() {
                                            let is_current = *step == self.wizard_step;
                                            if filter_chip(ui, step.title(), is_current).clicked() {
                                                self.wizard_step = *step;
                                            }
                                            if idx + 1 < WizardStep::ALL.len() {
                                                ui.label(
                                                    RichText::new("→")
                                                        .font(FontId::monospace(11.0))
                                                        .color(colors::TXT_MUTED),
                                                );
                                            }
                                        }
                                    });
                                    ui.add_space(18.0);

                                    if let Some(err) = self.error_message.clone() {
                                        draw_error_banner(ui, &err);
                                        ui.add_space(12.0);
                                    }

                                    Frame::none()
                                        .fill(colors::BG_SURFACE)
                                        .stroke(Stroke::new(1.0_f32, colors::LINE))
                                        .rounding(Rounding::same(RADIUS_CARD))
                                        .inner_margin(Margin::same(24.0))
                                        .show(ui, |ui| {
                                            ui.set_min_width(card_w.max(320.0) - 48.0);
                                            match self.wizard_step {
                                                WizardStep::Details => self.draw_wizard_details(ui),
                                                WizardStep::Background => {
                                                    self.draw_wizard_background(ctx, ui)
                                                }
                                                WizardStep::Participants => {
                                                    self.draw_wizard_participants(ui)
                                                }
                                                WizardStep::Output => self.draw_wizard_output(ui),
                                            }
                                        });
                                    ui.add_space(32.0);
                                });
                            });
                    });
            });
    }

    fn draw_wizard_details(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("步驟 1：基本資料")
                .font(FontId::proportional(15.0))
                .color(colors::INK)
                .strong(),
        );
        ui.label(
            RichText::new("活動名稱會作為預設輸出檔名，方便日後管理不同場次。")
                .font(FontId::proportional(12.0))
                .color(colors::TXT_MUTED),
        );
        ui.add_space(14.0);

        field_label(ui, "專案名稱");
        ui.add(
            egui::TextEdit::singleline(&mut self.wizard_project.project_name)
                .desired_width(420.0)
                .margin(Margin::symmetric(10.0, 6.0))
                .hint_text("例如：2027 春季年會證書"),
        );
        ui.add_space(8.0);

        field_label(ui, "活動名稱（Event Name）");
        ui.add(
            egui::TextEdit::singleline(&mut self.wizard_project.event_name)
                .desired_width(420.0)
                .margin(Margin::symmetric(10.0, 6.0))
                .hint_text("例如：2027 年度數位轉型研討會"),
        );
        ui.label(
            RichText::new(format!(
                "預計輸出檔名：{}",
                self.wizard_project.suggested_output_filename()
            ))
            .font(FontId::monospace(11.0))
            .color(colors::TXT_MUTED),
        );
        ui.add_space(14.0);

        field_label(ui, "版型預設（可選）");
        let templates = self.templates.clone();
        ui.horizontal_wrapped(|ui| {
            for tpl in templates {
                let selected = self
                    .wizard_project
                    .template_preset_id
                    .as_deref()
                    .is_some_and(|id| id == tpl.id);
                if filter_chip(ui, tpl.name, selected).clicked() {
                    self.wizard_project.apply_template(&tpl);
                }
            }
        });
    }

    fn draw_wizard_background(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("步驟 2：證書底圖")
                .font(FontId::proportional(15.0))
                .color(colors::INK)
                .strong(),
        );
        ui.label(
            RichText::new("支援 PNG、JPG、BMP、WEBP。若暫無底圖，也可先點下一步稍後再選。")
                .font(FontId::proportional(12.0))
                .color(colors::TXT_MUTED),
        );
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            if primary_button(ui, "選擇證書底圖...", 30.0, true).clicked() {
                if let Some(path) = FileDialog::new()
                    .add_filter("圖片檔案", &["png", "jpg", "jpeg", "bmp", "webp"])
                    .pick_file()
                {
                    self.load_wizard_background(ctx, &path);
                }
            }
            if self.wizard_project.template_path.is_some()
                && secondary_button(ui, "清除", 30.0, true).clicked()
            {
                self.wizard_project.template_path = None;
                self.wizard_bg_texture = None;
                self.wizard_bg_size = None;
            }
        });

        let path_text = self
            .wizard_project
            .template_path
            .as_deref()
            .unwrap_or("尚未選擇底圖");
        ui.label(
            RichText::new(path_text)
                .font(FontId::monospace(10.5))
                .color(colors::TXT_MUTED),
        );

        if let Some((w, h)) = self.wizard_bg_size {
            ui.label(
                RichText::new(format!("尺寸：{w} × {h} px"))
                    .font(FontId::monospace(10.5))
                    .color(colors::TXT_SECONDARY),
            );
        }

        ui.add_space(10.0);
        if let Some(tex) = self.wizard_bg_texture.as_ref() {
            let max_w = 560.0_f32;
            let max_h = 320.0_f32;
            let ts = tex.size_vec2();
            let scale = (max_w / ts.x).min(max_h / ts.y).min(1.0);
            ui.image((tex.id(), ts * scale));
        }
    }

    fn draw_wizard_participants(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("步驟 3：匯入參與者名單")
                .font(FontId::proportional(15.0))
                .color(colors::INK)
                .strong(),
        );
        ui.label(
            RichText::new("直接從 Excel 複製姓名欄位貼上（每行一位），或匯入 .xlsx 活頁簿。")
                .font(FontId::proportional(12.0))
                .color(colors::TXT_MUTED),
        );
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            if primary_button(ui, "匯入 Excel (.xlsx)...", 30.0, true).clicked() {
                if let Some(path) = FileDialog::new()
                    .add_filter("Excel 活頁簿", &["xlsx"])
                    .pick_file()
                {
                    match Self::import_xlsx_into(&mut self.wizard_project.participants_text, &path)
                    {
                        Ok(count) => {
                            self.error_message = None;
                            self.show_toast(format!("已匯入 {count} 筆名單"));
                        }
                        Err(err) => {
                            self.error_message = Some(format!("讀取 Excel 失敗：{err}"));
                        }
                    }
                }
            }
            if secondary_button(ui, "清空名單", 30.0, true).clicked() {
                self.wizard_project.participants_text.clear();
            }
        });
        ui.add_space(8.0);

        ui.add(
            egui::TextEdit::multiline(&mut self.wizard_project.participants_text)
                .desired_rows(9)
                .desired_width(f32::INFINITY)
                .font(FontId::monospace(12.0))
                .hint_text("陳曉明\n林雅琪\nAlex Lin"),
        );

        let count = parse_participant_lines(&self.wizard_project.participants_text).len();
        ui.label(
            RichText::new(format!("目前共 {count} 筆有效姓名"))
                .font(FontId::monospace(11.0))
                .color(colors::INK),
        );
    }

    fn draw_wizard_output(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("步驟 4：字型與輸出設定")
                .font(FontId::proportional(15.0))
                .color(colors::INK)
                .strong(),
        );
        ui.label(
            RichText::new("確認後即可進入工作區拖曳調整姓名位置並匯出。")
                .font(FontId::proportional(12.0))
                .color(colors::TXT_MUTED),
        );
        ui.add_space(14.0);

        field_label(ui, "姓名字型");
        ui.horizontal(|ui| {
            if secondary_button(ui, "選擇字型檔（.ttf / .otf / .ttc）...", 30.0, true).clicked()
            {
                if let Some(path) = FileDialog::new()
                    .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                    .pick_file()
                {
                    self.wizard_project.font_path = path.to_string_lossy().to_string();
                }
            }
            badge_label(ui, &truncate_chars(&self.wizard_project.font_path, 34));
        });
        ui.add_space(10.0);

        field_label(ui, "輸出格式");
        ui.horizontal(|ui| {
            let pdf = self.wizard_project.output_mode == OutputMode::Pdf;
            if filter_chip(ui, OutputMode::Pdf.label_zh(), pdf).clicked() {
                self.wizard_project.output_mode = OutputMode::Pdf;
            }
            if filter_chip(ui, OutputMode::Zip.label_zh(), !pdf).clicked() {
                self.wizard_project.output_mode = OutputMode::Zip;
            }
        });
        ui.add_space(10.0);

        field_label(ui, "輸出資料夾");
        ui.horizontal(|ui| {
            if secondary_button(ui, "選擇輸出資料夾...", 30.0, true).clicked() {
                if let Some(dir) = FileDialog::new().pick_folder() {
                    self.wizard_project.output_dir = Some(dir.to_string_lossy().to_string());
                }
            }
            ui.label(
                RichText::new(
                    self.wizard_project
                        .output_dir
                        .as_deref()
                        .unwrap_or("預設：程式旁的 output 資料夾"),
                )
                .font(FontId::monospace(10.5))
                .color(colors::TXT_MUTED),
            );
        });
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            studio_switch(ui, &mut self.wizard_save_on_finish);
            ui.label(
                RichText::new("完成後立即另存專案檔（.certproj），方便下次重新開啟")
                    .font(FontId::proportional(12.0))
                    .color(colors::INK),
            );
        });
    }

    // -------------------------------------------------------------------------
    // Modals & Toasts (matching HTML prototype)
    // -------------------------------------------------------------------------
    fn draw_modals(&mut self, ctx: &egui::Context) {
        if self.show_batch_modal {
            self.draw_batch_import_modal(ctx);
        }
        if self.show_reset_modal {
            self.draw_reset_confirm_modal(ctx);
        }
    }

    fn draw_batch_import_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("batch_modal_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, Rounding::ZERO, colors::SCRIM);

                let modal_w = 460.0_f32.min(screen.width() - 32.0);
                let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, 316.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(modal_rect), |ui| {
                    Frame::none()
                        .fill(colors::BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, colors::LINE))
                        .rounding(Rounding::same(RADIUS_CARD))
                        .inner_margin(Margin::ZERO)
                        .show(ui, |ui| {
                            // Header
                            Frame::none()
                                .inner_margin(Margin::symmetric(20.0, 14.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("匯入 Excel / 批次貼上")
                                                .font(FontId::proportional(13.0))
                                                .color(colors::INK)
                                                .strong(),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let close = ui.add(
                                                    egui::Button::new(
                                                        RichText::new("×")
                                                            .font(FontId::proportional(18.0))
                                                            .color(colors::TXT_MUTED),
                                                    )
                                                    .frame(false),
                                                );
                                                if close.clicked() {
                                                    self.show_batch_modal = false;
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.separator();

                            // Body
                            Frame::none()
                                .inner_margin(Margin::symmetric(20.0, 16.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("每行一筆姓名（可直接從 Excel 貼上）")
                                                .font(FontId::proportional(12.0))
                                                .color(colors::TXT_SECONDARY),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if secondary_button(ui, "讀取 .xlsx...", 26.0, true)
                                                    .clicked()
                                                {
                                                    if let Some(path) = FileDialog::new()
                                                        .add_filter("Excel 活頁簿", &["xlsx"])
                                                        .pick_file()
                                                    {
                                                        match Self::import_xlsx_into(
                                                            &mut self.batch_paste_buffer,
                                                            &path,
                                                        ) {
                                                            Ok(n) => {
                                                                self.show_toast(format!(
                                                                    "已讀取 Excel 共 {n} 筆"
                                                                ));
                                                            }
                                                            Err(err) => {
                                                                self.error_message = Some(format!(
                                                                    "讀取 Excel 失敗：{err}"
                                                                ));
                                                            }
                                                        }
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.batch_paste_buffer)
                                            .desired_rows(7)
                                            .desired_width(f32::INFINITY)
                                            .font(FontId::monospace(12.0))
                                            .hint_text("王大明\n李小美\nAlex Lin"),
                                    );
                                });

                            // Footer
                            Frame::none()
                                .fill(colors::BG_SUBTLE)
                                .inner_margin(Margin::symmetric(20.0, 12.0))
                                .show(ui, |ui| {
                                    let r = ui.max_rect();
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(r.min.x - 20.0, r.min.y - 12.0),
                                            Pos2::new(r.max.x + 20.0, r.min.y - 12.0),
                                        ],
                                        Stroke::new(1.0_f32, colors::LINE),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if primary_button(ui, "批次加入", 30.0, true).clicked()
                                        {
                                            let incoming =
                                                parse_participant_lines(&self.batch_paste_buffer);
                                            if !incoming.is_empty() {
                                                let count = incoming.len();
                                                let mut merged = self.recipients();
                                                merged.extend(incoming);
                                                self.set_recipients(&merged);
                                                self.active_recipient_idx =
                                                    merged.len().saturating_sub(1);
                                                self.batch_paste_buffer.clear();
                                                self.show_toast(format!("已匯入 {count} 筆收件人"));
                                            }
                                            self.show_batch_modal = false;
                                        }
                                        if secondary_button(ui, "取代現有名單", 30.0, true)
                                            .clicked()
                                        {
                                            let incoming =
                                                parse_participant_lines(&self.batch_paste_buffer);
                                            if !incoming.is_empty() {
                                                let count = incoming.len();
                                                self.set_recipients(&incoming);
                                                self.active_recipient_idx = 0;
                                                self.batch_paste_buffer.clear();
                                                self.show_toast(format!(
                                                    "已取代為 {count} 筆收件人"
                                                ));
                                            }
                                            self.show_batch_modal = false;
                                        }
                                        if secondary_button(ui, "取消", 30.0, true).clicked() {
                                            self.show_batch_modal = false;
                                        }
                                    });
                                });
                        });
                });
            });
    }

    fn draw_reset_confirm_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("reset_modal_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, Rounding::ZERO, colors::SCRIM);

                let modal_w = 400.0_f32.min(screen.width() - 32.0);
                let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, 152.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(modal_rect), |ui| {
                    Frame::none()
                        .fill(colors::BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, colors::LINE))
                        .rounding(Rounding::same(RADIUS_CARD))
                        .inner_margin(Margin::ZERO)
                        .show(ui, |ui| {
                            Frame::none()
                                .inner_margin(Margin::symmetric(20.0, 18.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("確定要重置所有工作室設定？")
                                            .font(FontId::proportional(14.0))
                                            .color(colors::INK)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "此操作會將 config.json 的偏好設定還原至初始預設值。",
                                        )
                                        .font(FontId::proportional(12.0))
                                        .color(colors::TXT_SECONDARY),
                                    );
                                });
                            Frame::none()
                                .fill(colors::BG_SUBTLE)
                                .inner_margin(Margin::symmetric(20.0, 12.0))
                                .show(ui, |ui| {
                                    let r = ui.max_rect();
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(r.min.x - 20.0, r.min.y - 12.0),
                                            Pos2::new(r.max.x + 20.0, r.min.y - 12.0),
                                        ],
                                        Stroke::new(1.0_f32, colors::LINE),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if primary_button(ui, "確認重置", 30.0, true).clicked()
                                        {
                                            let recent = self.config.recent_projects.clone();
                                            self.config = AppConfig {
                                                recent_projects: recent,
                                                ..AppConfig::default()
                                            };
                                            let _ = self.config.save();
                                            self.settings_dirty = false;
                                            self.show_reset_modal = false;
                                            self.show_toast("已重置工作室設定");
                                        }
                                        if secondary_button(ui, "取消", 30.0, true).clicked() {
                                            self.show_reset_modal = false;
                                        }
                                    });
                                });
                        });
                });
            });
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some((msg, created_at)) = self.toast.clone() else {
            return;
        };
        let elapsed = created_at.elapsed();
        let lifetime = Duration::from_millis(2400);
        if elapsed >= lifetime {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(120));

        egui::Area::new(egui::Id::new("studio_toast"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-20.0, -20.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(colors::INK)
                    .stroke(Stroke::new(1.0_f32, colors::INK_HOVER))
                    .rounding(Rounding::same(RADIUS_CONTROL))
                    .inner_margin(Margin::symmetric(14.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(msg)
                                .font(FontId::proportional(12.0))
                                .color(Color32::WHITE),
                        );
                    });
            });
    }
}

impl eframe::App for CertGenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export(ctx);
        self.show_top_bar(ctx);

        match self.screen {
            AppScreen::Menu => self.show_menu(ctx),
            AppScreen::Workspace => self.show_workspace(ctx),
            AppScreen::Settings => self.show_settings(ctx),
            AppScreen::NewProjectWizard => self.show_wizard(ctx),
        }

        self.draw_modals(ctx);
        self.draw_toast(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.config.save();
    }
}

// -----------------------------------------------------------------------------
// Compact UI Helper Builders
// -----------------------------------------------------------------------------

fn inspector_section(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    Frame::none()
        .inner_margin(Margin::symmetric(16.0, 14.0))
        .show(ui, |ui| {
            ui.set_width(RIGHT_INSPECTOR_WIDTH - 32.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(
                RichText::new(title)
                    .font(FontId::proportional(11.0))
                    .color(colors::TXT_MUTED),
            );
            ui.add_space(2.0);
            add_contents(ui);
        });
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [Pos2::new(r.min.x, r.min.y), Pos2::new(r.max.x, r.min.y)],
        Stroke::new(1.0_f32, colors::LINE),
    );
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text)
            .font(FontId::proportional(11.0))
            .color(colors::TXT_SECONDARY),
    );
}

fn switch_row(ui: &mut egui::Ui, label: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(FontId::proportional(12.0))
                .color(colors::INK),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if studio_switch(ui, value).changed() {
                changed = true;
            }
        });
    });
    changed
}

fn tone_button(
    ui: &mut egui::Ui,
    label: &str,
    bg: Color32,
    active: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let border = if active {
        colors::INK
    } else if resp.hovered() {
        colors::LINE_STRONG
    } else {
        colors::LINE
    };
    let fg = if active {
        colors::INK
    } else {
        colors::TXT_SECONDARY
    };
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn filter_chip_sized(ui: &mut egui::Ui, label: &str, active: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let (bg, border, fg) = if active {
        (colors::INK, colors::INK, Color32::WHITE)
    } else if resp.hovered() {
        (colors::BG_SURFACE, colors::LINE_STRONG, colors::INK)
    } else {
        (colors::BG_SURFACE, colors::LINE, colors::TXT_SECONDARY)
    };
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.5),
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn settings_section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .font(FontId::proportional(13.0))
            .color(colors::INK)
            .strong(),
    );
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [Pos2::new(r.min.x, r.min.y), Pos2::new(r.max.x, r.min.y)],
        Stroke::new(1.0_f32, colors::LINE),
    );
}

fn settings_row(
    ui: &mut egui::Ui,
    title: &str,
    desc: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    Frame::none()
        .inner_margin(Margin::symmetric(0.0, 14.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(FontId::proportional(13.0))
                            .color(colors::INK),
                    );
                    ui.label(
                        RichText::new(desc)
                            .font(FontId::proportional(11.5))
                            .color(colors::TXT_MUTED),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    add_control(ui);
                });
            });
        });
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [Pos2::new(r.min.x, r.min.y), Pos2::new(r.max.x, r.min.y)],
        Stroke::new(1.0_f32, colors::LINE),
    );
}

fn badge_label(ui: &mut egui::Ui, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(10.5), colors::INK);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 16.0, 26.0), Sense::hover());
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        colors::BG_SUBTLE,
        Stroke::new(1.0_f32, colors::LINE),
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, colors::INK);
}

fn draw_error_banner(ui: &mut egui::Ui, message: &str) {
    Frame::none()
        .fill(colors::ERROR_BG)
        .stroke(Stroke::new(1.0_f32, colors::ERROR_BORDER))
        .rounding(Rounding::same(RADIUS_CONTROL))
        .inner_margin(Margin::symmetric(10.0, 7.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("錯誤：{message}"))
                    .font(FontId::proportional(11.5))
                    .color(colors::BORDEAUX),
            );
        });
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

/// Loads a CJK font into `egui` at startup so Traditional Chinese UI text never renders as tofu (`□□□`).
/// Keeps `egui`'s default monospace font first for crisp tabular ASCII/numeric metadata, with CJK as fallback.
fn setup_cjk_ui_fonts(ctx: &egui::Context, preferred_font_path: &str) {
    let mut candidates = Vec::new();
    if !preferred_font_path.trim().is_empty() {
        candidates.push(PathBuf::from(preferred_font_path));
    }
    candidates.extend(candidate_ui_font_paths());

    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            if FontVec::try_from_vec_and_index(bytes.clone(), 0).is_err() {
                continue;
            }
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
