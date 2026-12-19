/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
type Icons = BTreeMap<u32, String>;
/// Manifest data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    /// manifest version.
    pub manifest_version: u32,
    /// name.
    pub name: String,
    /// version.
    pub version: String,
    /// description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// default locale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_locale: Option<String>,
    /// icons.
    pub icons: Icons,
    /// gecko id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gecko_id: Option<String>,
    /// permissions.
    pub permissions: Vec<String>,
    /// host permissions.
    pub host_permissions: Vec<String>,
    /// optional permissions.
    pub optional_permissions: Vec<String>,
    /// content scripts.
    pub content_scripts: Vec<ContentScript>,
    /// background.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// options page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options_page: Option<String>,
    /// options open in tab.
    pub options_open_in_tab: bool,
    /// web accessible resources.
    pub web_accessible_resources: Vec<WebAccessibleResource>,
    /// dnr rulesets.
    pub dnr_rulesets: Vec<DnrRulesetDecl>,
    /// raw.
    pub raw: Value,
}

/// Content Script data.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ContentScript {
    /// matches.
    pub matches: Vec<String>,
    /// exclude matches.
    pub exclude_matches: Vec<String>,
    /// include globs.
    pub include_globs: Vec<String>,
    /// exclude globs.
    pub exclude_globs: Vec<String>,
    /// js.
    pub js: Vec<String>,
    /// css.
    pub css: Vec<String>,
    /// run at.
    pub run_at: RunAt,
    /// all frames.
    pub all_frames: bool,
    /// match about blank.
    pub match_about_blank: bool,
    /// world.
    pub world: World,
}

/// Action data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Action {
    /// default icon.
    pub default_icon: Icons,
    /// default title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_title: Option<String>,
    /// default popup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_popup: Option<String>,
}

/// Web Accessible Resource data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebAccessibleResource {
    /// resources.
    pub resources: Vec<String>,
    /// matches.
    pub matches: Vec<String>,
}

/// Dnr Ruleset Decl data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnrRulesetDecl {
    /// id.
    pub id: String,
    /// enabled.
    pub enabled: bool,
    /// path.
    pub path: String,
}

/// Injection timing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunAt {
    DocumentStart,
    DocumentEnd,
    #[default]
    DocumentIdle,
}
/// JavaScript execution environment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum World {
    #[default]
    Isolated,
    Main,
}
/// Background execution configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Background {
    Scripts {
        scripts: Vec<String>,
        persistent: bool,
        module: bool,
    },
    Page {
        page: String,
        persistent: bool,
    },
    ServiceWorker {
        path: String,
        module: bool,
    },
}
/// Invalid manifest syntax or required fields.
#[derive(Debug, Clone)]
pub enum ManifestError {
    Json(String),
    Missing(&'static str),
    Unsupported(String),
}
impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Manifest error: {self:?}")
    }
}
impl std::error::Error for ManifestError {}

pub(crate) fn json(text: &str) -> serde_json::Result<Value> {
    let mut b = text.trim_start_matches('\u{feff}').as_bytes().to_vec();
    let (mut i, mut quoted) = (0, false);
    while i < b.len() {
        match b[i] {
            b'"' => quoted = !quoted,
            b'\\' if quoted => i += 1,
            b'/' if !quoted && b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && !matches!(b[i], 10 | 13) {
                    b[i] = 32;
                    i += 1
                }
            }
            b'/' if !quoted && b.get(i + 1) == Some(&b'*') => {
                let start = i;
                i += 2;
                while i + 1 < b.len() && &b[i..i + 2] != b"*/" {
                    i += 1
                }
                if i + 1 >= b.len() {
                    break;
                }
                b[start..i + 2].fill(32);
                i += 1
            }
            _ => (),
        }
        i += 1
    }
    serde_json::from_slice(&b)
}
fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn list(v: &Value) -> Vec<String> {
    items(v).filter_map(string).collect()
}
fn icons(v: &Value) -> Icons {
    if let Some(path) = string(v) {
        return [(16, path)].into();
    }
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.parse().ok()?, string(v)?)))
        .collect()
}
fn action_key(v: &Value) -> Option<&'static str> {
    ["action", "browser_action", "page_action"]
        .into_iter()
        .find(|k| v[*k].is_object())
}
/// Parse a commented MV2 or MV3 manifest, retaining unknown properties.
pub fn parse_manifest(text: &str) -> Result<Manifest, ManifestError> {
    use ManifestError::*;
    let v = json(text).map_err(|e| Json(e.to_string()))?;
    let mv = v["manifest_version"]
        .as_u64()
        .ok_or(Missing("manifest_version"))?;
    if !matches!(mv, 2 | 3) {
        return Err(Unsupported(mv.to_string()));
    }
    let (mut permissions, mut host_permissions) =
        (list(&v["permissions"]), list(&v["host_permissions"]));
    permissions.retain(|p| {
        if p == "<all_urls>" || p.contains("://") {
            if mv == 2 {
                host_permissions.push(p.clone())
            }
            false
        } else {
            true
        }
    });
    let b = &v["background"];
    let persistent = mv == 2 && b["persistent"].as_bool().unwrap_or(true);
    let module = b["type"] == "module";
    let scripts = list(&b["scripts"]);
    let background = if !scripts.is_empty() {
        Some(Background::Scripts {
            scripts,
            persistent,
            module,
        })
    } else if let Some(path) = string(&b["service_worker"]) {
        Some(Background::ServiceWorker { path, module })
    } else {
        string(&b["page"]).map(|page| Background::Page { page, persistent })
    };
    let action = action_key(&v).map(|k| {
        let a = &v[k];
        Action {
            default_icon: icons(&a["default_icon"]),
            default_title: string(&a["default_title"]),
            default_popup: string(&a["default_popup"]),
        }
    });
    let ui = &v["options_ui"];
    let war = &v["web_accessible_resources"];
    let web_accessible_resources = if mv == 2 {
        let resources = list(war);
        if resources.is_empty() {
            vec![]
        } else {
            vec![WebAccessibleResource {
                resources,
                matches: vec!["<all_urls>".into()],
            }]
        }
    } else {
        items(war)
            .filter(|w| w.is_object())
            .map(|w| WebAccessibleResource {
                resources: list(&w["resources"]),
                matches: list(&w["matches"]),
            })
            .collect()
    };
    Ok(Manifest {
        manifest_version: mv as _,
        name: string(&v["name"]).ok_or(Missing("name"))?,
        version: string(&v["version"]).ok_or(Missing("version"))?,
        description: string(&v["description"]),
        default_locale: string(&v["default_locale"]),
        icons: icons(&v["icons"]),
        gecko_id: ["browser_specific_settings", "applications"]
            .iter()
            .find_map(|k| string(&v[*k]["gecko"]["id"])),
        permissions,
        host_permissions,
        optional_permissions: list(&v["optional_permissions"]),
        content_scripts: items(&v["content_scripts"])
            .filter(|c| c.is_object())
            .map(|c| ContentScript {
                matches: list(&c["matches"]),
                exclude_matches: list(&c["exclude_matches"]),
                include_globs: list(&c["include_globs"]),
                exclude_globs: list(&c["exclude_globs"]),
                css: list(&c["css"]),
                js: list(&c["js"]),
                run_at: RunAt::deserialize(&c["run_at"]).unwrap_or_default(),
                world: World::deserialize(&c["world"]).unwrap_or_default(),
                all_frames: c["all_frames"].as_bool().unwrap_or(false),
                match_about_blank: c["match_about_blank"].as_bool().unwrap_or(false),
            })
            .collect(),
        background,
        action,
        options_page: string(&ui["page"]).or_else(|| string(&v["options_page"])),
        options_open_in_tab: if ui["page"].is_string() {
            ui["open_in_tab"].as_bool().unwrap_or(false)
        } else {
            v["options_page"].is_string()
        },
        web_accessible_resources,
        dnr_rulesets: items(&v["declarative_net_request"]["rule_resources"])
            .filter_map(|r| DnrRulesetDecl::deserialize(r).ok())
            .collect(),
        raw: v,
    })
}
impl Manifest {
    /// Resolve display strings and their runtime manifest counterparts.
    pub fn localize(&mut self, m: &crate::i18n::Messages) {
        let update = |s: &mut String, v: &mut Value| {
            *s = m.localize(s);
            *v = Value::String(s.clone())
        };
        update(&mut self.name, &mut self.raw["name"]);
        if let Some(s) = &mut self.description {
            update(s, &mut self.raw["description"])
        }
        if let Some(k) = action_key(&self.raw)
            && let Some(s) = self.action.as_mut().and_then(|a| a.default_title.as_mut())
        {
            update(s, &mut self.raw[k]["default_title"])
        }
    }
    /// Prefer the smallest sufficiently large icon.
    pub fn best_icon(&self, size: u32) -> Option<&str> {
        std::iter::once(&self.icons)
            .chain(self.action.iter().map(|a| &a.default_icon))
            .find_map(|map| {
                map.range(size..)
                    .next()
                    .or_else(|| map.last_key_value())
                    .map(|(_, p)| p.as_str())
            })
    }
}
