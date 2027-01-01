use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use ab_glyph::{FontArc, FontVec};
use anyhow::Result;
use egui::{
    Color32, ColorImage, FontData, FontDefinitions, FontFamily, Frame, Margin, Pos2, Rect,
    Rounding, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use image::RgbaImage;
use rfd::FileDialog;

use crate::config::{candidate_ui_font_paths, portable_root_dir, AppConfig, OutputMode};
use crate::io::{parse_participant_lines, read_participants_from_xlsx};
use crate::project::{builtin_templates, ProjectFile, ProjectTemplate, PROJECT_FILE_EXT};
use crate::renderer::{draw_centered_name, export_pdf, export_zip, load_font_arc, RenderOptions};

/// Active top-level screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    Launcher,
    Templates,
    NewProjectWizard,
    Editor,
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
}

impl CertGenApp {
    /// Initializes the app, loads `config.json`, configures CJK UI fonts, and opens on the Launcher menu.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppConfig::load();
        setup_cjk_ui_fonts(&cc.egui_ctx, &config.font_path);

        let default_project = ProjectFile::from_config_defaults(&config);
        let mut app = Self {
            config,
            screen: AppScreen::Launcher,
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
            status_message: "歡迎使用 cert-gen，請選擇新增專案、開啟專案或從範本開始。".to_string(),
            error_message: None,
            last_output_path: None,
            export_rx: None,
            export_progress: None,
        };

        // Preload default render font silently so wizard & editor are ready immediately.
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

        // Allow opening a .certproj file directly via command-line argument (both Windows & macOS).
        if let Some(arg_path) = std::env::args_os().nth(1).map(PathBuf::from) {
            if arg_path.is_file() {
                app.open_project_path(&arg_path);
            }
        }

        app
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
                self.screen = AppScreen::Editor;
            }
            Err(err) => {
                self.error_message = Some(format!("開啟專案失敗：{err}"));
            }
        }
    }

    fn apply_active_project(&mut self, project: ProjectFile, project_path: Option<PathBuf>) {
        self.project = project;
        self.current_project_path = project_path;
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
                "找不到原本的證書底圖（此專案檔來自其他作業系統），請點選左側「選擇底圖圖片...」重新指定。"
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
        self.screen = AppScreen::Editor;
        self.status_message = "專案建立完成！可在右側預覽圖直接拖曳調整姓名位置。".to_string();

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
        parse_participant_lines(&self.project.participants_text)
            .into_iter()
            .next()
            .unwrap_or_else(|| "王小明".to_string())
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
            self.error_message = Some("請先選擇證書底圖。".to_string());
            return;
        };
        let Some(font) = self.loaded_font.clone() else {
            self.error_message = Some("請先選擇可用的字型檔案（.ttf / .otf / .ttc）。".to_string());
            return;
        };

        let names = parse_participant_lines(&self.project.participants_text);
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

        let mode = self.project.output_mode;
        let out_path = out_dir.join(self.project.suggested_output_filename());

        let opts = self.render_options();
        let dpi = self.project.dpi;
        let total = names.len();
        let (tx, rx) = mpsc::channel();

        self.export_rx = Some(rx);
        self.export_progress = Some((0, total));
        self.error_message = None;
        self.status_message = format!("正在批次產生證書（0 / {total}）...");

        // Persist style defaults to config.json for future projects.
        self.config.font_path = self.project.font_path.clone();
        self.config.output_dir = self.project.output_dir.clone();
        self.config.output_mode = self.project.output_mode;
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

    // -------------------------------------------------------------------------
    // Screen: Launcher / Templates
    // -------------------------------------------------------------------------
    fn show_launcher_or_templates(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("launcher_sidebar")
            .resizable(false)
            .exact_width(220.0)
            .show(ctx, |ui| {
                ui.add_space(16.0);
                ui.heading("cert-gen");
                ui.small("證書批次產生器");
                ui.add_space(20.0);

                if ui
                    .selectable_label(self.screen == AppScreen::Launcher, "🏠  開始")
                    .clicked()
                {
                    self.screen = AppScreen::Launcher;
                }
                if ui
                    .selectable_label(self.screen == AppScreen::Templates, "🎨  範本庫")
                    .clicked()
                {
                    self.screen = AppScreen::Templates;
                }

                ui.add_space(16.0);
                ui.separator();
                ui.add_space(8.0);
                if ui.button("➕  新增專案").clicked() {
                    self.start_wizard(None);
                }
                if ui.button("📂  開啟專案...").clicked() {
                    self.open_project_dialog();
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(8.0);
                    ui.small(format!("版本 v{}", env!("CARGO_PKG_VERSION")));
                    ui.small("免安裝可攜版 · 離線可用");
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(12.0);
                if let Some(ref err) = self.error_message {
                    ui.colored_label(Color32::from_rgb(200, 45, 45), format!("錯誤：{err}"));
                    ui.add_space(8.0);
                }

                match self.screen {
                    AppScreen::Launcher => self.draw_launcher_home(ui),
                    AppScreen::Templates => self.draw_templates_gallery(ui),
                    _ => {}
                }
            });
        });
    }

    fn draw_launcher_home(&mut self, ui: &mut egui::Ui) {
        ui.heading("歡迎使用 cert-gen");
        ui.label("快速建立新的證書專案、開啟既有專案檔，或直接套用內建版型範本。");
        ui.add_space(18.0);

        ui.horizontal_wrapped(|ui| {
            if action_card(
                ui,
                "新增專案",
                "逐步精靈引導設定\n活動名稱、底圖、名單與輸出",
                Color32::from_rgb(30, 102, 198),
            ) {
                self.start_wizard(None);
            }
            ui.add_space(12.0);
            if action_card(
                ui,
                "開啟專案",
                "載入先前儲存的\n.certproj 專案檔案",
                Color32::from_rgb(48, 128, 86),
            ) {
                self.open_project_dialog();
            }
            ui.add_space(12.0);
            if action_card(
                ui,
                "瀏覽範本",
                "從內建證書版型開始\n快速套用標準排版與字色",
                Color32::from_rgb(122, 82, 168),
            ) {
                self.screen = AppScreen::Templates;
            }
        });

        ui.add_space(28.0);
        ui.separator();
        ui.add_space(12.0);
        ui.strong("最近開啟的專案");
        ui.add_space(8.0);

        if self.config.recent_projects.is_empty() {
            ui.label("尚無最近開啟的專案。點擊上方「新增專案」即可開始建立！");
            return;
        }

        let recent_list = self.config.recent_projects.clone();
        let mut to_open: Option<PathBuf> = None;
        let mut to_remove: Option<String> = None;

        for path_str in recent_list {
            let path = PathBuf::from(&path_str);
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path_str);
            let exists = path.exists();

            Frame::none()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(Stroke::new(
                    1.0_f32,
                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                ))
                .rounding(Rounding::same(6.0))
                .inner_margin(Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            let title = if exists {
                                file_name.to_string()
                            } else {
                                format!("{file_name}（找不到檔案）")
                            };
                            if ui.link(title).clicked() {
                                to_open = Some(path.clone());
                            }
                            ui.small(&path_str);
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("移除").clicked() {
                                to_remove = Some(path_str.clone());
                            }
                            if ui.add_enabled(exists, egui::Button::new("開啟")).clicked() {
                                to_open = Some(path.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if let Some(p) = to_open {
            self.open_project_path(&p);
        }
        if let Some(rem) = to_remove {
            self.config.remove_recent_project(&rem);
            let _ = self.config.save();
        }
    }

    fn draw_templates_gallery(&mut self, ui: &mut egui::Ui) {
        ui.heading("選擇證書版型範本");
        ui.label(
            "選好範本後，精靈會自動套用預設姓名位置、字體大小與建議配色，並引導你匯入底圖與名單。",
        );
        ui.add_space(16.0);

        let templates = self.templates.clone();
        let mut chosen: Option<ProjectTemplate> = None;

        ui.horizontal_wrapped(|ui| {
            for tpl in templates {
                let swatch =
                    Color32::from_rgb(tpl.text_color[0], tpl.text_color[1], tpl.text_color[2]);
                Frame::none()
                    .fill(ui.visuals().extreme_bg_color)
                    .stroke(Stroke::new(
                        1.0_f32,
                        ui.visuals().widgets.noninteractive.bg_stroke.color,
                    ))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.horizontal(|ui| {
                            ui.strong(tpl.name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                    ui.painter().rect_filled(rect, 3.0, swatch);
                                    ui.small(tpl.subtitle);
                                },
                            );
                        });
                        ui.add_space(6.0);
                        ui.label(tpl.description);
                        ui.add_space(8.0);
                        ui.small(format!(
                            "預設輸出：{} · 位置 ({:.0}%, {:.0}%)",
                            tpl.output_mode.label_zh(),
                            tpl.pos_x_ratio * 100.0,
                            tpl.pos_y_ratio * 100.0
                        ));
                        ui.add_space(10.0);
                        if ui.button("使用此範本開始精靈").clicked() {
                            chosen = Some(tpl);
                        }
                    });
                ui.add_space(10.0);
            }
        });

        if let Some(tpl) = chosen {
            self.start_wizard(Some(tpl));
        }
    }

    // -------------------------------------------------------------------------
    // Screen: New Project Wizard
    // -------------------------------------------------------------------------
    fn show_wizard(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("wizard_header")
            .frame(Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(20.0, 14.0)))
            .show(ctx, |ui| {
                ui.heading("新增證書專案精靈");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for (idx, step) in WizardStep::ALL.iter().enumerate() {
                        let is_current = *step == self.wizard_step;
                        let is_done = (*step as usize) < (self.wizard_step as usize);
                        let color = if is_current {
                            Color32::from_rgb(30, 102, 198)
                        } else if is_done {
                            Color32::from_rgb(48, 128, 86)
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        let label = egui::RichText::new(step.title()).color(color).strong();
                        if ui.selectable_label(is_current, label).clicked() {
                            self.wizard_step = *step;
                        }
                        if idx + 1 < WizardStep::ALL.len() {
                            ui.label("→");
                        }
                    }
                });
            });

        egui::TopBottomPanel::bottom("wizard_footer")
            .frame(Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(20.0, 12.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("取消並返回主畫面").clicked() {
                        self.screen = AppScreen::Launcher;
                        self.error_message = None;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(next) = self.wizard_step.next() {
                            if ui.button("下一步 →").clicked() {
                                self.wizard_step = next;
                            }
                        } else if ui.button("完成並進入編輯器").clicked() {
                            self.finish_wizard();
                        }

                        if let Some(prev) = self.wizard_step.prev() {
                            if ui.button("← 上一步").clicked() {
                                self.wizard_step = prev;
                            }
                        }
                    });
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(12.0);
                if let Some(ref err) = self.error_message {
                    ui.colored_label(Color32::from_rgb(200, 45, 45), format!("錯誤：{err}"));
                    ui.add_space(8.0);
                }

                match self.wizard_step {
                    WizardStep::Details => self.draw_wizard_step_details(ui),
                    WizardStep::Background => self.draw_wizard_step_background(ctx, ui),
                    WizardStep::Participants => self.draw_wizard_step_participants(ui),
                    WizardStep::Output => self.draw_wizard_step_output(ui),
                }
            });
        });
    }

    fn draw_wizard_step_details(&mut self, ui: &mut egui::Ui) {
        ui.heading("步驟 1：輸入專案與活動名稱");
        ui.label("活動名稱會作為預設輸出檔名，方便日後管理不同場次的證書。");
        ui.add_space(14.0);

        ui.label("專案名稱：");
        ui.add(
            egui::TextEdit::singleline(&mut self.wizard_project.project_name)
                .desired_width(420.0)
                .hint_text("例如：2027 春季年會證書"),
        );
        ui.add_space(10.0);

        ui.label("活動名稱（Event Name）：");
        ui.add(
            egui::TextEdit::singleline(&mut self.wizard_project.event_name)
                .desired_width(420.0)
                .hint_text("例如：2027 年度數位轉型研討會"),
        );
        ui.small(format!(
            "預計輸出檔名：{}",
            self.wizard_project.suggested_output_filename()
        ));
        ui.add_space(16.0);

        ui.strong("版型預設（可選）：");
        ui.add_space(6.0);
        let templates = self.templates.clone();
        ui.horizontal_wrapped(|ui| {
            for tpl in templates {
                let selected = self
                    .wizard_project
                    .template_preset_id
                    .as_deref()
                    .is_some_and(|id| id == tpl.id);
                if ui.selectable_label(selected, tpl.name).clicked() {
                    self.wizard_project.apply_template(&tpl);
                }
            }
        });
    }

    fn draw_wizard_step_background(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.heading("步驟 2：選擇證書底圖");
        ui.label("支援 PNG、JPG、BMP、WEBP 格式。若暫時沒有底圖，也可先點「下一步」稍後再選。");
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            if ui.button("選擇證書底圖...").clicked() {
                if let Some(path) = FileDialog::new()
                    .add_filter("圖片檔案", &["png", "jpg", "jpeg", "bmp", "webp"])
                    .pick_file()
                {
                    self.load_wizard_background(ctx, &path);
                }
            }
            if self.wizard_project.template_path.is_some() && ui.button("清除").clicked() {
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
        ui.small(path_text);

        if let Some((w, h)) = self.wizard_bg_size {
            ui.small(format!("底圖尺寸：{w} × {h} px"));
        }

        ui.add_space(12.0);
        if let Some(tex) = self.wizard_bg_texture.as_ref() {
            let max_w = 560.0_f32;
            let max_h = 340.0_f32;
            let ts = tex.size_vec2();
            let scale = (max_w / ts.x).min(max_h / ts.y).min(1.0);
            ui.image((tex.id(), ts * scale));
        }
    }

    fn draw_wizard_step_participants(&mut self, ui: &mut egui::Ui) {
        ui.heading("步驟 3：匯入參與者名單");
        ui.label("可直接從 Excel 複製姓名欄位並貼上（每行一位），或直接匯入 .xlsx 檔案。");
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            if ui.button("匯入 Excel (.xlsx)...").clicked() {
                if let Some(path) = FileDialog::new()
                    .add_filter("Excel 活頁簿", &["xlsx"])
                    .pick_file()
                {
                    match Self::import_xlsx_into(&mut self.wizard_project.participants_text, &path)
                    {
                        Ok(count) => {
                            self.error_message = None;
                            self.status_message = format!("已匯入 {count} 筆名單。");
                        }
                        Err(err) => {
                            self.error_message = Some(format!("讀取 Excel 失敗：{err}"));
                        }
                    }
                }
            }
            if ui.button("清空名單").clicked() {
                self.wizard_project.participants_text.clear();
            }
        });
        ui.add_space(6.0);

        ui.add(
            egui::TextEdit::multiline(&mut self.wizard_project.participants_text)
                .desired_rows(10)
                .desired_width(520.0)
                .hint_text("王小明\n陳大文\nAlex Lin"),
        );

        let count = parse_participant_lines(&self.wizard_project.participants_text).len();
        ui.strong(format!("目前共 {count} 筆有效姓名"));
    }

    fn draw_wizard_step_output(&mut self, ui: &mut egui::Ui) {
        ui.heading("步驟 4：字型與輸出設定");
        ui.label("確認字型與輸出格式後，即可進入編輯器拖曳微調姓名位置。");
        ui.add_space(14.0);

        ui.strong("姓名字型");
        if ui.button("選擇字型檔（.ttf / .otf / .ttc）...").clicked() {
            if let Some(path) = FileDialog::new()
                .add_filter("字型檔案", &["ttf", "otf", "ttc"])
                .pick_file()
            {
                self.wizard_project.font_path = path.to_string_lossy().to_string();
            }
        }
        ui.small(&self.wizard_project.font_path);
        ui.add_space(12.0);

        ui.strong("輸出格式");
        ui.radio_value(
            &mut self.wizard_project.output_mode,
            OutputMode::Pdf,
            OutputMode::Pdf.label_zh(),
        );
        ui.radio_value(
            &mut self.wizard_project.output_mode,
            OutputMode::Zip,
            OutputMode::Zip.label_zh(),
        );
        ui.add_space(12.0);

        ui.strong("輸出資料夾");
        if ui.button("選擇輸出資料夾...").clicked() {
            if let Some(dir) = FileDialog::new().pick_folder() {
                self.wizard_project.output_dir = Some(dir.to_string_lossy().to_string());
            }
        }
        ui.small(
            self.wizard_project
                .output_dir
                .as_deref()
                .unwrap_or("預設：程式旁的 output 資料夾"),
        );
        ui.add_space(14.0);

        ui.checkbox(
            &mut self.wizard_save_on_finish,
            "完成後立即選擇位置儲存專案檔（.certproj），方便下次重新開啟",
        );

        ui.add_space(14.0);
        Frame::none()
            .fill(ui.visuals().extreme_bg_color)
            .stroke(Stroke::new(
                1.0_f32,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .rounding(Rounding::same(6.0))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.strong("專案摘要");
                let count = parse_participant_lines(&self.wizard_project.participants_text).len();
                ui.label(format!("專案名稱：{}", self.wizard_project.project_name));
                ui.label(format!(
                    "活動名稱：{}",
                    if self.wizard_project.event_name.trim().is_empty() {
                        "（未設定）"
                    } else {
                        self.wizard_project.event_name.trim()
                    }
                ));
                ui.label(format!(
                    "證書底圖：{}",
                    self.wizard_project
                        .template_path
                        .as_deref()
                        .unwrap_or("（稍後於編輯器選擇）")
                ));
                ui.label(format!("名單人數：{count} 人"));
                ui.label(format!(
                    "輸出檔案：{}",
                    self.wizard_project.suggested_output_filename()
                ));
            });
    }

    // -------------------------------------------------------------------------
    // Screen: Editor
    // -------------------------------------------------------------------------
    fn show_editor(&mut self, ctx: &egui::Context) {
        self.poll_export(ctx);

        if self.preview_dirty {
            self.rebuild_preview_texture(ctx);
        }

        // Top project toolbar
        egui::TopBottomPanel::top("editor_toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("← 主畫面").clicked() {
                    self.screen = AppScreen::Launcher;
                }
                ui.separator();
                ui.strong(&self.project.project_name);
                if !self.project.event_name.trim().is_empty() {
                    ui.small(format!("· {}", self.project.event_name.trim()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("另存專案...").clicked() {
                        self.save_current_project(true);
                    }
                    if ui.button("儲存專案").clicked() {
                        self.save_current_project(false);
                    }
                });
            });
        });

        // Left control panel
        egui::SidePanel::left("control_panel")
            .resizable(true)
            .default_width(340.0)
            .min_width(280.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.strong("專案與活動");
                    ui.horizontal(|ui| {
                        ui.label("活動名稱：");
                        ui.text_edit_singleline(&mut self.project.event_name);
                    });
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
                        .project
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
                    ui.small(&self.project.font_path);
                    ui.add_space(6.0);

                    // 3. Participants
                    ui.strong("3. 參與者名單（每行一個姓名）");
                    ui.horizontal(|ui| {
                        if ui.button("匯入 Excel (.xlsx)...").clicked() {
                            if let Some(path) = FileDialog::new()
                                .add_filter("Excel 活頁簿", &["xlsx"])
                                .pick_file()
                            {
                                match Self::import_xlsx_into(
                                    &mut self.project.participants_text,
                                    &path,
                                ) {
                                    Ok(count) => {
                                        self.preview_dirty = true;
                                        self.error_message = None;
                                        self.status_message = format!(
                                            "已從 Excel 匯入 {count} 筆名單：{}",
                                            path.display()
                                        );
                                    }
                                    Err(err) => {
                                        self.error_message =
                                            Some(format!("讀取 Excel 失敗：{err}"));
                                    }
                                }
                            }
                        }
                        if ui.button("清空名單").clicked() {
                            self.project.participants_text.clear();
                            self.preview_dirty = true;
                        }
                    });
                    let prev_sample = self.sample_name();
                    ui.add(
                        egui::TextEdit::multiline(&mut self.project.participants_text)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text("可直接從 Excel 複製貼上姓名\n王小明\n陳大文\nAlex Lin"),
                    );
                    if self.sample_name() != prev_sample {
                        self.preview_dirty = true;
                    }
                    let count = parse_participant_lines(&self.project.participants_text).len();
                    ui.small(format!("目前共 {count} 筆有效姓名"));
                    ui.add_space(6.0);

                    // 4. Typography & style
                    ui.strong("4. 文字外觀（自動縮字置中）");
                    let mut size_pct = self.project.font_size_ratio * 100.0;
                    if ui
                        .add(egui::Slider::new(&mut size_pct, 1.5..=20.0).text("字體大小 (%)"))
                        .changed()
                    {
                        self.project.font_size_ratio = size_pct / 100.0;
                        self.preview_dirty = true;
                    }

                    let mut max_w_pct = self.project.max_text_width_ratio * 100.0;
                    if ui
                        .add(egui::Slider::new(&mut max_w_pct, 20.0..=95.0).text("最大寬度 (%)"))
                        .changed()
                    {
                        self.project.max_text_width_ratio = max_w_pct / 100.0;
                        self.preview_dirty = true;
                    }

                    ui.horizontal(|ui| {
                        ui.label("文字顏色：");
                        if ui
                            .color_edit_button_srgb(&mut self.project.text_color)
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
                        &mut self.project.output_mode,
                        OutputMode::Pdf,
                        OutputMode::Pdf.label_zh(),
                    );
                    ui.radio_value(
                        &mut self.project.output_mode,
                        OutputMode::Zip,
                        OutputMode::Zip.label_zh(),
                    );
                    ui.small(format!(
                        "輸出檔名：{}",
                        self.project.suggested_output_filename()
                    ));

                    if ui.button("選擇輸出資料夾...").clicked() {
                        if let Some(dir) = FileDialog::new().pick_folder() {
                            self.project.output_dir = Some(dir.to_string_lossy().to_string());
                            self.config.output_dir = self.project.output_dir.clone();
                            let _ = self.config.save();
                        }
                    }
                    let out_label = self
                        .project
                        .output_dir
                        .as_deref()
                        .unwrap_or("預設：程式旁的 output 資料夾");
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
                        self.project.pos_x_ratio * 100.0,
                        self.project.pos_y_ratio * 100.0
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
                    if (new_x - self.project.pos_x_ratio).abs() > 1e-4
                        || (new_y - self.project.pos_y_ratio).abs() > 1e-4
                    {
                        self.project.pos_x_ratio = new_x;
                        self.project.pos_y_ratio = new_y;
                        self.preview_dirty = true;
                    }
                }
            }

            // Draw subtle alignment guides when hovering or dragging.
            if response.hovered() || response.dragged() {
                let cx = image_rect.min.x + image_rect.width() * self.project.pos_x_ratio;
                let cy = image_rect.min.y + image_rect.height() * self.project.pos_y_ratio;
                let half_max_w = image_rect.width() * self.project.max_text_width_ratio * 0.5;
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
}

impl eframe::App for CertGenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        match self.screen {
            AppScreen::Launcher | AppScreen::Templates => self.show_launcher_or_templates(ctx),
            AppScreen::NewProjectWizard => self.show_wizard(ctx),
            AppScreen::Editor => self.show_editor(ctx),
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.config.save();
    }
}

/// Renders a clickable start-screen action card and returns `true` when clicked.
fn action_card(ui: &mut egui::Ui, title: &str, subtitle: &str, accent: Color32) -> bool {
    let desired_size = Vec2::new(220.0, 112.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());
    let bg = if response.hovered() {
        accent.linear_multiply(0.18)
    } else {
        ui.visuals().extreme_bg_color
    };
    let border_color = if response.hovered() {
        accent
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };

    ui.painter().rect(
        rect,
        Rounding::same(8.0),
        bg,
        Stroke::new(1.5_f32, border_color),
    );
    // Accent stripe on top
    let stripe = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 6.0));
    ui.painter()
        .rect_filled(stripe, Rounding::same(4.0), accent);

    let title_pos = rect.min + Vec2::new(16.0, 22.0);
    ui.painter().text(
        title_pos,
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(19.0),
        ui.visuals().text_color(),
    );
    let sub_pos = rect.min + Vec2::new(16.0, 52.0);
    ui.painter().text(
        sub_pos,
        egui::Align2::LEFT_TOP,
        subtitle,
        egui::FontId::proportional(13.0),
        ui.visuals().weak_text_color(),
    );

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    response.clicked()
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
