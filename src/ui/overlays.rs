/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Everything that floats over the page: the command bar, panels, menus, dialogs, the
//! extension popup, toasts and tooltips.

use std::sync::Arc;

use egui::{
    Align2, Area, Color32, FontId, Frame, Id, Key, Margin, Order, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, vec2,
};
use servo::{ContextMenuItem, SelectElementOptionOrOptgroup, SimpleDialog};

use super::icons::{self, Icon};
use super::theme::{MARGIN, Palette, SIDEBAR_WIDTH};
use super::{Panel, UiAction, UiState, View};

const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Google", "https://www.google.com/search?q=%s"),
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("Brave Search", "https://search.brave.com/search?q=%s"),
    ("Startpage", "https://www.startpage.com/do/search?q=%s"),
    ("Ecosia", "https://www.ecosia.org/search?q=%s"),
];

pub fn draw(ui: &mut Ui, view: &View, st: &mut UiState, out: &mut Vec<UiAction>) {
    let ctx = ui.ctx().clone();
    let palette = st.palette;

    popup(&ctx, view, st, out);
    page_menu(&ctx, st, &palette, out);
    select_popup(&ctx, st, &palette, out);
    page_dialog(&ctx, st, &palette, out);
    auth_dialog(&ctx, st, &palette, out);
    match st.panel {
        Some(Panel::Extensions) => extensions_panel(&ctx, view, st, &palette, out),
        Some(Panel::Settings) => settings_panel(&ctx, view, st, &palette, out),
        None => {},
    }
    command_bar(&ctx, view, st, &palette, out);
    toasts(&ctx, view, st, &palette);
    tooltip(&ctx, st, &palette);
}

fn panel_frame(palette: &Palette) -> Frame {
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.panel_border))
        .corner_radius(12)
        .inner_margin(Margin::same(10))
        .shadow(egui::Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
}

/// True when the pointer was pressed this frame outside `rect`.
fn pressed_outside(ctx: &egui::Context, rect: Rect) -> bool {
    ctx.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
    })
}

fn escape(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.key_pressed(Key::Escape))
}

// --- Command bar ----------------------------------------------------------------------------

enum Suggestion {
    Go(String),
    Search(String),
    Tab(crate::tabs::TabId, String),
}

fn looks_like_url(text: &str) -> bool {
    let text = text.trim();
    if text.contains(' ') {
        return false;
    }
    text.contains("://")
        || text.starts_with("localhost")
        || text.starts_with("about:")
        || text.starts_with("file:")
        || (text.contains('.') && !text.ends_with('.') && !text.starts_with('.'))
}

fn command_bar(ctx: &egui::Context, view: &View, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let Some(bar) = st.command_bar.as_mut() else {
        return;
    };
    let screen = ctx.content_rect();
    let width = (st.content_rect.width() * 0.6).clamp(420.0, 680.0);
    let pos = Pos2::new(
        st.content_rect.center().x - width / 2.0,
        st.content_rect.min.y + st.content_rect.height() * 0.18,
    );

    // Dim the page behind the bar, as Zen does.
    ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::unique("command-dim")))
        .rect_filled(screen, 0, Color32::from_black_alpha(70));

    let query = bar.text.trim().to_owned();
    let mut suggestions = Vec::new();
    if !query.is_empty() {
        if looks_like_url(&query) {
            suggestions.push(Suggestion::Go(query.clone()));
            suggestions.push(Suggestion::Search(query.clone()));
        } else {
            suggestions.push(Suggestion::Search(query.clone()));
        }
        let lower = query.to_lowercase();
        for tab in &view.tabs.tabs {
            if suggestions.len() >= 8 {
                break;
            }
            let url = tab.url.as_str();
            if tab.title.to_lowercase().contains(&lower) || url.to_lowercase().contains(&lower) {
                suggestions.push(Suggestion::Tab(tab.id, tab.title.clone()));
            }
        }
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
        bar.selected = (bar.selected + 1).min(suggestions.len().saturating_sub(1));
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
        bar.selected = bar.selected.saturating_sub(1);
    }
    bar.selected = bar.selected.min(suggestions.len().saturating_sub(1));

    let mut chosen: Option<usize> = None;
    let mut close = escape(ctx);
    let response = Area::new(Id::unique("command-bar"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            panel_frame(palette).inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.set_width(width - 16.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 32.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Search, palette.text_dim);
                    let edit = egui::TextEdit::singleline(&mut bar.text)
                        .frame(Frame::NONE)
                        .font(FontId::proportional(17.0))
                        .desired_width(f32::INFINITY)
                        .hint_text(if bar.new_tab { "Search or enter address — opens in a new tab" } else { "Search or enter address" })
                        .text_color(palette.text);
                    let response = ui.add(edit);
                    if bar.just_opened {
                        response.request_focus();
                        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                            let range = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(bar.text.chars().count()),
                            );
                            state.cursor.set_char_range(Some(range));
                            state.store(ui.ctx(), response.id);
                        }
                        bar.just_opened = false;
                    }
                    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        chosen = Some(bar.selected);
                    }
                });
                if !suggestions.is_empty() {
                    ui.add_space(4.0);
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.cursor().min.y,
                        Stroke::new(1.0, palette.separator),
                    );
                    ui.add_space(4.0);
                }
                for (i, suggestion) in suggestions.iter().enumerate() {
                    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                    if i == bar.selected || response.hovered() {
                        ui.painter().rect_filled(r, 8, if i == bar.selected { palette.active } else { palette.hover });
                    }
                    let (icon, title, detail) = match suggestion {
                        Suggestion::Go(url) => (Icon::Globe, url.clone(), "Open"),
                        Suggestion::Search(q) => (Icon::Search, q.clone(), "Search"),
                        Suggestion::Tab(_, title) => (Icon::Sidebar, title.clone(), "Switch to tab"),
                    };
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(Pos2::new(r.min.x + 18.0, r.center().y), vec2(20.0, 20.0)),
                        icon,
                        palette.text_dim,
                    );
                    let galley = ui.painter().layout_no_wrap(detail.to_owned(), FontId::proportional(12.0), palette.text_faint);
                    let detail_w = galley.size().x;
                    ui.painter().galley(
                        Pos2::new(r.max.x - detail_w - 10.0, r.center().y - galley.size().y / 2.0),
                        galley,
                        palette.text_faint,
                    );
                    let text_rect = Rect::from_min_max(
                        Pos2::new(r.min.x + 36.0, r.min.y),
                        Pos2::new(r.max.x - detail_w - 20.0, r.max.y),
                    );
                    let galley = ui.painter().layout_no_wrap(title, FontId::proportional(14.0), palette.text);
                    ui.painter().with_clip_rect(text_rect).galley(
                        Pos2::new(text_rect.min.x, r.center().y - galley.size().y / 2.0),
                        galley,
                        palette.text,
                    );
                    if response.clicked() {
                        chosen = Some(i);
                    }
                }
            });
        });
    let rect = response.response.rect;
    st.overlay_rects.push(screen);
    if pressed_outside(ctx, rect) {
        close = true;
    }

    if let Some(index) = chosen {
        let new_tab = bar.new_tab;
        match suggestions.get(index) {
            Some(Suggestion::Go(text)) => out.push(if new_tab { UiAction::OpenInNewTab(text.clone()) } else { UiAction::Navigate(text.clone()) }),
            Some(Suggestion::Search(q)) => {
                // Force a search even when the text looks like an address.
                let encoded = percent_encoding::utf8_percent_encode(q, percent_encoding::NON_ALPHANUMERIC).to_string();
                let url = view.settings.search_url.replace("%s", &encoded);
                out.push(if new_tab { UiAction::OpenInNewTab(url) } else { UiAction::Navigate(url) });
            },
            Some(Suggestion::Tab(id, _)) => out.push(UiAction::Activate(*id)),
            None => {},
        }
        close = true;
        out.push(UiAction::FocusContent);
    }
    if close {
        st.command_bar = None;
    }
}

// --- Panels ---------------------------------------------------------------------------------

fn panel_area(ctx: &egui::Context, st: &mut UiState, id: &str, width: f32, palette: &Palette, add: impl FnOnce(&mut Ui)) {
    let screen = ctx.content_rect();
    let x = if st.content_rect.min.x > SIDEBAR_WIDTH * 0.5 { MARGIN } else { MARGIN * 2.0 };
    let response = Area::new(Id::unique(id))
        .order(Order::Foreground)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(Pos2::new(screen.min.x + x, screen.max.y - 48.0))
        .constrain(true)
        .show(ctx, |ui| {
            panel_frame(palette).show(ui, |ui| {
                ui.set_width(width);
                ui.set_max_height(screen.height() - 80.0);
                add(ui);
            });
        });
    let rect = response.response.rect;
    st.overlay_rects.push(rect);
    // Clicking the footer buttons toggles the panel itself; don't fight that.
    let footer = Rect::from_min_max(Pos2::new(screen.min.x, screen.max.y - 46.0), Pos2::new(screen.min.x + SIDEBAR_WIDTH, screen.max.y));
    if escape(ctx) || (pressed_outside(ctx, rect) && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| footer.contains(p)))) {
        st.panel = None;
    }
}

fn heading(ui: &mut Ui, text: &str, palette: &Palette) {
    ui.label(RichText::new(text).size(15.0).strong().color(palette.text));
    ui.add_space(4.0);
}

fn extensions_panel(ctx: &egui::Context, view: &View, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let palette = *palette;
    let mut close_panel = false;
    panel_area(ctx, st, "extensions-panel", 330.0, &palette, |ui| {
        heading(ui, "Extensions", &palette);
        if view.extensions.is_empty() {
            ui.label(
                RichText::new("No extensions yet. Install a .xpi, .crx or .zip file, or drop one onto the window.")
                    .color(palette.text_dim),
            );
        }
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for ext in view.extensions {
                ui.add_space(4.0);
                Frame::new()
                    .fill(palette.field)
                    .corner_radius(10)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                            match &ext.icon {
                                Some(texture) => {
                                    let tint = if ext.enabled { Color32::WHITE } else { Color32::from_white_alpha(90) };
                                    ui.painter().image(texture.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                                },
                                None => icons::paint(ui.painter(), r, Icon::Puzzle, palette.text_dim),
                            }
                            ui.vertical(|ui| {
                                let color = if ext.enabled { palette.text } else { palette.text_dim };
                                ui.label(RichText::new(&ext.name).strong().color(color));
                                ui.label(RichText::new(format!("Version {}", ext.version)).size(11.0).color(palette.text_faint));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let mut enabled = ext.enabled;
                                if toggle(ui, &mut enabled, &palette).changed() {
                                    out.push(UiAction::ExtensionSetEnabled(ext.id.clone(), enabled));
                                }
                            });
                        });
                        if !ext.description.is_empty() {
                            ui.label(RichText::new(&ext.description).size(12.0).color(palette.text_dim));
                        }
                        if ext.rule_count > 0 {
                            ui.label(
                                RichText::new(format!("{} network rules active", ext.rule_count))
                                    .size(11.0)
                                    .color(palette.text_faint),
                            );
                        }
                        for warning in &ext.warnings {
                            ui.label(RichText::new(format!("⚠ {warning}")).size(11.0).color(palette.danger));
                        }
                        ui.horizontal(|ui| {
                            if ext.has_options && ext.enabled && ui.small_button("Options").clicked() {
                                out.push(UiAction::ExtensionOptions(ext.id.clone()));
                                close_panel = true;
                            }
                            if ui.small_button(RichText::new("Remove").color(palette.danger)).clicked() {
                                out.push(UiAction::ExtensionRemove(ext.id.clone()));
                            }
                        });
                    });
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Install from file…").clicked() {
                out.push(UiAction::ExtensionInstallFromFile);
            }
            if ui.button("Load unpacked…").clicked() {
                out.push(UiAction::ExtensionOpenFolder);
            }
        });
    });
    if close_panel {
        st.panel = None;
    }
}

fn settings_panel(ctx: &egui::Context, view: &View, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let palette = *palette;
    let mut settings = view.settings.clone();
    let mut changed = false;
    panel_area(ctx, st, "settings-panel", 320.0, &palette, |ui| {
        heading(ui, "Settings", &palette);

        ui.label(RichText::new("Look").color(palette.text_faint).size(11.5));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Compact mode").color(palette.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= toggle(ui, &mut settings.compact_mode, &palette).changed();
            });
        });
        ui.label(RichText::new("Hides the sidebar until the pointer reaches the left edge. Ctrl+Alt+C").size(11.0).color(palette.text_faint));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Show memory use").color(palette.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= toggle(ui, &mut settings.show_memory, &palette).changed();
            });
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Memory").color(palette.text_faint).size(11.5));
        ui.label(RichText::new("Unload tabs not used for").color(palette.text));
        let mut minutes = settings.unload_after_minutes;
        let response = ui.add(
            egui::Slider::new(&mut minutes, 0..=120)
                .suffix(" min")
                .custom_formatter(|v, _| if v == 0.0 { "never".to_owned() } else { format!("{v:.0}") }),
        );
        if response.changed() {
            settings.unload_after_minutes = minutes;
            changed = true;
        }
        ui.label(RichText::new("Unload background tabs when system memory use is above").color(palette.text));
        let mut percent = settings.low_memory_percent;
        if ui.add(egui::Slider::new(&mut percent, 50..=99).suffix(" %")).changed() {
            settings.low_memory_percent = percent;
            changed = true;
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Search").color(palette.text_faint).size(11.5));
        let current = SEARCH_ENGINES
            .iter()
            .find(|(_, url)| *url == settings.search_url)
            .map(|(name, _)| *name)
            .unwrap_or("Custom");
        egui::ComboBox::from_id_salt("search-engine")
            .selected_text(current)
            .width(200.0)
            .show_ui(ui, |ui| {
                for (name, url) in SEARCH_ENGINES {
                    if ui.selectable_label(settings.search_url == *url, *name).clicked() {
                        settings.search_url = (*url).to_owned();
                        changed = true;
                    }
                }
            });
        ui.label(RichText::new("Home page").color(palette.text));
        let home = ui.text_edit_singleline(&mut settings.home_url);
        if home.lost_focus() {
            changed = true;
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Privacy").color(palette.text_faint).size(11.5));
        ui.horizontal(|ui| {
            if ui.button("Clear cookies").clicked() {
                out.push(UiAction::ClearCookies);
            }
            if ui.button("Clear cache").clicked() {
                out.push(UiAction::ClearCache);
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Ren {} · Servo {}", env!("CARGO_PKG_VERSION"), "0.9"))
                .size(11.0)
                .color(palette.text_faint),
        );
    });
    if changed {
        out.push(UiAction::SettingsChanged(settings));
    }
}

/// A small on/off switch.
fn toggle(ui: &mut Ui, on: &mut bool, palette: &Palette) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.12);
    let fill = super::theme::lerp_color(palette.field.gamma_multiply(1.8), palette.accent, t);
    ui.painter().rect_filled(rect, 9, fill);
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
    ui.painter().circle_filled(Pos2::new(x, rect.center().y), 6.5, Color32::WHITE);
    response
}

// --- Page controls --------------------------------------------------------------------------

fn page_menu(ctx: &egui::Context, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let Some(menu) = &st.page_menu else {
        return;
    };
    let mut done = false;
    let response = Area::new(Id::unique("page-menu"))
        .order(Order::Foreground)
        .fixed_pos(menu.pos)
        .constrain(true)
        .show(ctx, |ui| {
            panel_frame(palette).inner_margin(Margin::same(5)).show(ui, |ui| {
                ui.set_width(230.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for item in menu.menu.items() {
                    match item {
                        ContextMenuItem::Item { label, action, enabled } => {
                            if menu_row(ui, label, *enabled, palette).clicked() {
                                out.push(UiAction::ContextMenuSelect(*action));
                                done = true;
                            }
                        },
                        ContextMenuItem::Separator => {
                            ui.separator();
                        },
                    }
                }
                if !menu.extension_items.is_empty() {
                    ui.separator();
                    for item in &menu.extension_items {
                        if menu_row(ui, &item.title, true, palette).clicked() {
                            out.push(UiAction::ContextMenuExtension(item.ext_id.clone(), item.item_id.clone()));
                            done = true;
                        }
                    }
                }
            });
        });
    let rect = response.response.rect;
    st.overlay_rects.push(rect);
    if !done && (escape(ctx) || pressed_outside(ctx, rect)) {
        out.push(UiAction::ContextMenuDismiss);
    }
}

fn menu_row(ui: &mut Ui, label: &str, enabled: bool, palette: &Palette) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && response.hovered() {
        ui.painter().rect_filled(r, 6, palette.hover);
    }
    ui.painter().text(
        Pos2::new(r.min.x + 10.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        if enabled { palette.text } else { palette.text_faint },
    );
    response
}

fn select_popup(ctx: &egui::Context, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let Some(select) = st.select.as_mut() else {
        return;
    };
    let multiple = select.control.allow_select_multiple();
    let mut selected = select.control.selected_options();
    let mut submit = false;
    let anchor = select.anchor;
    let response = Area::new(Id::unique("select-popup"))
        .order(Order::Foreground)
        .fixed_pos(anchor.left_bottom() + vec2(0.0, 2.0))
        .constrain(true)
        .show(ctx, |ui| {
            Frame::new()
                .fill(Color32::from_gray(250))
                .stroke(Stroke::new(1.0, Color32::from_gray(200)))
                .corner_radius(8)
                .inner_margin(Margin::same(4))
                .shadow(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(60) })
                .show(ui, |ui| {
                    ui.set_min_width(anchor.width().max(120.0));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        let mut row = |ui: &mut Ui, option: &servo::SelectElementOption, indent: f32| {
                            let is_selected = selected.contains(&option.id);
                            let (r, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 24.0),
                                if option.is_disabled { Sense::hover() } else { Sense::click() },
                            );
                            if is_selected {
                                ui.painter().rect_filled(r, 4, palette.accent.gamma_multiply(0.35));
                            } else if response.hovered() && !option.is_disabled {
                                ui.painter().rect_filled(r, 4, Color32::from_gray(225));
                            }
                            let color = if option.is_disabled { Color32::from_gray(160) } else { Color32::from_gray(25) };
                            ui.painter().text(
                                Pos2::new(r.min.x + 8.0 + indent, r.center().y),
                                Align2::LEFT_CENTER,
                                &option.label,
                                FontId::proportional(13.0),
                                color,
                            );
                            if response.clicked() {
                                if multiple {
                                    if let Some(i) = selected.iter().position(|id| *id == option.id) {
                                        selected.remove(i);
                                    } else {
                                        selected.push(option.id);
                                    }
                                } else {
                                    selected = vec![option.id];
                                    submit = true;
                                }
                            }
                        };
                        for entry in select.control.options() {
                            match entry {
                                SelectElementOptionOrOptgroup::Option(option) => row(ui, option, 0.0),
                                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                    ui.label(RichText::new(label).strong().size(12.0).color(Color32::from_gray(80)));
                                    for option in options {
                                        row(ui, option, 10.0);
                                    }
                                },
                            }
                        }
                    });
                    if multiple {
                        ui.add_space(4.0);
                        if ui.button("Done").clicked() {
                            submit = true;
                        }
                    }
                });
        });
    let rect = response.response.rect;
    st.overlay_rects.push(rect);
    if selected != select.control.selected_options() {
        select.control.select(selected.clone());
    }
    if submit {
        out.push(UiAction::SelectSubmit(selected));
    } else if escape(ctx) || pressed_outside(ctx, rect) {
        out.push(if multiple { UiAction::SelectSubmit(selected) } else { UiAction::SelectDismiss });
    }
}

/// A box centred over the page, with the page dimmed behind it.
fn page_modal(ctx: &egui::Context, st: &mut UiState, id: &str, palette: &Palette, add: impl FnOnce(&mut Ui)) -> Rect {
    let card = st.content_rect;
    ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::unique((id, "dim"))))
        .rect_filled(card, super::theme::CARD_RADIUS, Color32::from_black_alpha(90));
    st.overlay_rects.push(card);
    let response = Area::new(Id::unique(id))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(Pos2::new(card.center().x, card.min.y + 60.0))
        .show(ctx, |ui| {
            panel_frame(palette).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_width(380.0);
                add(ui);
            });
        });
    response.response.rect
}

fn page_dialog(ctx: &egui::Context, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let Some(mut state) = st.dialog.take() else {
        return;
    };
    let mut respond = None;
    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    page_modal(ctx, st, "page-dialog", palette, |ui| {
        // Page text must never look like browser text: say where it came from.
        ui.label(RichText::new(format!("{} says", state.origin)).size(12.0).color(palette.text_faint));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            ui.label(RichText::new(state.dialog.message()).color(palette.text));
        });
        if let SimpleDialog::Prompt(_) = &state.dialog {
            ui.add_space(6.0);
            let response = ui.add(egui::TextEdit::singleline(&mut state.input).desired_width(f32::INFINITY));
            response.request_focus();
        }
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("  OK  ").clicked() || enter {
                respond = Some(true);
            }
            if !matches!(state.dialog, SimpleDialog::Alert(_)) && ui.button("Cancel").clicked() {
                respond = Some(false);
            }
        });
    });
    if escape(ctx) {
        respond = Some(false);
    }
    st.dialog = Some(state);
    if let Some(ok) = respond {
        out.push(UiAction::DialogRespond(ok));
    }
}

fn auth_dialog(ctx: &egui::Context, st: &mut UiState, palette: &Palette, out: &mut Vec<UiAction>) {
    let Some(mut state) = st.auth.take() else {
        return;
    };
    let mut respond = None;
    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    page_modal(ctx, st, "auth-dialog", palette, |ui| {
        ui.label(RichText::new("Sign in").size(15.0).strong().color(palette.text));
        ui.label(RichText::new(format!("{} is asking for a username and password.", state.host)).color(palette.text_dim));
        ui.add_space(8.0);
        ui.label("Username");
        ui.add(egui::TextEdit::singleline(&mut state.username).desired_width(f32::INFINITY));
        ui.label("Password");
        ui.add(egui::TextEdit::singleline(&mut state.password).password(true).desired_width(f32::INFINITY));
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Sign in").clicked() || enter {
                respond = Some(Some((state.username.clone(), state.password.clone())));
            }
            if ui.button("Cancel").clicked() {
                respond = Some(None);
            }
        });
    });
    if escape(ctx) {
        respond = Some(None);
    }
    st.auth = Some(state);
    if let Some(answer) = respond {
        out.push(UiAction::AuthRespond(answer));
    }
}

// --- Extension popup ------------------------------------------------------------------------

fn popup(ctx: &egui::Context, view: &View, st: &mut UiState, out: &mut Vec<UiAction>) {
    let Some(popup) = &view.popup else {
        st.popup_rect = None;
        return;
    };
    let screen = ctx.content_rect();
    let size = popup.size;
    let mut pos = Pos2::new(popup.anchor.min.x, popup.anchor.max.y + 6.0);
    pos.x = pos.x.min(screen.max.x - size.x - 8.0).max(screen.min.x + 4.0);
    pos.y = pos.y.min(screen.max.y - size.y - 8.0).max(screen.min.y + 4.0);
    let rect = Rect::from_min_size(pos, size);

    let painter = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("ext-popup")));
    let shadow = egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
    painter.add(shadow.as_shape(rect, 4));
    painter.rect_filled(rect, 4, Color32::WHITE);
    let blit = popup.blit.clone();
    painter.add(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let clip = info.viewport_in_pixels();
            let rect = euclid::default::Rect::new(
                euclid::default::Point2D::new(clip.left_px, clip.from_bottom_px),
                euclid::default::Size2D::new(clip.width_px, clip.height_px),
            );
            blit(painter.gl(), rect);
        })),
    });
    painter.rect_stroke(rect, 4, Stroke::new(1.0, st.palette.panel_border), StrokeKind::Outside);
    st.popup_rect = Some(rect);
    st.overlay_rects.push(rect);

    let anchor = popup.anchor;
    if escape(ctx) || (pressed_outside(ctx, rect) && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| anchor.contains(p)))) {
        out.push(UiAction::ClosePopup);
    }
}

// --- Toasts and tooltips --------------------------------------------------------------------

fn toasts(ctx: &egui::Context, view: &View, st: &mut UiState, palette: &Palette) {
    const LIFETIME: f64 = 4.5;
    st.toasts.retain(|toast| view.time - toast.shown_at < LIFETIME);
    if st.toasts.is_empty() {
        return;
    }
    let card = st.content_rect;
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("toasts")));
    let mut y = card.max.y - 14.0;
    for toast in st.toasts.iter().rev() {
        let age = view.time - toast.shown_at;
        let alpha = (((LIFETIME - age) / 0.4).clamp(0.0, 1.0) * (age / 0.15).clamp(0.0, 1.0)) as f32;
        let color = if toast.error { palette.danger } else { palette.text };
        let galley = painter.layout(
            toast.text.clone(),
            FontId::proportional(13.0),
            color.gamma_multiply(alpha),
            360.0,
        );
        let size = galley.size() + vec2(24.0, 16.0);
        let rect = Rect::from_min_size(Pos2::new(card.max.x - size.x - 14.0, y - size.y), size);
        painter.rect_filled(rect, 10, palette.panel.gamma_multiply(alpha));
        painter.rect_stroke(rect, 10, Stroke::new(1.0, palette.panel_border.gamma_multiply(alpha)), StrokeKind::Inside);
        painter.galley(rect.min + vec2(12.0, 8.0), galley, color);
        y = rect.min.y - 8.0;
    }
    ctx.request_repaint();
}

fn tooltip(ctx: &egui::Context, st: &UiState, palette: &Palette) {
    let Some(text) = &st.tooltip else {
        return;
    };
    if text.is_empty() {
        return;
    }
    let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("page-tooltip")));
    let galley = painter.layout(text.clone(), FontId::proportional(12.5), palette.text, 380.0);
    let size = galley.size() + vec2(14.0, 10.0);
    let screen = ctx.content_rect();
    let mut pos = pointer + vec2(12.0, 18.0);
    pos.x = pos.x.min(screen.max.x - size.x - 4.0);
    pos.y = pos.y.min(screen.max.y - size.y - 4.0);
    let rect = Rect::from_min_size(pos, size);
    painter.rect_filled(rect, 6, palette.panel);
    painter.rect_stroke(rect, 6, Stroke::new(1.0, palette.panel_border), StrokeKind::Inside);
    painter.galley(rect.min + vec2(7.0, 5.0), galley, palette.text);
}
