use super::*;
fn color(v: &Value) -> Result<[u8; 4], String> {
    if v.is_array() {
        return serde_json::from_value(v.clone()).map_err(|_| BAD.into());
    }
    let s = string(v)?.to_ascii_lowercase();
    let hex = match s.as_str() {
        "red" => "ff0000",
        "blue" => "0000ff",
        "green" => "008000",
        "white" => "ffffff",
        "black" => "000000",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "gray" | "grey" => "808080",
        "purple" => "800080",
        "transparent" => return Ok([0; 4]),
        _ => s.strip_prefix('#').ok_or(BAD)?,
    };
    let mut out = [255; 4];
    if !matches!(hex.len(), 3 | 6) || !hex.is_ascii() {
        return Err(BAD.into());
    }
    for (i, c) in out[..3].iter_mut().enumerate() {
        let w = hex.len() / 3;
        *c = u8::from_str_radix(&hex[i * w..(i + 1) * w], 16).map_err(|_| BAD)?
            * if w == 1 { 17 } else { 1 }
    }
    Ok(out)
}
fn item(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
impl Ext {
    fn prop(&self, id: Option<i64>, key: &str) -> &Value {
        self.live
            .actions
            .get(&id)
            .and_then(|v| v.get(key))
            .or_else(|| self.live.actions.get(&None)?.get(key))
            .unwrap_or(&Null)
    }
    pub(super) fn button(&self, id: Option<i64>) -> ActionInfo {
        let a = self.manifest.action.as_ref();
        let icon = self
            .prop(id, "icon")
            .as_str()
            .or_else(|| {
                let icons = &a?.default_icon;
                icons
                    .range(32..)
                    .next()
                    .or_else(|| icons.last_key_value())
                    .map(|(_, s)| s.as_str())
            })
            .or_else(|| self.manifest.best_icon(32))
            .and_then(|s| self.file(s));
        let badge = self
            .prop(id, "text")
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                id.filter(|_| self.state.count_badge)
                    .and_then(|n| self.live.counts.get(&n))
                    .map(i64::to_string)
            })
            .unwrap_or_default();
        ActionInfo {
            key: self.key,
            title: self
                .prop(id, "title")
                .as_str()
                .or_else(|| a?.default_title.as_deref())
                .unwrap_or(&self.manifest.name)
                .into(),
            icon,
            badge_text: badge,
            badge_color: color(self.prop(id, "color")).unwrap_or([60, 90, 200, 255]),
            enabled: self.prop(id, "enabled") != false,
        }
    }
    pub(super) fn popup(&self, id: Option<i64>) -> Option<String> {
        self.prop(id, "popup")
            .as_str()
            .or_else(|| self.manifest.action.as_ref()?.default_popup.as_deref())
            .filter(|s| !s.is_empty())
            .map(|s| self.url(s))
    }
    pub(super) fn action(&mut self, m: &str, p: &Value, ops: Ops) -> Answer {
        if !p["tabId"].is_null() && !p["tabId"].is_i64() {
            return Err(BAD.into());
        }
        let id = p.as_i64().or_else(|| p["tabId"].as_i64());
        let (k, v) = match m {
            "getTitle" => return Ok(json!(self.button(id).title)),
            "getBadgeText" => return Ok(json!(self.button(id).badge_text)),
            "getBadgeBackgroundColor" => return Ok(json!(self.button(id).badge_color)),
            "getBadgeTextColor" => return Ok(self.prop(id, "foreground").clone()),
            "isEnabled" => return Ok(json!(self.button(id).enabled)),
            "getPopup" => return Ok(json!(self.popup(id).unwrap_or_default())),
            "getUserSettings" => return Ok(json!({"isOnToolbar":true})),
            "openPopup" => {
                let id = id.or_else(|| ops.tabs().iter().find(|t| t.active).map(|t| t.id));
                if let Some(u) = self.popup(id) {
                    ops.open_popup(self.key, &u)
                }
                return Ok(Null);
            }
            "enable" | "disable" => ("enabled", json!(m == "enable")),
            "setBadgeText" | "setTitle" | "setPopup" => {
                let k = match m {
                    "setTitle" => "title",
                    "setPopup" => "popup",
                    _ => "text",
                };
                let v = p.get(k).ok_or(BAD)?;
                if !v.is_null() && !v.is_string() {
                    return Err(BAD.into());
                }
                (k, v.clone())
            }
            "setBadgeBackgroundColor" | "setBadgeTextColor" => (
                if m == "setBadgeTextColor" {
                    "foreground"
                } else {
                    "color"
                },
                json!(color(&p["color"])?),
            ),
            "setIcon" => {
                let path = &p["path"];
                if path.is_null() {
                    return Ok(Null);
                }
                let s = path
                    .as_str()
                    .or_else(|| {
                        path.as_object()?
                            .iter()
                            .filter_map(|(k, v)| {
                                Some((k.parse::<u32>().ok()?.abs_diff(32), v.as_str()?))
                            })
                            .min()?
                            .1
                            .into()
                    })
                    .ok_or(BAD)?;
                self.file(s).ok_or("Missing icon")?;
                ("icon", json!(s))
            }
            _ => return Ok(Null),
        };
        let obj = self.live.actions.entry(id).or_insert_with(|| json!({}));
        if v.is_null() {
            if let Some(map) = obj.as_object_mut() {
                map.remove(k);
            }
        } else {
            obj[k] = v
        }
        ops.ui_changed();
        Ok(Null)
    }
    pub(super) fn menu(&mut self, m: &str, p: &Value, q: &Value, ops: Ops) -> Answer {
        let items = &mut self.live.menus;
        match m {
            "create" => {
                if !p["id"].is_string() && !p["id"].is_number() {
                    return Err(BAD.into());
                }
                if let Some(v) = items.iter_mut().find(|v| v["id"] == p["id"]) {
                    *v = p.clone()
                } else {
                    items.push(p.clone())
                }
            }
            "update" => items
                .iter_mut()
                .find(|v| v["id"] == *p)
                .and_then(Value::as_object_mut)
                .ok_or(BAD)?
                .extend(q.as_object().ok_or(BAD)?.clone()),
            "remove" => {
                if p.is_null() {
                    return Err(BAD.into());
                }
                let mut ids = vec![p.clone()];
                loop {
                    let len = items.len();
                    items.retain(|v| {
                        if ids.contains(&v["id"]) || ids.contains(&v["parentId"]) {
                            ids.push(v["id"].clone());
                            false
                        } else {
                            true
                        }
                    });
                    if items.len() == len {
                        break;
                    }
                }
            }
            "removeAll" => items.clear(),
            _ => return Ok(Null),
        }
        self.state.menus = self.live.menus.clone();
        self.dirty("state");
        ops.ui_changed();
        Ok(Null)
    }
    pub(super) fn menu_items(&self, c: &MenuContext) -> Vec<MenuItem> {
        let items = &self.live.menus;
        items
            .iter()
            .filter_map(|v| {
                if items.iter().any(|x| x["parentId"] == v["id"]) {
                    return None;
                }
                let mut title = vec![];
                let mut node = v;
                loop {
                    if title.len() >= items.len()
                        || node["visible"] == false
                        || node["enabled"] == false
                        || node["type"] == "separator"
                    {
                        return None;
                    }
                    let contexts = &node["contexts"];
                    let page = c.link_url.is_none()
                        && !c.image
                        && c.selection_text.is_none()
                        && !c.editable;
                    if !(contexts.is_null() && page
                        || contexts.as_array().is_some_and(|list| {
                            list.iter().any(|k| match k.as_str() {
                                Some("all" | "frame") => true,
                                Some("page") => page,
                                Some("image") => c.image,
                                Some("editable") => c.editable,
                                Some("selection") => c.selection_text.is_some(),
                                Some("link") => c.link_url.is_some(),
                                _ => false,
                            })
                        }))
                    {
                        return None;
                    }
                    if !node["documentUrlPatterns"].is_null()
                        && !patterns(&node["documentUrlPatterns"], &c.page_url)
                    {
                        return None;
                    }
                    if !node["targetUrlPatterns"].is_null()
                        && !c
                            .link_url
                            .iter()
                            .chain(&c.src_url)
                            .any(|u| patterns(&node["targetUrlPatterns"], u))
                    {
                        return None;
                    }
                    title.push(node["title"].as_str()?);
                    if node["parentId"].is_null() {
                        break;
                    }
                    node = items.iter().find(|x| x["id"] == node["parentId"])?
                }
                title.reverse();
                Some(MenuItem {
                    key: self.key,
                    item_id: item(&v["id"]),
                    title: title
                        .join(" ▸ ")
                        .replace("%s", c.selection_text.as_deref().unwrap_or_default()),
                })
            })
            .collect()
    }
    pub(super) fn click(&mut self, id: &str, c: &MenuContext, tab: Option<TabInfo>, ops: Ops) {
        let Some(v) = self.live.menus.iter().find(|v| item(&v["id"]) == id) else {
            return;
        };
        let mut info =
            json!({"menuItemId":v["id"],"pageUrl":c.page_url,"editable":c.editable,"frameId":0});
        for (k, s) in [
            ("linkUrl", &c.link_url),
            ("srcUrl", &c.src_url),
            ("selectionText", &c.selection_text),
        ] {
            if let Some(s) = s {
                info[k] = json!(s)
            }
        }
        if c.image {
            info["mediaType"] = json!("image")
        }
        self.event("contextMenus.onClicked", json!([info, tab]), ops)
    }
    pub(super) fn alarm(&mut self, m: &str, p: &Value, q: &Value) -> Answer {
        if !p.is_null() && !p.is_string() {
            return Err(BAD.into());
        }
        let name = p.as_str().unwrap_or_default();
        let alarms = &mut self.live.alarms;
        match m {
            "create" => {
                if ["when", "delayInMinutes", "periodInMinutes"]
                    .iter()
                    .any(|key| !q[*key].is_null() && !q[*key].is_number())
                {
                    return Err(BAD.into());
                }
                let now = millis();
                let period = q["periodInMinutes"].as_f64();
                let delay = if let Some(t) = q["when"].as_f64() {
                    (t - now) / 1000.
                } else {
                    q["delayInMinutes"].as_f64().or(period).ok_or(BAD)? * 60.
                };
                let delay = delay.max(1.);
                let deadline = Instant::now()
                    .checked_add(Duration::try_from_secs_f64(delay).map_err(|_| BAD)?)
                    .ok_or(BAD)?;
                let mut info = json!({"name":name,"scheduledTime":now+delay*1000.});
                if let Some(n) = period {
                    if n <= 0. || Duration::try_from_secs_f64(n * 60.).is_err() {
                        return Err(BAD.into());
                    }
                    info["periodInMinutes"] = json!(n)
                }
                alarms.insert(name.into(), (deadline, info));
                Ok(Null)
            }
            "get" => Ok(json!(alarms.get(name).map(|a| &a.1))),
            "getAll" => Ok(json!(alarms.values().map(|a| &a.1).collect::<Vec<_>>())),
            "clear" => Ok(json!(alarms.remove(name).is_some())),
            "clearAll" => {
                let any = !alarms.is_empty();
                alarms.clear();
                Ok(json!(any))
            }
            _ => Ok(Null),
        }
    }
    pub(super) fn fire(&mut self, now: Instant, ops: Ops) {
        let mut due = vec![];
        self.live.alarms.retain(|_, (time, v)| {
            if *time > now {
                return true;
            }
            due.push(v.clone());
            if let Some(period) = v["periodInMinutes"].as_f64()
                && let Ok(d) = Duration::try_from_secs_f64((period * 60.).max(1.))
                && let Some(next) = now.checked_add(d)
            {
                v["scheduledTime"] = json!(
                    v["scheduledTime"].as_f64().unwrap_or_default()
                        + next.duration_since(*time).as_secs_f64() * 1000.
                );
                *time = next;
                true
            } else {
                false
            }
        });
        let fired = !due.is_empty();
        for v in due {
            self.event("alarms.onAlarm", json!([v]), ops)
        }
        if fired && let Some(t) = &mut self.live.bg {
            *t = now.max(*t)
        }
    }
}
