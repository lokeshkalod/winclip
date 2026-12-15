use crate::daemon::send_request;
use crate::protocol::{ClipboardContent, ClipboardItem, Request, Response};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use eframe::egui;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn run_popup() -> Result<(), eframe::Error> {
    let items = match send_request(&Request::GetHistory) {
        Ok(Response::History(list)) => list,
        _ => Vec::new(),
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([368.0, 460.0])
            .with_min_inner_size([340.0, 320.0])
            .with_decorations(false)
            .with_always_on_top()
            .with_transparent(true)
            .with_resizable(false),
        ..Default::default()
    };

    eframe::run_native(
        "Clipboard",
        options,
        Box::new(move |cc| Ok(Box::new(WinClipApp::new(cc, items)))),
    )
}

struct ThemeColors {
    bg: egui::Color32,
    border: egui::Color32,
    card_bg: egui::Color32,
    card_hover: egui::Color32,
    text_primary: egui::Color32,
    text_muted: egui::Color32,
    accent: egui::Color32,
    pill_bg: egui::Color32,
    pill_hover: egui::Color32,
    danger: egui::Color32,
}

impl ThemeColors {
    fn dark() -> Self {
        Self {
            bg: egui::Color32::from_rgba_unmultiplied(32, 32, 32, 248),
            border: egui::Color32::from_rgb(58, 58, 58),
            card_bg: egui::Color32::from_rgb(43, 43, 43),
            card_hover: egui::Color32::from_rgb(54, 54, 54),
            text_primary: egui::Color32::from_rgb(245, 245, 245),
            text_muted: egui::Color32::from_rgb(160, 160, 160),
            accent: egui::Color32::from_rgb(96, 205, 255), // Windows 11 Accent Blue
            pill_bg: egui::Color32::from_rgb(52, 52, 52),
            pill_hover: egui::Color32::from_rgb(68, 68, 68),
            danger: egui::Color32::from_rgb(255, 110, 110),
        }
    }

    fn light() -> Self {
        Self {
            bg: egui::Color32::from_rgba_unmultiplied(243, 243, 243, 250),
            border: egui::Color32::from_rgb(214, 214, 214),
            card_bg: egui::Color32::from_rgb(255, 255, 255),
            card_hover: egui::Color32::from_rgb(247, 249, 252),
            text_primary: egui::Color32::from_rgb(27, 27, 27),
            text_muted: egui::Color32::from_rgb(110, 110, 110),
            accent: egui::Color32::from_rgb(0, 103, 192), // Windows 11 Light Accent Blue
            pill_bg: egui::Color32::from_rgb(230, 230, 230),
            pill_hover: egui::Color32::from_rgb(215, 215, 215),
            danger: egui::Color32::from_rgb(196, 43, 28),
        }
    }
}

struct WinClipApp {
    items: Vec<ClipboardItem>,
    textures: HashMap<u64, egui::TextureHandle>,
    selected_idx: usize,
    search_query: String,
    focus_search: bool,
    dark_mode: bool,
    was_focused: bool,
    daemon_connected: bool,
}

impl WinClipApp {
    fn new(cc: &eframe::CreationContext<'_>, items: Vec<ClipboardItem>) -> Self {
        let dark_mode = cc.egui_ctx.style().visuals.dark_mode;
        let daemon_connected = send_request(&Request::Ping).is_ok();
        Self {
            items,
            textures: HashMap::new(),
            selected_idx: 0,
            search_query: String::new(),
            focus_search: false,
            dark_mode,
            was_focused: false,
            daemon_connected,
        }
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let q = self.search_query.trim().to_lowercase();
        let mut indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if q.is_empty() {
                    return true;
                }
                match &item.content {
                    ClipboardContent::Text(t) => t.to_lowercase().contains(&q),
                    ClipboardContent::Image { width, height, .. } => {
                        format!("image {width}x{height}").contains(&q)
                    }
                }
            })
            .map(|(idx, _)| idx)
            .collect();

        // Keep pinned items first, just like quick-access pinned entries, preserving recency within groups.
        indices.sort_by_key(|&i| !self.items[i].pinned);
        indices
    }

    fn select_and_close(&self, ctx: &egui::Context, id: u64) {
        let _ = send_request(&Request::SelectItem(id));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn toggle_pin(&mut self, id: u64) {
        if send_request(&Request::TogglePin(id)).is_ok() {
            if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                item.pinned = !item.pinned;
            }
        }
    }

    fn delete_item(&mut self, id: u64) {
        if send_request(&Request::DeleteItem(id)).is_ok() {
            self.items.retain(|i| i.id != id);
            self.textures.remove(&id);
        }
    }

    fn clear_unpinned(&mut self) {
        if send_request(&Request::ClearUnpinned).is_ok() {
            self.items.retain(|i| i.pinned);
            let valid_ids: Vec<u64> = self.items.iter().map(|i| i.id).collect();
            self.textures.retain(|k, _| valid_ids.contains(k));
        }
    }
}

impl eframe::App for WinClipApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let theme = if self.dark_mode {
            ThemeColors::dark()
        } else {
            ThemeColors::light()
        };

        // Close automatically when clicking outside (like Windows Win+V).
        let is_focused = ctx.input(|i| i.focused);
        if is_focused {
            self.was_focused = true;
        } else if self.was_focused {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let visible_indices = self.filtered_indices();
        if self.selected_idx >= visible_indices.len() && !visible_indices.is_empty() {
            self.selected_idx = visible_indices.len() - 1;
        }

        // Keyboard shortcuts: Esc, Up/Down, Enter, Delete, Ctrl+P, /
        let mut action_select: Option<u64> = None;
        let mut action_pin: Option<u64> = None;
        let mut action_delete: Option<u64> = None;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if i.key_pressed(egui::Key::ArrowDown) && !visible_indices.is_empty() {
                self.selected_idx = (self.selected_idx + 1).min(visible_indices.len() - 1);
            }
            if i.key_pressed(egui::Key::ArrowUp) && !visible_indices.is_empty() {
                self.selected_idx = self.selected_idx.saturating_sub(1);
            }
            if i.key_pressed(egui::Key::Enter) && !visible_indices.is_empty() {
                let real_idx = visible_indices[self.selected_idx];
                action_select = Some(self.items[real_idx].id);
            }
            if i.key_pressed(egui::Key::Delete) && !visible_indices.is_empty() {
                let real_idx = visible_indices[self.selected_idx];
                action_delete = Some(self.items[real_idx].id);
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::P) && !visible_indices.is_empty() {
                let real_idx = visible_indices[self.selected_idx];
                action_pin = Some(self.items[real_idx].id);
            }
            if i.key_pressed(egui::Key::Slash) {
                self.focus_search = true;
            }
        });

        if let Some(id) = action_select {
            self.select_and_close(ctx, id);
            return;
        }
        if let Some(id) = action_pin {
            self.toggle_pin(id);
        }
        if let Some(id) = action_delete {
            self.delete_item(id);
        }

        let visible_indices = self.filtered_indices();

        let outer_frame = egui::Frame::none()
            .fill(theme.bg)
            .stroke(egui::Stroke::new(1.0, theme.border))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::same(14.0));

        egui::CentralPanel::default()
            .frame(outer_frame)
            .show(ctx, |ui| {
                // Draggable Windows 11-style Header Bar
                let header_resp = ui
                    .horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Clipboard")
                                .size(16.0)
                                .strong()
                                .color(theme.text_primary),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Close button
                            let close_btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new("✕").size(13.0).color(theme.text_muted),
                                )
                                .frame(false)
                                .min_size(egui::vec2(24.0, 24.0)),
                            );
                            if close_btn.clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }

                            // Theme toggle
                            let theme_label = if self.dark_mode { "☀" } else { "🌙" };
                            let theme_btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new(theme_label)
                                        .size(13.0)
                                        .color(theme.text_muted),
                                )
                                .frame(false)
                                .min_size(egui::vec2(24.0, 24.0)),
                            );
                            if theme_btn.on_hover_text("Toggle theme").clicked() {
                                self.dark_mode = !self.dark_mode;
                            }

                            // "Clear all" pill button (like Windows 11)
                            let clear_btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new("Clear all")
                                        .size(12.0)
                                        .color(theme.text_primary),
                                )
                                .fill(theme.pill_bg)
                                .rounding(egui::Rounding::same(6.0))
                                .min_size(egui::vec2(68.0, 24.0)),
                            );
                            if clear_btn.on_hover_text("Clear unpinned items").clicked() {
                                self.clear_unpinned();
                            }
                        });
                    })
                    .response;

                if header_resp.interact(egui::Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.add_space(8.0);

                // Compact search bar
                let search_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text("Search clipboard... ( / )")
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(10.0, 6.0)),
                );
                if self.focus_search {
                    search_resp.request_focus();
                    self.focus_search = false;
                }

                ui.add_space(10.0);

                if !self.daemon_connected {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.0);
                            ui.label(
                                egui::RichText::new("Background service not running")
                                    .size(14.0)
                                    .strong()
                                    .color(theme.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new("Run `winclip daemon` first to record history.")
                                    .size(12.0)
                                    .color(theme.text_muted),
                            );
                        });
                    });
                    return;
                }

                if visible_indices.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(50.0);
                            ui.label(
                                egui::RichText::new("Nothing here yet")
                                    .size(15.0)
                                    .strong()
                                    .color(theme.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "You'll see your clipboard history here once you've copied something.",
                                )
                                .size(12.0)
                                .color(theme.text_muted),
                            );
                        });
                    });
                    return;
                }

                // Scrollable list of Windows-style clipboard cards
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut clicked_select: Option<u64> = None;
                        let mut clicked_pin: Option<u64> = None;
                        let mut clicked_delete: Option<u64> = None;

                        for (vis_pos, &real_idx) in visible_indices.iter().enumerate() {
                            let item = &self.items[real_idx];
                            let is_selected = vis_pos == self.selected_idx;

                            let card_stroke = if is_selected {
                                egui::Stroke::new(1.5, theme.accent)
                            } else {
                                egui::Stroke::new(1.0, theme.border)
                            };

                            let card_frame = egui::Frame::none()
                                .fill(theme.card_bg)
                                .stroke(card_stroke)
                                .rounding(egui::Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(12.0, 10.0));

                            let card_resp = card_frame.show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    // Left content area
                                    ui.vertical(|ui| {
                                        ui.set_max_width(ui.available_width() - 56.0);
                                        match &item.content {
                                            ClipboardContent::Text(text) => {
                                                let preview = truncate_preview(text, 180, 4);
                                                ui.label(
                                                    egui::RichText::new(preview)
                                                        .size(13.0)
                                                        .color(theme.text_primary),
                                                );
                                            }
                                            ClipboardContent::Image {
                                                width,
                                                height,
                                                rgba_base64,
                                            } => {
                                                let tex = self.textures.entry(item.id).or_insert_with(|| {
                                                    let bytes = B64.decode(rgba_base64).unwrap_or_default();
                                                    let color_img = if bytes.len() >= width * height * 4 {
                                                        egui::ColorImage::from_rgba_unmultiplied(
                                                            [*width, *height],
                                                            &bytes[..width * height * 4],
                                                        )
                                                    } else {
                                                        egui::ColorImage::example()
                                                    };
                                                    ctx.load_texture(
                                                        format!("clip_img_{}", item.id),
                                                        color_img,
                                                        egui::TextureOptions::LINEAR,
                                                    )
                                                });
                                                let max_w = ui.available_width().min(220.0);
                                                let aspect = *height as f32 / (*width as f32).max(1.0);
                                                let disp_h = (max_w * aspect).min(96.0);
                                                let disp_w = disp_h / aspect.max(0.01);
                                                ui.image((tex.id(), egui::vec2(disp_w, disp_h)));
                                                ui.add_space(3.0);
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "Image • {}×{}",
                                                        width, height
                                                    ))
                                                    .size(11.0)
                                                    .color(theme.text_muted),
                                                );
                                            }
                                        }

                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(format_age(item.timestamp_secs))
                                                .size(10.5)
                                                .color(theme.text_muted),
                                        );
                                    });

                                    // Right action buttons (Pin & Delete)
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Min),
                                        |ui| {
                                            // Delete button
                                            let del_btn = ui.add(
                                                egui::Button::new(
                                                    egui::RichText::new("✕")
                                                        .size(12.0)
                                                        .color(theme.text_muted),
                                                )
                                                .frame(false)
                                                .min_size(egui::vec2(22.0, 22.0)),
                                            );
                                            if del_btn.hovered() {
                                                draw_icon_bg(ui, del_btn.rect, theme.pill_hover);
                                            }
                                            if del_btn.on_hover_text("Delete (Del)").clicked() {
                                                clicked_delete = Some(item.id);
                                            }

                                            // Pin button
                                            let pin_color = if item.pinned {
                                                theme.accent
                                            } else {
                                                theme.text_muted
                                            };
                                            let pin_symbol = if item.pinned { "●" } else { "○" };
                                            let pin_btn = ui.add(
                                                egui::Button::new(
                                                    egui::RichText::new(pin_symbol)
                                                        .size(13.0)
                                                        .color(pin_color),
                                                )
                                                .frame(false)
                                                .min_size(egui::vec2(22.0, 22.0)),
                                            );
                                            if pin_btn
                                                .on_hover_text(if item.pinned {
                                                    "Unpin (Ctrl+P)"
                                                } else {
                                                    "Pin (Ctrl+P)"
                                                })
                                                .clicked()
                                            {
                                                clicked_pin = Some(item.id);
                                            }
                                        },
                                    );
                                });
                            });

                            let card_click = card_resp.response.interact(egui::Sense::click());
                            if card_click.hovered() {
                                self.selected_idx = vis_pos;
                            }
                            if card_click.clicked()
                                && clicked_pin.is_none()
                                && clicked_delete.is_none()
                            {
                                clicked_select = Some(item.id);
                            }

                            ui.add_space(6.0);
                        }

                        if let Some(id) = clicked_select {
                            self.select_and_close(ctx, id);
                        }
                        if let Some(id) = clicked_pin {
                            self.toggle_pin(id);
                        }
                        if let Some(id) = clicked_delete {
                            self.delete_item(id);
                        }
                    });
            });
    }
}

fn draw_icon_bg(ui: &egui::Ui, rect: egui::Rect, color: egui::Color32) {
    ui.painter().rect_filled(rect, 4.0, color);
}

fn truncate_preview(text: &str, max_chars: usize, max_lines: usize) -> String {
    let mut out = String::new();
    let mut line_count = 0usize;
    let mut char_count = 0usize;

    for line in text.lines() {
        if line_count >= max_lines {
            out.push_str("...");
            break;
        }
        if line_count > 0 {
            out.push('\n');
        }
        for ch in line.chars() {
            if char_count >= max_chars {
                out.push_str("...");
                return out;
            }
            out.push(ch);
            char_count += 1;
        }
        line_count += 1;
    }
    out
}

fn format_age(timestamp_secs: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let diff = now.saturating_sub(timestamp_secs);
    if diff < 60 {
        "Just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}
