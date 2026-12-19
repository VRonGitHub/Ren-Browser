/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Window input: keyboard shortcuts, window resizing, and routing events to either the
//! interface (egui) or the page (Servo).

use std::path::PathBuf;
use std::time::Duration;

use euclid::Scale;
use servo::{
    RenderingContext, CompositionEvent, CompositionState, Cursor, DevicePoint, ImeEvent, InputEvent, MouseButton as ServoMouseButton,
    MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, WebView, WebViewPoint, WheelDelta,
    WheelEvent, WheelMode,
};
use url::Url;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window};

use crate::browser::Browser;
use crate::keyutils::keyboard_event_from_winit;
use crate::tabs::TabKind;
use crate::ui::UiAction;

/// Pixels per wheel "line", as servoshell uses.
const LINE_HEIGHT: f32 = 76.0;
/// How close to the window edge (physical pixels) a drag resizes the window.
const RESIZE_BORDER: f64 = 6.0;

pub fn set_servo_cursor(window: &Window, cursor: Cursor) {
    let icon = match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
        Cursor::None => {
            window.set_cursor_visible(false);
            return;
        },
    };
    window.set_cursor(icon);
    window.set_cursor_visible(true);
}

/// Which webview the pointer is over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PointerTarget {
    Ui,
    Page,
    Popup,
}

impl Browser {
    pub fn handle_window_event(&mut self, event: WindowEvent) {
        if matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::CursorEntered { .. } | WindowEvent::KeyboardInput { .. }) {
            log::debug!("input: {event:?}");
        }
        match &event {
            WindowEvent::RedrawRequested => {
                self.redraw();
                return;
            },
            WindowEvent::CloseRequested => {
                self.request_exit();
                return;
            },
            WindowEvent::Resized(size) => {
                self.window_ctx.resize(*size);
                self.request_redraw();
            },
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let scale = Scale::new(*scale_factor as f32);
                for tab in &self.tabs.tabs {
                    if let Some(webview) = &tab.webview {
                        webview.set_hidpi_scale_factor(scale);
                    }
                }
                if let Some(popup) = &self.ext.popup {
                    popup.webview.set_hidpi_scale_factor(scale);
                }
            },
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::DroppedFile(path) => {
                self.dropped_file(path.clone());
                return;
            },
            _ => {},
        }

        if let WindowEvent::KeyboardInput { event: key, is_synthetic: false, .. } = &event
            && key.state == ElementState::Pressed
            && self.shortcut(key)
        {
            self.schedule_redraw(Duration::ZERO);
            return;
        }

        if self.handle_resize_edges(&event) {
            return;
        }

        let target = self.pointer_target();
        let (to_egui, to_servo) = match &event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = *position;
                let new_target = self.pointer_target();
                if new_target != target {
                    self.pointer_left(target);
                }
                self.pointer_in_page = new_target != PointerTarget::Ui;
                if self.pointer_in_page {
                    if let Some(cursor) = self.tabs.active().map(|t| t.cursor).filter(|_| new_target == PointerTarget::Page) {
                        set_servo_cursor(&self.window, cursor);
                    }
                }
                (true, new_target != PointerTarget::Ui)
            },
            WindowEvent::CursorLeft { .. } => {
                self.pointer_left(target);
                self.pointer_in_page = false;
                (true, false)
            },
            WindowEvent::MouseInput { state, button, .. } => {
                if *state == ElementState::Pressed {
                    match button {
                        MouseButton::Back => {
                            self.apply(UiAction::Back);
                            return;
                        },
                        MouseButton::Forward => {
                            self.apply(UiAction::Forward);
                            return;
                        },
                        _ => {},
                    }
                    match target {
                        PointerTarget::Page => {
                            self.ui.content_focused = true;
                            self.ui.url_editing = false;
                            self.popup_focused = false;
                        },
                        PointerTarget::Popup => self.popup_focused = true,
                        PointerTarget::Ui => {},
                    }
                    self.update_webview_focus();
                }
                (true, target != PointerTarget::Ui)
            },
            WindowEvent::MouseWheel { .. } => (target == PointerTarget::Ui, target != PointerTarget::Ui),
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) => {
                let page = self.keyboard_goes_to_page();
                (!page, page)
            },
            _ => (true, false),
        };

        if to_egui {
            let response = self.egui.on_window_event(&self.window, &event);
            if response.repaint {
                self.schedule_redraw(Duration::ZERO);
            }
        }
        if to_servo {
            self.forward_to_servo(&event, target);
        }
    }

    fn pointer_target(&self) -> PointerTarget {
        let scale = self.window.scale_factor();
        let point = egui::pos2((self.cursor.x / scale) as f32, (self.cursor.y / scale) as f32);
        if self.ui.popup_rect.is_some_and(|r| r.contains(point)) && self.ext.popup.is_some() {
            PointerTarget::Popup
        } else if self.ui.point_is_in_page(point) && self.tabs.active().is_some_and(|t| t.is_loaded()) {
            PointerTarget::Page
        } else {
            PointerTarget::Ui
        }
    }

    fn pointer_left(&self, target: PointerTarget) {
        let left = InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default());
        match target {
            PointerTarget::Page => {
                if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
                    webview.notify_input_event(left);
                }
            },
            PointerTarget::Popup => {
                if let Some(popup) = &self.ext.popup {
                    popup.webview.notify_input_event(left);
                }
            },
            PointerTarget::Ui => {},
        }
    }

    fn keyboard_goes_to_page(&self) -> bool {
        let ui_has_keyboard = self.ui.command_bar.is_some()
            || self.ui.dialog.is_some()
            || self.ui.auth.is_some()
            || self.ui.url_editing
            || self.egui.egui_ctx.egui_wants_keyboard_input();
        !ui_has_keyboard && (self.popup_focused || (self.ui.content_focused && self.tabs.active().is_some_and(|t| t.is_loaded())))
    }

    pub(crate) fn update_webview_focus(&self) {
        let page_focused = self.ui.content_focused && !self.popup_focused;
        if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
            webview.set_focused(page_focused);
        }
        if let Some(popup) = &self.ext.popup {
            popup.webview.set_focused(self.popup_focused);
        }
    }

    /// The webview and its top-left corner (physical pixels) for an input target.
    fn input_webview(&self, target: PointerTarget, keyboard: bool) -> Option<(&WebView, PhysicalPosition<f64>)> {
        let scale = self.window.scale_factor();
        let use_popup = if keyboard { self.popup_focused } else { target == PointerTarget::Popup };
        if use_popup {
            let popup = self.ext.popup.as_ref()?;
            let rect = self.ui.popup_rect?;
            return Some((&popup.webview, PhysicalPosition::new(rect.min.x as f64 * scale, rect.min.y as f64 * scale)));
        }
        let webview = self.tabs.active().and_then(|t| t.webview.as_ref())?;
        let rect = self.ui.content_rect;
        Some((webview, PhysicalPosition::new(rect.min.x as f64 * scale, rect.min.y as f64 * scale)))
    }

    fn forward_to_servo(&mut self, event: &WindowEvent, target: PointerTarget) {
        let keyboard = matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_));
        let dismiss_ime = matches!(event, WindowEvent::Ime(Ime::Disabled)) && self.ime_control.take().is_some();
        let Some((webview, origin)) = self.input_webview(target, keyboard) else {
            return;
        };
        let point = WebViewPoint::Device(DevicePoint::new(
            (self.cursor.x - origin.x) as f32,
            (self.cursor.y - origin.y) as f32,
        ));
        match event {
            WindowEvent::CursorMoved { .. } => {
                webview.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(point)));
            },
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => ServoMouseButton::Primary,
                    MouseButton::Right => ServoMouseButton::Secondary,
                    MouseButton::Middle => ServoMouseButton::Auxiliary,
                    MouseButton::Back => ServoMouseButton::Back,
                    MouseButton::Forward => ServoMouseButton::Forward,
                    MouseButton::Other(value) => ServoMouseButton::Other(*value),
                };
                let action = match state {
                    ElementState::Pressed => MouseButtonAction::Down,
                    ElementState::Released => MouseButtonAction::Up,
                };
                webview.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point)));
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => ((x * LINE_HEIGHT) as f64, (y * LINE_HEIGHT) as f64),
                    MouseScrollDelta::PixelDelta(delta) => (delta.x, delta.y),
                };
                let delta = WheelDelta { x, y, z: 0.0, mode: WheelMode::DeltaPixel };
                let modifiers = crate::keyutils::keyboard_modifiers_from_winit_modifiers(self.modifiers);
                webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(delta, point, modifiers)));
            },
            WindowEvent::KeyboardInput { event, .. } => {
                let event = keyboard_event_from_winit(event, self.modifiers);
                webview.notify_input_event(InputEvent::Keyboard(event));
            },
            WindowEvent::Ime(ime) => {
                let composition = |state, data: String| InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data }));
                match ime {
                    Ime::Enabled => {
                        webview.notify_input_event(composition(CompositionState::Start, String::new()));
                    },
                    Ime::Preedit(text, _) => {
                        webview.notify_input_event(composition(CompositionState::Update, text.clone()));
                    },
                    Ime::Commit(text) => {
                        webview.notify_input_event(composition(CompositionState::Update, text.clone()));
                        webview.notify_input_event(composition(CompositionState::End, text.clone()));
                    },
                    Ime::Disabled => {
                        if dismiss_ime {
                            webview.notify_input_event(InputEvent::Ime(ImeEvent::Dismissed));
                        }
                    },
                }
            },
            _ => {},
        }
    }

    /// The window has no system frame, so let the outer few pixels resize it.
    fn handle_resize_edges(&mut self, event: &WindowEvent) -> bool {
        if self.window.is_maximized() || self.window.fullscreen().is_some() {
            return false;
        }
        let size = self.window.inner_size();
        let direction = |p: PhysicalPosition<f64>| {
            let (w, h) = (size.width as f64, size.height as f64);
            let left = p.x < RESIZE_BORDER;
            let right = p.x > w - RESIZE_BORDER;
            let top = p.y < RESIZE_BORDER;
            let bottom = p.y > h - RESIZE_BORDER;
            match (left, right, top, bottom) {
                (true, _, true, _) => Some(ResizeDirection::NorthWest),
                (_, true, true, _) => Some(ResizeDirection::NorthEast),
                (true, _, _, true) => Some(ResizeDirection::SouthWest),
                (_, true, _, true) => Some(ResizeDirection::SouthEast),
                (true, ..) => Some(ResizeDirection::West),
                (_, true, ..) => Some(ResizeDirection::East),
                (_, _, true, _) => Some(ResizeDirection::North),
                (_, _, _, true) => Some(ResizeDirection::South),
                _ => None,
            }
        };
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let dir = direction(*position);
                if dir != self.resize_dir {
                    self.resize_dir = dir;
                    let icon = match dir {
                        Some(ResizeDirection::North | ResizeDirection::South) => Some(CursorIcon::NsResize),
                        Some(ResizeDirection::East | ResizeDirection::West) => Some(CursorIcon::EwResize),
                        Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => Some(CursorIcon::NwseResize),
                        Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => Some(CursorIcon::NeswResize),
                        None => None,
                    };
                    self.window.set_cursor(icon.unwrap_or(CursorIcon::Default));
                }
                false
            },
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                if let Some(dir) = self.resize_dir {
                    let _ = self.window.drag_resize_window(dir);
                    return true;
                }
                false
            },
            _ => false,
        }
    }

    /// Browser keyboard shortcuts. Returns true if the key was used.
    fn shortcut(&mut self, key: &KeyEvent) -> bool {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        match &key.logical_key {
            Key::Character(c) if ctrl => {
                let c = c.to_lowercase();
                match c.as_str() {
                    "t" if shift => self.reopen_closed_tab(),
                    "t" => self.ui.open_command_bar(true, String::new()),
                    "l" => self.focus_address_bar(),
                    "w" => {
                        if let Some(id) = self.tabs.active_id() {
                            self.close_tab(id);
                        }
                    },
                    "r" => self.apply(UiAction::Reload),
                    "c" if alt => self.apply(UiAction::ToggleCompact),
                    "e" if shift => self.toggle_panel(crate::ui::Panel::Extensions),
                    "," => self.toggle_panel(crate::ui::Panel::Settings),
                    "=" | "+" => self.zoom(Some(1.1)),
                    "-" => self.zoom(Some(1.0 / 1.1)),
                    "0" => self.zoom(None),
                    "d" if shift => {
                        if let Some(id) = self.tabs.active_id() {
                            let kind = match self.tabs.get(id).map(|t| t.kind) {
                                Some(TabKind::Normal) => TabKind::Pinned,
                                _ => TabKind::Normal,
                            };
                            self.apply(UiAction::SetTabKind(id, kind));
                        }
                    },
                    digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() && digit != "0" => {
                        let order = self.tabs.switch_order();
                        let n = digit.as_bytes()[0] - b'0';
                        let target = if n == 9 { order.last() } else { order.get(n as usize - 1) };
                        if let Some(id) = target.copied() {
                            self.activate(id);
                        }
                    },
                    _ => return false,
                }
                true
            },
            Key::Character(c) if alt && c.as_str().eq_ignore_ascii_case("d") => {
                self.focus_address_bar();
                true
            },
            Key::Named(NamedKey::Tab) if ctrl => {
                let order = self.tabs.switch_order();
                if let Some(current) = self.tabs.active_id()
                    && let Some(index) = order.iter().position(|id| *id == current)
                    && order.len() > 1
                {
                    let next = if shift { (index + order.len() - 1) % order.len() } else { (index + 1) % order.len() };
                    self.activate(order[next]);
                }
                true
            },
            Key::Named(NamedKey::F5) => {
                self.apply(UiAction::Reload);
                true
            },
            Key::Named(NamedKey::F6) => {
                self.focus_address_bar();
                true
            },
            Key::Named(NamedKey::F11) => {
                let fullscreen = self.window.fullscreen().is_some();
                self.window.set_fullscreen((!fullscreen).then_some(winit::window::Fullscreen::Borderless(None)));
                true
            },
            Key::Named(NamedKey::ArrowLeft) if alt => {
                self.apply(UiAction::Back);
                true
            },
            Key::Named(NamedKey::ArrowRight) if alt => {
                self.apply(UiAction::Forward);
                true
            },
            Key::Named(NamedKey::Escape) if self.ext.popup.is_some() && self.popup_focused => {
                self.close_popup();
                true
            },
            _ => false,
        }
    }

    fn toggle_panel(&mut self, panel: crate::ui::Panel) {
        self.ui.panel = if self.ui.panel == Some(panel) { None } else { Some(panel) };
    }

    fn focus_address_bar(&mut self) {
        let current = self.tabs.active().map(|t| t.url.to_string()).unwrap_or_default();
        if self.settings.compact_mode {
            self.ui.open_command_bar(false, current);
        } else {
            self.ui.url_text = current;
            self.ui.url_editing = true;
            self.ui.focus_url = true;
            self.ui.content_focused = false;
        }
        self.update_webview_focus();
    }

    fn zoom(&mut self, factor: Option<f32>) {
        if let Some(tab) = self.tabs.active_mut() {
            tab.zoom = match factor {
                Some(f) => (tab.zoom * f).clamp(0.3, 5.0),
                None => 1.0,
            };
            if let Some(webview) = &tab.webview {
                webview.set_page_zoom(tab.zoom);
            }
        }
    }

    fn dropped_file(&mut self, path: PathBuf) {
        let is_extension = path.is_dir() && path.join("manifest.json").is_file()
            || path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "xpi" | "crx" | "zip"));
        if is_extension {
            self.install_extension(path);
        } else if let Ok(url) = Url::from_file_path(&path) {
            let after = self.tabs.active_id();
            self.open_tab(url, true, TabKind::Normal, after);
        }
    }
}
