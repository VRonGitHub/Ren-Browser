/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use regex::Regex;
use serde_json::{Map, Value, json};
use std::{path::Path, sync::LazyLock};
/// Merged locale catalog.
#[derive(Debug, Clone, Default)]
pub struct Messages {
    locale: String,
    map: Map<String, Value>,
}
impl Messages {
    /// Empty catalog.
    pub fn empty() -> Self {
        Self::default()
    }
    /// Load regional, language and default catalogs in order.
    pub fn load(dir: &Path, default: Option<&str>, ui: &str) -> Self {
        let mut out = Self::empty();
        let ui = ui.replace('-', "_");
        let mut seen = Vec::new();
        for lang in [Some(ui.as_str()), ui.split_once('_').map(|p| p.0), default]
            .into_iter()
            .flatten()
        {
            if lang.is_empty()
                || !lang
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                || seen.contains(&lang)
            {
                continue;
            }
            seen.push(lang);
            let Some(Value::Object(entries)) = crate::install::resolve_extension_file(
                dir,
                &format!("_locales/{lang}/messages.json"),
            )
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| crate::manifest::json(&s).ok()) else {
                continue;
            };
            if out.locale.is_empty() {
                out.locale = lang.into()
            }
            for (k, v) in entries {
                let Some(m) = v["message"].as_str() else {
                    continue;
                };
                let ph: Map<_, _> = v["placeholders"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(n, p)| {
                        Some((
                            n.to_ascii_lowercase(),
                            json!({"content":p["content"].as_str()?}),
                        ))
                    })
                    .collect();
                out.map
                    .entry(k.to_ascii_lowercase())
                    .or_insert_with(|| json!({"message":m,"placeholders":ph}));
            }
        }
        out
    }
    /// Expand placeholders and positional arguments once.
    pub fn get(&self, name: &str, subs: &[String]) -> Option<String> {
        static PH: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\$\$|\$[1-9]|\$[a-zA-Z_][a-zA-Z0-9_]*\$").unwrap());
        let v = self.map.get(&name.to_ascii_lowercase())?;
        fn expand(s: &str, allow: bool, v: &Value, subs: &[String]) -> String {
            let mut out = String::new();
            let mut i = 0;
            for m in PH.find_iter(s) {
                out.push_str(&s[i..m.start()]);
                i = m.end();
                let t = m.as_str();
                match t.as_bytes()[1] {
                    b'$' => out.push('$'),
                    n @ b'1'..=b'9' => {
                        out.push_str(subs.get((n - b'1') as usize).map_or("", String::as_str))
                    }
                    _ if allow => out.push_str(&expand(
                        v["placeholders"][t.trim_matches('$').to_ascii_lowercase()]["content"]
                            .as_str()
                            .unwrap_or(""),
                        false,
                        v,
                        subs,
                    )),
                    _ => out.push_str(t),
                }
            }
            out.push_str(&s[i..]);
            out
        }
        Some(expand(v["message"].as_str()?, true, v, subs))
    }
    /// Replace manifest message references.
    pub fn localize(&self, s: &str) -> String {
        static MSG: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)__MSG_([a-z0-9_@]+?)__").unwrap());
        MSG.replace_all(s, |c: &regex::Captures| {
            self.get(&c[1], &[]).unwrap_or_default()
        })
        .into_owned()
    }
    /// Catalog for the JavaScript runtime.
    pub fn to_json(&self) -> Value {
        Value::Object(self.map.clone())
    }
    /// First successfully loaded locale.
    pub fn locale(&self) -> &str {
        &self.locale
    }
}
