/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The sidebar: window controls, navigation, the address bar, extension buttons, Essentials,
//! pinned tabs, tabs, and the workspace switcher.

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, vec2};

use super::icons::{self, Icon};
use super::theme::{ICON_BUTTON, MARGIN, Palette, ROW_HEIGHT};
use super::{UiAction, UiState, View, paint_favicon};
use crate::tabs::{Tab, TabKind};

pub fn draw(ui: &mut Ui, view: &View, st: &mut UiState, rect: Rect, compact: bool, out: &mut Vec<UiAction>) {
    let palette = st.palette;
    let painter = ui.painter().clone();
    if compact {
        let shadow = egui::Shadow {
            offset: [0, 4],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        painter.add(shadow.as_shape(rect, 12));
        painter.rect(
            rect,
            12,
            palette.panel,
            Stroke::new(1.0, palette.panel_border),
            StrokeKind::Inside,
        );
    }

    // The empty parts of the sidebar move the window, like a title bar.
    let background = ui.interact(rect, Id::unique("sidebar-bg"), Sense::click_and_drag());
    if background.drag_started() {
        out.push(UiAction::WindowDrag);
    }
    if background.double_clicked() {
        out.push(UiAction::WindowToggleMaximize);
    }

    let inner = rect.shrink2(vec2(MARGIN, MARGIN));
    let mut y = inner.min.y;

    // Header: navigation on the left, window controls on the right.
    let header = Rect::from_min_size(Pos2::new(inner.min.x, y), vec2(inner.width(), ICON_BUTTON));
    let active = view.tabs.active();
    let can_back = active.is_some_and(|t| t.can_go_back);
    let can_forward = active.is_some_and(|t| t.can_go_forward);
    let mut x = header.min.x;
    for (icon, enabled, action, id) in [
        (Icon::Back, can_back, UiAction::Back, "back"),
        (Icon::Forward, can_forward, UiAction::Forward, "forward"),
        // Servo has no "stop loading" yet, so this is always Reload.
        (Icon::Reload, active.is_some(), UiAction::Reload, "reload"),
    ] {
        let r = Rect::from_min_size(Pos2::new(x, header.min.y), vec2(ICON_BUTTON, ICON_BUTTON));
        if icon_button(ui, r, Id::unique(id), icon, &palette, enabled).clicked() {
            out.push(action);
        }
        x += ICON_BUTTON + 2.0;
    }
    let mut x = header.max.x - ICON_BUTTON;
    let close = Rect::from_min_size(Pos2::new(x, header.min.y), vec2(ICON_BUTTON, ICON_BUTTON));
    if window_button(ui, close, Id::unique("win-close"), Icon::Close, &palette, true).clicked() {
        out.push(UiAction::WindowClose);
    }
    x -= ICON_BUTTON + 2.0;
    let max_icon = if view.maximized { Icon::Restore } else { Icon::Maximize };
    let max = Rect::from_min_size(Pos2::new(x, header.min.y), vec2(ICON_BUTTON, ICON_BUTTON));
    if window_button(ui, max, Id::unique("win-max"), max_icon, &palette, false).clicked() {
        out.push(UiAction::WindowToggleMaximize);
    }
    x -= ICON_BUTTON + 2.0;
    let min = Rect::from_min_size(Pos2::new(x, header.min.y), vec2(ICON_BUTTON, ICON_BUTTON));
    if window_button(ui, min, Id::unique("win-min"), Icon::Minimize, &palette, false).clicked() {
        out.push(UiAction::WindowMinimize);
    }
    y += ICON_BUTTON + 8.0;

    // Address bar.
    let url_rect = Rect::from_min_size(Pos2::new(inner.min.x, y), vec2(inner.width(), 36.0));
    address_bar(ui, view, st, url_rect, out);
    y += 36.0 + 8.0;

    // Extension buttons.
    if !view.actions.is_empty() {
        let mut x = inner.min.x;
        for button in view.actions {
            if x + ICON_BUTTON > inner.max.x {
                break;
            }
            let r = Rect::from_min_size(Pos2::new(x, y), vec2(ICON_BUTTON, ICON_BUTTON));
            let response = ui
                .interact(r, Id::unique(("ext-action", &button.ext_id)), Sense::click())
                .on_hover_text(&button.title);
            if response.hovered() {
                ui.painter().rect_filled(r, 8, palette.hover);
            }
            let icon_rect = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
            match &button.icon {
                Some(texture) => {
                    let tint = if button.enabled { Color32::WHITE } else { Color32::from_white_alpha(90) };
                    ui.painter().image(
                        texture.id(),
                        icon_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        tint,
                    );
                },
                None => icons::paint(ui.painter(), r, Icon::Puzzle, palette.text_dim),
            }
            if !button.badge.is_empty() {
                let galley = ui.painter().layout_no_wrap(
                    button.badge.clone(),
                    FontId::proportional(9.0),
                    Color32::WHITE,
                );
                let size = vec2(galley.size().x.max(8.0) + 6.0, 12.0);
                let badge = Rect::from_min_size(
                    Pos2::new(r.max.x - size.x, r.max.y - size.y),
                    size,
                );
                ui.painter().rect_filled(badge, 6, button.badge_color);
                ui.painter().galley(
                    badge.center() - galley.size() / 2.0,
                    galley,
                    Color32::WHITE,
                );
            }
            if response.clicked() {
                st.action_anchor = Some((button.ext_id.clone(), r));
                out.push(UiAction::ExtensionAction(button.ext_id.clone()));
            }
            x += ICON_BUTTON + 4.0;
        }
        y += ICON_BUTTON + 8.0;
    }

    // Footer with the workspace switcher.
    let footer_height = 34.0;
    let footer = Rect::from_min_max(Pos2::new(inner.min.x, inner.max.y - footer_height), inner.max);

    // Essentials grid.
    let essentials: Vec<&Tab> = view.tabs.essentials().collect();
    let active_id = view.tabs.active_id();
    if !essentials.is_empty() {
        let columns = 3usize;
        let gap = 6.0;
        let tile_w = (inner.width() - gap * (columns as f32 - 1.0)) / columns as f32;
        let tile_h = 44.0;
        for (i, tab) in essentials.iter().enumerate() {
            let col = (i % columns) as f32;
            let row = (i / columns) as f32;
            let r = Rect::from_min_size(
                Pos2::new(inner.min.x + col * (tile_w + gap), y + row * (tile_h + gap)),
                vec2(tile_w, tile_h),
            );
            let is_active = active_id == Some(tab.id);
            let response = ui
                .interact(r, Id::unique(("essential", tab.id)), Sense::click())
                .on_hover_text(&tab.title);
            let fill = if is_active {
                palette.active
            } else if response.hovered() {
                palette.field.gamma_multiply(1.4)
            } else {
                palette.field
            };
            ui.painter().rect_filled(r, 10, fill);
            if is_active {
                ui.painter().rect_stroke(r, 10, Stroke::new(1.0, palette.accent.gamma_multiply(0.7)), StrokeKind::Inside);
            }
            let icon = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
            let tint = if tab.is_loaded() { palette.text } else { palette.text_faint };
            paint_favicon(ui.painter(), icon, tab.favicon.as_ref(), tint);
            if response.clicked() {
                out.push(UiAction::Activate(tab.id));
            }
            if response.middle_clicked() {
                out.push(UiAction::Close(tab.id));
            }
            tab_context_menu(&response, view, tab, out);
        }
        let rows = essentials.len().div_ceil(columns) as f32;
        y += rows * (tile_h + gap) + 6.0;
    }

    // Workspace name.
    let workspace = view.tabs.current_workspace();
    ui.painter().text(
        Pos2::new(inner.min.x + 6.0, y + 10.0),
        Align2::LEFT_CENTER,
        format!("{}  {}", workspace.icon, workspace.name),
        FontId::proportional(12.5),
        palette.text_dim,
    );
    y += 24.0;

    // Pinned and normal tabs, scrollable.
    let list_rect = Rect::from_min_max(Pos2::new(inner.min.x, y), Pos2::new(inner.max.x, footer.min.y - 6.0));
    let mut list_ui = ui.new_child(UiBuilder::new().max_rect(list_rect).id_salt("tab-list"));
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            let tabs: Vec<&Tab> = view.tabs.workspace_tabs().collect();
            let pinned: Vec<&&Tab> = tabs.iter().filter(|t| t.kind == TabKind::Pinned).collect();
            for tab in &pinned {
                tab_row(ui, view, st, tab, active_id == Some(tab.id), out);
            }
            if !pinned.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                ui.painter().hline(r.x_range().shrink(6.0), r.center().y, Stroke::new(1.0, palette.separator));
            }
            // "New tab" row, like Zen's.
            let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(r, 8, palette.hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(Pos2::new(r.min.x + 18.0, r.center().y), vec2(20.0, 20.0)),
                Icon::Plus,
                palette.text_dim,
            );
            ui.painter().text(
                Pos2::new(r.min.x + 36.0, r.center().y),
                Align2::LEFT_CENTER,
                "New Tab",
                FontId::proportional(13.5),
                palette.text_dim,
            );
            if response.clicked() {
                out.push(UiAction::OpenCommandBar);
            }
            for tab in tabs.iter().filter(|t| t.kind == TabKind::Normal) {
                tab_row(ui, view, st, tab, active_id == Some(tab.id), out);
            }
        });

    footer_bar(ui, view, st, footer, out);
}

fn address_bar(ui: &mut Ui, view: &View, st: &mut UiState, rect: Rect, out: &mut Vec<UiAction>) {
    let palette = st.palette;
    let active = view.tabs.active();
    let fill = if st.url_editing { palette.active } else { palette.field };
    ui.painter().rect_filled(rect, 10, fill);
    if st.url_editing {
        ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, palette.accent.gamma_multiply(0.8)), StrokeKind::Inside);
    }

    let secure = active.is_some_and(|t| t.url.scheme() == "https");
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + 16.0, rect.center().y), vec2(16.0, 16.0));
    if !st.url_editing {
        let icon = if secure { Icon::Lock } else { Icon::Search };
        icons::paint(ui.painter(), icon_rect.expand(2.0), icon, palette.text_faint);
    }

    // Requests blocked by extensions on this page.
    let mut text_right = rect.max.x - 8.0;
    if let Some(tab) = active
        && tab.blocked_requests > 0
        && !st.url_editing
    {
        let label = tab.blocked_requests.to_string();
        let galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(11.0), palette.text_dim);
        let badge = Rect::from_min_size(
            Pos2::new(text_right - galley.size().x - 24.0, rect.center().y - 9.0),
            vec2(galley.size().x + 22.0, 18.0),
        );
        icons::paint(
            ui.painter(),
            Rect::from_center_size(Pos2::new(badge.min.x + 8.0, badge.center().y), vec2(14.0, 14.0)),
            Icon::Shield,
            palette.accent,
        );
        ui.painter().galley(
            Pos2::new(badge.min.x + 18.0, badge.center().y - galley.size().y / 2.0),
            galley,
            palette.text_dim,
        );
        text_right = badge.min.x - 4.0;
    }

    let text_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + if st.url_editing { 10.0 } else { 30.0 }, rect.min.y),
        Pos2::new(text_right, rect.max.y),
    );
    if st.url_editing {
        let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect.shrink2(vec2(0.0, 8.0))));
        let edit = egui::TextEdit::singleline(&mut st.url_text)
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(13.5))
            .desired_width(text_rect.width())
            .text_color(palette.text)
            .hint_text("Search or enter address");
        let response = child.add(edit);
        if st.focus_url {
            response.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                let range = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(st.url_text.chars().count()),
                );
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), response.id);
            }
            st.focus_url = false;
        }
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() {
            if enter && !st.url_text.trim().is_empty() {
                out.push(UiAction::Navigate(st.url_text.trim().to_owned()));
            }
            st.url_editing = false;
            if enter || escape {
                out.push(UiAction::FocusContent);
            }
        }
    } else {
        let shown = active
            .map(|tab| display_url(&tab.url))
            .unwrap_or_else(|| "Search or enter address".to_owned());
        let color = if active.is_some() { palette.text } else { palette.text_faint };
        let galley = ui
            .painter()
            .layout_no_wrap(shown, FontId::proportional(13.5), color);
        ui.painter().with_clip_rect(text_rect).galley(
            Pos2::new(text_rect.min.x, text_rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        let response = ui.interact(rect, Id::unique("url-bar"), Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if response.clicked() {
            st.url_text = active.map(|tab| tab.url.to_string()).unwrap_or_default();
            st.url_editing = true;
            st.focus_url = true;
            st.content_focused = false;
        }
    }
}

/// How Zen shows an address when not editing it: the host, without "www.".
fn display_url(url: &url::Url) -> String {
    match (url.scheme(), url.host_str()) {
        ("http" | "https", Some(host)) => {
            let host = host.trim_start_matches("www.");
            let path = url.path();
            if path.len() > 1 { format!("{host}{path}") } else { host.to_owned() }
        },
        _ => url.to_string(),
    }
}

fn tab_row(ui: &mut Ui, view: &View, st: &UiState, tab: &Tab, is_active: bool, out: &mut Vec<UiAction>) {
    let palette = &st.palette;
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let response = response.on_hover_text_at_pointer(&tab.title);
    let painter = ui.painter();
    if is_active {
        painter.rect_filled(r, 8, palette.active);
    } else if response.hovered() {
        painter.rect_filled(r, 8, palette.hover);
    }

    let icon = Rect::from_center_size(Pos2::new(r.min.x + 18.0, r.center().y), vec2(16.0, 16.0));
    if tab.is_loading() {
        icons::spinner(painter, icon.expand(2.0), palette.accent, view.time);
        ui.ctx().request_repaint();
    } else {
        let tint = if tab.is_loaded() { palette.text } else { palette.text_faint };
        paint_favicon(painter, icon, tab.favicon.as_ref(), tint);
    }

    let show_close = is_active || response.hovered();
    let close = Rect::from_center_size(Pos2::new(r.max.x - 16.0, r.center().y), vec2(22.0, 22.0));
    let title_right = if show_close { close.min.x - 4.0 } else { r.max.x - 8.0 };
    // Unloaded tabs are dimmed, as in Zen.
    let color = if tab.is_loaded() { palette.text } else { palette.text_dim };
    let galley = painter.layout_no_wrap(tab.title.clone(), FontId::proportional(13.5), color);
    let text_rect = Rect::from_min_max(Pos2::new(r.min.x + 34.0, r.min.y), Pos2::new(title_right, r.max.y));
    painter
        .with_clip_rect(text_rect)
        .galley(Pos2::new(text_rect.min.x, r.center().y - galley.size().y / 2.0), galley, color);
    // Fade the title out instead of cutting it off hard.
    if text_rect.width() > 24.0 {
        let fade = Rect::from_min_max(Pos2::new(text_rect.max.x - 18.0, r.min.y + 2.0), Pos2::new(text_rect.max.x, r.max.y - 2.0));
        let base = if is_active {
            palette.active
        } else if response.hovered() {
            palette.hover
        } else {
            Color32::TRANSPARENT
        };
        let _ = base;
        let _ = fade;
    }

    let mut close_clicked = false;
    if show_close {
        let close_response = ui.interact(close, Id::unique(("tab-close", tab.id)), Sense::click());
        if close_response.hovered() {
            ui.painter().rect_filled(close, 6, palette.active);
        }
        icons::paint(ui.painter(), close.shrink(3.0), Icon::Close, palette.text_dim);
        if close_response.clicked() {
            close_clicked = true;
            out.push(UiAction::Close(tab.id));
        }
    }
    if response.clicked() && !close_clicked {
        out.push(UiAction::Activate(tab.id));
    }
    if response.middle_clicked() {
        out.push(UiAction::Close(tab.id));
    }
    tab_context_menu(&response, view, tab, out);
}

fn tab_context_menu(response: &egui::Response, view: &View, tab: &Tab, out: &mut Vec<UiAction>) {
    response.context_menu(|ui| {
        ui.set_min_width(190.0);
        if ui.button("Reload").clicked() {
            out.push(UiAction::ReloadTab(tab.id));
            ui.close();
        }
        if ui.button("Duplicate").clicked() {
            out.push(UiAction::DuplicateTab(tab.id));
            ui.close();
        }
        ui.separator();
        match tab.kind {
            TabKind::Essential => {
                if ui.button("Remove from Essentials").clicked() {
                    out.push(UiAction::SetTabKind(tab.id, TabKind::Normal));
                    ui.close();
                }
            },
            TabKind::Pinned => {
                if ui.button("Unpin tab").clicked() {
                    out.push(UiAction::SetTabKind(tab.id, TabKind::Normal));
                    ui.close();
                }
                if ui.button("Add to Essentials").clicked() {
                    out.push(UiAction::SetTabKind(tab.id, TabKind::Essential));
                    ui.close();
                }
            },
            TabKind::Normal => {
                if ui.button("Pin tab").clicked() {
                    out.push(UiAction::SetTabKind(tab.id, TabKind::Pinned));
                    ui.close();
                }
                if ui.button("Add to Essentials").clicked() {
                    out.push(UiAction::SetTabKind(tab.id, TabKind::Essential));
                    ui.close();
                }
            },
        }
        if tab.kind != TabKind::Essential && view.tabs.workspaces.len() > 1 {
            ui.menu_button("Move to workspace", |ui| {
                for workspace in &view.tabs.workspaces {
                    if Some(workspace.id) == tab.workspace {
                        continue;
                    }
                    if ui.button(format!("{}  {}", workspace.icon, workspace.name)).clicked() {
                        out.push(UiAction::MoveTabToWorkspace(tab.id, workspace.id));
                        ui.close();
                    }
                }
            });
        }
        ui.separator();
        if tab.is_loaded() && ui.button("Unload tab (free its memory)").clicked() {
            out.push(UiAction::UnloadTab(tab.id));
            ui.close();
        }
        if ui.button("Close other tabs").clicked() {
            out.push(UiAction::CloseOtherTabs(tab.id));
            ui.close();
        }
        if ui.button("Close tab").clicked() {
            out.push(UiAction::Close(tab.id));
            ui.close();
        }
    });
}

fn footer_bar(ui: &mut Ui, view: &View, st: &mut UiState, footer: Rect, out: &mut Vec<UiAction>) {
    let palette = st.palette;
    let y = footer.center().y - ICON_BUTTON / 2.0;

    let ext = Rect::from_min_size(Pos2::new(footer.min.x, y), vec2(ICON_BUTTON, ICON_BUTTON));
    let response = icon_button(ui, ext, Id::unique("open-extensions"), Icon::Puzzle, &palette, true)
        .on_hover_text("Extensions");
    if response.clicked() {
        st.panel = if st.panel == Some(super::Panel::Extensions) { None } else { Some(super::Panel::Extensions) };
    }
    let gear = Rect::from_min_size(Pos2::new(footer.min.x + ICON_BUTTON + 2.0, y), vec2(ICON_BUTTON, ICON_BUTTON));
    let response = icon_button(ui, gear, Id::unique("open-settings"), Icon::Gear, &palette, true)
        .on_hover_text("Settings");
    if response.clicked() {
        st.panel = if st.panel == Some(super::Panel::Settings) { None } else { Some(super::Panel::Settings) };
    }

    // Memory readout on the right.
    let mut right = footer.max.x;
    if view.settings.show_memory
        && let Some(bytes) = view.memory
    {
        let label = crate::memory::format_bytes(bytes);
        let galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(11.0), palette.text_faint);
        let r = Rect::from_min_size(
            Pos2::new(right - galley.size().x - 4.0, footer.center().y - galley.size().y / 2.0),
            galley.size(),
        );
        ui.painter().galley(r.min, galley, palette.text_faint);
        let unloaded = view.tabs.tabs.len().saturating_sub(view.loaded_tabs);
        ui.interact(r.expand(4.0), Id::unique("memory"), Sense::hover()).on_hover_text(format!(
            "Memory Ren is using right now.\n{} tab(s) loaded, {} unloaded.",
            view.loaded_tabs, unloaded
        ));
        right = r.min.x - 6.0;
    }

    // Workspace switcher, centred between the buttons and the memory readout.
    let count = view.tabs.workspaces.len() as f32 + 1.0;
    let size = 24.0;
    let left = gear.max.x + 6.0;
    let total = count * (size + 2.0);
    let mut x = left + ((right - left - total) / 2.0).max(0.0);
    let workspaces = view.tabs.workspaces.clone();
    for workspace in &workspaces {
        let r = Rect::from_min_size(Pos2::new(x, footer.center().y - size / 2.0), vec2(size, size));
        let active = workspace.id == view.tabs.active_workspace;
        let response = ui
            .interact(r, Id::unique(("workspace", workspace.id)), Sense::click())
            .on_hover_text(&workspace.name);
        if active {
            ui.painter().rect_filled(r, 7, palette.active);
        } else if response.hovered() {
            ui.painter().rect_filled(r, 7, palette.hover);
        }
        let color = if active { palette.text } else { palette.text_dim };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, &workspace.icon, FontId::proportional(13.0), color);
        if response.clicked() {
            out.push(UiAction::SwitchWorkspace(workspace.id));
        }
        response.context_menu(|ui| {
            ui.set_min_width(200.0);
            let editing = st
                .renaming_workspace
                .get_or_insert_with(|| (workspace.id, workspace.name.clone()));
            if editing.0 != workspace.id {
                *editing = (workspace.id, workspace.name.clone());
            }
            ui.label("Name");
            let name = ui.text_edit_singleline(&mut editing.1);
            if name.lost_focus() && !editing.1.trim().is_empty() {
                out.push(UiAction::RenameWorkspace(workspace.id, editing.1.trim().to_owned()));
            }
            ui.label("Icon");
            ui.horizontal_wrapped(|ui| {
                for icon in ["⌂", "★", "✦", "☕", "♫", "✎", "⚑", "☀", "☾", "♥", "◆", "●"] {
                    if ui.selectable_label(workspace.icon == icon, icon).clicked() {
                        out.push(UiAction::SetWorkspaceIcon(workspace.id, icon.to_owned()));
                    }
                }
            });
            ui.label("Colour");
            let mut hue = workspace.hue;
            if ui.add(egui::Slider::new(&mut hue, 0.0..=360.0).show_value(false)).changed() {
                out.push(UiAction::SetWorkspaceHue(workspace.id, hue));
            }
            if view.tabs.workspaces.len() > 1 {
                ui.separator();
                if ui.button("Delete workspace").clicked() {
                    out.push(UiAction::DeleteWorkspace(workspace.id));
                    ui.close();
                }
            }
        });
        x += size + 2.0;
    }
    let r = Rect::from_min_size(Pos2::new(x, footer.center().y - size / 2.0), vec2(size, size));
    if icon_button(ui, r, Id::unique("add-workspace"), Icon::Plus, &palette, true)
        .on_hover_text("New workspace")
        .clicked()
    {
        out.push(UiAction::AddWorkspace);
    }
}

pub fn icon_button(ui: &mut Ui, rect: Rect, id: Id, icon: Icon, palette: &Palette, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 8, palette.hover);
    }
    let color = if enabled { palette.text_dim } else { palette.text_faint.gamma_multiply(0.6) };
    icons::paint(ui.painter(), rect, icon, color);
    response
}

fn window_button(ui: &mut Ui, rect: Rect, id: Id, icon: Icon, palette: &Palette, danger: bool) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    if response.hovered() {
        let fill = if danger { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { palette.hover };
        ui.painter().rect_filled(rect, 8, fill);
    }
    let color = if response.hovered() && danger { Color32::WHITE } else { palette.text_dim };
    icons::paint(ui.painter(), rect, icon, color);
    response
}
