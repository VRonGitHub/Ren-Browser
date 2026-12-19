/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The browser: one window, one Servo instance, tabs, the egui interface, and extensions.
//!
//! Memory notes:
//! * Every tab shares one offscreen rendering context (one WebRender instance). Only the
//!   active tab is shown and painted.
//! * Tabs not looked at for a while are unloaded: their `WebView` is dropped, which frees the
//!   page; the tab keeps its URL, title and favicon and reloads when clicked.
//! * Restored tabs start unloaded; only the active one loads at startup.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use euclid::Scale;
use servo::{
    ContextMenuElementInformationFlags, EmbedderControl, EmbedderControlId, FilePicker,
    LoadStatus, OffscreenRenderingContext, Opts, Preferences, RenderingContext, Servo,
    ServoBuilder, SimpleDialog, Theme, UserContentManager, WebView, WebViewBuilder, WebViewId,
    WindowRenderingContext,
};
use url::Url;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowAttributes};

use crate::AppEvent;
use crate::delegate::{RenDelegate, ServoEvent};
use crate::extensions::ExtState;
use crate::session::{self, Settings};
use crate::tabs::{Tab, TabId, TabKind, Tabs, display_title};
use crate::ui::{self, AuthState, DialogState, PageMenu, SelectPopup, UiAction, UiState, View};

use ren_ext_host::{TabEvent, ViewId};

/// Results of work done off the main thread (file dialogs).
#[derive(Debug)]
pub enum JobResult {
    /// The user picked an extension package or folder to install (`None`: cancelled).
    InstallPicked(Option<PathBuf>),
    /// Files picked for a page's `<input type=file>`.
    FilesPicked(u64, Option<Vec<PathBuf>>),
}

/// Something finished asynchronously inside Servo that the browser must react to.
pub enum Callback {
    /// The result of `evaluate_javascript` for the extension host.
    Host(u64, Result<serde_json::Value, String>),
    /// The measured content size of the extension popup, in CSS pixels.
    PopupSize(f32, f32),
}

/// How often background work runs.
const MEMORY_POLL: Duration = Duration::from_secs(2);
const UNLOAD_POLL: Duration = Duration::from_secs(20);
const SESSION_SAVE_DELAY: Duration = Duration::from_secs(2);

pub struct Browser {
    pub(crate) proxy: EventLoopProxy<AppEvent>,
    pub(crate) window: Window,
    pub(crate) servo: Servo,
    pub(crate) window_ctx: Rc<WindowRenderingContext>,
    pub(crate) content_ctx: Rc<OffscreenRenderingContext>,
    pub(crate) egui: egui_glow::EguiGlow,
    pub(crate) delegate: Rc<RenDelegate>,
    pub(crate) user_content: Rc<UserContentManager>,
    pub(crate) tabs: Tabs,
    pub(crate) settings: Settings,
    pub(crate) ui: UiState,
    pub(crate) ext: ExtState,
    pub(crate) callbacks: Rc<RefCell<Vec<Callback>>>,
    /// Tab and view notifications for the extension host, delivered after each pump step.
    pub(crate) ext_notices: Vec<ExtNotice>,

    started: Instant,
    exit: bool,
    redraw_at: Option<Instant>,
    pub(crate) content_dirty: bool,
    pub(crate) content_size: PhysicalSize<u32>,
    pub(crate) modifiers: ModifiersState,
    /// Pointer position in physical pixels.
    pub(crate) cursor: PhysicalPosition<f64>,
    pub(crate) pointer_in_page: bool,
    pub(crate) resize_dir: Option<winit::window::ResizeDirection>,
    pub(crate) popup_focused: bool,
    pub(crate) ime_control: Option<EmbedderControlId>,
    session_dirty_at: Option<Instant>,
    memory: Option<u64>,
    memory_checked: Instant,
    unload_checked: Instant,
    file_pickers: HashMap<u64, FilePicker>,
    next_job: u64,
    closed_tabs: Vec<(Url, TabKind, Option<u64>)>,
    pub(crate) last_frame: Instant,
    #[cfg(debug_assertions)]
    pub(crate) test_script: Option<crate::testing::TestScript>,
}

/// Queued for the extension host, so `BrowserOps` methods never re-enter it.
pub enum ExtNotice {
    Tab(TabEvent),
    ViewReset(ViewId, bool),
    BackgroundLoaded(ren_ext_host::ExtKey),
}

impl Browser {
    pub fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<AppEvent>) -> Result<Self, String> {
        let (tabs, settings) = session::load().unwrap_or_else(|| (Tabs::new(), Settings::default()));

        let attributes = WindowAttributes::default()
            .with_title("Ren")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(LogicalSize::new(560.0, 360.0))
            .with_window_icon(crate::ui::theme::window_icon())
            .with_visible(false);
        let window = event_loop
            .create_window(attributes)
            .map_err(|e| format!("could not create the window: {e}"))?;

        let display_handle = event_loop
            .display_handle()
            .map_err(|e| format!("no display handle: {e}"))?;
        let window_handle = window
            .window_handle()
            .map_err(|e| format!("no window handle: {e}"))?;
        let window_ctx = Rc::new(
            WindowRenderingContext::new(display_handle, window_handle, window.inner_size())
                .map_err(|e| format!("could not create an OpenGL context: {e:?}"))?,
        );
        window_ctx
            .make_current()
            .map_err(|e| format!("could not make the OpenGL context current: {e:?}"))?;
        let content_ctx = Rc::new(window_ctx.offscreen_context(PhysicalSize::new(800, 600)));

        let egui = egui_glow::EguiGlow::new(event_loop, window_ctx.glow_gl_api(), None, None, true);
        egui.egui_ctx.set_fonts(crate::ui::theme::fonts());
        egui.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        // Extensions first: their protocol handler must be registered before Servo starts.
        let ext = ExtState::new();
        let mut protocols = servo::protocol_handler::ProtocolRegistry::default();
        if let Some(resources) = ext.resources() {
            let _ = protocols.register(
                crate::extensions::SCHEME,
                crate::extensions::protocol::ExtensionProtocol::new(resources),
            );
        }

        let servo_dir = crate::paths::data_dir().join("servo");
        let _ = std::fs::create_dir_all(&servo_dir);
        let opts = Opts {
            config_dir: Some(servo_dir),
            ..Opts::default()
        };
        let preferences = preferences_from_args(Preferences {
            user_agent: user_agent(),
            ..Preferences::default()
        });
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences)
            .protocol_registry(protocols)
            .event_loop_waker(Box::new(crate::Waker(proxy.clone())))
            .build();

        let user_content = Rc::new(UserContentManager::new(&servo));
        let hue = tabs.current_workspace().hue;
        let now = Instant::now();

        let mut browser = Self {
            proxy,
            window,
            servo,
            window_ctx,
            content_ctx,
            egui,
            delegate: RenDelegate::new(),
            user_content,
            tabs,
            settings,
            ui: UiState::new(hue),
            ext,
            callbacks: Rc::new(RefCell::new(Vec::new())),
            ext_notices: Vec::new(),
            started: now,
            exit: false,
            redraw_at: Some(now),
            content_dirty: true,
            content_size: PhysicalSize::new(800, 600),
            modifiers: ModifiersState::empty(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            pointer_in_page: false,
            resize_dir: None,
            popup_focused: false,
            ime_control: None,
            session_dirty_at: None,
            memory: crate::memory::process_private_bytes(),
            memory_checked: now,
            unload_checked: now,
            file_pickers: HashMap::new(),
            next_job: 1,
            closed_tabs: Vec::new(),
            last_frame: now,
            #[cfg(debug_assertions)]
            test_script: crate::testing::TestScript::from_env(),
        };

        // `--load-extension <path>` (as in Chrome) installs or updates an extension at startup.
        // Other arguments are URLs (or files) to open, so Ren can be the default browser.
        let mut open = Vec::new();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            if arg == "--load-extension" {
                if let Some(path) = args.next() {
                    for path in path.split(',') {
                        browser.install_extension(PathBuf::from(path));
                    }
                }
            } else if arg == "--pref" {
                args.next(); // Applied before Servo started.
            } else if !arg.starts_with("--") {
                let path = PathBuf::from(&arg);
                let url = if path.exists() { Url::from_file_path(std::fs::canonicalize(&path).unwrap_or(path)).ok() } else { browser.resolve_input(&arg) };
                open.extend(url);
            }
        }

        browser.ext.register_all_user_scripts(&browser.user_content);
        browser.refresh_extension_ui();

        // Load the tab that was active; everything else stays unloaded until clicked.
        if !open.is_empty() {
            for url in open {
                browser.open_tab(url, true, TabKind::Normal, None);
            }
        } else if let Some(id) = browser.tabs.active_id() {
            browser.activate(id);
        } else if browser.tabs.tabs.iter().all(|t| t.workspace != Some(browser.tabs.active_workspace) && t.kind != TabKind::Essential) {
            let home = browser.settings.home_url.clone();
            if let Ok(url) = Url::parse(&home) {
                browser.open_tab(url, true, TabKind::Normal, None);
            }
        }

        browser.window.set_visible(true);
        browser.window.request_redraw();
        Ok(browser)
    }

    pub(crate) fn time(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    pub(crate) fn request_exit(&mut self) {
        self.exit = true;
    }

    pub(crate) fn schedule_redraw(&mut self, after: Duration) {
        let at = Instant::now() + after;
        self.redraw_at = Some(self.redraw_at.map_or(at, |current| current.min(at)));
    }

    pub fn request_redraw(&mut self) {
        self.redraw_at = None;
        self.window.request_redraw();
    }

    pub(crate) fn mark_session_dirty(&mut self) {
        if self.session_dirty_at.is_none() {
            self.session_dirty_at = Some(Instant::now());
        }
    }

    // ---------------------------------------------------------------------------------------
    // The event pump
    // ---------------------------------------------------------------------------------------

    /// Let Servo run, then react to everything it reported.
    pub fn pump(&mut self) {
        for _ in 0..4 {
            self.servo.spin_event_loop();
            let events = self.delegate.take_events();
            let callbacks = std::mem::take(&mut *self.callbacks.borrow_mut());
            if events.is_empty() && callbacks.is_empty() && self.ext_notices.is_empty() {
                break;
            }
            for event in events {
                self.handle_servo_event(event);
            }
            for callback in callbacks {
                match callback {
                    Callback::Host(reply, result) => {
                        self.with_host(|host, ops| host.script_result(reply, result, ops));
                    },
                    Callback::PopupSize(width, height) => self.set_popup_content_size(width, height),
                }
            }
            self.flush_ext_notices();
        }
        self.after_host_calls();
    }

    fn handle_servo_event(&mut self, event: ServoEvent) {
        match event {
            ServoEvent::FrameReady(id) => {
                if self.tabs.active().and_then(Tab::webview_id) == Some(id) {
                    self.content_dirty = true;
                    self.schedule_redraw(Duration::ZERO);
                } else if self.ext.popup_webview_id() == Some(id) {
                    self.ext.popup_dirty();
                    self.schedule_redraw(Duration::ZERO);
                }
            },
            ServoEvent::UrlChanged(id, url) => {
                let active = self.tabs.active().and_then(Tab::webview_id) == Some(id);
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.url = url.clone();
                    let tab_id = tab.id;
                    if active && !self.ui.url_editing {
                        self.ui.url_text = url.to_string();
                    }
                    self.ext_notices.push(ExtNotice::Tab(TabEvent::Navigation {
                        tab_id: tab_id as i64,
                        url: url.to_string(),
                        phase: ren_ext_host::NavigationPhase::Committed,
                    }));
                    self.notify_tab_updated(tab_id, serde_json::json!({ "url": url.as_str() }));
                    self.mark_session_dirty();
                    self.schedule_redraw(Duration::ZERO);
                }
            },
            ServoEvent::TitleChanged(id, title) => {
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.title = title
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| display_title(&tab.url));
                    let (tab_id, title) = (tab.id, tab.title.clone());
                    if self.tabs.active_id() == Some(tab_id) {
                        self.window.set_title(&format!("{title} — Ren"));
                    }
                    self.notify_tab_updated(tab_id, serde_json::json!({ "title": title }));
                    self.mark_session_dirty();
                    self.schedule_redraw(Duration::ZERO);
                }
            },
            ServoEvent::StatusText(id, text) => {
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.status_text = text.clone();
                    if self.tabs.active().and_then(Tab::webview_id) == Some(id) {
                        self.ui.status_text = text;
                        self.schedule_redraw(Duration::ZERO);
                    }
                }
            },
            ServoEvent::LoadStatus(id, status) => self.handle_load_status(id, status),
            ServoEvent::Cursor(id, cursor) => {
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.cursor = cursor;
                }
                let in_page_view = self.tabs.active().and_then(Tab::webview_id) == Some(id)
                    || self.ext.popup_webview_id() == Some(id);
                if in_page_view && self.pointer_in_page {
                    crate::input::set_servo_cursor(&self.window, cursor);
                }
            },
            ServoEvent::Favicon(id) => self.update_favicon(id),
            ServoEvent::History(id, entries, current) => {
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.can_go_back = current > 0;
                    tab.can_go_forward = current + 1 < entries.len();
                    self.schedule_redraw(Duration::ZERO);
                }
            },
            ServoEvent::Closed(id) => {
                if let Some(tab_id) = self.tabs.by_webview(id).map(|t| t.id) {
                    self.close_tab(tab_id);
                } else if self.ext.popup_webview_id() == Some(id) {
                    self.close_popup();
                } else if let Some(key) = self.ext.background_key(id) {
                    self.ext.backgrounds.remove(&key);
                    self.ext_notices.push(ExtNotice::ViewReset(ViewId::Background(key), true));
                }
            },
            ServoEvent::Crashed(id, reason) => {
                if let Some(tab) = self.tabs.by_webview_mut(id) {
                    tab.crashed = Some(reason.clone());
                    tab.load_status = LoadStatus::Complete;
                    let now = self.time();
                    self.ui.toast(format!("A page crashed: {reason}"), true, now);
                    self.schedule_redraw(Duration::ZERO);
                } else {
                    log::warn!("An extension page crashed: {reason}");
                }
            },
            ServoEvent::CreateNew(parent, request) => {
                let after = self.tabs.by_webview(parent).map(|t| t.id);
                let webview = request
                    .builder(self.content_ctx.clone())
                    .delegate(self.delegate.clone())
                    .user_content_manager(self.user_content.clone())
                    .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
                    .build();
                let url = webview.url().unwrap_or_else(|| Url::parse("about:blank").unwrap());
                let id = self.tabs.next_tab_id();
                let workspace = Some(self.tabs.active_workspace);
                let mut tab = Tab::new(id, workspace, TabKind::Normal, url);
                tab.load_status = LoadStatus::Started;
                tab.webview = Some(webview);
                self.tabs.insert(tab, after.filter(|a| self.tabs.get(*a).is_some_and(|t| t.kind == TabKind::Normal)));
                self.notify_tab_created(id);
                self.activate(id);
            },
            ServoEvent::ShowControl(id, control) => self.show_control(id, control),
            ServoEvent::HideControl(_id, control_id) => self.hide_control(control_id),
            ServoEvent::Resource(id, load) => crate::extensions::dnr::handle_resource(self, id, load),
            ServoEvent::Permission(_id, request) => {
                // Ren has no permission prompts yet: deny (camera, location, notifications...).
                request.deny();
            },
            ServoEvent::Authentication(id, request) => {
                if self.tabs.by_webview(id).is_some() {
                    let host = request.url().host_str().unwrap_or("").to_owned();
                    self.ui.auth = Some(AuthState {
                        request,
                        username: String::new(),
                        password: String::new(),
                        host,
                    });
                    self.schedule_redraw(Duration::ZERO);
                }
            },
            ServoEvent::Navigation(_id, request) => request.allow(),
            ServoEvent::Fullscreen(_id, fullscreen) => {
                self.window.set_fullscreen(fullscreen.then_some(winit::window::Fullscreen::Borderless(None)));
            },
            ServoEvent::Console(id, level, message) => {
                if self.tabs.by_webview(id).is_none() {
                    log::info!("[extension {level:?}] {message}");
                } else {
                    log::debug!("[page {level:?}] {message}");
                }
            },
        }
    }

    fn handle_load_status(&mut self, id: WebViewId, status: LoadStatus) {
        if let Some(tab) = self.tabs.by_webview_mut(id) {
            tab.load_status = status;
            let tab_id = tab.id as i64;
            let url = tab.url.to_string();
            match status {
                LoadStatus::Started => {
                    tab.crashed = None;
                    self.ext_notices.push(ExtNotice::ViewReset(ViewId::Tab(tab_id), false));
                    self.ext_notices.push(ExtNotice::Tab(TabEvent::Navigation {
                        tab_id,
                        url,
                        phase: ren_ext_host::NavigationPhase::BeforeNavigate,
                    }));
                    self.notify_tab_updated(tab_id as TabId, serde_json::json!({ "status": "loading" }));
                },
                LoadStatus::HeadParsed => {
                    self.ext_notices.push(ExtNotice::Tab(TabEvent::Navigation {
                        tab_id,
                        url,
                        phase: ren_ext_host::NavigationPhase::DomContentLoaded,
                    }));
                },
                LoadStatus::Complete | LoadStatus::Stopped => {
                    self.ext_notices.push(ExtNotice::Tab(TabEvent::Navigation {
                        tab_id,
                        url,
                        phase: ren_ext_host::NavigationPhase::Completed,
                    }));
                    self.notify_tab_updated(tab_id as TabId, serde_json::json!({ "status": "complete" }));
                },
            }
            self.schedule_redraw(Duration::ZERO);
        } else if let Some(key) = self.ext.background_key(id) {
            match status {
                LoadStatus::Started => self.ext_notices.push(ExtNotice::ViewReset(ViewId::Background(key), false)),
                LoadStatus::Complete => self.ext_notices.push(ExtNotice::BackgroundLoaded(key)),
                _ => {},
            }
        } else if self.ext.popup_webview_id() == Some(id) {
            match status {
                LoadStatus::Started => {
                    if let Some(key) = self.ext.popup_key() {
                        self.ext_notices.push(ExtNotice::ViewReset(ViewId::Popup(key), false));
                    }
                },
                LoadStatus::Complete => self.measure_popup(),
                _ => {},
            }
        }
    }

    pub(crate) fn flush_ext_notices(&mut self) {
        while !self.ext_notices.is_empty() {
            let notices = std::mem::take(&mut self.ext_notices);
            for notice in notices {
                match notice {
                    ExtNotice::Tab(event) => {
                        self.with_host(|host, ops| host.tab_event(event, ops));
                    },
                    ExtNotice::ViewReset(view, closed) => {
                        self.with_host(|host, ops| host.view_reset(view, closed, ops));
                    },
                    ExtNotice::BackgroundLoaded(key) => {
                        self.with_host(|host, ops| host.background_loaded(key, ops));
                    },
                }
            }
        }
    }

    /// Things host calls asked for that need the host itself (content scripts, UI caches).
    pub(crate) fn after_host_calls(&mut self) {
        if !self.ext.scripts_dirty.is_empty() {
            let keys = std::mem::take(&mut self.ext.scripts_dirty);
            for key in keys {
                self.ext.refresh_user_script(key, &self.user_content);
            }
        }
        let active = self.tabs.active_id().map(|id| id as i64);
        if self.ext.ui_dirty || self.ext.buttons_tab != active {
            self.refresh_extension_ui();
        }
    }

    pub(crate) fn refresh_extension_ui(&mut self) {
        let active = self.tabs.active_id().map(|id| id as i64);
        self.ext.refresh_ui(&self.egui.egui_ctx, active);
        self.schedule_redraw(Duration::ZERO);
    }

    /// Run `f` with the extension host and `self` as its `BrowserOps`.
    pub(crate) fn with_host<R>(&mut self, f: impl FnOnce(&mut ren_ext_host::Host, &mut Self) -> R) -> Option<R> {
        let mut host = self.ext.host.take()?;
        let result = f(&mut host, self);
        self.ext.host = Some(host);
        Some(result)
    }

    // ---------------------------------------------------------------------------------------
    // Tabs
    // ---------------------------------------------------------------------------------------

    pub(crate) fn create_webview(&self, url: Url) -> WebView {
        let webview = WebViewBuilder::new(&self.servo, self.content_ctx.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
            .delegate(self.delegate.clone())
            .user_content_manager(self.user_content.clone())
            .build();
        webview.notify_theme_change(Theme::Light);
        webview
    }

    /// Open a tab. Returns its id.
    pub(crate) fn open_tab(&mut self, url: Url, activate: bool, kind: TabKind, after: Option<TabId>) -> TabId {
        let id = self.tabs.next_tab_id();
        let workspace = if kind == TabKind::Essential { None } else { Some(self.tabs.active_workspace) };
        let mut tab = Tab::new(id, workspace, kind, url.clone());
        tab.load_status = LoadStatus::Started;
        tab.webview = Some(self.create_webview(url));
        if !activate && let Some(webview) = &tab.webview {
            webview.hide();
        }
        self.tabs.insert(tab, after);
        self.notify_tab_created(id);
        if activate {
            self.activate(id);
        }
        self.mark_session_dirty();
        id
    }

    pub(crate) fn activate(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get(id) else {
            return;
        };
        if let Some(workspace) = tab.workspace
            && workspace != self.tabs.active_workspace
        {
            self.tabs.active_workspace = workspace;
        }
        let previous = self.tabs.active_id();
        if let Some(previous) = previous.filter(|p| *p != id)
            && let Some(webview) = self.tabs.get(previous).and_then(|t| t.webview.as_ref())
        {
            webview.hide();
            webview.set_focused(false);
        }
        let workspace = self.tabs.active_workspace;
        if let Some(ws) = self.tabs.workspace_mut(workspace) {
            ws.active_tab = Some(id);
        }

        let needs_load = self.tabs.get(id).is_some_and(|t| t.webview.is_none());
        if needs_load {
            let url = self.tabs.get(id).map(|t| t.url.clone()).unwrap();
            let webview = self.create_webview(url);
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.webview = Some(webview);
                tab.load_status = LoadStatus::Started;
                tab.crashed = None;
            }
            self.notify_tab_updated(id, serde_json::json!({ "discarded": false }));
        }
        let size = self.content_size;
        let focused = self.ui.content_focused;
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.last_active = Instant::now();
            if let Some(webview) = &tab.webview {
                webview.show();
                webview.resize(size);
                webview.set_focused(focused);
            }
            if !self.ui.url_editing {
                self.ui.url_text = tab.url.to_string();
            }
            self.ui.status_text = None;
            let title = format!("{} — Ren", tab.title);
            self.window.set_title(&title);
        }
        self.ui.select = None;
        self.ui.page_menu = None;
        self.content_dirty = true;
        if previous != Some(id) {
            self.ext_notices.push(ExtNotice::Tab(TabEvent::Activated { tab_id: id as i64 }));
        }
        self.mark_session_dirty();
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn close_tab(&mut self, id: TabId) {
        let was_active = self.tabs.active_id() == Some(id);
        let next = self.tabs.neighbour_of(id);
        let Some(tab) = self.tabs.remove(id) else {
            return;
        };
        if !tab.url.as_str().starts_with("about:") {
            self.closed_tabs.push((tab.url.clone(), tab.kind, tab.workspace));
            if self.closed_tabs.len() > 20 {
                self.closed_tabs.remove(0);
            }
        }
        drop(tab);
        for workspace in &mut self.tabs.workspaces {
            if workspace.active_tab == Some(id) {
                workspace.active_tab = None;
            }
        }
        self.ext_notices.push(ExtNotice::ViewReset(ViewId::Tab(id as i64), true));
        self.ext_notices.push(ExtNotice::Tab(TabEvent::Removed { tab_id: id as i64 }));
        if was_active {
            if let Some(next) = next {
                self.activate(next);
            } else {
                self.window.set_title("Ren");
                self.ui.url_text.clear();
            }
        }
        self.mark_session_dirty();
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn reopen_closed_tab(&mut self) {
        if let Some((url, kind, workspace)) = self.closed_tabs.pop() {
            if let Some(workspace) = workspace.filter(|w| self.tabs.workspace(*w).is_some()) {
                self.tabs.active_workspace = workspace;
            }
            let kind = if kind == TabKind::Essential { TabKind::Normal } else { kind };
            self.open_tab(url, true, kind, None);
        }
    }

    /// Drop a tab's page to free its memory. It reloads when activated.
    pub(crate) fn unload_tab(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        if tab.webview.take().is_none() {
            return;
        }
        tab.load_status = LoadStatus::Complete;
        tab.status_text = None;
        tab.blocked_requests = 0;
        self.ext_notices.push(ExtNotice::ViewReset(ViewId::Tab(id as i64), false));
        self.notify_tab_updated(id, serde_json::json!({ "discarded": true }));
        if self.tabs.active_id() == Some(id) {
            self.content_dirty = true;
        }
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn navigate_tab(&mut self, id: TabId, url: Url) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        tab.url = url.clone();
        tab.title = display_title(&url);
        match &tab.webview {
            Some(webview) => webview.load(url),
            None => {
                if self.tabs.active_id() == Some(id) {
                    self.activate(id);
                }
            },
        }
        self.mark_session_dirty();
        self.schedule_redraw(Duration::ZERO);
    }

    /// Turn what the user typed into a URL: an address if it looks like one, else a search.
    pub(crate) fn resolve_input(&self, text: &str) -> Option<Url> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if let Ok(url) = Url::parse(text)
            && matches!(url.scheme(), "http" | "https" | "file" | "about" | "data" | crate::extensions::SCHEME)
        {
            return Some(url);
        }
        let looks_like_host = !text.contains(' ')
            && (text.starts_with("localhost")
                || (text.contains('.') && !text.starts_with('.') && !text.ends_with('.')));
        if looks_like_host && let Ok(url) = Url::parse(&format!("https://{text}")) {
            return Some(url);
        }
        let query = percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string();
        Url::parse(&self.settings.search_url.replace("%s", &query)).ok()
    }

    pub(crate) fn notify_tab_created(&mut self, id: TabId) {
        if let Some(info) = self.tab_info(id) {
            self.ext_notices.push(ExtNotice::Tab(TabEvent::Created(info)));
        }
    }

    pub(crate) fn notify_tab_updated(&mut self, id: TabId, change: serde_json::Value) {
        if self.ext.host.is_none() && self.ext.is_empty() {
            return;
        }
        if let Some(info) = self.tab_info(id) {
            self.ext_notices.push(ExtNotice::Tab(TabEvent::Updated { tab: info, change }));
        }
    }

    pub(crate) fn tab_info(&self, id: TabId) -> Option<ren_ext_host::TabInfo> {
        let index = self.tabs.index_of(id)?;
        let tab = &self.tabs.tabs[index];
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
        let scale = self.window.scale_factor();
        Some(ren_ext_host::TabInfo {
            id: tab.id as i64,
            index: index as i64,
            window_id: 1,
            active: self.tabs.active_id() == Some(id),
            pinned: tab.kind != TabKind::Normal,
            highlighted: self.tabs.active_id() == Some(id),
            incognito: false,
            url: tab.url.to_string(),
            title: tab.title.clone(),
            fav_icon_url: String::new(),
            status: if tab.is_loading() { "loading" } else { "complete" }.to_owned(),
            discarded: !tab.is_loaded(),
            audible: false,
            muted_info: Default::default(),
            width: (self.content_size.width as f64 / scale) as i64,
            height: (self.content_size.height as f64 / scale) as i64,
            last_accessed: now_ms - tab.last_active.elapsed().as_millis() as f64,
        })
    }

    fn update_favicon(&mut self, id: WebViewId) {
        let ctx = self.egui.egui_ctx.clone();
        let Some(tab) = self.tabs.by_webview_mut(id) else {
            return;
        };
        let Some(webview) = &tab.webview else {
            return;
        };
        let texture = webview
            .favicon()
            .and_then(|image| crate::ui::theme::favicon_texture(&ctx, &image, &format!("favicon-{}", tab.id)));
        if texture.is_some() {
            tab.favicon = texture;
            self.schedule_redraw(Duration::ZERO);
        }
    }

    // ---------------------------------------------------------------------------------------
    // Page controls (dialogs, menus, pickers)
    // ---------------------------------------------------------------------------------------

    fn show_control(&mut self, id: WebViewId, control: EmbedderControl) {
        let scale = self.window.scale_factor() as f32;
        let origin = self.ui.content_rect.min;
        match control {
            EmbedderControl::SimpleDialog(dialog) => self.show_dialog(id, dialog),
            EmbedderControl::SelectElement(select) => {
                let rect = select.position();
                let anchor = egui::Rect::from_min_max(
                    origin + egui::vec2(rect.min.x as f32, rect.min.y as f32) / scale,
                    origin + egui::vec2(rect.max.x as f32, rect.max.y as f32) / scale,
                );
                self.ui.select = Some(SelectPopup { control: select, anchor });
                self.schedule_redraw(Duration::ZERO);
            },
            EmbedderControl::ContextMenu(menu) => {
                let rect = menu.position();
                let pos = origin + egui::vec2(rect.min.x as f32, rect.min.y as f32) / scale;
                let info = menu.element_info().clone();
                let page_url = self.tabs.by_webview(id).map(|t| t.url.to_string()).unwrap_or_default();
                let ctx = ren_ext_host::MenuContext {
                    page_url,
                    link_url: info.link_url.as_ref().map(|u| u.to_string()),
                    src_url: info.image_url.as_ref().map(|u| u.to_string()),
                    selection_text: None,
                    editable: info.flags.contains(ContextMenuElementInformationFlags::EditableText),
                    image: info.flags.contains(ContextMenuElementInformationFlags::Image),
                };
                let extension_items = self
                    .ext
                    .host
                    .as_ref()
                    .map(|host| host.context_menu_items(&ctx))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|item| ui::ExtensionMenuItem {
                        ext_id: item.key.0.to_string(),
                        item_id: item.item_id,
                        title: item.title,
                    })
                    .collect();
                self.ext.menu_context = Some(ctx);
                self.ui.page_menu = Some(PageMenu { webview_id: id, menu, pos, extension_items });
                self.schedule_redraw(Duration::ZERO);
            },
            EmbedderControl::FilePicker(picker) => {
                let job = self.next_job;
                self.next_job += 1;
                let multiple = picker.allow_select_multiple();
                let filters: Vec<String> = picker.filter_patterns().iter().map(|p| p.0.clone()).collect();
                self.file_pickers.insert(job, picker);
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let mut dialog = rfd::FileDialog::new();
                    if !filters.is_empty() {
                        dialog = dialog.add_filter("Allowed files", &filters);
                    }
                    let picked = if multiple {
                        dialog.pick_files()
                    } else {
                        dialog.pick_file().map(|p| vec![p])
                    };
                    let _ = proxy.send_event(AppEvent::Job(JobResult::FilesPicked(job, picked)));
                });
            },
            EmbedderControl::ColorPicker(_picker) => {
                // No colour picker yet; dropping it answers with no change.
            },
            EmbedderControl::InputMethod(control) => {
                self.ime_control = Some(control.id());
                self.window.set_ime_allowed(true);
                let rect = control.position();
                let pos = PhysicalPosition::new(
                    (origin.x * scale) as f64 + rect.min.x as f64,
                    (origin.y * scale) as f64 + rect.max.y as f64,
                );
                self.window.set_ime_cursor_area(pos, PhysicalSize::new(rect.width().max(1) as u32, rect.height().max(1) as u32));
            },
            EmbedderControl::Tooltip(tooltip) => {
                self.ui.tooltip = Some(tooltip.text.clone());
                self.schedule_redraw(Duration::ZERO);
            },
        }
    }

    fn hide_control(&mut self, control_id: EmbedderControlId) {
        if self.ui.select.as_ref().is_some_and(|s| s.control.id() == control_id) {
            self.ui.select = None;
        }
        if self.ui.page_menu.as_ref().is_some_and(|m| m.menu.id() == control_id) {
            self.ui.page_menu = None;
        }
        if self.ime_control == Some(control_id) {
            self.ime_control = None;
            self.window.set_ime_allowed(false);
        }
        self.ui.tooltip = None;
        self.schedule_redraw(Duration::ZERO);
    }

    fn show_dialog(&mut self, id: WebViewId, dialog: SimpleDialog) {
        // Extension API calls arrive as prompt() calls; answer them without showing anything.
        if let SimpleDialog::Prompt(mut prompt) = dialog {
            if prompt.message().starts_with(ren_ext_host::ren_ext_bridge::PROMPT_PREFIX) {
                let message = prompt.message().to_owned();
                let reply = self.view_and_url(id).and_then(|(view, url)| {
                    self.with_host(|host, ops| host.handle_prompt(view, &url, &message, ops)).flatten()
                });
                match reply {
                    Some(reply) => {
                        prompt.set_current_value(&reply);
                        prompt.confirm();
                    },
                    None => prompt.dismiss(),
                }
                return;
            }
            return self.show_page_dialog(id, SimpleDialog::Prompt(prompt));
        }
        self.show_page_dialog(id, dialog);
    }

    fn show_page_dialog(&mut self, id: WebViewId, dialog: SimpleDialog) {
        let Some(tab) = self.tabs.by_webview(id) else {
            // Dialogs from background pages and popups are not shown.
            dialog.dismiss();
            return;
        };
        if self.tabs.active_id() != Some(tab.id) || self.ui.dialog.is_some() {
            dialog.dismiss();
            return;
        }
        let origin = tab.url.host_str().map(str::to_owned).unwrap_or_else(|| "This page".to_owned());
        let input = match &dialog {
            SimpleDialog::Prompt(prompt) => prompt.current_value().to_owned(),
            _ => String::new(),
        };
        self.ui.dialog = Some(DialogState { dialog, input, origin });
        self.schedule_redraw(Duration::ZERO);
    }

    /// The extension-host view and current URL of a webview.
    pub(crate) fn view_and_url(&self, id: WebViewId) -> Option<(ViewId, String)> {
        if let Some(tab) = self.tabs.by_webview(id) {
            let url = tab.webview.as_ref().and_then(WebView::url).unwrap_or_else(|| tab.url.clone());
            return Some((ViewId::Tab(tab.id as i64), url.to_string()));
        }
        if let Some(key) = self.ext.background_key(id) {
            let url = self.ext.backgrounds.get(&key).and_then(WebView::url)?;
            return Some((ViewId::Background(key), url.to_string()));
        }
        if self.ext.popup_webview_id() == Some(id) {
            let key = self.ext.popup_key()?;
            let url = self.ext.popup_url()?;
            return Some((ViewId::Popup(key), url.to_string()));
        }
        None
    }

    pub fn handle_job_result(&mut self, result: JobResult) {
        match result {
            JobResult::InstallPicked(Some(path)) => self.install_extension(path),
            JobResult::InstallPicked(None) => {},
            JobResult::FilesPicked(job, paths) => {
                if let Some(mut picker) = self.file_pickers.remove(&job) {
                    match paths {
                        Some(paths) => {
                            picker.select(&paths);
                            picker.submit();
                        },
                        None => picker.dismiss(),
                    }
                }
            },
        }
    }

    pub(crate) fn pick_extension_file(&self, folder: bool) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let picked = if folder {
                rfd::FileDialog::new().set_title("Load an unpacked extension").pick_folder()
            } else {
                rfd::FileDialog::new()
                    .set_title("Install an extension")
                    .add_filter("Extensions", &["xpi", "crx", "zip"])
                    .pick_file()
            };
            let _ = proxy.send_event(AppEvent::Job(JobResult::InstallPicked(picked)));
        });
    }

    pub(crate) fn install_extension(&mut self, path: PathBuf) {
        let result = self.with_host(|host, ops| host.install(&path, ops));
        let now = self.time();
        match result {
            Some(Ok(key)) => {
                let name = self
                    .ext
                    .host
                    .as_ref()
                    .and_then(|h| h.extensions().into_iter().find(|e| e.key == key))
                    .map(|e| e.name)
                    .unwrap_or_else(|| "Extension".to_owned());
                self.ui.toast(format!("{name} was added"), false, now);
                self.ext.ui_dirty = true;
            },
            Some(Err(error)) => self.ui.toast(format!("Could not install: {error}"), true, now),
            None => self.ui.toast("Extensions are unavailable", true, now),
        }
        self.after_host_calls();
        self.schedule_redraw(Duration::ZERO);
    }

    // ---------------------------------------------------------------------------------------
    // Drawing
    // ---------------------------------------------------------------------------------------

    pub(crate) fn redraw(&mut self) {
        self.redraw_at = None;
        self.last_frame = Instant::now();
        let time = self.time();
        let mut actions = Vec::new();

        let content_blit: Option<ui::BlitFn> = self.content_ctx.render_to_parent_callback().map(Arc::from);
        let popup = self.ext.popup_view();
        let loaded_tabs = self.tabs.tabs.iter().filter(|t| t.is_loaded()).count();
        let maximized = self.window.is_maximized();
        {
            let view = View {
                tabs: &self.tabs,
                settings: &self.settings,
                extensions: &self.ext.entries,
                actions: &self.ext.buttons,
                memory: self.memory,
                loaded_tabs,
                content_blit,
                popup,
                maximized,
                time,
            };
            let state = &mut self.ui;
            self.egui.run(&self.window, |ui| ui::draw(ui, &view, state, &mut actions));
        }
        // egui sets the arrow cursor over the page; put the page's own cursor back.
        if self.pointer_in_page
            && self.resize_dir.is_none()
            && let Some(tab) = self.tabs.active()
        {
            crate::input::set_servo_cursor(&self.window, tab.cursor);
        }

        // Keep the page exactly the size of its card.
        let scale = self.window.scale_factor() as f32;
        let rect = self.ui.content_rect;
        let size = PhysicalSize::new(
            (rect.width() * scale).round().max(1.0) as u32,
            (rect.height() * scale).round().max(1.0) as u32,
        );
        if size != self.content_size {
            self.content_size = size;
            if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
                webview.resize(size);
            }
            self.content_dirty = true;
        }

        if self.content_dirty {
            if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
                let _ = self.content_ctx.make_current();
                webview.paint();
                self.content_ctx.present();
            }
            self.content_dirty = false;
        }
        self.ext.paint_popup();

        let _ = self.window_ctx.make_current();
        self.window_ctx.prepare_for_rendering();
        self.egui.paint(&self.window);
        self.window_ctx.present();

        if self.egui.egui_ctx.has_requested_repaint() {
            self.schedule_redraw(Duration::from_millis(16));
        }

        if !actions.is_empty() {
            log::debug!("ui actions: {actions:?}");
        }
        log::trace!("frame drawn, pointer {:?}", self.egui.egui_ctx.input(|i| i.pointer.hover_pos()));
        for action in actions {
            self.apply(action);
        }
        self.flush_ext_notices();
        self.after_host_calls();
    }

    // ---------------------------------------------------------------------------------------
    // Housekeeping
    // ---------------------------------------------------------------------------------------

    pub fn housekeeping(&mut self) {
        let now = Instant::now();

        if now.duration_since(self.memory_checked) >= MEMORY_POLL {
            self.memory_checked = now;
            let memory = crate::memory::process_private_bytes();
            // Only redraw when the shown value changes noticeably.
            let changed = match (memory, self.memory) {
                (Some(a), Some(b)) => a.abs_diff(b) > 1 << 20,
                (a, b) => a.is_some() != b.is_some(),
            };
            self.memory = memory;
            if changed && self.settings.show_memory {
                self.schedule_redraw(Duration::ZERO);
            }
        }

        if now.duration_since(self.unload_checked) >= UNLOAD_POLL {
            self.unload_checked = now;
            self.unload_idle_tabs(now);
        }

        if self.session_dirty_at.is_some_and(|at| now.duration_since(at) >= SESSION_SAVE_DELAY) {
            self.session_dirty_at = None;
            session::save(&self.tabs, &self.settings);
        }

        if !self.ext.started {
            self.ext.started = true;
            self.with_host(|host, ops| host.startup(ops));
            self.after_host_calls();
        }
        if self.ext.host.as_ref().and_then(|h| h.next_deadline()).is_some_and(|d| d <= now) {
            self.with_host(|host, ops| host.tick(now, ops));
            self.flush_ext_notices();
            self.after_host_calls();
        }
        #[cfg(debug_assertions)]
        self.run_test_script();
        self.ext.housekeeping(now, &self.callbacks);
        if self.ext.take_measure_request() {
            self.measure_popup();
        }
    }

    fn unload_idle_tabs(&mut self, now: Instant) {
        let visible: Vec<TabId> = self.tabs.workspaces.iter().filter_map(|w| w.active_tab).collect();
        let current = self.tabs.active_id();
        let mut candidates: Vec<(Instant, TabId)> = self
            .tabs
            .tabs
            .iter()
            .filter(|t| t.is_loaded() && Some(t.id) != current)
            .map(|t| (t.last_active, t.id))
            .collect();
        candidates.sort();

        if self.settings.unload_after_minutes > 0 {
            let limit = Duration::from_secs(self.settings.unload_after_minutes as u64 * 60);
            for (last_active, id) in &candidates {
                if now.duration_since(*last_active) >= limit {
                    log::info!("Unloading idle tab {id}");
                    self.unload_tab(*id);
                }
            }
        }

        // Under memory pressure, unload the least recently used background tab each time.
        if let Some(load) = crate::memory::system_memory_load_percent()
            && load >= self.settings.low_memory_percent
            && let Some((_, id)) = candidates.iter().find(|(_, id)| self.tabs.get(*id).is_some_and(Tab::is_loaded) && !visible.contains(id)).or(candidates.first())
        {
            log::info!("System memory at {load}%: unloading tab {id}");
            self.unload_tab(*id);
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let mut deadline = self.redraw_at;
        let mut consider = |at: Instant| {
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        };
        consider(self.memory_checked + MEMORY_POLL);
        consider(self.unload_checked + UNLOAD_POLL);
        if let Some(at) = self.session_dirty_at {
            consider(at + SESSION_SAVE_DELAY);
        }
        if let Some(at) = self.ext.host.as_ref().and_then(|h| h.next_deadline()) {
            consider(at);
        }
        if let Some(at) = self.ext.next_deadline() {
            consider(at);
        }
        if !self.ext.started {
            consider(Instant::now());
        }
        #[cfg(debug_assertions)]
        if let Some(at) = self.test_script.as_ref().and_then(|s| s.next_deadline()) {
            consider(at);
        }
        deadline
    }

    pub fn shutdown(&mut self) {
        session::save(&self.tabs, &self.settings);
        if let Some(host) = &mut self.ext.host {
            host.shutdown();
        }
        // Drop webviews before Servo goes away.
        self.ext.close_all();
        for tab in &mut self.tabs.tabs {
            tab.webview = None;
        }
        self.servo.spin_event_loop();
        let _ = self.window_ctx.make_current();
        self.egui.destroy();
    }

    // ---------------------------------------------------------------------------------------
    // Interface actions
    // ---------------------------------------------------------------------------------------

    pub(crate) fn apply(&mut self, action: UiAction) {
        let now = self.time();
        match action {
            UiAction::Activate(id) => {
                self.ui.content_focused = true;
                self.activate(id);
            },
            UiAction::Close(id) => self.close_tab(id),
            UiAction::Navigate(text) => {
                if let Some(url) = self.resolve_input(&text) {
                    match self.tabs.active_id() {
                        Some(id) => self.navigate_tab(id, url),
                        None => {
                            self.open_tab(url, true, TabKind::Normal, None);
                        },
                    }
                    self.ui.content_focused = true;
                }
            },
            UiAction::OpenInNewTab(text) => {
                if let Some(url) = self.resolve_input(&text) {
                    let after = self.tabs.active_id();
                    self.open_tab(url, true, TabKind::Normal, after);
                    self.ui.content_focused = true;
                }
            },
            UiAction::Back => {
                if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
                    webview.go_back(1);
                }
            },
            UiAction::Forward => {
                if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
                    webview.go_forward(1);
                }
            },
            UiAction::Reload => {
                if let Some(id) = self.tabs.active_id() {
                    self.reload_tab(id);
                }
            },
            UiAction::ReloadTab(id) => self.reload_tab(id),
            UiAction::OpenCommandBar => self.ui.open_command_bar(true, String::new()),
            UiAction::SwitchWorkspace(id) => self.switch_workspace(id),
            UiAction::AddWorkspace => {
                const ICONS: [&str; 6] = ["★", "✦", "☕", "♫", "✎", "⚑"];
                let n = self.tabs.workspaces.len();
                let hue = (258.0 + 67.0 * n as f32) % 360.0;
                let id = self.tabs.add_workspace(&format!("Space {}", n + 1), ICONS[n % ICONS.len()], hue);
                self.switch_workspace(id);
                self.mark_session_dirty();
            },
            UiAction::DeleteWorkspace(id) => self.delete_workspace(id),
            UiAction::RenameWorkspace(id, name) => {
                if let Some(workspace) = self.tabs.workspace_mut(id) {
                    workspace.name = name;
                }
                self.mark_session_dirty();
            },
            UiAction::SetWorkspaceIcon(id, icon) => {
                if let Some(workspace) = self.tabs.workspace_mut(id) {
                    workspace.icon = icon;
                }
                self.mark_session_dirty();
            },
            UiAction::SetWorkspaceHue(id, hue) => {
                if let Some(workspace) = self.tabs.workspace_mut(id) {
                    workspace.hue = hue;
                }
                self.mark_session_dirty();
            },
            UiAction::SetTabKind(id, kind) => {
                let workspace = self.tabs.active_workspace;
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.kind = kind;
                    tab.workspace = if kind == TabKind::Essential { None } else { Some(tab.workspace.unwrap_or(workspace)) };
                }
                // Keep pinned tabs together at the end of the pinned group.
                self.tabs.move_before(id, None);
                self.notify_tab_updated(id, serde_json::json!({ "pinned": kind != TabKind::Normal }));
                self.mark_session_dirty();
            },
            UiAction::MoveTabToWorkspace(id, workspace) => {
                let was_active = self.tabs.active_id() == Some(id);
                let next = if was_active { self.tabs.neighbour_of(id) } else { None };
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.workspace = Some(workspace);
                    if let Some(webview) = &tab.webview {
                        webview.hide();
                    }
                }
                if let Some(ws) = self.tabs.workspace_mut(workspace) && ws.active_tab.is_none() {
                    ws.active_tab = Some(id);
                }
                if was_active && let Some(next) = next {
                    self.activate(next);
                }
                self.mark_session_dirty();
            },
            UiAction::UnloadTab(id) => self.unload_tab(id),
            UiAction::DuplicateTab(id) => {
                if let Some(tab) = self.tabs.get(id) {
                    let url = tab.url.clone();
                    let kind = if tab.kind == TabKind::Essential { TabKind::Normal } else { tab.kind };
                    self.open_tab(url, true, kind, Some(id));
                }
            },
            UiAction::CloseOtherTabs(id) => {
                let others: Vec<TabId> = self
                    .tabs
                    .workspace_tabs()
                    .filter(|t| t.id != id && t.kind == TabKind::Normal)
                    .map(|t| t.id)
                    .collect();
                for other in others {
                    self.close_tab(other);
                }
            },
            UiAction::ToggleCompact => {
                self.settings.compact_mode = !self.settings.compact_mode;
                self.mark_session_dirty();
            },
            UiAction::WindowDrag => {
                let _ = self.window.drag_window();
            },
            UiAction::WindowMinimize => self.window.set_minimized(true),
            UiAction::WindowToggleMaximize => self.window.set_maximized(!self.window.is_maximized()),
            UiAction::WindowClose => self.request_exit(),
            UiAction::ExtensionAction(ext_id) => self.extension_action_clicked(&ext_id),
            UiAction::ExtensionSetEnabled(ext_id, enabled) => {
                if let Some(key) = crate::extensions::parse_key(&ext_id) {
                    self.with_host(|host, ops| host.set_enabled(key, enabled, ops));
                    self.ext.ui_dirty = true;
                }
            },
            UiAction::ExtensionRemove(ext_id) => {
                if let Some(key) = crate::extensions::parse_key(&ext_id) {
                    match self.with_host(|host, ops| host.uninstall(key, ops)) {
                        Some(Ok(())) => self.ui.toast("Extension removed", false, now),
                        Some(Err(error)) => self.ui.toast(format!("Could not remove it: {error}"), true, now),
                        None => {},
                    }
                    self.ext.ui_dirty = true;
                }
            },
            UiAction::ExtensionOptions(ext_id) => {
                let url = crate::extensions::parse_key(&ext_id)
                    .and_then(|key| self.ext.host.as_ref().and_then(|h| h.options_url(key)))
                    .and_then(|url| Url::parse(&url).ok());
                if let Some(url) = url {
                    let after = self.tabs.active_id();
                    self.open_tab(url, true, TabKind::Normal, after);
                }
            },
            UiAction::ExtensionInstallFromFile => self.pick_extension_file(false),
            UiAction::ExtensionOpenFolder => self.pick_extension_file(true),
            UiAction::ContextMenuSelect(action) => {
                if let Some(menu) = self.ui.page_menu.take() {
                    menu.menu.select(action);
                }
            },
            UiAction::ContextMenuExtension(ext_id, item_id) => {
                let menu = self.ui.page_menu.take();
                if let (Some(key), Some(menu)) = (crate::extensions::parse_key(&ext_id), menu) {
                    let tab = self.tabs.by_webview(menu.webview_id).and_then(|t| self.tab_info(t.id));
                    let ctx = self.ext.menu_context.take().unwrap_or_default();
                    menu.menu.dismiss();
                    self.with_host(|host, ops| host.context_menu_clicked(key, &item_id, &ctx, tab, ops));
                }
            },
            UiAction::ContextMenuDismiss => {
                if let Some(menu) = self.ui.page_menu.take() {
                    menu.menu.dismiss();
                }
            },
            UiAction::SelectSubmit(selected) => {
                if let Some(mut select) = self.ui.select.take() {
                    select.control.select(selected);
                    select.control.submit();
                }
            },
            UiAction::SelectDismiss => {
                // Dropping the control answers it with the current selection.
                self.ui.select = None;
            },
            UiAction::DialogRespond(ok) => {
                if let Some(state) = self.ui.dialog.take() {
                    match state.dialog {
                        SimpleDialog::Prompt(mut prompt) => {
                            if ok {
                                prompt.set_current_value(&state.input);
                                prompt.confirm();
                            } else {
                                prompt.dismiss();
                            }
                        },
                        dialog => {
                            if ok {
                                dialog.confirm();
                            } else {
                                dialog.dismiss();
                            }
                        },
                    }
                }
                self.ui.content_focused = true;
            },
            UiAction::AuthRespond(credentials) => {
                if let Some(state) = self.ui.auth.take()
                    && let Some((username, password)) = credentials
                {
                    state.request.authenticate(username, password);
                }
            },
            UiAction::ClosePopup => self.close_popup(),
            UiAction::SettingsChanged(settings) => {
                self.settings = settings;
                self.mark_session_dirty();
            },
            UiAction::ClearCookies => {
                self.servo.site_data_manager().clear_cookies(None);
                self.ui.toast("Cookies cleared", false, now);
            },
            UiAction::ClearCache => {
                self.servo.network_manager().clear_cache();
                self.ui.toast("Cache cleared", false, now);
            },
            UiAction::FocusContent => self.ui.content_focused = true,
        }
        if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
            webview.set_focused(self.ui.content_focused && !self.popup_focused);
        }
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn reload_tab(&mut self, id: TabId) {
        let is_active = self.tabs.active_id() == Some(id);
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        tab.crashed = None;
        match &tab.webview {
            Some(webview) => webview.reload(),
            None if is_active => self.activate(id),
            None => {},
        }
    }

    fn switch_workspace(&mut self, id: crate::tabs::WorkspaceId) {
        if self.tabs.workspace(id).is_none() {
            return;
        }
        if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
            webview.hide();
        }
        self.tabs.active_workspace = id;
        match self.tabs.active_id().or_else(|| self.tabs.workspace_tabs().next().map(|t| t.id)) {
            Some(tab) => self.activate(tab),
            None => {
                self.ui.url_text.clear();
                self.window.set_title("Ren");
            },
        }
        self.mark_session_dirty();
    }

    fn delete_workspace(&mut self, id: crate::tabs::WorkspaceId) {
        if self.tabs.workspaces.len() <= 1 {
            return;
        }
        let doomed: Vec<TabId> = self.tabs.tabs.iter().filter(|t| t.workspace == Some(id)).map(|t| t.id).collect();
        let fallback = self.tabs.workspaces.iter().find(|w| w.id != id).map(|w| w.id).unwrap();
        if self.tabs.active_workspace == id {
            self.switch_workspace(fallback);
        }
        for tab in doomed {
            self.close_tab(tab);
        }
        self.tabs.workspaces.retain(|w| w.id != id);
        self.mark_session_dirty();
    }

    fn extension_action_clicked(&mut self, ext_id: &str) {
        let Some(key) = crate::extensions::parse_key(ext_id) else {
            return;
        };
        if self.ext.popup_key() == Some(key) {
            self.close_popup();
            return;
        }
        let tab = self.tabs.active_id().and_then(|id| self.tab_info(id));
        let popup = self.with_host(|host, ops| host.action_clicked(key, tab, ops)).flatten();
        if let Some(url) = popup {
            self.open_popup(key, &url);
        }
    }
}

/// Apply `--pref name=value` arguments (as in servoshell) on top of `defaults`. Values are
/// JSON when they parse as JSON (`--pref layout_threads=1`), strings otherwise.
fn preferences_from_args(defaults: Preferences) -> Preferences {
    let mut args = std::env::args().skip(1);
    let mut overrides = serde_json::Map::new();
    while let Some(arg) = args.next() {
        if arg != "--pref" {
            continue;
        }
        let Some((name, value)) = args.next().and_then(|p| p.split_once('=').map(|(n, v)| (n.to_owned(), v.to_owned())))
        else {
            log::warn!("--pref needs name=value");
            continue;
        };
        let value = serde_json::from_str(&value).unwrap_or(serde_json::Value::String(value));
        overrides.insert(name.replace('.', "_"), value);
    }
    if overrides.is_empty() {
        return defaults;
    }
    let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(&defaults) else {
        return defaults;
    };
    for (name, value) in overrides {
        if merged.contains_key(&name) {
            log::info!("Preference {name} = {value}");
            merged.insert(name, value);
        } else {
            log::warn!("Unknown preference {name}");
        }
    }
    serde_json::from_value(serde_json::Value::Object(merged)).unwrap_or_else(|error| {
        log::warn!("Ignoring --pref values: {error}");
        defaults
    })
}

fn user_agent() -> String {
    // Present as Firefox on Windows (like Zen), so sites send their normal pages.
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0 Ren/0.1".to_owned()
}
