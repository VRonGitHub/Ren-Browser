use super::*;
fn keys(v: &Value) -> Result<Vec<String>, String> {
    if let Some(s) = v.as_str() {
        Ok(vec![s.into()])
    } else {
        strings(v)
    }
}
fn matches(t: &TabInfo, q: &Value) -> bool {
    let check = |k: &str, b: bool| q[k].is_null() || q[k] == b;
    check("active", t.active)
        && check("currentWindow", true)
        && check("lastFocusedWindow", true)
        && check("pinned", t.pinned)
        && check("discarded", t.discarded)
        && (q["windowId"].is_null() || q["windowId"] == 1 || q["windowId"] == -2)
        && (q["index"].is_null() || q["index"] == t.index)
        && (q["status"].is_null() || q["status"] == t.status)
        && (q["url"].is_null() || patterns(&q["url"], &t.url))
        && q["title"]
            .as_str()
            .is_none_or(|g| glob_matches(g, &t.title))
}
impl Ext {
    pub(super) fn api(
        &mut self,
        t: Target,
        name: &str,
        a: &Value,
        id: u64,
        engine: &mut Engine,
        ops: Ops,
    ) -> Answer {
        let p = &a[0];
        let q = &a[1];
        let (ns, m) = name.split_once('.').unwrap_or(("", ""));
        let tab = || {
            if p.is_null() {
                ops.tabs()
                    .iter()
                    .find(|t| t.active)
                    .map(|t| t.id)
                    .ok_or("No active tab")
            } else {
                p.as_i64().ok_or(BAD)
            }
        };
        match ns {
            "storage" => return self.storage(m, p, ops),
            "action" | "browserAction" | "pageAction" => return self.action(m, p, ops),
            "contextMenus" | "menus" => return self.menu(m, p, q, ops),
            "alarms" => return self.alarm(m, p, q),
            "permissions" => return self.permissions(m, p),
            "declarativeNetRequest" => return self.rules(m, p, engine, ops),
            "windows" => {
                let mut w = json!({"id":1,"focused":true,"type":"normal","state":"normal","incognito":false,"alwaysOnTop":false});
                if p["populate"] == true || q["populate"] == true {
                    w["tabs"] = json!(ops.tabs())
                }
                return match m {
                    "getCurrent" | "getLastFocused" | "get" => Ok(w),
                    "getAll" => Ok(json!([w])),
                    "create" => {
                        for u in keys(&p["url"])? {
                            ops.create_tab(&u, true, false)?;
                        }
                        Ok(w)
                    }
                    _ => Ok(Null),
                };
            }
            _ => (),
        }
        match name {
            "runtime.openOptionsPage" => {
                ops.create_tab(
                    &self.url(
                        self.manifest
                            .options_page
                            .as_ref()
                            .ok_or("No options page")?,
                    ),
                    true,
                    false,
                )?;
            }
            "runtime.setUninstallURL" => {
                let s = string(p)?;
                if !s.is_empty()
                    && !Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
                {
                    return Err(BAD.into());
                }
                self.state.uninstall = s.into();
                self.dirty("state")
            }
            "notifications.create" => {
                ops.notify(
                    q["title"].as_str().unwrap_or_default(),
                    q["message"].as_str().unwrap_or_default(),
                );
                return Ok(json!(
                    p.as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| id.to_string())
                ));
            }
            "notifications.clear" => return Ok(json!(true)),
            "i18n.detectLanguage" => return Ok(json!({"isReliable":false,"languages":[]})),
            "tabs.query" => {
                if !p.is_object() {
                    return Err(BAD.into());
                }
                return Ok(json!(
                    ops.tabs()
                        .into_iter()
                        .filter(|t| matches(t, p))
                        .collect::<Vec<_>>()
                ));
            }
            "tabs.get" => {
                return Ok(json!(
                    ops.tabs()
                        .into_iter()
                        .find(|t| Some(t.id) == p.as_i64())
                        .ok_or("Unknown tab")?
                ));
            }
            "tabs.getCurrent" => {
                return Ok(json!(
                    ops.tabs()
                        .into_iter()
                        .find(|x| t.kind != 0 && ViewId::Tab(x.id) == t.view)
                ));
            }
            "tabs.create" => {
                if !p.is_object() {
                    return Err(BAD.into());
                }
                return Ok(json!(ops.create_tab(
                    p["url"].as_str().unwrap_or("about:blank"),
                    p["active"] != false,
                    p["pinned"] == true
                )?));
            }
            "tabs.update" => {
                if !q.is_object() {
                    return Err(BAD.into());
                }
                return Ok(json!(ops.update_tab(
                    tab()?,
                    &TabUpdate {
                        url: q["url"].as_str().map(str::to_owned),
                        active: q["active"].as_bool(),
                        pinned: q["pinned"].as_bool(),
                        muted: q["muted"].as_bool()
                    }
                )?));
            }
            "tabs.duplicate" => return Ok(json!(ops.duplicate_tab(p.as_i64().ok_or(BAD)?)?)),
            "tabs.remove" => {
                let ids: Vec<i64> = if let Some(n) = p.as_i64() {
                    vec![n]
                } else {
                    serde_json::from_value(p.clone()).map_err(|_| BAD)?
                };
                for n in ids {
                    ops.remove_tab(n)?
                }
            }
            "tabs.reload" => ops.reload_tab(tab()?, q["bypassCache"] == true)?,
            "scripting.registerContentScripts"
            | "scripting.updateContentScripts"
            | "scripting.unregisterContentScripts"
            | "scripting.getRegisteredContentScripts" => return self.register(m, p, ops),
            "tabs.executeScript"
            | "tabs.insertCSS"
            | "tabs.removeCSS"
            | "scripting.executeScript"
            | "scripting.insertCSS"
            | "scripting.removeCSS" => {
                let mv3 = ns == "scripting";
                let (n, d) = if mv3 {
                    (p["target"]["tabId"].as_i64().ok_or(BAD)?, p)
                } else {
                    (tab()?, q)
                };
                let files = self.files(&if mv3 {
                    strings(&d["files"])?
                } else {
                    keys(&d["file"])?
                })?;
                let code = d["code"].as_str();
                let view = ViewId::Tab(n);
                if m == "executeScript" {
                    let args = json!([]);
                    let func = d["func"]
                        .as_str()
                        .map(|f| (f, d.get("args").unwrap_or(&args)));
                    if func.is_none() && files.is_empty() && code.is_none() {
                        return Err(BAD.into());
                    }
                    let js = bridge::execute_script_code(
                        &self.cfg(0),
                        id,
                        &files,
                        func,
                        code,
                        d["world"] == "MAIN",
                    );
                    self.live.scripts.insert(
                        id,
                        Script {
                            from: t,
                            tab: n,
                            mv3,
                        },
                    );
                    ops.evaluate(view, js, Some(id))
                } else {
                    let css = if let Some(s) = d["css"].as_str().or(code) {
                        s.into()
                    } else if !files.is_empty() {
                        files
                            .into_iter()
                            .map(|f| f.1)
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        return Err(BAD.into());
                    };
                    let insert = m == "insertCSS";
                    let css = json!(css);
                    let host = &self.host;
                    ops.evaluate(view,format!(r#"(()=>{{let c={css};if({insert}){{let s=document.createElement('style');s.dataset.ren='{host}';s.textContent=c;(document.head||document.documentElement).append(s)}}else for(let s of document.querySelectorAll('style[data-ren="{host}"]'))if(s.textContent===c)s.remove()}})()"#),None)
                }
            }
            _ => (),
        }
        Ok(Null)
    }
    fn register(&mut self, m: &str, p: &Value, ops: Ops) -> Answer {
        let mut all: Vec<_> = self
            .state
            .scripts
            .iter()
            .chain(&self.live.temporary)
            .cloned()
            .collect();
        let ids = strings(&p["ids"])?;
        let selected = |s: &Value| p["ids"].is_null() || ids.iter().any(|i| s["id"] == *i);
        match m {
            "getRegisteredContentScripts" => {
                return Ok(json!(
                    all.iter().filter(|s| selected(s)).collect::<Vec<_>>()
                ));
            }
            "unregisterContentScripts" => {
                if !p.is_object() && !p.is_null() {
                    return Err(BAD.into());
                }
                all.retain(|s| !selected(s))
            }
            _ => {
                for v in p.as_array().ok_or(BAD)? {
                    let id = string(&v["id"])?;
                    let old = all.iter_mut().find(|s| s["id"] == id);
                    if m == "updateContentScripts" {
                        let s = old.ok_or("Unknown script")?;
                        s.as_object_mut()
                            .ok_or(BAD)?
                            .extend(v.as_object().ok_or(BAD)?.clone());
                        self.source(s)?;
                    } else {
                        if old.is_some() || id.is_empty() {
                            return Err(BAD.into());
                        }
                        self.source(v)?;
                        all.push(v.clone())
                    }
                }
            }
        }
        (self.state.scripts, self.live.temporary) = all
            .into_iter()
            .partition(|v| v["persistAcrossSessions"] != false);
        self.dirty("state");
        ops.content_scripts_changed(self.key);
        Ok(Null)
    }
    fn storage(&mut self, m: &str, p: &Value, ops: Ops) -> Answer {
        let Some((area, op)) = m.split_once('.') else {
            return Ok(Null);
        };
        let data = match area {
            "local" | "sync" => self
                .areas
                .entry(area.into())
                .or_insert_with(|| read(&self.dir, &format!("{area}.json"))),
            "session" => &mut self.live.session,
            "managed" if op == "get" => return Ok(json!({})),
            "managed" if op == "getKeys" => return Ok(json!([])),
            _ => return Ok(Null),
        };
        let mut changes = json!({});
        match op {
            "getKeys" => return Ok(json!(data.keys().collect::<Vec<_>>())),
            "get" | "getBytesInUse" => {
                let mut result = if p.is_null() {
                    Value::Object(data.clone())
                } else {
                    json!({})
                };
                if !p.is_null() {
                    for k in keys(p)? {
                        if let Some(v) = data.get(&k) {
                            result[k] = v.clone()
                        }
                    }
                }
                return Ok(if op == "get" {
                    result
                } else {
                    json!(result.to_string().len())
                });
            }
            "set" => {
                for (k, v) in p.as_object().ok_or(BAD)? {
                    if data.get(k) != Some(v) {
                        changes[k] = json!({"newValue":v});
                        if let Some(old) = data.insert(k.clone(), v.clone()) {
                            changes[k]["oldValue"] = old
                        }
                    }
                }
            }
            "remove" | "clear" => {
                let names = if op == "clear" {
                    data.keys().cloned().collect()
                } else {
                    keys(p)?
                };
                for k in names {
                    if let Some(old) = data.remove(&k) {
                        changes[k] = json!({"oldValue":old})
                    }
                }
            }
            _ => return Ok(Null),
        }
        if changes != json!({}) {
            if area != "session" {
                self.dirty(area)
            }
            self.event("storage.onChanged", json!([changes, area]), ops)
        }
        Ok(Null)
    }
    fn permissions(&mut self, m: &str, p: &Value) -> Answer {
        let mut want = strings(&p["permissions"])?;
        want.extend(strings(&p["origins"])?);
        let required = |s: &String| {
            self.inst.manifest.permissions.contains(s)
                || self.inst.manifest.host_permissions.contains(s)
        };
        match m {
            "getAll" => {
                let (origins, permissions): (Vec<_>, Vec<_>) = self
                    .manifest
                    .permissions
                    .iter()
                    .chain(&self.manifest.host_permissions)
                    .chain(&self.state.granted)
                    .partition(|s| s.contains("://") || *s == "<all_urls>");
                return Ok(json!({"permissions":permissions,"origins":origins}));
            }
            "contains" => {
                return Ok(json!(
                    want.iter()
                        .all(|s| required(s) || self.state.granted.contains(s))
                ));
            }
            "request" => {
                let hosts = strings(&self.manifest.raw["optional_host_permissions"])?;
                if want.iter().any(|s| {
                    !required(s)
                        && !self.manifest.optional_permissions.contains(s)
                        && !hosts.contains(s)
                }) {
                    return Ok(json!(false));
                }
                self.state
                    .granted
                    .extend(want.into_iter().filter(|s| !required(s)))
            }
            "remove" => {
                if want.iter().any(required) {
                    return Ok(json!(false));
                }
                self.state.granted.retain(|s| !want.contains(s))
            }
            _ => return Ok(Null),
        }
        self.dirty("state");
        Ok(json!(true))
    }
}
