/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Glue between Servo and the extension host (`ren-ext-host`): background pages and popups as
//! webviews, content scripts as user scripts, the `ren-extension://` protocol, network rules,
//! and the [`BrowserOps`] implementation.

pub mod dnr;
pub mod protocol;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use euclid::Scale;
use ren_ext_host::{BrowserOps, ExtKey, Host, MenuContext, Resources, TabInfo, TabUpdate, ViewId};
use servo::{JSValue, OffscreenRenderingContext, RenderingContext, UserContentManager, UserScript, WebView, WebViewBuilder, WebViewId};
use url::Url;
use winit::dpi::PhysicalSize;

use crate::browser::{Browser, Callback, ExtNotice};
use crate::tabs::TabKind;
use crate::ui::{ActionButton, ExtensionEntry, PopupView};

pub const SCHEME: &str = "ren-extension";

/// Extension ids in the interface are `ExtKey`s as strings.
pub fn parse_key(id: &str) -> Option<ExtKey> {
    id.parse().ok().map(ExtKey)
}

pub struct Popup {
    pub key: ExtKey,
    pub webview: WebView,
    pub ctx: Rc<OffscreenRenderingContext>,
    /// Size in points.
    pub size: egui::Vec2,
    pub anchor: egui::Rect,
    pub dirty: bool,
    measures_left: u8,
    next_measure: Option<Instant>,
}

pub struct ExtState {
    pub host: Option<Host>,
    resources: Option<Arc<Resources>>,
    pub backgrounds: HashMap<ExtKey, WebView>,
    pub popup: Option<Popup>,
    user_scripts: HashMap<ExtKey, Rc<UserScript>>,
    pub entries: Vec<ExtensionEntry>,
    pub buttons: Vec<ActionButton>,
    pub buttons_tab: Option<i64>,
    pub ui_dirty: bool,
    textures: HashMap<PathBuf, Option<egui::TextureHandle>>,
    pub scripts_dirty: Vec<ExtKey>,
    pub started: bool,
    pub menu_context: Option<MenuContext>,
    measure_requested: bool,
}

impl ExtState {
    pub fn new() -> Self {
        let host = std::panic::catch_unwind(|| {
            Host::new(
                crate::paths::extensions_dir(),
                crate::paths::extension_storage_dir(),
                "en_US",
                env!("CARGO_PKG_VERSION"),
            )
        });
        let host = match host {
            Ok(host) => Some(host),
            Err(_) => {
                log::error!("Extension support failed to start");
                None
            },
        };
        let resources = host.as_ref().map(Host::resources);
        Self {
            host,
            resources,
            backgrounds: HashMap::new(),
            popup: None,
            user_scripts: HashMap::new(),
            entries: Vec::new(),
            buttons: Vec::new(),
            buttons_tab: None,
            ui_dirty: true,
            textures: HashMap::new(),
            scripts_dirty: Vec::new(),
            started: false,
            menu_context: None,
            measure_requested: false,
        }
    }

    pub fn resources(&self) -> Option<Arc<Resources>> {
        self.resources.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn register_all_user_scripts(&mut self, user_content: &UserContentManager) {
        let keys: Vec<ExtKey> = self
            .host
            .as_ref()
            .map(|h| h.extensions().into_iter().filter(|e| e.enabled).map(|e| e.key).collect())
            .unwrap_or_default();
        for key in keys {
            self.refresh_user_script(key, user_content);
        }
    }

    pub fn refresh_user_script(&mut self, key: ExtKey, user_content: &UserContentManager) {
        if let Some(old) = self.user_scripts.remove(&key) {
            user_content.remove_script(old);
        }
        if let Some(source) = self.host.as_ref().and_then(|h| h.user_script(key)) {
            let script = Rc::new(UserScript::new(source, None));
            user_content.add_script(script.clone());
            self.user_scripts.insert(key, script);
        }
    }

    pub fn refresh_ui(&mut self, ctx: &egui::Context, active_tab: Option<i64>) {
        self.ui_dirty = false;
        self.buttons_tab = active_tab;
        let Some(host) = self.host.as_ref() else {
            return;
        };
        let summaries = host.extensions();
        let actions = host.action_buttons(active_tab);
        let mut entries = Vec::with_capacity(summaries.len());
        for e in summaries {
            let icon = e.icon.as_ref().and_then(|p| self.texture(ctx, p));
            entries.push(ExtensionEntry {
                id: e.key.0.to_string(),
                name: e.name,
                version: e.version,
                description: e.description,
                enabled: e.enabled,
                icon,
                has_options: e.has_options,
                warnings: e.warnings,
                rule_count: e.rule_count,
            });
        }
        let mut buttons = Vec::with_capacity(actions.len());
        for a in actions {
            let icon = a.icon.as_ref().and_then(|p| self.texture(ctx, p));
            let [r, g, b, alpha] = a.badge_color;
            buttons.push(ActionButton {
                ext_id: a.key.0.to_string(),
                title: a.title,
                icon,
                badge: a.badge_text,
                badge_color: egui::Color32::from_rgba_unmultiplied(r, g, b, alpha),
                enabled: a.enabled,
            });
        }
        self.entries = entries;
        self.buttons = buttons;
    }

    /// Load (once) an extension icon as a texture. PNG, JPEG, WebP and ICO are supported.
    fn texture(&mut self, ctx: &egui::Context, path: &PathBuf) -> Option<egui::TextureHandle> {
        if let Some(cached) = self.textures.get(path) {
            return cached.clone();
        }
        let texture = image::open(path).ok().map(|image| {
            let image = if image.width() > 64 || image.height() > 64 {
                image.resize(64, 64, image::imageops::FilterType::Triangle)
            } else {
                image
            };
            let rgba = image.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            ctx.load_texture(path.display().to_string(), color, egui::TextureOptions::LINEAR)
        });
        self.textures.insert(path.clone(), texture.clone());
        texture
    }

    pub fn background_key(&self, id: WebViewId) -> Option<ExtKey> {
        self.backgrounds.iter().find(|(_, w)| w.id() == id).map(|(k, _)| *k)
    }

    pub fn popup_webview_id(&self) -> Option<WebViewId> {
        self.popup.as_ref().map(|p| p.webview.id())
    }

    pub fn popup_key(&self) -> Option<ExtKey> {
        self.popup.as_ref().map(|p| p.key)
    }

    pub fn popup_url(&self) -> Option<Url> {
        self.popup.as_ref().and_then(|p| p.webview.url())
    }

    pub fn popup_dirty(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.dirty = true;
        }
    }

    pub fn popup_view(&self) -> Option<PopupView> {
        let popup = self.popup.as_ref()?;
        let blit = popup.ctx.render_to_parent_callback()?;
        Some(PopupView {
            blit: Arc::from(blit),
            size: popup.size,
            anchor: popup.anchor,
        })
    }

    pub fn paint_popup(&mut self) {
        if let Some(popup) = &mut self.popup
            && popup.dirty
        {
            let _ = popup.ctx.make_current();
            popup.webview.paint();
            popup.ctx.present();
            popup.dirty = false;
        }
    }

    pub fn housekeeping(&mut self, now: Instant, _callbacks: &Rc<RefCell<Vec<Callback>>>) {
        if let Some(popup) = &mut self.popup
            && popup.next_measure.is_some_and(|at| at <= now)
        {
            popup.next_measure = None;
            self.measure_requested = true;
        }
    }

    pub fn take_measure_request(&mut self) -> bool {
        std::mem::take(&mut self.measure_requested)
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.popup.as_ref().and_then(|p| p.next_measure)
    }

    pub fn close_all(&mut self) {
        self.popup = None;
        self.backgrounds.clear();
    }
}

pub(crate) fn js_to_json(value: JSValue) -> serde_json::Value {
    use serde_json::Value;
    match value {
        JSValue::Undefined | JSValue::Null => Value::Null,
        JSValue::Boolean(b) => Value::Bool(b),
        JSValue::Number(n) => serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null),
        JSValue::String(s) => Value::String(s),
        JSValue::Element(_) | JSValue::ShadowRoot(_) | JSValue::Frame(_) | JSValue::Window(_) => Value::Null,
        JSValue::Array(items) => Value::Array(items.into_iter().map(js_to_json).collect()),
        JSValue::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, js_to_json(v))).collect()),
    }
}

const POPUP_MIN: egui::Vec2 = egui::vec2(40.0, 30.0);
const POPUP_MAX: egui::Vec2 = egui::vec2(800.0, 600.0);
const MEASURE_SCRIPT: &str = "(function(){var d=document.documentElement,b=document.body;\
if(!b)return JSON.stringify([0,0]);var s=getComputedStyle(b),r=b.getBoundingClientRect();\
var w=r.width+(parseFloat(s.marginLeft)||0)+(parseFloat(s.marginRight)||0);\
var h=Math.max(d.getBoundingClientRect().height,r.bottom+(parseFloat(s.marginBottom)||0));\
return JSON.stringify([Math.ceil(Math.max(w,d.scrollWidth>innerWidth?d.scrollWidth:w)),Math.ceil(h)]);})()";

impl Browser {
    pub(crate) fn open_popup(&mut self, key: ExtKey, url: &str) {
        self.close_popup();
        let Ok(url) = Url::parse(url) else {
            return;
        };
        let scale = self.window.scale_factor() as f32;
        let size = egui::vec2(360.0, 240.0);
        let physical = PhysicalSize::new((size.x * scale) as u32, (size.y * scale) as u32);
        let ctx = Rc::new(self.window_ctx.offscreen_context(physical));
        let webview = WebViewBuilder::new(&self.servo, ctx.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(scale))
            .delegate(self.delegate.clone())
            .build();
        webview.show();
        webview.set_focused(true);
        let anchor = self
            .ui
            .action_anchor
            .as_ref()
            .filter(|(id, _)| parse_key(id) == Some(key))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| egui::Rect::from_min_size(egui::pos2(12.0, 90.0), egui::vec2(28.0, 28.0)));
        self.ext.popup = Some(Popup {
            key,
            webview,
            ctx,
            size,
            anchor,
            dirty: true,
            measures_left: 3,
            next_measure: None,
        });
        self.popup_focused = true;
        if let Some(webview) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
            webview.set_focused(false);
        }
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn close_popup(&mut self) {
        if let Some(popup) = self.ext.popup.take() {
            self.ext_notices.push(ExtNotice::ViewReset(ViewId::Popup(popup.key), true));
            drop(popup);
        }
        self.popup_focused = false;
        self.ui.popup_rect = None;
        self.schedule_redraw(Duration::ZERO);
    }

    pub(crate) fn measure_popup(&mut self) {
        let Some(popup) = &self.ext.popup else {
            return;
        };
        let callbacks = self.callbacks.clone();
        popup.webview.evaluate_javascript(MEASURE_SCRIPT, move |result| {
            if let Ok(JSValue::String(json)) = result
                && let Ok([w, h]) = serde_json::from_str::<[f32; 2]>(&json)
            {
                callbacks.borrow_mut().push(Callback::PopupSize(w, h));
            }
        });
    }

    pub(crate) fn set_popup_content_size(&mut self, width: f32, height: f32) {
        let scale = self.window.scale_factor() as f32;
        let Some(popup) = &mut self.ext.popup else {
            return;
        };
        if width >= 1.0 && height >= 1.0 {
            let size = egui::vec2(width, height).clamp(POPUP_MIN, POPUP_MAX);
            if (size - popup.size).length() > 1.0 {
                popup.size = size;
                popup.webview.resize(PhysicalSize::new((size.x * scale) as u32, (size.y * scale) as u32));
                popup.dirty = true;
            }
        }
        // Popups often fill in after loading (async data), so measure a couple more times.
        if popup.measures_left > 0 {
            popup.measures_left -= 1;
            popup.next_measure = Some(Instant::now() + Duration::from_millis(350));
        }
        self.schedule_redraw(Duration::ZERO);
    }

    fn tab_id(&self, tab_id: i64) -> Result<crate::tabs::TabId, String> {
        let id = u64::try_from(tab_id).map_err(|_| format!("No tab with id: {tab_id}."))?;
        if self.tabs.get(id).is_some() {
            Ok(id)
        } else {
            Err(format!("No tab with id: {tab_id}."))
        }
    }

    fn webview_for(&self, view: ViewId) -> Option<&WebView> {
        match view {
            ViewId::Tab(id) => u64::try_from(id).ok().and_then(|id| self.tabs.get(id)).and_then(|t| t.webview.as_ref()),
            ViewId::Background(key) => self.ext.backgrounds.get(&key),
            ViewId::Popup(key) => self.ext.popup.as_ref().filter(|p| p.key == key).map(|p| &p.webview),
        }
    }
}

impl BrowserOps for Browser {
    fn tabs(&self) -> Vec<TabInfo> {
        self.tabs.tabs.iter().filter_map(|t| self.tab_info(t.id)).collect()
    }

    fn create_tab(&mut self, url: &str, active: bool, pinned: bool) -> Result<TabInfo, String> {
        let url = if url.is_empty() { self.settings.home_url.as_str() } else { url };
        let url = Url::parse(url).map_err(|e| format!("Invalid url: {e}"))?;
        let kind = if pinned { TabKind::Pinned } else { TabKind::Normal };
        let after = self.tabs.active_id();
        let id = self.open_tab(url, active, kind, after);
        self.tab_info(id).ok_or_else(|| "The tab was closed".to_owned())
    }

    fn update_tab(&mut self, tab_id: i64, update: &TabUpdate) -> Result<TabInfo, String> {
        let id = self.tab_id(tab_id)?;
        if let Some(url) = &update.url {
            let url = Url::parse(url).map_err(|e| format!("Invalid url: {e}"))?;
            self.navigate_tab(id, url);
        }
        if let Some(pinned) = update.pinned {
            let kind = if pinned { TabKind::Pinned } else { TabKind::Normal };
            self.apply(crate::ui::UiAction::SetTabKind(id, kind));
        }
        if update.active == Some(true) {
            self.activate(id);
        }
        self.tab_info(id).ok_or_else(|| "The tab was closed".to_owned())
    }

    fn remove_tab(&mut self, tab_id: i64) -> Result<(), String> {
        let id = self.tab_id(tab_id)?;
        self.close_tab(id);
        Ok(())
    }

    fn reload_tab(&mut self, tab_id: i64, _bypass_cache: bool) -> Result<(), String> {
        let id = self.tab_id(tab_id)?;
        Browser::reload_tab(self, id);
        Ok(())
    }

    fn duplicate_tab(&mut self, tab_id: i64) -> Result<TabInfo, String> {
        let id = self.tab_id(tab_id)?;
        let (url, kind) = {
            let tab = self.tabs.get(id).unwrap();
            (tab.url.clone(), if tab.kind == TabKind::Essential { TabKind::Normal } else { tab.kind })
        };
        let new = self.open_tab(url, true, kind, Some(id));
        self.tab_info(new).ok_or_else(|| "The tab was closed".to_owned())
    }

    fn evaluate(&mut self, view: ViewId, script: String, reply: Option<u64>) {
        let callbacks = self.callbacks.clone();
        match self.webview_for(view) {
            Some(webview) => webview.evaluate_javascript(script, move |result| {
                if let Some(reply) = reply {
                    let result = result.map(js_to_json).map_err(|e| format!("{e:?}"));
                    callbacks.borrow_mut().push(Callback::Host(reply, result));
                }
            }),
            None => {
                if let Some(reply) = reply {
                    callbacks.borrow_mut().push(Callback::Host(reply, Err("The page is not loaded".to_owned())));
                }
            },
        }
    }

    fn start_background(&mut self, ext: ExtKey, url: &str) {
        if self.ext.backgrounds.contains_key(&ext) {
            return;
        }
        let Ok(url) = Url::parse(url) else {
            log::warn!("Bad background page URL: {url}");
            return;
        };
        log::info!("Starting extension background page {url}");
        let webview = WebViewBuilder::new(&self.servo, self.content_ctx.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
            .delegate(self.delegate.clone())
            .build();
        webview.hide();
        self.ext.backgrounds.insert(ext, webview);
    }

    fn stop_background(&mut self, ext: ExtKey) {
        if self.ext.backgrounds.remove(&ext).is_some() {
            log::info!("Stopped extension background page {}", ext.0);
        }
    }

    fn open_popup(&mut self, ext: ExtKey, url: &str) {
        Browser::open_popup(self, ext, url);
    }

    fn close_popup(&mut self, ext: ExtKey) {
        if self.ext.popup_key() == Some(ext) {
            Browser::close_popup(self);
        }
    }

    fn notify(&mut self, title: &str, message: &str) {
        let now = self.time();
        let text = if title.is_empty() { message.to_owned() } else { format!("{title}\n{message}") };
        self.ui.toast(text, false, now);
        self.schedule_redraw(Duration::ZERO);
    }

    fn ui_changed(&mut self) {
        self.ext.ui_dirty = true;
        self.schedule_redraw(Duration::ZERO);
    }

    fn content_scripts_changed(&mut self, ext: ExtKey) {
        if !self.ext.scripts_dirty.contains(&ext) {
            self.ext.scripts_dirty.push(ext);
        }
    }

    fn rules_changed(&mut self) {
        self.ext.ui_dirty = true;
    }
}
