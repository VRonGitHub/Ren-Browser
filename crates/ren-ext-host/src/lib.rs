/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The browser side of Ren's WebExtension support: answers the bridge calls described in
//! `crates/ren-ext-bridge/PROTOCOL.md`, keeps extension state (storage, alarms, context menus,
//! toolbar button state, ports, background pages), and evaluates declarativeNetRequest rules.
//!
//! This crate does not depend on Servo. Everything it needs from the browser goes through the
//! [`BrowserOps`] trait; everything the browser needs from it is a method on [`Host`].
//!
//! # Threading
//! [`Host`] lives on the browser's main thread and is not `Send`. [`Resources`] is shared with
//! the network threads that serve `ren-extension://` URLs, so it is `Send + Sync`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;
use url::Url;

pub use ren_ext_bridge;
pub use ren_ext_core;
use ren_ext_core::dnr::{Outcome, RedirectTarget, RequestInfo};

// -------------------------------------------------------------------------------------------
// Identifiers
// -------------------------------------------------------------------------------------------

/// A loaded extension, stable for the lifetime of the [`Host`] (not across restarts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExtKey(pub u32);

/// A top-level webview, as the extension host sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewId {
    /// A browser tab, by its extension-API tab id (the same id used in [`TabInfo::id`]).
    /// Options pages and other extension pages opened in tabs are also `Tab`s.
    Tab(i64),
    /// The hidden background page of an extension.
    Background(ExtKey),
    /// The toolbar-button popup of an extension.
    Popup(ExtKey),
}

// -------------------------------------------------------------------------------------------
// Data the browser gives the host
// -------------------------------------------------------------------------------------------

/// A tab, serialised exactly as the `Tab` shape in PROTOCOL.md (camelCase).
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: i64,
    pub index: i64,
    pub window_id: i64,
    pub active: bool,
    pub pinned: bool,
    pub highlighted: bool,
    pub incognito: bool,
    pub url: String,
    pub title: String,
    pub fav_icon_url: String,
    /// `"loading"` or `"complete"`.
    pub status: String,
    /// True for tabs that are unloaded to save memory.
    pub discarded: bool,
    pub audible: bool,
    pub muted_info: MutedInfo,
    pub width: i64,
    pub height: i64,
    /// Milliseconds since the Unix epoch.
    pub last_accessed: f64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct MutedInfo {
    pub muted: bool,
}

/// Changes requested by `tabs.update`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabUpdate {
    pub url: Option<String>,
    pub active: Option<bool>,
    pub pinned: Option<bool>,
    pub muted: Option<bool>,
}

/// Tab lifecycle notifications from the browser.
#[derive(Clone, Debug)]
pub enum TabEvent {
    Created(TabInfo),
    /// `change` is the `changeInfo` object of `tabs.onUpdated`, e.g. `{"status":"loading"}`,
    /// `{"url":"…"}`, `{"title":"…"}`, `{"status":"complete"}`, `{"pinned":true}`,
    /// `{"discarded":true}`, `{"favIconUrl":"…"}`.
    Updated {
        tab: TabInfo,
        change: Value,
    },
    Removed {
        tab_id: i64,
    },
    Activated {
        tab_id: i64,
    },
    /// Top-level navigation progress, for `webNavigation.*`.
    Navigation {
        tab_id: i64,
        url: String,
        phase: NavigationPhase,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationPhase {
    /// `webNavigation.onBeforeNavigate`
    BeforeNavigate,
    /// `webNavigation.onCommitted`
    Committed,
    /// `webNavigation.onDOMContentLoaded`
    DomContentLoaded,
    /// `webNavigation.onCompleted`
    Completed,
}

/// Where a context menu was opened, for `contextMenus` filtering and `onClicked` info.
#[derive(Clone, Debug, Default)]
pub struct MenuContext {
    pub page_url: String,
    pub link_url: Option<String>,
    pub src_url: Option<String>,
    pub selection_text: Option<String>,
    pub editable: bool,
    /// The context menu was opened on an image (`src_url` is the image).
    pub image: bool,
}

// -------------------------------------------------------------------------------------------
// Data the host gives the browser
// -------------------------------------------------------------------------------------------

/// An installed extension, for the Extensions panel.
#[derive(Clone, Debug)]
pub struct ExtSummary {
    pub key: ExtKey,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    /// Absolute path of the best icon around 48px, if any.
    pub icon: Option<PathBuf>,
    pub has_options: bool,
    /// Things that won't work, e.g. unsupported permissions or rules that failed to parse.
    pub warnings: Vec<String>,
    /// Enabled declarativeNetRequest rules.
    pub rule_count: usize,
}

/// An extension's toolbar button, in the state it has for the given tab.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionInfo {
    pub key: ExtKey,
    pub title: String,
    /// Absolute path of the icon to show (around 32px), if any.
    pub icon: Option<PathBuf>,
    pub badge_text: String,
    /// RGBA.
    pub badge_color: [u8; 4],
    pub enabled: bool,
}

/// A context-menu item contributed by an extension.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub key: ExtKey,
    /// The extension's item id (string form; numeric ids are converted).
    pub item_id: String,
    /// The title with `%s` replaced by the selection, as Chrome does.
    pub title: String,
}

/// A file served from `ren-extension://`.
#[derive(Clone, Debug)]
pub struct Served {
    pub body: Vec<u8>,
    /// e.g. `text/html; charset=utf-8`, `text/javascript; charset=utf-8`, `image/png`.
    pub mime: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    NotFound,
    /// A web page asked for a file not listed in `web_accessible_resources`.
    Forbidden,
}

// -------------------------------------------------------------------------------------------
// What the host needs from the browser
// -------------------------------------------------------------------------------------------

/// Everything the host asks the browser to do. Implemented by the browser.
///
/// Methods are called from inside [`Host`] methods, synchronously. They must not call back into
/// the `Host` (the browser defers anything that would).
pub trait BrowserOps {
    /// Every tab, in sidebar order (`index` is the position in this list). One window, id 1.
    fn tabs(&self) -> Vec<TabInfo>;
    fn create_tab(&mut self, url: &str, active: bool, pinned: bool) -> Result<TabInfo, String>;
    fn update_tab(&mut self, tab_id: i64, update: &TabUpdate) -> Result<TabInfo, String>;
    fn remove_tab(&mut self, tab_id: i64) -> Result<(), String>;
    fn reload_tab(&mut self, tab_id: i64, bypass_cache: bool) -> Result<(), String>;
    fn duplicate_tab(&mut self, tab_id: i64) -> Result<TabInfo, String>;
    /// Evaluate `script` in the top-level document of `view`. If `reply` is `Some(n)`, the
    /// browser later calls [`Host::script_result`] with `n` and the script's completion value
    /// (strings as `Value::String`, numbers, booleans, null, arrays/objects as JSON), or `Err`
    /// with a message if evaluation failed or the view is gone. Unloaded tabs are an error.
    fn evaluate(&mut self, view: ViewId, script: String, reply: Option<u64>);
    /// Create the hidden background webview for `ext` and load `url` in it. The browser calls
    /// [`Host::background_loaded`] once the page has finished loading.
    fn start_background(&mut self, ext: ExtKey, url: &str);
    /// Destroy the background webview of `ext` (if running).
    fn stop_background(&mut self, ext: ExtKey);
    /// Show `url` as the popup of `ext`'s toolbar button (replacing any open popup).
    fn open_popup(&mut self, ext: ExtKey, url: &str);
    fn close_popup(&mut self, ext: ExtKey);
    /// Show a short notification (a toast in Ren's UI).
    fn notify(&mut self, title: &str, message: &str);
    /// Toolbar button state, context menus or the extension list changed: redraw the UI.
    fn ui_changed(&mut self);
    /// The content-script bundle of `ext` changed (or the extension was enabled, disabled,
    /// installed or removed): fetch [`Host::user_script`] again and re-register it.
    fn content_scripts_changed(&mut self, ext: ExtKey);
    /// The declarativeNetRequest rules changed (for UI counters only; the host evaluates them).
    fn rules_changed(&mut self) {}
}

// -------------------------------------------------------------------------------------------
// Shared resources (network threads)
// -------------------------------------------------------------------------------------------

/// What the `ren-extension://` protocol handler needs, shared with network threads.
pub struct Resources {
    entries: RwLock<HashMap<String, Arc<resources::Entry>>>,
}

impl Resources {
    /// Serve `ren-extension://<host><path>` (`path` starts with `/`, may contain a query or
    /// percent-escapes). `initiator` is the URL of the document that asked for it, or `None` for
    /// browser-initiated loads (typed URL, popup, options page, background page).
    ///
    /// * `/__ren/shim.js` → the page-context shim (`PageContext::Page`) for that extension;
    ///   `/__ren/background.js` → the background-context shim;
    ///   `/__ren/background.html` → `background_page_html(spec)` with the background shim tag.
    /// * Any `.html`/`.htm` file of the extension → served with the page shim injected
    ///   (`inject_shim`). The generated background page must include the *background* shim,
    ///   not the page shim.
    /// * Other files → their bytes, with a MIME type from the extension.
    /// * Disabled or unknown extension → `NotFound`.
    /// * A load initiated by a document that is not itself on this extension's origin is
    ///   allowed only for files matching the manifest's `web_accessible_resources`
    ///   (MV2: list of globs; MV3: objects with `resources` + `matches`), else `Forbidden`.
    pub fn load(
        &self,
        host: &str,
        path: &str,
        initiator: Option<&Url>,
    ) -> Result<Served, LoadError> {
        self.serve(host, path, initiator)
    }
}

// -------------------------------------------------------------------------------------------
// The host
// -------------------------------------------------------------------------------------------

pub struct Host {
    root: PathBuf,
    storage: PathBuf,
    locale: Arc<str>,
    version: Arc<str>,
    resources: Arc<Resources>,
    exts: BTreeMap<ExtKey, Ext>,
    engine: Engine,
    next: u32,
    serial: u64,
}

impl Host {
    /// Load every extension installed under `extensions_dir` (see
    /// `ren_ext_core::install::load_installed`). Persistent state (enabled flags, storage
    /// areas, dynamic DNR rules, enabled rulesets) lives under `storage_dir`. Load static DNR
    /// rulesets here. Does not start background pages: see [`Host::startup`].
    pub fn new(
        extensions_dir: PathBuf,
        storage_dir: PathBuf,
        ui_locale: &str,
        browser_version: &str,
    ) -> Self {
        let mut h = Self {
            root: extensions_dir,
            storage: storage_dir,
            locale: ui_locale.into(),
            version: browser_version.into(),
            resources: Arc::new(Resources {
                entries: Default::default(),
            }),
            exts: BTreeMap::new(),
            engine: Engine::new(),
            next: 0,
            serial: 0,
        };
        let mut all: Vec<_> = install::load_installed(&h.root)
            .into_iter()
            .filter_map(|r| r.map_err(|(p, e)| log::warn!("{}: {e}", p.display())).ok())
            .collect();
        all.sort_by_cached_key(|i| read::<State>(&h.storage.join(&i.host), "state.json").order);
        for i in all {
            let key = h.allocate();
            h.add(i, key)
        }
        h
    }

    /// Shared state for the `ren-extension://` protocol handler.
    pub fn resources(&self) -> Arc<Resources> {
        self.resources.clone()
    }

    /// Start backgrounds that must run from startup (MV2 persistent backgrounds), and fire
    /// `runtime.onStartup` for them. Called once, after the browser's first frame.
    pub fn startup(&mut self, ops: &mut dyn BrowserOps) {
        for e in self
            .exts
            .values_mut()
            .filter(|e| e.enabled() && e.persistent())
        {
            e.event("runtime.onStartup", json!([]), ops)
        }
    }

    /// Installed extensions, in installation order.
    pub fn extensions(&self) -> Vec<ExtSummary> {
        self.exts
            .values()
            .map(|e| ExtSummary {
                key: e.key,
                id: e.id.clone(),
                name: e.manifest.name.clone(),
                description: e.manifest.description.clone().unwrap_or_default(),
                version: e.manifest.version.clone(),
                enabled: e.enabled(),
                icon: e.manifest.best_icon(48).and_then(|p| e.file(p)),
                has_options: e.manifest.options_page.is_some(),
                warnings: e.warnings.clone(),
                rule_count: if e.enabled() {
                    e.static_count() + e.dynamic.len() + e.session_ids.len()
                } else {
                    0
                },
            })
            .collect()
    }

    /// Toolbar buttons of enabled extensions, in the state they have for `tab_id`
    /// (per-tab badge/title/icon overrides fall back to the global ones).
    pub fn action_buttons(&self, tab_id: Option<i64>) -> Vec<ActionInfo> {
        self.exts
            .values()
            .filter(|e| e.enabled() && e.manifest.action.is_some())
            .map(|e| e.button(tab_id))
            .collect()
    }

    /// Install (or update in place) from a `.xpi`/`.zip`/`.crx` file or an unpacked directory.
    /// Fires `runtime.onInstalled` (`reason: "install"` or `"update"`), starting its background
    /// page if it has one, and calls `ops.content_scripts_changed`.
    pub fn install(&mut self, path: &Path, ops: &mut dyn BrowserOps) -> Result<ExtKey, String> {
        let inst = install::install_from_path(path, &self.root).map_err(|e| e.to_string())?;
        let key = self
            .key_for_host(&inst.host)
            .unwrap_or_else(|| self.allocate());
        let info = if let Some(mut old) = self.exts.remove(&key) {
            old.stop(ops);
            old.write();
            self.engine.remove_extension(&old.id);
            json!({"reason":"update","previousVersion":old.manifest.version})
        } else {
            json!({"reason":"install"})
        };
        self.add(inst, key);
        if let Some(e) = self.exts.get_mut(&key).filter(|e| e.enabled()) {
            e.event("runtime.onInstalled", json!([info]), ops)
        }
        self.changed(key, ops);
        Ok(key)
    }

    /// Enable or disable. Disabling stops its background page and popup, removes its content
    /// scripts and suspends its DNR rules. Persisted.
    pub fn set_enabled(&mut self, key: ExtKey, enabled: bool, ops: &mut dyn BrowserOps) {
        let Some(e) = self.exts.get_mut(&key).filter(|e| e.enabled() != enabled) else {
            return;
        };
        e.state.disabled = !enabled;
        e.dirty("state");
        self.engine.set_extension_enabled(&e.id, enabled);
        if !enabled {
            e.stop(ops)
        }
        self.resources.refresh(e);
        if enabled && e.persistent() {
            e.wake(ops)
        }
        self.changed(key, ops)
    }

    /// Uninstall: stop everything, delete its files and stored data.
    pub fn uninstall(&mut self, key: ExtKey, ops: &mut dyn BrowserOps) -> Result<(), String> {
        let e = self.exts.get(&key).ok_or("Unknown extension")?;
        install::uninstall(&self.root, &e.host).map_err(|e| e.to_string())?;
        let mut e = self.exts.remove(&key).ok_or(BAD)?;
        e.stop(ops);
        self.resources.remove(&e.host);
        self.engine.remove_extension(&e.id);
        self.changed(key, ops);
        if !e.state.uninstall.is_empty() {
            let _ = ops.create_tab(&e.state.uninstall, true, false);
        }
        if e.dir.exists() {
            fs::remove_dir_all(e.dir).map_err(|e| e.to_string())?
        }
        Ok(())
    }

    /// The URL of the options page (`options_ui.page` or `options_page`), if any.
    pub fn options_url(&self, key: ExtKey) -> Option<String> {
        let e = self.exts.get(&key)?;
        Some(e.url(e.manifest.options_page.as_ref()?))
    }

    /// The user script to register for `key` with Servo's `UserContentManager` (it runs in every
    /// document and frame and filters by URL itself), or `None` if disabled or it has no content
    /// scripts (manifest `content_scripts` plus `scripting.registerContentScripts`).
    pub fn user_script(&self, key: ExtKey) -> Option<String> {
        self.exts.get(&key).filter(|e| e.enabled())?.bundle()
    }

    /// The extension that owns a `ren-extension://<host>/` origin.
    pub fn key_for_host(&self, host: &str) -> Option<ExtKey> {
        self.exts.values().find(|e| e.host == host).map(|e| e.key)
    }

    /// A `window.prompt()` call made in `view` by a document at `url`. Returns `None` if the
    /// message is not a bridge call (or has an unknown token); the browser then shows a normal
    /// prompt dialog. Otherwise returns the reply string (`ok_reply` / `err_reply` /
    /// `pending_reply`) that `prompt()` must return.
    pub fn handle_prompt(
        &mut self,
        view: ViewId,
        url: &str,
        message: &str,
        ops: &mut dyn BrowserOps,
    ) -> Option<String> {
        let c = bridge::parse_call(message)?;
        let (e, kind) = self
            .exts
            .values_mut()
            .filter(|e| e.enabled())
            .find_map(|e| {
                let k = e.tokens.iter().position(|t| *t == c.token)?;
                Some((e, k))
            })?;
        if (kind == 0 && !matches!(view, ViewId::Tab(_)))
            || (kind != 0 && !url.starts_with(&e.url("")))
        {
            return None;
        }
        // Content hooks share the page world. A page that discovers a hook name
        // must not be able to use it as an extension-page capability.
        if kind == 0
            && !matches!(
                c.name.as_str(),
                "tabs.getCurrent" | "runtime.connect" | "runtime.sendMessage"
            )
            && matches!(
                c.name.split('.').next(),
                Some(
                    "tabs"
                        | "scripting"
                        | "runtime"
                        | "windows"
                        | "permissions"
                        | "action"
                        | "browserAction"
                        | "pageAction"
                        | "notifications"
                        | "alarms"
                        | "menus"
                        | "contextMenus"
                        | "declarativeNetRequest"
                )
            )
        {
            return Some(bridge::err_reply("API unavailable to content scripts"));
        }
        self.serial += 1;
        let id = self.serial;
        let target = Target {
            view,
            kind,
            frame: (!c.top_frame).then(|| c.iid.clone()),
        };
        if view == ViewId::Background(e.key) {
            e.live.bg = Some(Instant::now())
        }
        let result = if c.name == "runtime.reload" {
            e.stop(ops);
            self.resources.refresh(e);
            ops.content_scripts_changed(e.key);
            if e.manifest.background.is_some() {
                e.wake(ops)
            }
            Ok(Null)
        } else {
            let short = |v: &Value| {
                let mut v = v.to_string();
                v.truncate(v.floor_char_boundary(160));
                v
            };
            let trace = log::log_enabled!(log::Level::Trace)
                .then(|| (c.name.clone(), short(&Value::Array(c.args.clone()))));
            let result = e.call(target, url, c, id, &mut self.engine, ops);
            if let Some((name, args)) = trace {
                let outcome = match &result {
                    Ok(v) => short(v),
                    Err(s) => format!("error: {s}"),
                };
                log::trace!("{} {view:?} {name}{args} -> {outcome}", e.manifest.name);
            }
            result
        };
        Some(match result {
            Ok(_) if e.live.messages.contains_key(&id) || e.live.scripts.contains_key(&id) => {
                bridge::pending_reply(id)
            }
            Ok(v) => bridge::ok_reply(&v),
            Err(s) => bridge::err_reply(&s),
        })
    }

    /// The result of an [`BrowserOps::evaluate`] call that asked for a reply.
    pub fn script_result(
        &mut self,
        reply: u64,
        result: Result<Value, String>,
        ops: &mut dyn BrowserOps,
    ) {
        for e in self.exts.values_mut() {
            if e.live.scripts.contains_key(&reply) {
                e.script_done(reply, result, ops);
                break;
            }
        }
    }

    /// The background page of `key` finished loading: deliver events queued while it started.
    pub fn background_loaded(&mut self, key: ExtKey, ops: &mut dyn BrowserOps) {
        if let Some(e) = self.exts.get_mut(&key).filter(|e| e.live.bg.is_some()) {
            e.live.ready = true;
            for (target, v) in std::mem::take(&mut e.live.queue) {
                e.send(&target, v, ops)
            }
        }
    }

    /// `view` navigated to a new document (its old document's shim instances are gone), or was
    /// closed (`closed: true`). Disconnect ports, fail pending message replies to those
    /// instances, forget them. A closed `Background` or `Popup` view also clears its running
    /// state.
    pub fn view_reset(&mut self, view: ViewId, closed: bool, ops: &mut dyn BrowserOps) {
        for e in self.exts.values_mut() {
            e.reset(view, closed, ops)
        }
    }

    /// Tab lifecycle → `tabs.on*` / `webNavigation.on*` events for extensions that would see
    /// them. Starts (non-running, lazily started) backgrounds that have a background page, so
    /// listeners in MV3 service workers still see events.
    pub fn tab_event(&mut self, event: TabEvent, ops: &mut dyn BrowserOps) {
        let (name, args) = match event {
            TabEvent::Created(t) => ("tabs.onCreated", json!([t])),
            TabEvent::Updated { tab, change } => ("tabs.onUpdated", json!([tab.id, change, tab])),
            TabEvent::Removed { tab_id } => {
                for e in self.exts.values_mut() {
                    e.live.actions.remove(&Some(tab_id));
                    e.live.counts.remove(&tab_id);
                }
                (
                    "tabs.onRemoved",
                    json!([tab_id,{"windowId":1,"isWindowClosing":false}]),
                )
            }
            TabEvent::Activated { tab_id } => {
                ("tabs.onActivated", json!([{"tabId":tab_id,"windowId":1}]))
            }
            TabEvent::Navigation { tab_id, url, phase } => {
                use NavigationPhase::*;
                if phase == Committed {
                    for e in self.exts.values_mut() {
                        e.live.counts.remove(&tab_id);
                    }
                }
                (
                    match phase {
                        BeforeNavigate => "webNavigation.onBeforeNavigate",
                        Committed => "webNavigation.onCommitted",
                        DomContentLoaded => "webNavigation.onDOMContentLoaded",
                        Completed => "webNavigation.onCompleted",
                    },
                    json!([{"tabId":tab_id,"url":url,"frameId":0,"parentFrameId":-1,"timeStamp":millis()}]),
                )
            }
        };
        for e in self.exts.values_mut().filter(|e| e.enabled()) {
            e.event(name, args.clone(), ops)
        }
    }

    /// The toolbar button of `key` was clicked while `tab` was active. Returns the popup URL
    /// to open if the button has a popup for that tab; otherwise fires `action.onClicked`
    /// (MV3) / `browserAction.onClicked` (MV2) with the tab and returns `None`.
    pub fn action_clicked(
        &mut self,
        key: ExtKey,
        tab: Option<TabInfo>,
        ops: &mut dyn BrowserOps,
    ) -> Option<String> {
        let e = self.exts.get_mut(&key).filter(|e| e.enabled())?;
        let id = tab.as_ref().map(|t| t.id);
        if !e.button(id).enabled {
            return None;
        }
        if let Some(url) = e.popup(id) {
            return Some(url);
        }
        let name = if e.manifest.manifest_version == 3 {
            "action.onClicked"
        } else if e.manifest.raw.get("page_action").is_some() {
            "pageAction.onClicked"
        } else {
            "browserAction.onClicked"
        };
        e.event(name, json!([tab]), ops);
        None
    }

    /// Items extensions added with `contextMenus.create` / `menus.create` that apply here
    /// (`contexts`, `documentUrlPatterns`, `targetUrlPatterns`, `visible`, `enabled`).
    pub fn context_menu_items(&self, ctx: &MenuContext) -> Vec<MenuItem> {
        self.exts
            .values()
            .filter(|e| e.enabled())
            .flat_map(|e| e.menu_items(ctx))
            .collect()
    }

    /// Fire `contextMenus.onClicked` (and `menus.onClicked`) with Chrome's `OnClickData`.
    pub fn context_menu_clicked(
        &mut self,
        key: ExtKey,
        item_id: &str,
        ctx: &MenuContext,
        tab: Option<TabInfo>,
        ops: &mut dyn BrowserOps,
    ) {
        if let Some(e) = self.exts.get_mut(&key).filter(|e| e.enabled()) {
            e.click(item_id, ctx, tab, ops)
        }
    }

    /// Evaluate declarativeNetRequest rules for a request (`&self`: must be cheap). Called for
    /// every network request on the main thread.
    pub fn evaluate_request(&self, request: &RequestInfo) -> Outcome {
        self.engine.evaluate(request)
    }

    /// Record that a rule matched (for `getMatchedRules` and the action-count badge if the
    /// extension enabled `setExtensionActionOptions({displayActionCountAsBadgeText:true})`).
    pub fn record_match(&mut self, outcome: &Outcome, tab_id: Option<i64>) {
        if let Some((id, rule)) = rules::matched(outcome)
            && let Some(e) = self.exts.values_mut().find(|e| e.id == id)
        {
            e.record(rule, tab_id)
        }
    }

    /// The URL a DNR redirect points to (`ExtensionPath` → `ren-extension://<host><path>`).
    pub fn redirect_url(&self, ext_id: &str, target: &RedirectTarget) -> Option<String> {
        match target {
            RedirectTarget::Url(s) => Some(s.clone()),
            RedirectTarget::ExtensionPath(p) => {
                Some(self.exts.values().find(|e| e.id == ext_id)?.url(p))
            }
        }
    }

    /// The earliest time [`Host::tick`] has work to do (alarms, idle background shutdown,
    /// storage flush), if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.exts.values().filter_map(Ext::deadline).min()
    }

    /// Fire due alarms, stop idle MV3 backgrounds, write dirty storage to disk.
    pub fn tick(&mut self, now: Instant, ops: &mut dyn BrowserOps) {
        for e in self.exts.values_mut() {
            if e.flush.is_some_and(|t| t <= now) {
                e.write()
            }
            e.fire(now, ops);
            if !e.persistent()
                && e.live
                    .bg
                    .is_some_and(|t| now.saturating_duration_since(t) >= IDLE)
            {
                ops.stop_background(e.key);
                e.reset(ViewId::Background(e.key), true, ops)
            }
        }
    }

    /// Write everything to disk. Called when the browser exits.
    pub fn shutdown(&mut self) {
        for e in self.exts.values_mut() {
            e.write()
        }
    }
}

use ren_ext_bridge as bridge;
use ren_ext_core::{
    dnr::{self, Engine},
    i18n::Messages,
    install::{self, Installed, resolve_extension_file},
    manifest::{self, Background},
    patterns::{MatchPattern, glob_matches},
};
use serde::Deserialize;
use serde_json::{Value::Null, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    sync::RwLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
mod api;
mod resources;
mod routing;
mod rules;
#[cfg(test)]
mod tests;
mod ui;

type Answer = Result<Value, String>;
type Ops<'a> = &'a mut dyn BrowserOps;
const BAD: &str = "Invalid extension arguments";
const IDLE: Duration = Duration::from_secs(180);
fn millis() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.
}
fn secret() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    format!("{:032x}", u128::from_le_bytes(bytes))
}
fn strings(v: &Value) -> Result<Vec<String>, String> {
    if v.is_null() {
        Ok(vec![])
    } else {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())
    }
}
fn string(v: &Value) -> Result<&str, String> {
    v.as_str().ok_or_else(|| BAD.into())
}
fn patterns(v: &Value, url: &str) -> bool {
    let check = |v: &Value| {
        v.as_str()
            .and_then(|s| MatchPattern::parse(s).ok())
            .is_some_and(|p| p.matches_str(url))
    };
    v.as_array()
        .map_or_else(|| check(v), |a| a.iter().any(check))
}
fn read<T: serde::de::DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    fs::read(dir.join(name))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn save(dir: &Path, name: &str, v: &impl Serialize) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, serde_json::to_vec(v)?)?;
    fs::rename(tmp, dir.join(name))
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    disabled: bool,
    granted: HashSet<String>,
    scripts: Vec<Value>,
    uninstall: String,
    sets: HashMap<String, bool>,
    disabled_rules: HashMap<String, Vec<u32>>,
    count_badge: bool,
    order: u64,
    /// contextMenus items. Chrome keeps them across restarts, so extensions only create them
    /// in `runtime.onInstalled`.
    menus: Vec<Value>,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Target {
    view: ViewId,
    kind: usize,
    frame: Option<String>,
}
struct Instance {
    target: Target,
    url: String,
    queue: VecDeque<Value>,
    frame_id: i64,
}
struct Channel {
    from: Target,
    to: Vec<Target>,
}
struct Script {
    from: Target,
    tab: i64,
    mv3: bool,
}
#[derive(Default)]
struct Live {
    instances: HashMap<String, Instance>,
    bg: Option<Instant>,
    ready: bool,
    queue: Vec<(Target, Value)>,
    messages: HashMap<u64, Channel>,
    ports: HashMap<u64, Channel>,
    scripts: HashMap<u64, Script>,
    menus: Vec<Value>,
    actions: HashMap<Option<i64>, Value>,
    alarms: HashMap<String, (Instant, Value)>,
    history: VecDeque<Value>,
    counts: HashMap<i64, i64>,
    session: serde_json::Map<String, Value>,
    temporary: Vec<Value>,
}
struct Ext {
    key: ExtKey,
    inst: Installed,
    dir: PathBuf,
    state: State,
    tokens: [String; 3],
    locale: Arc<str>,
    version: Arc<str>,
    messages: Value,
    live: Live,
    areas: HashMap<String, serde_json::Map<String, Value>>,
    dirty: HashSet<String>,
    flush: Option<Instant>,
    warnings: Vec<String>,
    static_ids: HashMap<String, Vec<u32>>,
    dynamic: Vec<u32>,
    session_ids: Vec<u32>,
}
impl std::ops::Deref for Ext {
    type Target = Installed;
    fn deref(&self) -> &Installed {
        &self.inst
    }
}
impl Ext {
    fn enabled(&self) -> bool {
        !self.state.disabled
    }
    fn url(&self, p: &str) -> String {
        format!(
            "ren-extension://{}/{}",
            self.host,
            p.trim_start_matches('/')
        )
    }
    fn file(&self, p: &str) -> Option<PathBuf> {
        resolve_extension_file(&self.inst.dir, p)
    }
    fn text(&self, p: &str) -> Result<String, String> {
        self.file(p)
            .and_then(|f| fs::read_to_string(f).ok())
            .ok_or_else(|| format!("Cannot load {p}"))
    }
    fn persistent(&self) -> bool {
        matches!(
            self.manifest.background,
            Some(
                Background::Page {
                    persistent: true,
                    ..
                } | Background::Scripts {
                    persistent: true,
                    ..
                }
            )
        )
    }
    fn dirty(&mut self, area: &str) {
        self.dirty.insert(area.into());
        self.flush
            .get_or_insert_with(|| Instant::now() + Duration::from_secs(1));
    }
    fn write(&mut self) {
        self.dirty.retain(|area| {
            let r = match area.as_str() {
                "state" => save(&self.dir, "state.json", &self.state),
                _ => save(&self.dir, &format!("{area}.json"), &self.areas[area]),
            };
            if let Err(e) = r {
                log::warn!("Storage write failed: {e}");
                true
            } else {
                false
            }
        });
        self.flush = (!self.dirty.is_empty()).then(|| Instant::now() + Duration::from_secs(1));
    }
    fn stop(&mut self, ops: Ops) {
        if self.live.bg.is_some() {
            ops.stop_background(self.key)
        }
        ops.close_popup(self.key);
        self.live = Live::default();
        self.tokens = std::array::from_fn(|_| secret());
    }
    fn deadline(&self) -> Option<Instant> {
        self.flush
            .into_iter()
            .chain(
                self.live
                    .bg
                    .filter(|_| !self.persistent())
                    .map(|t| t + IDLE),
            )
            .chain(self.live.alarms.values().map(|a| a.0))
            .min()
    }
}
impl Host {
    fn add(&mut self, mut inst: Installed, key: ExtKey) {
        let dir = self.storage.join(&inst.host);
        let mut state: State = read(&dir, "state.json");
        let msgs = Messages::load(
            &inst.dir,
            inst.manifest.default_locale.as_deref(),
            &self.locale,
        );
        inst.manifest.localize(&msgs);
        let mut warnings: Vec<_> = inst
            .manifest
            .permissions
            .iter()
            .chain(&inst.manifest.optional_permissions)
            .filter(|p| {
                matches!(
                    p.as_str(),
                    "webRequestBlocking"
                        | "webRequest"
                        | "nativeMessaging"
                        | "debugger"
                        | "proxy"
                        | "offscreen"
                )
            })
            .map(|p| format!("Unsupported permission: {p}"))
            .collect();
        if inst.manifest.raw.get("devtools_page").is_some() {
            warnings.push("Unsupported devtools_page".into())
        }
        let fresh = state.order == 0;
        if fresh {
            state.order = self
                .exts
                .values()
                .map(|e| e.state.order)
                .max()
                .unwrap_or_default()
                .saturating_add(1)
        }
        let menus = state.menus.clone();
        let mut e = Ext {
            key,
            inst,
            dir,
            state,
            tokens: std::array::from_fn(|_| secret()),
            locale: self.locale.clone(),
            version: self.version.clone(),
            messages: msgs.to_json(),
            live: Live { menus, ..Live::default() },
            areas: HashMap::new(),
            dirty: HashSet::new(),
            flush: None,
            warnings,
            static_ids: HashMap::new(),
            dynamic: vec![],
            session_ids: vec![],
        };
        if fresh {
            e.dirty("state")
        }
        e.load_rules(&mut self.engine);
        self.resources.refresh(&e);
        self.exts.insert(key, e);
    }
    fn changed(&self, key: ExtKey, ops: Ops) {
        ops.content_scripts_changed(key);
        ops.rules_changed();
        ops.ui_changed()
    }
    fn allocate(&mut self) -> ExtKey {
        self.next += 1;
        ExtKey(self.next)
    }
}
