use std::{process::Command as Process, time::Duration};

use eframe::egui::{
    self, Align2, Button, Color32, ComboBox, CornerRadius, Key, Rect, RichText, ScrollArea, Sense,
    Slider, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use lumenwall_shared::{
    Command, Fps, Scaling, Wallpaper, config_dir, system_executable, validate_local_file,
};

use crate::{
    Dialog, Filter, Page, Studio,
    style::{self, ACCENT, EDGE, MUTED, TEXT, Tone, button, child, icon, rect, tag, text, toggle},
};

impl Studio {
    pub(super) fn content(&mut self, ui: &mut Ui, bounds: Rect) {
        let (x, y, w) = (bounds.left(), bounds.top(), bounds.width());
        text(
            ui.painter(),
            pos2(x, y + 1.0),
            Align2::LEFT_TOP,
            self.page.title(),
            26.0,
            TEXT,
        );
        match self.page {
            Page::Library | Page::Shaders => self.library(ui, bounds),
            Page::Audio | Page::Displays | Page::Settings => {
                let area = Rect::from_min_max(pos2(x, y + 46.0), bounds.max);
                let mut body = child(ui, area, "tools");
                ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .max_height(area.height())
                    .show(&mut body, |ui| {
                        ui.set_min_width(w - 10.0);
                        match self.page {
                            Page::Audio => self.audio(ui),
                            Page::Displays => self.displays(ui),
                            Page::Settings => self.settings(ui),
                            _ => {}
                        }
                    });
            }
        }
    }

    fn library(&mut self, ui: &mut Ui, bounds: Rect) {
        let shaders = self.page == Page::Shaders;
        let (x, y, width) = (bounds.left(), bounds.top(), bounds.width());
        let y_search = y + 45.0;
        let filters = [
            (Filter::All, "All", None, 44.0),
            (Filter::Videos, "Videos", Some("play"), 72.0),
            (Filter::Shaders, "Shaders", Some("shaders"), 79.0),
            (Filter::Favorites, "Favorites", Some("star_outline"), 87.0),
        ];
        let search_width = if shaders {
            width
        } else {
            (width - 391.0).max(150.0)
        };
        let search = rect(x, y_search, search_width, 34.0);
        style::panel(ui.painter(), search, 6);
        icon(ui, rect(x + 11.0, y_search + 9.0, 16.0, 16.0), "search");
        ui.put(
            rect(x + 32.0, y_search + 3.0, search_width - 39.0, 28.0),
            TextEdit::singleline(&mut self.search)
                .hint_text("Search wallpapers…")
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .align(Align2::LEFT_CENTER),
        );
        if !shaders {
            let mut next = search.right() + 9.0;
            for (filter, label, symbol, button_width) in filters {
                let tone = if self.filter == filter {
                    Tone::Primary
                } else {
                    Tone::Neutral
                };
                if button(
                    ui,
                    rect(next, y_search, button_width, 34.0),
                    label,
                    symbol,
                    tone,
                )
                .clicked()
                {
                    self.filter = filter;
                }
                next += button_width + 5.0;
            }
        }

        let add_y = y_search + 51.0;
        let label = if self.importing {
            "Importing…"
        } else if shaders {
            "Add Shader"
        } else {
            "Add Wallpaper"
        };
        if button(
            ui,
            rect(x, add_y, 145.0, 34.0),
            label,
            Some("plus"),
            Tone::Primary,
        )
        .clicked()
        {
            self.pick(shaders);
        }
        let hint = if shaders {
            "WGSL and HLSL"
        } else {
            "MP4, WebM, MKV, WGSL, and HLSL"
        };
        text(
            ui.painter(),
            pos2(x + 157.0, add_y + 17.0),
            Align2::LEFT_CENTER,
            hint,
            12.0,
            MUTED,
        );

        let y_grid = add_y + 53.0;
        let mut grid = child(
            ui,
            Rect::from_min_max(pos2(x - 2.0, y_grid), bounds.max),
            "gallery",
        );
        let query = self.search.trim().to_lowercase();
        let items: Vec<_> = self
            .snapshot
            .config
            .library
            .iter()
            .filter(|item| {
                let format = if shaders {
                    item.kind.shader()
                } else {
                    match self.filter {
                        Filter::All => true,
                        Filter::Videos => item.kind.video(),
                        Filter::Shaders => item.kind.shader(),
                        Filter::Favorites => item.favorite,
                    }
                };
                format
                    && (query.is_empty()
                        || item.title.to_lowercase().contains(&query)
                        || item.kind.label().to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        ScrollArea::vertical()
            .max_height(bounds.bottom() - y_grid)
            .auto_shrink([false; 2])
            .show(&mut grid, |ui| {
                if items.is_empty() {
                    ui.add_space(22.0);
                    if self.snapshot.config.library.is_empty() && !shaders {
                        ui.label(
                            RichText::new("Your library is empty")
                                .size(18.0)
                                .color(TEXT),
                        );
                        ui.label(
                            RichText::new("Add a video or custom shader to get started.")
                                .color(MUTED),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                if query.is_empty() && self.filter == Filter::Favorites {
                                    "Star a wallpaper to see it here."
                                } else if shaders && self.snapshot.config.library.is_empty() {
                                    "No shaders added yet."
                                } else {
                                    "No matching wallpapers"
                                },
                            )
                            .color(MUTED),
                        );
                    }
                    return;
                }
                let gap = 9.0;
                let card_width = (width - 2.0 * gap - 1.0) / 3.0;
                let preview_height = card_width * 0.625;
                let height = preview_height + 54.0;
                let (allocated, _) = ui.allocate_exact_size(
                    vec2(width, items.len().div_ceil(3) as f32 * (height + gap)),
                    Sense::hover(),
                );
                for (row, cards) in items.chunks(3).enumerate() {
                    for (column, item) in cards.iter().enumerate() {
                        let x = allocated.left() + 2.0 + column as f32 * (card_width + gap);
                        let y = allocated.top() + 2.0 + row as f32 * (height + gap);
                        let r = rect(x, y, card_width, height);
                        if ui.clip_rect().intersects(r) {
                            self.card(
                                &mut child(ui, r.expand(1.0), &item.id),
                                r,
                                preview_height,
                                item,
                            );
                        }
                    }
                }
            });
    }

    fn card(&mut self, ui: &mut Ui, r: Rect, preview_height: f32, item: &Wallpaper) {
        let selected = self.selected == item.id;
        let applied = self.snapshot.config.current == item.id
            || self
                .snapshot
                .config
                .assignments
                .values()
                .any(|id| id == &item.id);
        let active = applied && self.snapshot.telemetry.status == lumenwall_shared::RESUME_MESSAGE;
        style::panel(ui.painter(), r, 10);
        let image = rect(
            r.left() + 1.0,
            r.top() + 1.0,
            r.width() - 2.0,
            preview_height,
        );
        let target = ui
            .interact(image, ui.scope_id().with("preview"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        target.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, &item.title)
        });
        let radius = CornerRadius {
            nw: 9,
            ne: 9,
            sw: 0,
            se: 0,
        };
        let live = ui.rect_contains_pointer(r)
            && self.dialog.is_none()
            && self
                .live
                .as_mut()
                .is_some_and(|preview| preview.paint(ui, image, radius, item, &self.snapshot));
        if !live {
            self.preview(ui, image, item, radius);
        }
        if target.clicked() {
            self.select_or_apply(item.id.clone(), true);
        }
        if active {
            style::active(ui.painter(), pos2(r.left() + 8.0, r.top() + 8.0));
        }
        let media = rect(r.right() - 29.0, r.top() + 7.0, 22.0, 22.0);
        ui.painter()
            .rect_filled(media, 5, Color32::from_black_alpha(147));
        icon(
            ui,
            media.shrink(3.0),
            if item.kind.shader() {
                "shaders"
            } else {
                "play"
            },
        );
        let title = rect(r.left() + 9.0, image.bottom() + 3.0, r.width() - 18.0, 23.0);
        style::clipped_text(ui.painter(), title, &item.title, 15.0, TEXT);
        if ui
            .interact(title, ui.scope_id().with("title"), Sense::click())
            .clicked()
        {
            self.select_or_apply(item.id.clone(), true);
        }
        let small = r.width() < 173.0;
        let meta_y = r.bottom() - 25.0;
        let resolution = if small && item.width >= 3800 {
            "4K".into()
        } else {
            item.resolution()
        };
        let meta_x = r.left() + 7.0;
        let offset = tag(
            ui,
            pos2(meta_x, meta_y),
            &resolution,
            if small { 9.8 } else { 10.5 },
        );
        let fps = item.frame_rate();
        if !small || resolution == "4K" {
            tag(ui, pos2(meta_x + offset, meta_y), &fps, 10.5);
        }
        let star = rect(r.right() - 47.0, meta_y - 1.0, 22.0, 22.0);
        if button(
            ui,
            star,
            "",
            Some(if item.favorite {
                "star_filled"
            } else {
                "star_outline"
            }),
            Tone::Bare,
        )
        .on_hover_text(if item.favorite {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        })
        .clicked()
        {
            self.command(Command::Favorite(item.id.clone()));
        }
        let menu = button(
            ui,
            rect(r.right() - 25.0, meta_y - 1.0, 21.0, 22.0),
            "",
            Some("more_dots"),
            Tone::Bare,
        )
        .on_hover_text("Wallpaper options");
        let menu_id = menu.id;
        egui::Popup::menu(&menu)
            .id(menu_id.with("menu"))
            .show(|ui| {
                if ui.button("Rename").clicked() {
                    self.dialog = Some(Dialog::Rename {
                        id: item.id.clone(),
                        title: item.title.clone(),
                    });
                    ui.close();
                }
                if let Some(path) = &item.path
                    && ui.button("Open file location").clicked()
                {
                    let result = system_executable("explorer.exe").and_then(|explorer| {
                        let safe_path = validate_local_file(path, None)?;
                        let arg = safe_path
                            .to_str()
                            .filter(|s| !s.contains('"'))
                            .ok_or_else(|| anyhow::anyhow!("Invalid file path"))?;
                        Process::new(explorer)
                            .arg(format!("/select,{arg}"))
                            .spawn()
                            .map_err(anyhow::Error::from)
                    });
                    if let Err(error) = result {
                        self.external_error(error.to_string());
                    }
                    ui.close();
                }
                if ui.button("Remove from library").clicked() {
                    self.dialog = Some(Dialog::Remove {
                        id: item.id.clone(),
                        title: item.title.clone(),
                    });
                    ui.close();
                }
            });
        if selected {
            ui.painter().rect_stroke(
                r.expand(1.0),
                10,
                Stroke::new(2.0, ACCENT),
                StrokeKind::Inside,
            );
        } else if target.hovered() {
            ui.painter()
                .rect_stroke(r, 10, Stroke::new(1.0, MUTED), StrokeKind::Inside);
        }
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, bounds: Rect) {
        let mut scroll = child(ui, bounds, "inspector-scroll");
        ScrollArea::vertical()
            .max_height(bounds.height())
            .auto_shrink([false; 2])
            .show(&mut scroll, |ui| {
                let w = bounds.width();
                let item = self.snapshot.config.wallpaper(&self.selected).cloned();
                let preview_space = if item.is_some() { 64.0 } else { 0.0 };
                let content_height = if item.is_some() {
                    preview_space + 212.0
                } else {
                    250.0
                };
                let (stack, _) = ui.allocate_exact_size(vec2(w, content_height), Sense::hover());
                let ui = &mut child(ui, stack, "sections");
                if let Some(item) = item {
                    let r = rect(stack.left(), stack.top(), w, preview_space);
                    let title_y = r.top();
                    let active = self.snapshot.config.assigned(&self.target) == item.id
                        && self.snapshot.telemetry.status == lumenwall_shared::RESUME_MESSAGE;
                    style::clipped_text(
                        ui.painter(),
                        rect(r.left(), title_y, w - if active { 68.0 } else { 1.0 }, 25.0),
                        &item.title,
                        21.5,
                        TEXT,
                    );
                    if active {
                        style::active(ui.painter(), pos2(r.right() - 59.0, title_y + 2.0));
                    }
                    let mut x = r.left();
                    let y = title_y + 30.0;
                    for label in [
                        item.kind.label().into(),
                        item.resolution(),
                        item.frame_rate(),
                    ] {
                        x += tag(ui, pos2(x, y), &label, 11.2);
                    }
                    let playback = rect(stack.left(), stack.top() + preview_space, w, 202.0);
                    self.playback(ui, playback);
                } else {
                    style::panel(ui.painter(), stack, 10);
                    let logo = rect(stack.center().x - 42.0, stack.top() + 30.0, 84.0, 84.0);
                    ui.put(
                        logo,
                        egui::Image::from_bytes(
                            "bytes://lumenwall-empty-brand.png",
                            include_bytes!("../../../assets/brand/lumenwall_logo_512.png"),
                        )
                        .fit_to_exact_size(logo.size()),
                    );
                    text(
                        ui.painter(),
                        pos2(stack.center().x, stack.top() + 139.0),
                        Align2::CENTER_CENTER,
                        "No wallpaper selected",
                        16.0,
                        TEXT,
                    );
                    text(
                        ui.painter(),
                        pos2(stack.center().x, stack.top() + 169.0),
                        Align2::CENTER_CENTER,
                        "Add a video or custom shader to get started.",
                        12.0,
                        MUTED,
                    );
                }
            });
    }

    fn playback(&mut self, ui: &mut Ui, r: Rect) {
        style::panel(ui.painter(), r, 10);
        section_heading(ui, r, "play", "Playback & Performance");
        let (x, y) = (r.left() + 10.0, r.top());
        let config = self.snapshot.config.clone();
        let paused = config.paused;
        let volume = self.volume;
        if button(
            ui,
            rect(x, y + 36.0, 50.0, 32.0),
            "",
            Some(if paused { "play" } else { "pause" }),
            Tone::Primary,
        )
        .on_hover_text(if paused {
            "Resume wallpaper"
        } else {
            "Pause wallpaper"
        })
        .clicked()
        {
            self.command(Command::Pause(!paused));
        }
        if button(
            ui,
            rect(x + 63.0, y + 36.0, 31.0, 32.0),
            "",
            Some(if config.muted {
                "volume_mute"
            } else {
                "volume_high"
            }),
            Tone::Bare,
        )
        .on_hover_text(if config.muted { "Unmute" } else { "Mute" })
        .clicked()
        {
            self.command(Command::SetMuted(!config.muted));
        }
        let vol_width = (r.width() - 150.0).max(70.0);
        let mut vol_ui = child(ui, rect(x + 102.0, y + 43.0, vol_width, 24.0), "volume");
        vol_ui.spacing_mut().slider_width = vol_width;
        let change = vol_ui
            .add(Slider::new(&mut self.volume, 0..=100).show_value(false))
            .on_hover_text("Volume");
        if slider_commit(ui, &change) && self.volume != config.volume {
            self.command(Command::SetVolume(self.volume));
        }
        text(
            ui.painter(),
            pos2(r.right() - 10.0, y + 52.0),
            Align2::RIGHT_CENTER,
            &format!("{volume}%"),
            11.0,
            MUTED,
        );
        let control_x = x + 83.0;
        let control_width = r.right() - control_x - 9.0;
        let row = |at: f32| rect(control_x, y + at, control_width, 27.0);
        for (label, offset) in [("FPS Limiter", 80.0), ("Scaling", 117.0)] {
            text(
                ui.painter(),
                pos2(x, y + offset + 13.5),
                Align2::LEFT_CENTER,
                label,
                12.8,
                TEXT,
            );
        }
        let fps_row = row(80.0);
        for (i, fps) in Fps::ALL.into_iter().enumerate() {
            if segment(ui, fps_row, i, 3, fps.label(), config.fps == fps) {
                self.command(Command::SetFps(fps));
            }
        }
        let scaling_row = row(117.0);
        for (i, scaling) in Scaling::ALL.into_iter().enumerate() {
            if segment(
                ui,
                scaling_row,
                i,
                4,
                scaling.label(),
                config.scaling == scaling,
            ) {
                self.command(Command::SetScaling(scaling));
            }
        }
        icon(ui, rect(x + 1.0, y + 157.0, 17.0, 17.0), "displays");
        text(
            ui.painter(),
            pos2(x + 25.0, y + 166.0),
            Align2::LEFT_CENTER,
            "Displays",
            12.8,
            TEXT,
        );
        let mut select = child(ui, row(153.0), "display-target");
        let total = self.snapshot.displays.len();
        let all = format!("All Monitors ({total})");
        let display_label = self
            .snapshot
            .displays
            .iter()
            .find(|display| display.id == self.target)
            .map_or(all.as_str(), |display| display.label());
        ComboBox::from_id_salt("target")
            .selected_text(display_label)
            .width(control_width)
            .show_ui(&mut select, |ui| {
                ui.selectable_value(&mut self.target, String::new(), &all);
                for display in &self.snapshot.displays {
                    ui.selectable_value(&mut self.target, display.id.clone(), display.label());
                }
            });
    }

    fn audio(&mut self, ui: &mut Ui) {
        group(ui, "System audio", |ui| {
            let enabled = self.snapshot.config.audio_reactive;
            if setting(ui, "WASAPI loopback", enabled) {
                self.command(Command::SetAudio(!enabled));
            }
            ui.label(
                RichText::new("Send playback-device audio levels to wallpaper shaders.")
                    .color(MUTED),
            );
            let response = ui.add(
                Slider::new(&mut self.gain, 0.0..=3.0)
                    .fixed_decimals(2)
                    .text("Reactivity gain"),
            );
            if slider_commit(ui, &response) && self.gain != self.snapshot.config.audio_gain {
                self.command(Command::SetAudioGain(self.gain));
            }
        });
        group(ui, "Live audio levels", |ui| {
            for (label, value) in ["Bass", "Mid", "Treble"]
                .into_iter()
                .zip(self.snapshot.telemetry.audio)
            {
                let level = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.label(label);
                ui.add(
                    egui::ProgressBar::new(level)
                        .fill(ACCENT)
                        .desired_width(ui.available_width() - 8.0),
                );
            }
        });
    }

    fn displays(&mut self, ui: &mut Ui) {
        let config = self.snapshot.config.clone();
        group(ui, "Wallpaper layout", |ui| {
            let spanning = config.scaling == Scaling::Span;
            if setting(ui, "Span across monitors", spanning) {
                self.command(Command::SetScaling(if spanning {
                    Scaling::Fill
                } else {
                    Scaling::Span
                }));
            }
        });
        if self.snapshot.displays.is_empty() {
            ui.label(RichText::new("Waiting for display information").color(MUTED));
        }
        for display in self.snapshot.displays.clone() {
            let title = if display.primary {
                format!("{} · Primary", display.label())
            } else {
                display.label().to_string()
            };
            group(ui, &title, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} × {}  ·  {} DPI",
                        display.width, display.height, display.dpi
                    ))
                    .color(MUTED),
                );
                let id = config.assigned(&display.id);
                let assigned = config
                    .wallpaper(id)
                    .map_or("No wallpaper", |item| item.title.as_str());
                ComboBox::from_id_salt(&display.id)
                    .selected_text(assigned)
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for item in &config.library {
                            if ui.selectable_label(id == item.id, &item.title).clicked() {
                                self.target = display.id.clone();
                                self.select_or_apply(item.id.clone(), true);
                            }
                        }
                    });
                if config.assignments.contains_key(&display.id)
                    && ui.button("Use all-monitor wallpaper").clicked()
                {
                    self.command(Command::ClearAssignment(display.id));
                }
            });
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        group(ui, "Windows integration", |ui| {
            let startup = self.snapshot.startup;
            if setting(ui, "Start LumenWall with Windows", startup) {
                self.command(Command::SetStartup(!startup));
            }
            let hotkey = self.snapshot.config.hotkey;
            if setting(ui, "Next wallpaper hotkey · Ctrl+Alt+Right", hotkey) {
                self.command(Command::SetHotkey(!hotkey));
            }
            if ui.button("Open configuration folder").clicked()
                && let Err(error) = config_dir().and_then(|path| {
                    std::fs::create_dir_all(&path)?;
                    let explorer = system_executable("explorer.exe")?;
                    Process::new(explorer).arg(path).spawn()?;
                    Ok(())
                })
            {
                self.external_error(error.to_string());
            }
        });
        group(ui, "Automatic pausing", |ui| {
            let fullscreen = self.snapshot.config.pause_fullscreen;
            if setting(ui, "Pause for fullscreen apps", fullscreen) {
                self.command(Command::SetFullscreenPause(!fullscreen));
            }
            ui.label(
                RichText::new("Hold playback while a game or video owns the whole screen.")
                    .color(MUTED),
            );
            let battery = self.snapshot.config.pause_battery;
            if setting(ui, "Pause on battery", battery) {
                self.command(Command::SetBatteryPause(!battery));
            }
        });
        group(ui, "Shader playback", |ui| {
            let speed = ui.add(
                Slider::new(&mut self.speed, 0.1..=3.0)
                    .fixed_decimals(2)
                    .suffix("×")
                    .text("Speed"),
            );
            if slider_commit(ui, &speed) && self.speed != self.snapshot.config.shader_speed {
                self.command(Command::SetShaderSpeed(self.speed));
            }
            ui.horizontal(|ui| {
                ui.label("Tint");
                let response = ui.color_edit_button_srgb(&mut self.color);
                // Commit once, when the picker is released or closed, instead of
                // writing the configuration file on every frame of a drag.
                if slider_commit(ui, &response) && self.color != self.snapshot.config.shader_color {
                    self.command(Command::SetShaderColor(self.color));
                }
                if ui.button("Reset tint").clicked() {
                    self.color = [255; 3];
                    self.command(Command::SetShaderColor(self.color));
                }
            });
        });
    }

    pub(super) fn draw_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let heading = match dialog {
            Dialog::Rename { .. } => "Rename wallpaper",
            Dialog::Remove { .. } => "Remove wallpaper",
        };
        let mut keep = true;
        let mut confirmed = None;
        egui::Window::new(heading)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                match &mut dialog {
                    Dialog::Rename { id, title } => {
                        let field = ui.add(TextEdit::singleline(title).desired_width(275.0));
                        if ui
                            .add_enabled(!title.trim().is_empty(), Button::new("Save name"))
                            .clicked()
                            || (field.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter))
                                && !title.trim().is_empty())
                        {
                            confirmed = Some(Command::Rename {
                                id: id.clone(),
                                title: title.clone(),
                            });
                        }
                    }
                    Dialog::Remove { id, title } => {
                        ui.label(format!("Remove {title} from your library?"));
                        if ui.button("Remove wallpaper").clicked() {
                            confirmed = Some(Command::Remove(id.clone()));
                        }
                    }
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    keep = false;
                }
            });
        if let Some(command) = confirmed {
            self.command(command);
        } else if keep {
            self.dialog = Some(dialog);
        }
    }

    pub(super) fn notifications(&mut self, ui: &mut Ui, area: Rect) {
        let fallback = if self.connected {
            self.snapshot
                .telemetry
                .error
                .as_deref()
                .map(|error| (error, true))
        } else if let Some(error) = self.connection_error.as_deref() {
            Some((error, true))
        } else {
            Some(("Connecting to the wallpaper daemon…", false))
        };
        let current = self
            .notice
            .as_ref()
            .and_then(|(message, error, time)| {
                (time.elapsed() < Duration::from_secs(if *error { 14 } else { 4 }))
                    .then_some((message.as_str(), *error))
            })
            .or(fallback);
        if let Some((message, error)) = current {
            let r = rect(
                area.left() + 16.0,
                area.bottom() - 46.0,
                area.width() - 32.0,
                34.0,
            );
            let mut top = child(ui, r, "notice");
            top.set_clip_rect(r);
            style::panel(top.painter(), r, 8);
            style::clipped_text(
                top.painter(),
                r.shrink2(vec2(11.0, 1.0)),
                message,
                12.0,
                if error {
                    Color32::from_rgb(247, 171, 177)
                } else {
                    TEXT
                },
            );
            top.interact(r, top.scope_id().with("message"), Sense::hover())
                .on_hover_text(message);
        }
    }

    pub(super) fn external_error(&mut self, message: String) {
        self.notice = Some((message, true, std::time::Instant::now()));
    }
}

fn slider_commit(ui: &Ui, response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !ui.input(|input| input.pointer.any_down()))
}

fn segment(ui: &mut Ui, r: Rect, index: usize, count: usize, label: &str, selected: bool) -> bool {
    let w = (r.width() - (count - 1) as f32 * 4.0) / count as f32;
    let r = rect(r.left() + index as f32 * (w + 4.0), r.top(), w, r.height());
    let response = ui.put(
        r,
        Button::new(RichText::new(label).color(Color32::TRANSPARENT))
            .min_size(r.size())
            .frame(false)
            .truncate(),
    );
    if selected {
        style::purple(ui.painter(), r, 6, false);
    } else {
        style::panel(ui.painter(), r, 6);
    }
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(r, 6, Color32::from_white_alpha(17));
    }
    text(
        ui.painter(),
        r.center(),
        Align2::CENTER_CENTER,
        label,
        11.5,
        TEXT,
    );
    response.clicked()
}

fn section_heading(ui: &Ui, r: Rect, symbol: &str, title: &str) {
    icon(
        ui,
        rect(r.left() + 10.0, r.top() + 12.0, 17.0, 17.0),
        symbol,
    );
    text(
        ui.painter(),
        pos2(r.left() + 36.0, r.top() + 20.0),
        Align2::LEFT_CENTER,
        title,
        14.5,
        TEXT,
    );
}

fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(Color32::from_rgb(31, 29, 44))
        .stroke(Stroke::new(1.0, EDGE))
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 10.0).max(200.0));
            ui.heading(title);
            ui.add_space(5.0);
            content(ui);
        });
    ui.add_space(4.0);
}

fn setting(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    text(
        ui.painter(),
        pos2(r.left(), r.center().y),
        Align2::LEFT_CENTER,
        label,
        14.0,
        TEXT,
    );
    let switch = rect(r.right() - 36.0, r.center().y - 10.0, 34.0, 20.0);
    toggle(ui, switch, label, enabled).clicked() || response.clicked()
}
