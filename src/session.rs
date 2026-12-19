/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Saving and restoring tabs, workspaces and settings across restarts.
//!
//! Restored tabs start unloaded: only the tab you look at gets a WebView, so a session with
//! fifty tabs starts as cheaply as one with a single tab.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::tabs::{Tab, TabKind, Tabs, Workspace, WorkspaceId};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Unload background tabs that haven't been viewed for this many minutes (0 = never).
    pub unload_after_minutes: u32,
    /// Unload all background tabs when system memory use goes above this percentage.
    pub low_memory_percent: u32,
    /// Hide the sidebar until the pointer reaches the left edge (Zen's compact mode).
    pub compact_mode: bool,
    pub search_url: String,
    pub home_url: String,
    /// Show Ren's own memory use in the sidebar footer.
    pub show_memory: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            unload_after_minutes: 10,
            low_memory_percent: 85,
            compact_mode: false,
            search_url: "https://duckduckgo.com/?q=%s".to_owned(),
            home_url: "https://duckduckgo.com/".to_owned(),
            show_memory: true,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedTab {
    workspace: Option<WorkspaceId>,
    kind: TabKind,
    url: String,
    title: String,
    #[serde(default)]
    active: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedSession {
    version: u32,
    workspaces: Vec<Workspace>,
    active_workspace: WorkspaceId,
    tabs: Vec<SavedTab>,
    #[serde(default)]
    settings: Settings,
}

fn session_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("session.json")
}

pub fn save(tabs: &Tabs, settings: &Settings) {
    let saved = SavedSession {
        version: 1,
        workspaces: tabs.workspaces.clone(),
        active_workspace: tabs.active_workspace,
        tabs: tabs
            .tabs
            .iter()
            .map(|tab| SavedTab {
                workspace: tab.workspace,
                kind: tab.kind,
                url: tab.url.to_string(),
                title: tab.title.clone(),
                active: tabs
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.active_tab == Some(tab.id)),
            })
            .collect(),
        settings: settings.clone(),
    };
    match serde_json::to_vec_pretty(&saved) {
        Ok(bytes) => {
            if let Err(error) = crate::paths::write_atomic(&session_path(), &bytes) {
                log::warn!("Could not save the session: {error}");
            }
        },
        Err(error) => log::warn!("Could not serialise the session: {error}"),
    }
}

/// Load the saved session, if there is one. Tabs come back unloaded.
pub fn load() -> Option<(Tabs, Settings)> {
    let bytes = std::fs::read(session_path()).ok()?;
    let saved: SavedSession = match serde_json::from_slice(&bytes) {
        Ok(saved) => saved,
        Err(error) => {
            log::warn!("Ignoring an unreadable session file: {error}");
            return None;
        },
    };
    if saved.workspaces.is_empty() {
        return None;
    }

    let mut tabs = Tabs::new();
    tabs.workspaces.clear();
    for workspace in saved.workspaces {
        tabs.restore_workspace(workspace);
    }
    tabs.active_workspace = if tabs.workspace(saved.active_workspace).is_some() {
        saved.active_workspace
    } else {
        tabs.workspaces[0].id
    };

    for saved_tab in saved.tabs {
        let Ok(url) = Url::parse(&saved_tab.url) else {
            continue;
        };
        let workspace = match saved_tab.kind {
            TabKind::Essential => None,
            _ => saved_tab
                .workspace
                .filter(|id| tabs.workspace(*id).is_some())
                .or(Some(tabs.active_workspace)),
        };
        let id = tabs.next_tab_id();
        let mut tab = Tab::new(id, workspace, saved_tab.kind, url);
        if !saved_tab.title.is_empty() {
            tab.title = saved_tab.title;
        }
        tabs.tabs.push(tab);
        if saved_tab.active {
            let target = workspace.unwrap_or(tabs.active_workspace);
            if let Some(workspace) = tabs.workspace_mut(target) {
                workspace.active_tab = Some(id);
            }
        }
    }
    Some((tabs, saved.settings))
}
