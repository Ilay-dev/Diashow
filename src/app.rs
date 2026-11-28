use crate::config::{AppConfig, FitMode, TransitionType};
use crate::media::{scan_folders, DecodedFrame, DecodedMedia, LoadRequest, MediaItem, MediaLoader};
use crate::theme::{
    self, BG_DEEP, BG_ELEVATED, BORDER_SUBTLE, PURE_BLACK, PURE_WHITE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, FontId, Key, Layout, Pos2,
    Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId,
};
use rand::seq::SliceRandom;
use std::time::{Duration, Instant};

const MAX_IMAGE_DIM: u32 = 2560;

pub struct DiashowApp {
    config: AppConfig,
    items: Vec<MediaItem>,
    order: Vec<usize>,
    order_pos: usize,

    loader: MediaLoader,
    loading_index: Option<usize>,
    prefetched: Option<DecodedMedia>,
    prefetch_requested: Option<usize>,

    // Active textures & Live Photo playback
    previous_tex: Option<TextureHandle>,
    current_still_tex: Option<TextureHandle>,
    current_item_index: Option<usize>,
    live_frames: Vec<DecodedFrame>,
    live_tex: Option<TextureHandle>,
    live_fps: f32,
    live_elapsed: f32,
    live_playing: bool,
    live_last_frame_idx: Option<usize>,

    // Playback & transition timing
    playing: bool,
    slide_elapsed: f32,
    transition_progress: f32,
    last_tick: Instant,

    // Popup window state
    popup_open: bool,
    is_fullscreen: bool,
    hud_timer: f32,
    last_pointer_pos: Option<Pos2>,
}

impl DiashowApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_monochrome_theme(&cc.egui_ctx);
        let config = AppConfig::load();
        let loader = MediaLoader::new();

        let mut app = Self {
            config,
            items: Vec::new(),
            order: Vec::new(),
            order_pos: 0,
            loader,
            loading_index: None,
            prefetched: None,
            prefetch_requested: None,
            previous_tex: None,
            current_still_tex: None,
            current_item_index: None,
            live_frames: Vec::new(),
            live_tex: None,
            live_fps: 24.0,
            live_elapsed: 0.0,
            live_playing: false,
            live_last_frame_idx: None,
            playing: true,
            slide_elapsed: 0.0,
            transition_progress: 1.0,
            last_tick: Instant::now(),
            popup_open: false,
            is_fullscreen: false,
            hud_timer: 3.0,
            last_pointer_pos: None,
        };

        app.rescan_folders();
        app
    }

    fn rescan_folders(&mut self) {
        self.items = scan_folders(&self.config.folders, self.config.recursive);
        self.rebuild_order();
        self.reset_media_state();
        if !self.order.is_empty() {
            self.request_current_slide();
        }
    }

    fn rebuild_order(&mut self) {
        self.order = (0..self.items.len()).collect();
        if self.config.shuffle && self.order.len() > 1 {
            let mut rng = rand::rng();
            self.order.shuffle(&mut rng);
        }
        self.order_pos = 0;
    }

    fn reset_media_state(&mut self) {
        self.previous_tex = None;
        self.current_still_tex = None;
        self.current_item_index = None;
        self.live_frames.clear();
        self.live_tex = None;
        self.live_playing = false;
        self.live_elapsed = 0.0;
        self.live_last_frame_idx = None;
        self.loading_index = None;
        self.prefetched = None;
        self.prefetch_requested = None;
        self.slide_elapsed = 0.0;
        self.transition_progress = 1.0;
    }

    fn current_real_index(&self) -> Option<usize> {
        self.order.get(self.order_pos).copied()
    }

    fn next_real_index(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let next_pos = if self.order_pos + 1 < self.order.len() {
            self.order_pos + 1
        } else if self.config.loop_playlist {
            0
        } else {
            return None;
        };
        self.order.get(next_pos).copied()
    }

    fn request_current_slide(&mut self) {
        let Some(idx) = self.current_real_index() else {
            return;
        };
        if let Some(pref) = self.prefetched.take() {
            if pref.item_index == idx {
                self.prefetched = Some(pref);
                return;
            }
        }
        if self.loading_index == Some(idx) {
            return;
        }
        self.loading_index = Some(idx);
        self.loader.request_load(LoadRequest {
            item_index: idx,
            item: self.items[idx].clone(),
            decode_live_photo: self.config.play_live_photos,
            max_dim: MAX_IMAGE_DIM,
        });
    }

    fn request_prefetch_next(&mut self) {
        let Some(next_idx) = self.next_real_index() else {
            return;
        };
        if Some(next_idx) == self.current_item_index
            || Some(next_idx) == self.prefetch_requested
            || self.prefetched.as_ref().map(|p| p.item_index) == Some(next_idx)
        {
            return;
        }
        self.prefetch_requested = Some(next_idx);
        self.loader.request_load(LoadRequest {
            item_index: next_idx,
            item: self.items[next_idx].clone(),
            decode_live_photo: self.config.play_live_photos,
            max_dim: MAX_IMAGE_DIM,
        });
    }

    fn go_next(&mut self, manual: bool) {
        if self.order.is_empty() {
            return;
        }
        if self.order_pos + 1 < self.order.len() {
            self.order_pos += 1;
        } else if self.config.loop_playlist || manual {
            self.order_pos = 0;
            if self.config.shuffle && self.order.len() > 1 {
                let mut rng = rand::rng();
                self.order.shuffle(&mut rng);
            }
        } else {
            self.playing = false;
            return;
        }
        self.slide_elapsed = 0.0;
        self.request_current_slide();
    }

    fn go_prev(&mut self) {
        if self.order.is_empty() {
            return;
        }
        if self.order_pos > 0 {
            self.order_pos -= 1;
        } else {
            self.order_pos = self.order.len() - 1;
        }
        self.slide_elapsed = 0.0;
        self.request_current_slide();
    }

    fn activate_decoded(&mut self, ctx: &egui::Context, decoded: DecodedMedia) {
        // Move current displayed texture to previous_tex for transition
        if self.live_playing {
            if let Some(lt) = self.live_tex.clone() {
                self.previous_tex = Some(lt);
            } else {
                self.previous_tex = self.current_still_tex.clone();
            }
        } else {
            self.previous_tex = self.current_still_tex.clone();
        }

        if let Some(frame) = decoded.still {
            let img = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
            let tex = ctx.load_texture(
                format!("slide_still_{}", decoded.item_index),
                img,
                TextureOptions::LINEAR,
            );
            self.current_still_tex = Some(tex);
        } else {
            self.current_still_tex = None;
        }

        self.live_frames = decoded.live_frames;
        self.live_fps = decoded.live_fps.max(1.0);
        self.live_elapsed = 0.0;
        self.live_last_frame_idx = None;
        self.live_tex = None;
        self.live_playing = self.config.play_live_photos && !self.live_frames.is_empty();

        if self.live_playing {
            self.upload_live_frame(ctx, 0);
        }

        self.current_item_index = Some(decoded.item_index);
        self.slide_elapsed = 0.0;

        if self.previous_tex.is_some() && self.config.transition != TransitionType::None {
            self.transition_progress = 0.0;
        } else {
            self.transition_progress = 1.0;
        }

        self.request_prefetch_next();
    }

    fn upload_live_frame(&mut self, ctx: &egui::Context, frame_idx: usize) {
        if self.live_last_frame_idx == Some(frame_idx) {
            return;
        }
        let Some(frame) = self.live_frames.get(frame_idx) else {
            return;
        };
        let img = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
        if let Some(ref mut tex) = self.live_tex {
            tex.set(img, TextureOptions::LINEAR);
        } else {
            self.live_tex = Some(ctx.load_texture("live_frame", img, TextureOptions::LINEAR));
        }
        self.live_last_frame_idx = Some(frame_idx);
    }

    fn poll_loader(&mut self, ctx: &egui::Context) {
        // Check if prefetched already matches current target
        if let Some(target_idx) = self.current_real_index() {
            if self.current_item_index != Some(target_idx) {
                if let Some(pref) = self.prefetched.take() {
                    if pref.item_index == target_idx {
                        self.loading_index = None;
                        self.activate_decoded(ctx, pref);
                    } else {
                        self.prefetched = Some(pref);
                    }
                }
            }
        }

        while let Some(decoded) = self.loader.try_recv() {
            if Some(decoded.item_index) == self.current_real_index() {
                self.loading_index = None;
                self.activate_decoded(ctx, decoded);
            } else {
                self.prefetch_requested = None;
                self.prefetched = Some(decoded);
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;

        self.poll_loader(ctx);

        if self.hud_timer > 0.0 {
            self.hud_timer = (self.hud_timer - dt).max(0.0);
        }

        // Advance transition
        if self.transition_progress < 1.0 {
            let dur = self.config.transition_secs.max(0.05);
            self.transition_progress = (self.transition_progress + dt / dur).min(1.0);
            if self.transition_progress >= 1.0 {
                self.previous_tex = None;
            }
        }

        // Advance Live Photo motion frames only while the popup window is actually visible
        if self.live_playing && !self.live_frames.is_empty() && self.playing && self.popup_open {
            self.live_elapsed += dt;
            let frame_idx = (self.live_elapsed * self.live_fps) as usize;
            if frame_idx < self.live_frames.len() {
                self.upload_live_frame(ctx, frame_idx);
            } else {
                // Finished Live Photo clip — settle cleanly onto the crisp still photo
                self.live_playing = false;
            }
        }

        // Advance slide timer
        if self.playing && !self.order.is_empty() && self.popup_open {
            // Ensure a Live Photo finishes playing before advancing to next slide
            let live_duration = if self.config.play_live_photos && !self.live_frames.is_empty() {
                self.live_frames.len() as f32 / self.live_fps
            } else {
                0.0
            };
            let effective_interval = self.config.interval_secs.max(live_duration + 0.5);
            self.slide_elapsed += dt;
            if self.slide_elapsed >= effective_interval {
                self.go_next(false);
            }
        }
    }

    fn live_photo_count(&self) -> usize {
        self.items.iter().filter(|i| i.is_live_photo).count()
    }

    fn render_dashboard(&mut self, ctx: &egui::Context) {
        // Top Header Bar
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::NONE
                    .fill(BG_DEEP)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(20, 14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("DIASHOW")
                                .size(18.0)
                                .strong()
                                .color(PURE_WHITE),
                        );
                        let count = self.items.len();
                        let live = self.live_photo_count();
                        let subtitle = if count == 0 {
                            "Keine Medien ausgewählt".to_string()
                        } else if live > 0 {
                            format!("{count} Medien  ·  {live} Live Photos")
                        } else {
                            format!("{count} Medien")
                        };
                        ui.label(RichText::new(subtitle).size(12.0).color(TEXT_SECONDARY));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.popup_open {
                            if ui
                                .add_sized(
                                    [160.0, 34.0],
                                    theme::secondary_button("Fenster schließen", false),
                                )
                                .clicked()
                            {
                                self.popup_open = false;
                                self.is_fullscreen = false;
                            }
                        } else {
                            let enabled = !self.items.is_empty();
                            ui.add_enabled_ui(enabled, |ui| {
                                if ui
                                    .add_sized(
                                        [160.0, 34.0],
                                        theme::primary_button("Diashow öffnen"),
                                    )
                                    .clicked()
                                {
                                    self.popup_open = true;
                                    self.hud_timer = 3.5;
                                    self.slide_elapsed = 0.0;
                                    if self.config.play_live_photos && !self.live_frames.is_empty() {
                                        self.live_playing = true;
                                        self.live_elapsed = 0.0;
                                        self.live_last_frame_idx = None;
                                    }
                                    if self.current_item_index.is_none() {
                                        self.request_current_slide();
                                    }
                                }
                            });
                        }
                    });
                });
            });

        // Main Content
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_DEEP)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let wide = ui.available_width() >= 680.0;
                    if wide {
                        ui.columns(2, |cols| {
                            self.render_folders_column(&mut cols[0]);
                            self.render_controls_column(&mut cols[1]);
                        });
                    } else {
                        self.render_folders_column(ui);
                        ui.add_space(12.0);
                        self.render_controls_column(ui);
                    }
                });
            });
    }

    fn render_folders_column(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ORDNER")
                        .size(11.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(theme::secondary_button("+ Ordner", false))
                        .clicked()
                    {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Ordner für Diashow auswählen")
                            .pick_folder()
                        {
                            if !self.config.folders.contains(&folder) {
                                self.config.folders.push(folder);
                                self.config.save();
                                self.rescan_folders();
                            }
                        }
                    }
                    if ui
                        .add(theme::secondary_button("↻", false))
                        .on_hover_text("Ordner neu einlesen")
                        .clicked()
                    {
                        self.rescan_folders();
                    }
                });
            });

            ui.add_space(8.0);

            let mut to_remove: Option<usize> = None;
            if self.config.folders.is_empty() {
                egui::Frame::NONE
                    .fill(BG_DEEP)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(24))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("Noch keine Ordner hinzugefügt")
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Unterstützt JPG, PNG, WebP, GIF, HEIC & Apple Live Photos (.MOV)")
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
            } else {
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("folders_scroll")
                    .show(ui, |ui| {
                        for (idx, folder) in self.config.folders.iter().enumerate() {
                            egui::Frame::NONE
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let name = folder
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("Ordner");
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(name).strong().color(TEXT_PRIMARY));
                                            ui.label(
                                                RichText::new(folder.to_string_lossy().as_ref())
                                                    .size(11.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("×").color(TEXT_SECONDARY),
                                                    )
                                                    .frame(false),
                                                )
                                                .on_hover_text("Ordner entfernen")
                                                .clicked()
                                            {
                                                to_remove = Some(idx);
                                            }
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
            }

            if let Some(idx) = to_remove {
                self.config.folders.remove(idx);
                self.config.save();
                self.rescan_folders();
            }

            ui.add_space(10.0);
            if ui
                .checkbox(&mut self.config.recursive, "Unterordner einschließen")
                .changed()
            {
                self.config.save();
                self.rescan_folders();
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            // Apple Live Photos & FFmpeg status
            ui.label(
                RichText::new("APPLE LIVE PHOTOS")
                    .size(11.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.play_live_photos,
                    "Live-Foto-Bewegung abspielen (.MOV)",
                )
                .changed()
            {
                self.config.save();
                self.prefetched = None;
                self.prefetch_requested = None;
            }

            ui.add_space(4.0);
            let status_text = if self.loader.ffmpeg_supports_hevc {
                "FFmpeg (HEVC) erkannt — Live Photos (.MOV) & HEIC aktiv"
            } else if self.loader.ffmpeg_available {
                "Älteres FFmpeg ohne HEVC erkannt — einige iPhone-Live-Photos benötigen ein aktuelles FFmpeg"
            } else {
                "FFmpeg nicht gefunden — Standardbilder aktiv (für .MOV/HEIC bitte ffmpeg installieren)"
            };
            ui.label(RichText::new(status_text).size(11.5).color(TEXT_MUTED));
        });

        ui.add_space(12.0);

        // Shortcuts reference card
        theme::card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("TASTENKÜRZEL IM DIASHOW-FENSTER")
                    .size(11.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);
            egui::Grid::new("shortcuts_grid")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    shortcut_row(ui, "F / Doppelklick", "Vollbild ein / aus");
                    shortcut_row(ui, "Esc", "Vollbild beenden");
                    shortcut_row(ui, "Leertaste", "Pause / Weiter");
                    shortcut_row(ui, "← / →", "Vorheriges / Nächstes Foto");
                });
        });
    }

    fn render_controls_column(&mut self, ui: &mut egui::Ui) {
        // Playback Card
        theme::card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("STEUERUNG")
                    .size(11.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);

            let has_media = !self.order.is_empty();
            ui.add_enabled_ui(has_media, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_sized([42.0, 34.0], theme::secondary_button("◀", false))
                        .on_hover_text("Vorheriges Foto")
                        .clicked()
                    {
                        self.go_prev();
                    }
                    let play_label = if self.playing { "⏸ Pause" } else { "▶ Start" };
                    if ui
                        .add_sized([100.0, 34.0], theme::primary_button(play_label))
                        .clicked()
                    {
                        self.playing = !self.playing;
                    }
                    if ui
                        .add_sized([42.0, 34.0], theme::secondary_button("▶", false))
                        .on_hover_text("Nächstes Foto")
                        .clicked()
                    {
                        self.go_next(true);
                    }

                    ui.add_space(6.0);

                    if ui
                        .add_sized(
                            [72.0, 34.0],
                            theme::secondary_button("Zufall", self.config.shuffle),
                        )
                        .clicked()
                    {
                        self.config.shuffle = !self.config.shuffle;
                        self.config.save();
                        self.rebuild_order();
                        self.request_current_slide();
                    }

                    if ui
                        .add_sized(
                            [76.0, 34.0],
                            theme::secondary_button("Schleife", self.config.loop_playlist),
                        )
                        .clicked()
                    {
                        self.config.loop_playlist = !self.config.loop_playlist;
                        self.config.save();
                    }
                });
            });

            ui.add_space(10.0);

            // Current slide info + monochrome progress bar
            let (current_name, is_live) = self
                .current_real_index()
                .and_then(|idx| self.items.get(idx))
                .map(|m| (m.display_name.as_str(), m.is_live_photo))
                .unwrap_or(("—", false));

            ui.horizontal(|ui| {
                ui.label(RichText::new(current_name).color(TEXT_PRIMARY));
                if is_live {
                    egui::Frame::NONE
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(5, 1))
                        .show(ui, |ui| {
                            ui.label(RichText::new("LIVE").size(10.0).strong().color(PURE_WHITE));
                        });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let counter = if self.order.is_empty() {
                        "0 / 0".to_string()
                    } else {
                        format!("{} / {}", self.order_pos + 1, self.order.len())
                    };
                    ui.label(RichText::new(counter).size(12.0).color(TEXT_SECONDARY));
                });
            });

            ui.add_space(4.0);
            let progress = if self.config.interval_secs > 0.0 && !self.order.is_empty() {
                (self.slide_elapsed / self.config.interval_secs).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (bar_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(bar_rect, CornerRadius::same(2), BG_ELEVATED);
            let fill_rect = Rect::from_min_size(
                bar_rect.min,
                Vec2::new(bar_rect.width() * progress, bar_rect.height()),
            );
            painter.rect_filled(fill_rect, CornerRadius::same(2), PURE_WHITE);
        });

        ui.add_space(12.0);

        // Speed & Transitions Card
        theme::card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("GESCHWINDIGKEIT & ÜBERGÄNGE")
                    .size(11.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(10.0);

            // Interval slider
            ui.horizontal(|ui| {
                ui.label(RichText::new("Anzeigedauer").color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.1} s", self.config.interval_secs))
                            .strong()
                            .color(PURE_WHITE),
                    );
                });
            });
            if ui
                .add(
                    egui::Slider::new(&mut self.config.interval_secs, 1.0..=60.0)
                        .show_value(false)
                        .step_by(0.5),
                )
                .changed()
            {
                self.config.save();
            }

            // Quick presets
            ui.horizontal(|ui| {
                for &secs in &[3.0_f32, 5.0, 10.0, 15.0, 30.0] {
                    let selected = (self.config.interval_secs - secs).abs() < 0.01;
                    if ui
                        .add(theme::secondary_button(&format!("{}s", secs as u32), selected))
                        .clicked()
                    {
                        self.config.interval_secs = secs;
                        self.config.save();
                    }
                }
            });

            ui.add_space(12.0);
            ui.label(RichText::new("Übergang").color(TEXT_PRIMARY));
            ui.add_space(4.0);

            egui::Grid::new("transitions_grid")
                .num_columns(3)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    let col_w = ((ui.available_width() - 12.0) / 3.0).max(80.0);
                    for (i, t) in TransitionType::ALL.iter().enumerate() {
                        let selected = self.config.transition == *t;
                        if ui
                            .add_sized([col_w, 30.0], theme::secondary_button(t.label(), selected))
                            .clicked()
                        {
                            self.config.transition = *t;
                            self.config.save();
                        }
                        if (i + 1) % 3 == 0 {
                            ui.end_row();
                        }
                    }
                });

            if self.config.transition != TransitionType::None {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Übergangsdauer").color(TEXT_PRIMARY));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.1} s", self.config.transition_secs))
                                .strong()
                                .color(PURE_WHITE),
                        );
                    });
                });
                if ui
                    .add(
                        egui::Slider::new(&mut self.config.transition_secs, 0.2..=2.5)
                            .show_value(false)
                            .step_by(0.1),
                    )
                    .changed()
                {
                    self.config.save();
                }
            }
        });

        ui.add_space(12.0);

        // Display Options Card
        theme::card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("ANZEIGE")
                    .size(11.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Bildanpassung").color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for mode in [FitMode::Cover, FitMode::Contain] {
                        let selected = self.config.fit_mode == mode;
                        if ui
                            .add(theme::secondary_button(mode.label(), selected))
                            .clicked()
                        {
                            self.config.fit_mode = mode;
                            self.config.save();
                        }
                    }
                });
            });

            ui.add_space(6.0);
            if ui
                .checkbox(&mut self.config.show_hud, "Info-Einblendung bei Mausbewegung")
                .changed()
            {
                self.config.save();
            }
        });
    }

    fn render_popup_window(&mut self, ctx: &egui::Context) {
        if !self.popup_open {
            return;
        }

        let viewport_id = ViewportId::from_hash_of("diashow_popup_viewport");
        let builder = ViewportBuilder::default()
            .with_title("Diashow")
            .with_inner_size([1120.0, 680.0])
            .with_min_inner_size([400.0, 300.0])
            .with_fullscreen(self.is_fullscreen);

        ctx.show_viewport_immediate(viewport_id, builder, |popup_ctx, _class| {
            // Check if popup window was closed by user
            if popup_ctx.input(|i| i.viewport().close_requested()) {
                self.popup_open = false;
                self.is_fullscreen = false;
                return;
            }

            // Handle keyboard shortcuts on popup window
            let (toggle_fs, exit_fs, toggle_play, next_key, prev_key, pointer_moved) =
                popup_ctx.input(|i| {
                    let pos = i.pointer.hover_pos();
                    let moved = pos.is_some() && pos != self.last_pointer_pos;
                    if pos.is_some() {
                        self.last_pointer_pos = pos;
                    }
                    (
                        i.key_pressed(Key::F),
                        i.key_pressed(Key::Escape),
                        i.key_pressed(Key::Space),
                        i.key_pressed(Key::ArrowRight),
                        i.key_pressed(Key::ArrowLeft),
                        moved,
                    )
                });

            if pointer_moved {
                self.hud_timer = 2.5;
            }

            if toggle_fs {
                self.is_fullscreen = !self.is_fullscreen;
                popup_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.is_fullscreen));
                self.hud_timer = 2.0;
            }
            if exit_fs && self.is_fullscreen {
                self.is_fullscreen = false;
                popup_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                self.hud_timer = 2.0;
            }
            if toggle_play {
                self.playing = !self.playing;
                self.hud_timer = 2.0;
            }
            if next_key {
                self.go_next(true);
                self.hud_timer = 2.0;
            }
            if prev_key {
                self.go_prev();
                self.hud_timer = 2.0;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(PURE_BLACK))
                .show(popup_ctx, |ui| {
                    let canvas = ui.max_rect();
                    let response = ui.allocate_rect(canvas, Sense::click());
                    if response.double_clicked() {
                        self.is_fullscreen = !self.is_fullscreen;
                        popup_ctx
                            .send_viewport_cmd(ViewportCommand::Fullscreen(self.is_fullscreen));
                        self.hud_timer = 2.0;
                    }

                    let painter = ui.painter_at(canvas);
                    painter.rect_filled(canvas, CornerRadius::ZERO, PURE_BLACK);

                    // Pick active current texture (Live Photo frame if playing, otherwise crisp still)
                    let active_tex = if self.live_playing {
                        self.live_tex.as_ref().or(self.current_still_tex.as_ref())
                    } else {
                        self.current_still_tex.as_ref()
                    };

                    if let Some(curr) = active_tex {
                        self.paint_slide_with_transition(&painter, canvas, curr);
                    } else if self.items.is_empty() {
                        painter.text(
                            canvas.center(),
                            Align2::CENTER_CENTER,
                            "Keine Medien geladen",
                            FontId::proportional(16.0),
                            TEXT_SECONDARY,
                        );
                    } else {
                        painter.text(
                            canvas.center(),
                            Align2::CENTER_CENTER,
                            "Lade...",
                            FontId::proportional(15.0),
                            TEXT_MUTED,
                        );
                    }

                    // Minimal monochrome HUD overlay (auto-hides)
                    if self.config.show_hud && self.hud_timer > 0.0 {
                        let alpha = ((self.hud_timer / 0.6).min(1.0) * 230.0) as u8;
                        self.paint_hud(&painter, canvas, alpha);
                    }
                });

            if self.playing || self.transition_progress < 1.0 || self.live_playing || self.hud_timer > 0.0 {
                popup_ctx.request_repaint_after(Duration::from_millis(16));
            }
        });
    }

    fn paint_slide_with_transition(
        &self,
        painter: &egui::Painter,
        canvas: Rect,
        curr: &TextureHandle,
    ) {
        let t = ease_in_out_cubic(self.transition_progress);
        let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

        match self.config.transition {
            TransitionType::None => {
                let rect = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode);
                painter.image(curr.id(), rect, full_uv, Color32::WHITE);
            }
            TransitionType::Crossfade => {
                if let Some(prev) = &self.previous_tex {
                    if t < 1.0 {
                        let prev_rect = fit_rect(canvas, prev.size_vec2(), self.config.fit_mode);
                        let prev_alpha = ((1.0 - t) * 255.0) as u8;
                        painter.image(
                            prev.id(),
                            prev_rect,
                            full_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, prev_alpha),
                        );
                    }
                }
                let curr_rect = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode);
                let curr_alpha = (t * 255.0) as u8;
                painter.image(
                    curr.id(),
                    curr_rect,
                    full_uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, curr_alpha),
                );
            }
            TransitionType::FadeBlack => {
                if t < 0.5 {
                    if let Some(prev) = &self.previous_tex {
                        let prev_rect = fit_rect(canvas, prev.size_vec2(), self.config.fit_mode);
                        let alpha = ((1.0 - t * 2.0) * 255.0) as u8;
                        painter.image(
                            prev.id(),
                            prev_rect,
                            full_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                        );
                    }
                } else {
                    let curr_rect = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode);
                    let alpha = (((t - 0.5) * 2.0) * 255.0) as u8;
                    painter.image(
                        curr.id(),
                        curr_rect,
                        full_uv,
                        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                    );
                }
            }
            TransitionType::SlideLeft => {
                let w = canvas.width();
                if let Some(prev) = &self.previous_tex {
                    if t < 1.0 {
                        let prev_rect = fit_rect(canvas, prev.size_vec2(), self.config.fit_mode)
                            .translate(Vec2::new(-w * t, 0.0));
                        painter.image(prev.id(), prev_rect, full_uv, Color32::WHITE);
                    }
                }
                let curr_rect = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode)
                    .translate(Vec2::new(w * (1.0 - t), 0.0));
                painter.image(curr.id(), curr_rect, full_uv, Color32::WHITE);
            }
            TransitionType::SlideRight => {
                let w = canvas.width();
                if let Some(prev) = &self.previous_tex {
                    if t < 1.0 {
                        let prev_rect = fit_rect(canvas, prev.size_vec2(), self.config.fit_mode)
                            .translate(Vec2::new(w * t, 0.0));
                        painter.image(prev.id(), prev_rect, full_uv, Color32::WHITE);
                    }
                }
                let curr_rect = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode)
                    .translate(Vec2::new(-w * (1.0 - t), 0.0));
                painter.image(curr.id(), curr_rect, full_uv, Color32::WHITE);
            }
            TransitionType::Zoom => {
                if let Some(prev) = &self.previous_tex {
                    if t < 1.0 {
                        let base = fit_rect(canvas, prev.size_vec2(), self.config.fit_mode);
                        let scaled = scale_rect_from_center(base, 1.0 + 0.08 * t);
                        let alpha = ((1.0 - t) * 255.0) as u8;
                        painter.image(
                            prev.id(),
                            scaled,
                            full_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                        );
                    }
                }
                let base = fit_rect(canvas, curr.size_vec2(), self.config.fit_mode);
                let scaled = scale_rect_from_center(base, 0.94 + 0.06 * t);
                let alpha = (t * 255.0) as u8;
                painter.image(
                    curr.id(),
                    scaled,
                    full_uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                );
            }
        }
    }

    fn paint_hud(&self, painter: &egui::Painter, canvas: Rect, alpha: u8) {
        let bg = Color32::from_rgba_unmultiplied(12, 12, 12, (alpha as f32 * 0.78) as u8);
        let fg = Color32::from_rgba_unmultiplied(235, 235, 235, alpha);
        let muted = Color32::from_rgba_unmultiplied(160, 160, 160, alpha);
        let border = Color32::from_rgba_unmultiplied(64, 64, 64, alpha);

        // Top-left LIVE indicator if current item is a Live Photo
        if let Some(idx) = self.current_item_index {
            if let Some(item) = self.items.get(idx) {
                if item.is_live_photo {
                    let pill = Rect::from_min_size(
                        canvas.min + Vec2::new(18.0, 18.0),
                        Vec2::new(58.0, 24.0),
                    );
                    painter.rect_filled(pill, CornerRadius::same(12), bg);
                    painter.rect_stroke(pill, CornerRadius::same(12), Stroke::new(1.0_f32, border), StrokeKind::Inside);
                    painter.text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "◉ LIVE",
                        FontId::proportional(11.0),
                        fg,
                    );
                }
            }
        }

        // Bottom info bar
        let bar_h = 34.0;
        let bar_rect = Rect::from_min_max(
            Pos2::new(canvas.min.x + 18.0, canvas.max.y - bar_h - 18.0),
            Pos2::new(canvas.max.x - 18.0, canvas.max.y - 18.0),
        );
        painter.rect_filled(bar_rect, CornerRadius::same(8), bg);
        painter.rect_stroke(bar_rect, CornerRadius::same(8), Stroke::new(1.0_f32, border), StrokeKind::Inside);

        let left_text = if let Some(idx) = self.current_real_index() {
            let name = self
                .items
                .get(idx)
                .map(|m| m.display_name.as_str())
                .unwrap_or("");
            let state = if self.playing { "" } else { "  [PAUSE]" };
            format!("{} / {}  ·  {}{}", self.order_pos + 1, self.order.len(), name, state)
        } else {
            "Keine Medien".to_string()
        };

        painter.text(
            Pos2::new(bar_rect.min.x + 14.0, bar_rect.center().y),
            Align2::LEFT_CENTER,
            left_text,
            FontId::proportional(12.5),
            fg,
        );

        let right_hint = if self.is_fullscreen {
            "F / Esc: Vollbild beenden  ·  Leertaste: Pause  ·  ←/→: Wechsel"
        } else {
            "F: Vollbild  ·  Leertaste: Pause  ·  ←/→: Wechsel"
        };
        painter.text(
            Pos2::new(bar_rect.max.x - 14.0, bar_rect.center().y),
            Align2::RIGHT_CENTER,
            right_hint,
            FontId::proportional(11.5),
            muted,
        );
    }
}

impl eframe::App for DiashowApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
        self.render_dashboard(ctx);
        self.render_popup_window(ctx);

        if self.popup_open && self.playing {
            ctx.request_repaint_after(Duration::from_millis(60));
        } else if self.loading_index.is_some() || self.prefetch_requested.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
}

fn shortcut_row(ui: &mut egui::Ui, key: &str, desc: &str) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        egui::Frame::NONE
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(key).size(11.5).monospace().color(TEXT_PRIMARY));
            });
    });
    ui.label(RichText::new(desc).size(12.0).color(TEXT_SECONDARY));
    ui.end_row();
}

fn fit_rect(canvas: Rect, img_size: Vec2, mode: FitMode) -> Rect {
    if img_size.x <= 0.0 || img_size.y <= 0.0 || canvas.width() <= 0.0 || canvas.height() <= 0.0 {
        return canvas;
    }
    let scale_x = canvas.width() / img_size.x;
    let scale_y = canvas.height() / img_size.y;
    let scale = match mode {
        FitMode::Contain => scale_x.min(scale_y),
        FitMode::Cover => scale_x.max(scale_y),
    };
    let size = img_size * scale;
    Rect::from_center_size(canvas.center(), size)
}

fn scale_rect_from_center(rect: Rect, factor: f32) -> Rect {
    Rect::from_center_size(rect.center(), rect.size() * factor)
}

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}
