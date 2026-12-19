use super::*;
pub(super) fn matched(out: &Outcome) -> Option<(&str, u32)> {
    match out {
        Outcome::None => None,
        Outcome::Block { ext, rule_id }
        | Outcome::Allow { ext, rule_id }
        | Outcome::AllowAllRequests { ext, rule_id, .. }
        | Outcome::Redirect { ext, rule_id, .. }
        | Outcome::UpgradeScheme { ext, rule_id } => Some((ext, *rule_id)),
    }
}
fn list<T: serde::de::DeserializeOwned>(v: &Value) -> Result<Vec<T>, String> {
    if v.is_null() {
        Ok(vec![])
    } else {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())
    }
}
impl Ext {
    pub(super) fn load_rules(&mut self, engine: &mut Engine) {
        let id = self.inst.id.clone();
        let sets: Vec<_> = self
            .inst
            .manifest
            .dnr_rulesets
            .iter()
            .map(|s| (s.id.clone(), s.enabled))
            .collect();
        // Only enabled rulesets are parsed and compiled; the rest are loaded when enabled.
        for (set, default) in sets {
            if *self.state.sets.entry(set.clone()).or_insert(default) {
                self.load_ruleset(engine, &set)
            }
        }
        let rules: Vec<dnr::Rule> = read(&self.dir, "dynamic.json");
        self.dynamic = ids(&rules);
        if let Err(m) = engine.update_dynamic_rules(&id, &[], rules) {
            self.warnings.push(m);
            self.dynamic.clear()
        }
        engine.set_extension_enabled(&id, self.enabled())
    }
    /// Parse and compile one static ruleset declared in the manifest.
    fn load_ruleset(&mut self, engine: &mut Engine, set: &str) {
        let Some(path) = self
            .inst
            .manifest
            .dnr_rulesets
            .iter()
            .find(|s| s.id == set)
            .map(|s| s.path.clone())
        else {
            return;
        };
        let id = self.inst.id.clone();
        let warn = |e: &mut Self, w: String| {
            if !e.warnings.contains(&w) {
                e.warnings.push(w)
            }
        };
        let Ok(text) = self.text(&path) else {
            warn(self, format!("Cannot load {path}"));
            return;
        };
        let (rules, mut errors) = Engine::parse_rules(&text);
        drop(text);
        let mut ids: Vec<_> = rules.iter().map(|r| r.id).collect();
        let compile = engine.set_static_ruleset(&id, set, rules, true);
        if !compile.is_empty() {
            let invalid: HashSet<_> = compile.iter().filter_map(|e| e.rule_id).collect();
            ids.retain(|n| !invalid.contains(n));
            errors.extend(compile)
        }
        if !errors.is_empty() {
            warn(
                self,
                format!("{path}: {} rule errors ({})", errors.len(), errors[0].message),
            )
        }
        ids.sort_unstable();
        self.static_ids.insert(set.to_owned(), ids);
        if let Some(disable) = self.state.disabled_rules.get(set) {
            engine.disable_static_rules(&id, set, disable, &[]);
        }
    }
    fn declares_ruleset(&self, set: &str) -> bool {
        self.inst.manifest.dnr_rulesets.iter().any(|s| s.id == set)
    }
    pub(super) fn static_count(&self) -> usize {
        self.static_ids
            .iter()
            .filter(|(k, _)| self.state.sets.get(*k) == Some(&true))
            .map(|(k, ids)| {
                ids.len()
                    .saturating_sub(self.state.disabled_rules.get(k).map_or(0, Vec::len))
            })
            .sum()
    }
    fn rule(&self, n: u32) -> Value {
        let set = if self.dynamic.binary_search(&n).is_ok() {
            "_dynamic"
        } else if self.session_ids.binary_search(&n).is_ok() {
            "_session"
        } else {
            self.static_ids
                .iter()
                .find(|(k, v)| {
                    self.state.sets.get(*k) == Some(&true) && v.binary_search(&n).is_ok()
                })
                .map_or("", |(k, _)| k)
        };
        json!({"ruleId":n,"rulesetId":set})
    }
    pub(super) fn record(&mut self, n: u32, tab: Option<i64>) {
        let entry = json!({"rule":self.rule(n),"tabId":tab.unwrap_or(-1),"timeStamp":millis()});
        if self.live.history.len() >= 200 {
            self.live.history.pop_front();
        }
        self.live.history.push_back(entry);
        if self.state.count_badge
            && let Some(n) = tab
        {
            let count = self.live.counts.entry(n).or_default();
            *count = count.saturating_add(1)
        }
    }
    pub(super) fn rules(&mut self, m: &str, p: &Value, engine: &mut Engine, ops: Ops) -> Answer {
        let owned = self.inst.id.clone();
        let id = owned.as_str();
        if (m.starts_with("update") || m == "setExtensionActionOptions") && !p.is_object() {
            return Err(BAD.into());
        }
        match m {
            "getDynamicRules" => return Ok(json!(engine.dynamic_rules(id))),
            "getSessionRules" => return Ok(json!(engine.session_rules(id))),
            "updateDynamicRules" | "updateSessionRules" => {
                let remove = list(&p["removeRuleIds"])?;
                let add = list(&p["addRules"])?;
                if m == "updateDynamicRules" {
                    engine.update_dynamic_rules(id, &remove, add)?;
                    let v = engine.dynamic_rules(id);
                    self.dynamic = ids(&v);
                    save(&self.dir, "dynamic.json", &v).map_err(|e| e.to_string())?
                } else {
                    engine.update_session_rules(id, &remove, add)?;
                    self.session_ids = ids(&engine.session_rules(id))
                }
            }
            "getEnabledRulesets" => return Ok(json!(engine.enabled_rulesets(id))),
            "updateEnabledRulesets" => {
                let off = strings(&p["disableRulesetIds"])?;
                let on = strings(&p["enableRulesetIds"])?;
                if off.iter().chain(&on).any(|s| !self.declares_ruleset(s)) {
                    return Err(BAD.into());
                }
                // A disabled ruleset is dropped from memory; enabling it loads it again.
                for s in off {
                    engine.remove_static_ruleset(id, &s);
                    self.static_ids.remove(&s);
                    self.state.sets.insert(s, false);
                }
                for s in on {
                    if !self.static_ids.contains_key(&s) {
                        self.load_ruleset(engine, &s)
                    }
                    self.state.sets.insert(s, true);
                }
            }
            "getDisabledRuleIds" => {
                let s = string(&p["rulesetId"])?;
                return Ok(json!(if self.static_ids.contains_key(s) {
                    engine.disabled_static_rule_ids(id, s)
                } else {
                    self.state.disabled_rules.get(s).cloned().unwrap_or_default()
                }));
            }
            "updateStaticRules" => {
                let s = string(&p["rulesetId"])?;
                if !self.declares_ruleset(s) {
                    return Err(BAD.into());
                }
                let disable: Vec<u32> = list(&p["disableRuleIds"])?;
                let enable: Vec<u32> = list(&p["enableRuleIds"])?;
                let ids = if self.static_ids.contains_key(s) {
                    engine.disable_static_rules(id, s, &disable, &enable);
                    engine.disabled_static_rule_ids(id, s)
                } else {
                    // Not loaded: remember the overrides for when the ruleset is enabled.
                    let mut ids: std::collections::BTreeSet<u32> = self
                        .state
                        .disabled_rules
                        .get(s)
                        .into_iter()
                        .flatten()
                        .copied()
                        .chain(disable)
                        .collect();
                    for n in &enable {
                        ids.remove(n);
                    }
                    ids.into_iter().collect()
                };
                self.state.disabled_rules.insert(s.into(), ids);
            }
            "getAvailableStaticRuleCount" => {
                return Ok(json!(30000usize.saturating_sub(self.static_count())));
            }
            "isRegexSupported" => {
                let r=serde_json::from_value(json!({"id":1,"action":{"type":"block"},"condition":{"regexFilter":string(&p["regex"])?}})).map_err(|_|BAD)?;
                return Ok(
                    json!({"isSupported":Engine::new().update_session_rules(id,&[],vec![r]).is_ok()}),
                );
            }
            "getMatchedRules" => {
                return Ok(
                    json!({"rulesMatchedInfo":self.live.history.iter().filter(|v|(p["tabId"].is_null()||p["tabId"]==v["tabId"])&&v["timeStamp"].as_f64()>=p["minTimeStamp"].as_f64()).collect::<Vec<_>>()}),
                );
            }
            "setExtensionActionOptions" => {
                if let Some(b) = p["displayActionCountAsBadgeText"].as_bool() {
                    self.state.count_badge = b
                }
                let u = &p["tabUpdate"];
                if let (Some(n), Some(d)) = (u["tabId"].as_i64(), u["increment"].as_i64()) {
                    let c = self.live.counts.entry(n).or_default();
                    *c = c.saturating_add(d).max(0)
                }
                ops.ui_changed()
            }
            "testMatchOutcome" => {
                let url = Url::parse(string(&p["url"])?).map_err(|_| BAD)?;
                let initiator = p["initiator"].as_str().and_then(|s| Url::parse(s).ok());
                let r = RequestInfo {
                    url: &url,
                    method: p["method"].as_str().unwrap_or("GET"),
                    resource_type: serde_json::from_value(p["type"].clone()).map_err(|_| BAD)?,
                    initiator: initiator.as_ref(),
                    third_party: initiator
                        .as_ref()
                        .is_some_and(|u| u.host_str() != url.host_str()),
                    tab_id: p["tabId"].as_i64(),
                    allow_all: &[],
                };
                let outcome = engine.evaluate(&r);
                let rules = matched(&outcome)
                    .filter(|(ext, _)| *ext == id)
                    .map(|(_, n)| self.rule(n));
                return Ok(json!({"matchedRules":rules.into_iter().collect::<Vec<_>>()}));
            }
            _ => return Ok(Null),
        }
        self.dirty("state");
        ops.rules_changed();
        Ok(Null)
    }
}

fn ids(rules: &[dnr::Rule]) -> Vec<u32> {
    let mut ids: Vec<_> = rules.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids
}
