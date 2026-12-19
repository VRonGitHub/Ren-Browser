/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Tabs and workspaces, Zen style: global "Essentials", plus per-workspace pinned and normal tabs.
//!
//! A tab's `WebView` is optional. An unloaded ("discarded") tab keeps only its URL, title and
//! favicon, which is how Ren keeps background tabs from costing RAM.

use std::time::Instant;

use serde::{Deserialize, Serialize};
use servo::{LoadStatus, WebView, WebViewId};
use url::Url;

pub type TabId = u64;
pub type WorkspaceId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabKind {
    /// Shown as a tile at the top of the sidebar in every workspace.
    Essential,
    /// Pinned to the top of its workspace's tab list.
    Pinned,
    Normal,
}

pub struct Tab {
    pub id: TabId,
    /// `None` for Essentials, which belong to every workspace.
    pub workspace: Option<WorkspaceId>,
    pub kind: TabKind,
    pub url: Url,
    pub title: String,
    pub favicon: Option<egui::TextureHandle>,
    pub webview: Option<WebView>,
    pub load_status: LoadStatus,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub last_active: Instant,
    pub status_text: Option<String>,
    pub cursor: servo::Cursor,
    pub zoom: f32,
    /// declarativeNetRequest `allowAllRequests` outcomes for the current document.
    pub dnr_allow_all: Vec<(Box<str>, u32)>,
    /// Requests blocked by extensions on the current page, for the badge in the URL bar.
    pub blocked_requests: u32,
    pub crashed: Option<String>,
}

impl Tab {
    pub fn new(id: TabId, workspace: Option<WorkspaceId>, kind: TabKind, url: Url) -> Self {
        Self {
            id,
            workspace,
            kind,
            title: display_title(&url),
            url,
            favicon: None,
            webview: None,
            load_status: LoadStatus::Complete,
            can_go_back: false,
            can_go_forward: false,
            last_active: Instant::now(),
            status_text: None,
            cursor: servo::Cursor::Default,
            zoom: 1.0,
            dnr_allow_all: Vec::new(),
            blocked_requests: 0,
            crashed: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.webview.is_some()
    }

    pub fn is_loading(&self) -> bool {
        self.webview.is_some()
            && matches!(self.load_status, LoadStatus::Started | LoadStatus::HeadParsed)
    }

    pub fn webview_id(&self) -> Option<WebViewId> {
        self.webview.as_ref().map(WebView::id)
    }
}

/// A short title for a URL that hasn't reported one yet.
pub fn display_title(url: &Url) -> String {
    match url.host_str() {
        Some(host) => host.trim_start_matches("www.").to_owned(),
        None => url.as_str().chars().take(60).collect(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    /// A single character or emoji shown in the workspace switcher.
    pub icon: String,
    /// Hue (0-360) for this workspace's background gradient and accents.
    pub hue: f32,
    #[serde(skip)]
    pub active_tab: Option<TabId>,
}

pub struct Tabs {
    /// All tabs, in display order: Essentials (in order), then each workspace's tabs.
    pub tabs: Vec<Tab>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace: WorkspaceId,
    next_tab_id: TabId,
    next_workspace_id: WorkspaceId,
}

impl Tabs {
    pub fn new() -> Self {
        let mut tabs = Self {
            tabs: Vec::new(),
            workspaces: Vec::new(),
            active_workspace: 1,
            next_tab_id: 1,
            next_workspace_id: 1,
        };
        let id = tabs.add_workspace("Home", "⌂", 258.0);
        tabs.active_workspace = id;
        tabs
    }

    pub fn add_workspace(&mut self, name: &str, icon: &str, hue: f32) -> WorkspaceId {
        let id = self.next_workspace_id;
        self.next_workspace_id += 1;
        self.workspaces.push(Workspace {
            id,
            name: name.to_owned(),
            icon: icon.to_owned(),
            hue,
            active_tab: None,
        });
        id
    }

    /// Restore a workspace from the saved session, keeping its id.
    pub fn restore_workspace(&mut self, workspace: Workspace) {
        self.next_workspace_id = self.next_workspace_id.max(workspace.id + 1);
        self.workspaces.push(workspace);
    }

    pub fn workspace(&self, id: WorkspaceId) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    pub fn workspace_mut(&mut self, id: WorkspaceId) -> Option<&mut Workspace> {
        self.workspaces.iter_mut().find(|w| w.id == id)
    }

    pub fn current_workspace(&self) -> &Workspace {
        self.workspace(self.active_workspace)
            .or(self.workspaces.first())
            .expect("there is always at least one workspace")
    }

    pub fn next_tab_id(&mut self) -> TabId {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn by_webview(&self, webview_id: WebViewId) -> Option<&Tab> {
        self.tabs
            .iter()
            .find(|tab| tab.webview_id() == Some(webview_id))
    }

    pub fn by_webview_mut(&mut self, webview_id: WebViewId) -> Option<&mut Tab> {
        self.tabs
            .iter_mut()
            .find(|tab| tab.webview_id() == Some(webview_id))
    }

    /// The active tab of the current workspace.
    pub fn active_id(&self) -> Option<TabId> {
        self.current_workspace()
            .active_tab
            .filter(|id| self.get(*id).is_some_and(|tab| self.is_visible_in_current(tab)))
    }

    pub fn active(&self) -> Option<&Tab> {
        self.active_id().and_then(|id| self.get(id))
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active_id()?;
        self.get_mut(id)
    }

    pub fn is_visible_in_current(&self, tab: &Tab) -> bool {
        tab.kind == TabKind::Essential || tab.workspace == Some(self.active_workspace)
    }

    pub fn essentials(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|tab| tab.kind == TabKind::Essential)
    }

    /// Pinned tabs, then normal tabs, of the current workspace.
    pub fn workspace_tabs(&self) -> impl Iterator<Item = &Tab> {
        let workspace = self.active_workspace;
        let pinned = self
            .tabs
            .iter()
            .filter(move |tab| tab.kind == TabKind::Pinned && tab.workspace == Some(workspace));
        let normal = self
            .tabs
            .iter()
            .filter(move |tab| tab.kind == TabKind::Normal && tab.workspace == Some(workspace));
        pinned.chain(normal)
    }

    /// The tab order used for keyboard switching (Ctrl+Tab, Ctrl+1..9).
    pub fn switch_order(&self) -> Vec<TabId> {
        self.essentials()
            .chain(self.workspace_tabs())
            .map(|tab| tab.id)
            .collect()
    }

    /// Insert a tab. Normal tabs go right after `after` (if it is a normal tab in the same
    /// workspace), otherwise at the end.
    pub fn insert(&mut self, tab: Tab, after: Option<TabId>) -> TabId {
        let id = tab.id;
        let position = after
            .and_then(|after| self.index_of(after))
            .filter(|index| {
                let other = &self.tabs[*index];
                other.kind == tab.kind && other.workspace == tab.workspace
            })
            .map(|index| index + 1)
            .unwrap_or(self.tabs.len());
        self.tabs.insert(position, tab);
        id
    }

    pub fn remove(&mut self, id: TabId) -> Option<Tab> {
        let index = self.index_of(id)?;
        Some(self.tabs.remove(index))
    }

    /// Move `id` so that it is displayed just before `before` (or last when `before` is `None`).
    pub fn move_before(&mut self, id: TabId, before: Option<TabId>) {
        let Some(tab) = self.remove(id) else { return };
        let position = before
            .and_then(|before| self.index_of(before))
            .unwrap_or(self.tabs.len());
        self.tabs.insert(position, tab);
    }

    /// The tab to activate after `closing` is closed: its neighbour in the same list.
    pub fn neighbour_of(&self, closing: TabId) -> Option<TabId> {
        let order = self.switch_order();
        let index = order.iter().position(|id| *id == closing)?;
        order
            .get(index + 1)
            .or_else(|| index.checked_sub(1).and_then(|i| order.get(i)))
            .copied()
            .filter(|id| *id != closing)
    }
}
