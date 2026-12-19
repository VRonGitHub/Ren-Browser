/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Ren's interface, drawn with egui in the same OpenGL context Servo renders with.
//!
//! The layout follows Zen Browser's single-toolbar design: a sidebar on the left with
//! navigation, the address bar, Essentials, pinned tabs and tabs, and the page shown as a
//! rounded "card" floating on the workspace's gradient.

pub mod icons;
mod overlays;
mod sidebar;
pub mod theme;

use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use servo::{AuthenticationRequest, ContextMenu, ContextMenuAction, SelectElement, SimpleDialog, WebViewId};

use crate::session::Settings;
use crate::tabs::{TabId, TabKind, Tabs, WorkspaceId};
use theme::{CARD_RADIUS, MARGIN, Palette, SIDEBAR_WIDTH};

/// Copies an offscreen Servo framebuffer into the window, at a rect in GL pixel coordinates.
pub type BlitFn = Arc<dyn Fn(&glow::Context, euclid::default::Rect<i32>) + Send + Sync>;

/// What the interface asks the browser to do. Collected during a frame, applied after it.
#[derive(Debug, Clone)]
pub enum UiAction {
    Activate(TabId),
    Close(TabId),
    /// Navigate the active tab to what the user typed.
    Navigate(String),
    /// Open what the user typed in a new tab.
    OpenInNewTab(String),
    Back,
    Forward,
    Reload,
    OpenCommandBar,
    SwitchWorkspace(WorkspaceId),
    AddWorkspace,
    DeleteWorkspace(WorkspaceId),
    RenameWorkspace(WorkspaceId, String),
    SetWorkspaceIcon(WorkspaceId, String),
    SetWorkspaceHue(WorkspaceId, f32),
    SetTabKind(TabId, TabKind),
    MoveTabToWorkspace(TabId, WorkspaceId),
    UnloadTab(TabId),
    DuplicateTab(TabId),
    ReloadTab(TabId),
    CloseOtherTabs(TabId),
    ToggleCompact,
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    ExtensionAction(String),
    ExtensionSetEnabled(String, bool),
    ExtensionRemove(String),
    ExtensionOptions(String),
    ExtensionInstallFromFile,
    ExtensionOpenFolder,
    ContextMenuSelect(ContextMenuAction),
    ContextMenuExtension(String, String),
    ContextMenuDismiss,
    SelectSubmit(Vec<usize>),
    SelectDismiss,
    DialogRespond(bool),
    AuthRespond(Option<(String, String)>),
    ClosePopup,
    SettingsChanged(Settings),
    ClearCookies,
    ClearCache,
    FocusContent,
}

/// An installed extension, as the Extensions panel shows it.
#[derive(Clone)]
pub struct ExtensionEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub icon: Option<egui::TextureHandle>,
    pub has_options: bool,
    pub warnings: Vec<String>,
    pub rule_count: usize,
}

/// An extension's toolbar button.
#[derive(Clone)]
pub struct ActionButton {
    pub ext_id: String,
    pub title: String,
    pub icon: Option<egui::TextureHandle>,
    pub badge: String,
    pub badge_color: Color32,
    pub enabled: bool,
}

/// A context-menu item contributed by an extension (contextMenus API).
#[derive(Clone)]
pub struct ExtensionMenuItem {
    pub ext_id: String,
    pub item_id: String,
    pub title: String,
}

pub struct PageMenu {
    pub webview_id: WebViewId,
    pub menu: ContextMenu,
    pub pos: Pos2,
    pub extension_items: Vec<ExtensionMenuItem>,
}

pub struct SelectPopup {
    pub control: SelectElement,
    pub anchor: Rect,
}

pub struct DialogState {
    pub dialog: SimpleDialog,
    pub input: String,
    pub origin: String,
}

pub struct AuthState {
    pub request: AuthenticationRequest,
    pub username: String,
    pub password: String,
    pub host: String,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub shown_at: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Extensions,
    Settings,
}

pub struct CommandBar {
    pub text: String,
    /// Open the result in a new tab (Ctrl+T) rather than the current one (Ctrl+L in compact mode).
    pub new_tab: bool,
    pub selected: usize,
    pub just_opened: bool,
}

/// The extension popup currently shown, if any.
pub struct PopupView {
    pub blit: BlitFn,
    /// Size in points.
    pub size: egui::Vec2,
    pub anchor: Rect,
}

/// Everything the interface reads to draw a frame.
pub struct View<'a> {
    pub tabs: &'a Tabs,
    pub settings: &'a Settings,
    pub extensions: &'a [ExtensionEntry],
    pub actions: &'a [ActionButton],
    pub memory: Option<u64>,
    pub loaded_tabs: usize,
    pub content_blit: Option<BlitFn>,
    pub popup: Option<PopupView>,
    pub maximized: bool,
    pub time: f64,
}

/// Interface state that lives across frames.
pub struct UiState {
    pub palette: Palette,
    palette_from: Palette,
    palette_hue: f32,
    palette_changed_at: f64,
    pub url_text: String,
    pub url_editing: bool,
    pub focus_url: bool,
    pub command_bar: Option<CommandBar>,
    pub panel: Option<Panel>,
    pub page_menu: Option<PageMenu>,
    pub select: Option<SelectPopup>,
    pub dialog: Option<DialogState>,
    pub auth: Option<AuthState>,
    pub tooltip: Option<String>,
    pub toasts: Vec<Toast>,
    pub status_text: Option<String>,
    /// Where the page is drawn, in points. Mouse input inside it goes to the page.
    pub content_rect: Rect,
    /// Where the extension popup's page is drawn, in points.
    pub popup_rect: Option<Rect>,
    /// Interface elements floating over the page this frame (menus, panels, ...).
    pub overlay_rects: Vec<Rect>,
    /// Keyboard input goes to the page rather than the interface.
    pub content_focused: bool,
    /// 0 = hidden, 1 = shown. Only used in compact mode.
    pub sidebar_reveal: f32,
    pub renaming_workspace: Option<(WorkspaceId, String)>,
    /// Where the clicked extension button is, so its popup can be placed next to it.
    pub action_anchor: Option<(String, Rect)>,
}

impl UiState {
    pub fn new(hue: f32) -> Self {
        let palette = Palette::for_hue(hue);
        Self {
            palette,
            palette_from: palette,
            palette_hue: hue,
            palette_changed_at: f64::NEG_INFINITY,
            url_text: String::new(),
            url_editing: false,
            focus_url: false,
            command_bar: None,
            panel: None,
            page_menu: None,
            select: None,
            dialog: None,
            auth: None,
            tooltip: None,
            toasts: Vec::new(),
            status_text: None,
            content_rect: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
            popup_rect: None,
            overlay_rects: Vec::new(),
            content_focused: false,
            sidebar_reveal: 0.0,
            renaming_workspace: None,
            action_anchor: None,
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool, now: f64) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            shown_at: now,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn open_command_bar(&mut self, new_tab: bool, initial: String) {
        self.command_bar = Some(CommandBar {
            text: initial,
            new_tab,
            selected: 0,
            just_opened: true,
        });
        self.content_focused = false;
    }

    /// Whether a point (in points) should go to the page rather than the interface.
    pub fn point_is_in_page(&self, point: Pos2) -> bool {
        self.content_rect.contains(point)
            && !self.overlay_rects.iter().any(|rect| rect.contains(point))
            && self.popup_rect.is_none_or(|rect| !rect.contains(point))
    }

    fn update_palette(&mut self, hue: f32, time: f64) -> bool {
        if (hue - self.palette_hue).abs() > f32::EPSILON {
            self.palette_from = self.palette;
            self.palette_hue = hue;
            self.palette_changed_at = time;
        }
        let t = ((time - self.palette_changed_at) / 0.35).clamp(0.0, 1.0) as f32;
        let target = Palette::for_hue(hue);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.palette = theme::lerp_palette(&self.palette_from, &target, eased);
        t < 1.0
    }
}

/// Draw one frame of the interface.
pub fn draw(ui: &mut Ui, view: &View, st: &mut UiState, out: &mut Vec<UiAction>) {
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let hue = view.tabs.current_workspace().hue;
    if st.update_palette(hue, view.time) {
        ctx.request_repaint();
    }
    let palette = st.palette;
    theme::apply_style(&ctx, &palette);
    st.overlay_rects.clear();

    let painter = ui.painter().clone();
    theme::paint_background(&painter, screen, &palette);

    // Compact mode: the sidebar slides in over the page when the pointer reaches the left edge.
    let compact = view.settings.compact_mode;
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    if compact {
        let want = pointer.is_some_and(|p| p.x <= 6.0 || (st.sidebar_reveal > 0.5 && p.x <= SIDEBAR_WIDTH + 12.0))
            || st.url_editing
            || st.panel.is_some();
        let target = if want { 1.0 } else { 0.0 };
        let reveal = ctx.animate_value_with_time(egui::Id::unique("sidebar-reveal"), target, 0.16);
        st.sidebar_reveal = reveal;
    }

    let card = if compact {
        Rect::from_min_max(
            screen.min + vec2(MARGIN, MARGIN),
            screen.max - vec2(MARGIN, MARGIN),
        )
    } else {
        Rect::from_min_max(
            Pos2::new(screen.min.x + SIDEBAR_WIDTH, screen.min.y + MARGIN),
            screen.max - vec2(MARGIN, MARGIN),
        )
    };
    st.content_rect = card;

    draw_card(ui, view, st, card, &palette);

    let sidebar_rect = if compact {
        let x = -SIDEBAR_WIDTH + (SIDEBAR_WIDTH + MARGIN) * st.sidebar_reveal;
        Rect::from_min_size(
            Pos2::new(screen.min.x + x, screen.min.y + MARGIN),
            vec2(SIDEBAR_WIDTH - MARGIN, screen.height() - 2.0 * MARGIN),
        )
    } else {
        Rect::from_min_size(screen.min, vec2(SIDEBAR_WIDTH, screen.height()))
    };
    if !compact || st.sidebar_reveal > 0.01 {
        sidebar::draw(ui, view, st, sidebar_rect, compact, out);
        if compact {
            st.overlay_rects.push(sidebar_rect);
        }
    }

    overlays::draw(ui, view, st, out);
}

fn draw_card(ui: &mut Ui, view: &View, st: &mut UiState, card: Rect, palette: &Palette) {
    let painter = ui.painter().clone();
    let screen = ui.ctx().content_rect();

    let shadow = egui::Shadow {
        offset: [0, 2],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(70),
    };
    painter.add(shadow.as_shape(card, CARD_RADIUS));

    let active = view.tabs.active();
    let page_response = ui.interact(card, egui::Id::unique("page"), Sense::click());
    if page_response.clicked() || page_response.secondary_clicked() {
        out_focus(st);
    }

    match (active, &view.content_blit) {
        (Some(tab), Some(blit)) if tab.is_loaded() && tab.crashed.is_none() => {
            let blit = blit.clone();
            painter.add(egui::PaintCallback {
                rect: card,
                callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                    let clip = info.viewport_in_pixels();
                    let rect = euclid::default::Rect::new(
                        euclid::default::Point2D::new(clip.left_px, clip.from_bottom_px),
                        euclid::default::Size2D::new(clip.width_px, clip.height_px),
                    );
                    blit(painter.gl(), rect);
                })),
            });
            mask_corners(&painter, card, CARD_RADIUS as f32, palette, screen);
        },
        (Some(tab), _) => {
            painter.rect_filled(card, CARD_RADIUS, Color32::from_rgb(0xF6, 0xF6, 0xF8));
            let message = match &tab.crashed {
                Some(reason) => format!("This page crashed: {reason}\nReload to try again."),
                None => "Loading…".to_owned(),
            };
            painter.text(
                card.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(15.0),
                Color32::from_gray(90),
            );
        },
        (None, _) => {
            painter.rect_filled(card, CARD_RADIUS, Color32::from_black_alpha(40));
            painter.text(
                card.center() - vec2(0.0, 12.0),
                egui::Align2::CENTER_CENTER,
                "No tabs in this workspace",
                egui::FontId::proportional(17.0),
                palette.text_dim,
            );
            painter.text(
                card.center() + vec2(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                "Press Ctrl+T to open one",
                egui::FontId::proportional(13.0),
                palette.text_faint,
            );
        },
    }
    painter.rect_stroke(
        card,
        CARD_RADIUS,
        Stroke::new(1.0, palette.card_border),
        StrokeKind::Inside,
    );

    // A thin progress line along the top of the card while the page loads.
    if let Some(tab) = active
        && tab.is_loading()
    {
        let t = (view.time * 0.9).fract() as f32;
        let width = card.width() * 0.3;
        let x = card.min.x - width + (card.width() + width) * t;
        let bar = Rect::from_min_max(
            Pos2::new(x.max(card.min.x + 4.0), card.min.y + 1.0),
            Pos2::new((x + width).min(card.max.x - 4.0), card.min.y + 3.0),
        );
        if bar.width() > 0.0 {
            painter.rect_filled(bar, 1.0, palette.accent);
        }
        ui.ctx().request_repaint();
    }

    // Link targets under the pointer, bottom-left of the card, like Zen and Firefox.
    if let Some(status) = &st.status_text
        && !status.is_empty()
    {
        let galley = painter.layout_no_wrap(
            status.clone(),
            egui::FontId::proportional(12.0),
            palette.text,
        );
        let size = galley.size() + vec2(16.0, 8.0);
        let rect = Rect::from_min_size(
            Pos2::new(card.min.x + 6.0, card.max.y - size.y - 6.0),
            vec2(size.x.min(card.width() * 0.6), size.y),
        );
        painter.rect_filled(rect, 6.0, palette.panel);
        painter.rect_stroke(rect, 6.0, Stroke::new(1.0, palette.panel_border), StrokeKind::Inside);
        painter
            .with_clip_rect(rect.shrink(4.0))
            .galley(rect.min + vec2(8.0, 4.0), galley, palette.text);
    }
}

fn out_focus(st: &mut UiState) {
    st.content_focused = true;
    st.url_editing = false;
}

/// Servo paints the page into a rectangle; cover its four corners with the background so the
/// card looks rounded.
fn mask_corners(painter: &egui::Painter, card: Rect, radius: f32, palette: &Palette, screen: Rect) {
    const STEPS: usize = 8;
    let corners = [
        (card.left_top(), egui::vec2(1.0, 1.0), std::f32::consts::PI),
        (card.right_top(), egui::vec2(-1.0, 1.0), std::f32::consts::PI * 1.5),
        (card.right_bottom(), egui::vec2(-1.0, -1.0), 0.0),
        (card.left_bottom(), egui::vec2(1.0, -1.0), std::f32::consts::PI * 0.5),
    ];
    for (corner, inward, start_angle) in corners {
        let color = palette.bg_at(screen, corner);
        let center = corner + inward * radius;
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, color);
        for i in 0..=STEPS {
            let angle = start_angle + std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
            mesh.colored_vertex(center + egui::Vec2::angled(angle) * radius, color);
        }
        for i in 1..=STEPS as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Paint a favicon, or a globe when there is none.
pub fn paint_favicon(
    painter: &egui::Painter,
    rect: Rect,
    favicon: Option<&egui::TextureHandle>,
    color: Color32,
) {
    match favicon {
        Some(texture) => {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        },
        None => icons::paint(painter, rect.expand(3.0), icons::Icon::Globe, color),
    }
}
