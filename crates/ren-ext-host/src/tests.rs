use super::*;
#[derive(Default)]
struct Browser {
    eval: Vec<(ViewId, String, Option<u64>)>,
    starts: Vec<String>,
    stops: usize,
    changes: usize,
}
impl BrowserOps for Browser {
    fn tabs(&self) -> Vec<TabInfo> {
        (1..=2)
            .map(|id| TabInfo {
                id,
                index: id - 1,
                window_id: 1,
                active: id == 1,
                pinned: id == 2,
                highlighted: id == 1,
                incognito: false,
                url: format!("https://site.test/{id}"),
                title: format!("Tab {id}"),
                fav_icon_url: String::new(),
                status: "complete".into(),
                discarded: false,
                audible: false,
                muted_info: MutedInfo::default(),
                width: 900,
                height: 600,
                last_accessed: 0.,
            })
            .collect()
    }
    fn create_tab(&mut self, _: &str, _: bool, _: bool) -> Result<TabInfo, String> {
        Ok(self.tabs()[0].clone())
    }
    fn update_tab(&mut self, _: i64, _: &TabUpdate) -> Result<TabInfo, String> {
        Ok(self.tabs()[0].clone())
    }
    fn remove_tab(&mut self, _: i64) -> Result<(), String> {
        Ok(())
    }
    fn reload_tab(&mut self, _: i64, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn duplicate_tab(&mut self, _: i64) -> Result<TabInfo, String> {
        Ok(self.tabs()[0].clone())
    }
    fn evaluate(&mut self, v: ViewId, s: String, r: Option<u64>) {
        self.eval.push((v, s, r))
    }
    fn start_background(&mut self, _: ExtKey, url: &str) {
        self.starts.push(url.into())
    }
    fn stop_background(&mut self, _: ExtKey) {
        self.stops += 1
    }
    fn open_popup(&mut self, _: ExtKey, _: &str) {}
    fn close_popup(&mut self, _: ExtKey) {}
    fn notify(&mut self, _: &str, _: &str) {}
    fn ui_changed(&mut self) {}
    fn content_scripts_changed(&mut self, _: ExtKey) {
        self.changes += 1
    }
}
const KEY: ExtKey = ExtKey(1);
const TAB: ViewId = ViewId::Tab(1);
const BG: ViewId = ViewId::Background(KEY);
struct Fixture {
    root: PathBuf,
    h: Host,
    b: Browser,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn host(root: &Path) -> Host {
    Host::new(root.join("extensions"), root.join("state"), "en_US", "1")
}
fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("ren-host-{}", secret()));
    let src = root.join("src");
    fs::create_dir_all(src.join("_locales/en")).unwrap();
    let manifest = json!({"manifest_version":3,"name":"__MSG_title__","version":"1","default_locale":"en","background":{"service_worker":"worker.js"},"action":{"default_popup":"popup.html"},"content_scripts":[{"matches":["<all_urls>"],"js":["worker.js"]}],"web_accessible_resources":[{"resources":["*.txt"],"matches":["https://site.test/*"]}],"declarative_net_request":{"rule_resources":[{"id":"ads","enabled":true,"path":"rules.json"}]},"optional_permissions":["bookmarks"]});
    fs::write(src.join("manifest.json"), manifest.to_string()).unwrap();
    for (p, s) in [
        (
            "_locales/en/messages.json",
            r#"{"title":{"message":"Test extension"}}"#,
        ),
        ("popup.html", "<head></head>"),
        ("public.txt", "Hello"),
        ("worker.js", "console.log(1)"),
        (
            "rules.json",
            r#"[{"id":2,"action":{"type":"block"},"condition":{"urlFilter":"static.test"}}]"#,
        ),
    ] {
        fs::write(src.join(p), s).unwrap()
    }
    install::install_from_path(&src, &root.join("extensions")).unwrap();
    let mut f = Fixture {
        h: host(&root),
        b: Browser::default(),
        root,
    };
    f.hello(0);
    f
}
impl Fixture {
    fn ext(&self) -> &Ext {
        &self.h.exts[&KEY]
    }
    fn call(&mut self, k: usize, name: &str, args: Value) -> Value {
        let v = [TAB, ViewId::Popup(KEY), BG, TAB][k];
        let url = if k == 0 || k == 3 {
            "https://site.test/1".into()
        } else {
            self.ext().url("popup.html")
        };
        let msg = format!(
            "{}{}",
            bridge::PROMPT_PREFIX,
            json!({"t":self.ext().tokens[k%3],"i":k.to_string(),"f":u8::from(k==3),"c":name,"a":args})
        );
        serde_json::from_str(&self.h.handle_prompt(v, &url, &msg, &mut self.b).unwrap()).unwrap()
    }
    fn hello(&mut self, k: usize) {
        let v = self.call(k, "__hello", json!(["https://site.test/frame"]));
        assert_eq!(v["ok"]["frameId"], if k == 3 { Null } else { json!(0) });
        if k == 0 {
            assert_eq!(v["ok"]["tabId"], 1)
        }
    }
    fn restart(&mut self) {
        self.h.shutdown();
        self.h = host(&self.root);
        self.hello(0)
    }
    fn last(&self) -> &str {
        &self.b.eval.last().unwrap().1
    }
}
#[test]
fn resources_and_tokens() {
    let mut f = fixture();
    let r = f.h.resources();
    let h = f.ext().host.clone();
    assert_eq!(f.h.extensions()[0].name, "Test extension");
    assert!(f.h.user_script(KEY).unwrap().contains(&f.ext().tokens[0]));
    let outside = Url::parse("https://site.test/").unwrap();
    assert_eq!(
        r.load(&h, "/popup.html", Some(&outside)).unwrap_err(),
        LoadError::Forbidden
    );
    assert_eq!(
        r.load(&h, "/public%2Etxt?x", Some(&outside)).unwrap().body,
        b"Hello"
    );
    for (path, needle) in [
        ("/popup.html", "/__ren/shim.js"),
        ("/__ren/background.html", "/__ren/background.js"),
        ("/__ren/background.js", &f.ext().tokens[2]),
    ] {
        assert!(
            String::from_utf8(r.load(&h, path, None).unwrap().body)
                .unwrap()
                .contains(needle)
        )
    }
    let tokens = f.ext().tokens.clone();
    for (v, t) in [(TAB, "invalid"), (TAB, &tokens[1]), (BG, &tokens[0])] {
        let msg = format!(
            "{}{}",
            bridge::PROMPT_PREFIX,
            json!({"t":t,"i":"other","c":"__hello","a":[],"f":0})
        );
        assert!(
            f.h.handle_prompt(v, outside.as_str(), &msg, &mut f.b)
                .is_none()
        )
    }
    f.h.set_enabled(KEY, false, &mut f.b);
    assert_eq!(
        r.load(&h, "/popup.html", None).unwrap_err(),
        LoadError::NotFound
    )
}
#[test]
fn storage() {
    let mut f = fixture();
    f.hello(3);
    assert_eq!(
        f.call(0, "storage.local.set", json!([{"x":4}])),
        json!({"ok":null})
    );
    assert_eq!(
        f.last(),
        bridge::dispatch_script(
            &f.ext().tokens[0],
            &json!({"type":"event","name":"storage.onChanged","args":[{"x":{"newValue":4}},"local"]})
        )
    );
    assert_eq!(
        f.call(3, "__poll", json!([]))["ok"][0]["name"],
        "storage.onChanged"
    );
    f.call(0, "storage.session.set", json!([{"x":1}]));
    f.h.tick(Instant::now() + Duration::from_secs(2), &mut f.b);
    f.restart();
    assert_eq!(f.call(0, "storage.local.get", json!(["x"]))["ok"]["x"], 4);
    assert_eq!(f.call(0, "storage.local.getKeys", json!([]))["ok"], json!(["x"]));
    assert_eq!(
        f.call(0, "storage.session.get", json!([null]))["ok"],
        json!({})
    )
}
#[test]
fn messaging() {
    let mut f = fixture();
    f.h.startup(&mut f.b);
    assert!(f.b.starts.is_empty());
    let id = f.call(0, "runtime.sendMessage", json!(["ping", null]))["pending"].clone();
    assert!(id.is_number());
    assert!(f.b.starts[0].ends_with("/__ren/background.html"));
    assert!(f.b.eval.is_empty());
    f.hello(2);
    f.h.background_loaded(KEY, &mut f.b);
    assert!(f.last().contains("ping"));
    f.call(2, "__reply", json!([id, "pong", true]));
    assert!(f.last().contains("pong"));
    assert!(
        f.call(2, "tabs.sendMessage", json!([2, "no", {}]))["err"]
            .as_str()
            .unwrap()
            .contains("Receiving end")
    );
    f.hello(1);
    let id = f.call(0, "runtime.sendMessage", json!([1]))["pending"].clone();
    f.call(1, "__reply", json!([id, "first", true]));
    f.call(2, "__reply", json!([id, "late", true]));
    assert!(f.last().contains("first"));
    let id = f.call(0, "runtime.sendMessage", json!([1]))["pending"].clone();
    f.call(1, "__reply", json!([id, null, false]));
    f.call(2, "__reply", json!([id, null, false]));
    assert_eq!(
        f.last(),
        bridge::dispatch_script(
            &f.ext().tokens[0],
            &json!({"type":"reply","id":id,"ok":null})
        )
    )
}
#[test]
fn ui_and_alarms() {
    let mut f = fixture();
    f.hello(1);
    let q=f.call(1,"tabs.query",json!([{"active":true,"url":["https://*.test/*"],"title":"Tab *","index":0,"pinned":false,"windowId":1}]));
    assert_eq!(q["ok"].as_array().unwrap().len(), 1);
    f.call(1, "action.setBadgeText", json!([{"text":"A"}]));
    f.call(1, "action.setBadgeText", json!([{"text":"B","tabId":1}]));
    assert_eq!(f.h.action_buttons(Some(1))[0].badge_text, "B");
    assert_eq!(f.h.action_buttons(Some(2))[0].badge_text, "A");
    f.call(1,"contextMenus.create",json!([{"id":1,"title":"Find %s","contexts":["selection"],"documentUrlPatterns":["https://site.test/*"]}]));
    let mut c = MenuContext {
        page_url: "https://site.test/".into(),
        ..Default::default()
    };
    assert!(f.h.context_menu_items(&c).is_empty());
    c.selection_text = Some("it".into());
    assert_eq!(f.h.context_menu_items(&c)[0].title, "Find it");
    f.call(1, "alarms.create", json!(["go",{"delayInMinutes":1}]));
    let flush = f.h.next_deadline().unwrap();
    f.h.tick(flush, &mut f.b);
    let deadline = f.h.next_deadline().unwrap();
    f.h.tick(deadline, &mut f.b);
    assert!(f.last().contains("alarms.onAlarm"));
    f.h.tick(deadline + IDLE, &mut f.b);
    assert_eq!(f.b.stops, 1)
}
#[test]
fn rules_and_persistence() {
    let mut f = fixture();
    f.hello(1);
    assert_eq!(f.h.extensions()[0].rule_count, 1);
    let result=f.call(1,"declarativeNetRequest.updateDynamicRules",json!([{"addRules":[{"id":7,"action":{"type":"block"},"condition":{"urlFilter":"tracker.test"}}]}]));
    assert_eq!(result, json!({"ok":null}));
    let url = Url::parse("https://tracker.test/pixel").unwrap();
    let r = RequestInfo {
        url: &url,
        method: "GET",
        resource_type: dnr::ResourceType::Image,
        initiator: None,
        third_party: true,
        tab_id: Some(1),
        allow_all: &[],
    };
    assert!(matches!(
        f.h.evaluate_request(&r),
        Outcome::Block { rule_id: 7, .. }
    ));
    f.call(
        1,
        "declarativeNetRequest.updateStaticRules",
        json!([{"rulesetId":"ads","disableRuleIds":[2]}]),
    );
    f.call(
        1,
        "permissions.request",
        json!([{"permissions":["bookmarks"]}]),
    );
    f.restart();
    f.hello(1);
    assert_eq!(f.h.extensions()[0].rule_count, 1);
    assert_eq!(
        f.call(
            1,
            "permissions.contains",
            json!([{"permissions":["bookmarks"]}])
        )["ok"],
        true
    );
    assert!(matches!(
        f.h.evaluate_request(&r),
        Outcome::Block { rule_id: 7, .. }
    ));
    f.h.set_enabled(KEY, false, &mut f.b);
    assert_eq!(f.h.evaluate_request(&r), Outcome::None)
}
#[test]
fn rulesets_load_only_when_enabled() {
    let mut f = fixture();
    f.hello(1);
    let url = Url::parse("https://static.test/ad.js").unwrap();
    let r = RequestInfo {
        url: &url,
        method: "GET",
        resource_type: dnr::ResourceType::Script,
        initiator: None,
        third_party: true,
        tab_id: Some(1),
        allow_all: &[],
    };
    let dnr = |f: &mut Fixture, m: &str, a: Value| f.call(1, &format!("declarativeNetRequest.{m}"), json!([a]));
    assert!(matches!(f.h.evaluate_request(&r), Outcome::Block { rule_id: 2, .. }));
    dnr(&mut f, "updateEnabledRulesets", json!({"disableRulesetIds":["ads"]}));
    assert_eq!(f.h.evaluate_request(&r), Outcome::None);
    assert_eq!(f.h.extensions()[0].rule_count, 0);
    assert_eq!(dnr(&mut f, "getEnabledRulesets", Null)["ok"], json!([]));
    // Overrides made while a ruleset is unloaded apply once it loads again.
    dnr(&mut f, "updateStaticRules", json!({"rulesetId":"ads","disableRuleIds":[2, 9]}));
    dnr(&mut f, "updateStaticRules", json!({"rulesetId":"ads","enableRuleIds":[9]}));
    assert_eq!(dnr(&mut f, "getDisabledRuleIds", json!({"rulesetId":"ads"}))["ok"], json!([2]));
    f.restart();
    f.hello(1);
    assert_eq!(dnr(&mut f, "getEnabledRulesets", Null)["ok"], json!([]));
    dnr(&mut f, "updateEnabledRulesets", json!({"enableRulesetIds":["ads"]}));
    assert_eq!(f.h.evaluate_request(&r), Outcome::None);
    dnr(&mut f, "updateStaticRules", json!({"rulesetId":"ads","enableRuleIds":[2]}));
    assert!(matches!(f.h.evaluate_request(&r), Outcome::Block { rule_id: 2, .. }));
    assert_eq!(dnr(&mut f, "getEnabledRulesets", Null)["ok"], json!(["ads"]));
    assert!(dnr(&mut f, "updateEnabledRulesets", json!({"enableRulesetIds":["nope"]}))["err"].is_string());
}
#[test]
fn injections_and_ports() {
    let mut f = fixture();
    f.hello(1);
    let id = f.call(
        1,
        "scripting.executeScript",
        json!([{"target":{"tabId":1},"func":"()=>42"}]),
    )["pending"]
        .as_u64()
        .unwrap();
    assert_eq!(f.b.eval.last().unwrap().2, Some(id));
    f.h.script_result(id, Ok(json!(r#"{"pendingPromise":true}"#)), &mut f.b);
    f.call(0, "__reply", json!([id, 42, true]));
    assert_eq!(
        f.last(),
        bridge::dispatch_script(
            &f.ext().tokens[1],
            &json!({"type":"reply","id":id,"ok":[{"frameId":0,"result":42}]})
        )
    );
    let port = f.call(1, "tabs.connect", json!([1, "name"]))["ok"]["portId"].clone();
    f.call(0, "port.post", json!([port, "hi"]));
    assert!(f.last().contains("hi"));
    f.h.view_reset(TAB, true, &mut f.b);
    assert!(f.last().contains("disconnect"))
}
#[test]
fn registration_and_invalid_input() {
    let mut f = fixture();
    f.hello(1);
    let result=f.call(1,"scripting.registerContentScripts",json!([[{"id":"keep","matches":["https://site.test/*"],"js":["worker.js"]},{"id":"temporary","matches":["<all_urls>"],"js":["worker.js"],"persistAcrossSessions":false}]]));
    assert_eq!(result, json!({"ok":null}));
    assert_eq!(f.b.changes, 1);
    assert!(
        f.call(
            1,
            "scripting.updateContentScripts",
            json!([[{"id":"keep","js":["../invalid.js"]}]])
        )["err"]
            .is_string()
    );
    assert!(
        f.call(
            0,
            "scripting.executeScript",
            json!([{"target":{"tabId":2},"func":"()=>1"}])
        )["err"]
            .is_string()
    );
    for (method, args) in [
        ("action.setBadgeBackgroundColor", json!([{"color":"#☀"}])),
        ("alarms.create", json!([null,{"delayInMinutes":1e300}])),
        ("storage.local.set", json!([1])),
        ("tabs.remove", json!([["wrong"]])),
    ] {
        assert!(f.call(1, method, args)["err"].is_string())
    }
    f.restart();
    f.hello(1);
    let saved = f.call(1, "scripting.getRegisteredContentScripts", json!([{}]));
    assert_eq!(saved["ok"].as_array().unwrap().len(), 1);
    assert_eq!(saved["ok"][0]["id"], "keep");
    assert_eq!(f.call(1, "other.unknown", json!([])), json!({"ok":null}));
}
#[test]
fn install_update_and_uninstall() {
    let mut f = fixture();
    let src = f.root.join("src");
    let key = f.h.install(&src, &mut f.b).unwrap();
    assert_eq!(key, KEY);
    f.hello(2);
    f.h.background_loaded(key, &mut f.b);
    assert!(f.last().contains("previousVersion"));
    let origin = f.ext().host.clone();
    let r = f.h.resources();
    f.h.set_enabled(key, false, &mut f.b);
    f.h.shutdown();
    f.h = host(&f.root);
    assert!(!f.h.extensions()[0].enabled);
    f.h.set_enabled(key, true, &mut f.b);
    f.h.uninstall(key, &mut f.b).unwrap();
    assert!(f.h.extensions().is_empty());
    assert!(!f.root.join("state").join(&origin).exists());
    assert!(r.load(&origin, "/popup.html", None).is_err());
    let key = f.h.install(&src, &mut f.b).unwrap();
    assert_ne!(key, KEY);
    assert!(f.h.resources().load(&origin, "/popup.html", None).is_ok());
}

#[test]
fn persistent_mv2_page_and_startup() {
    let mut f = fixture();
    let src = f.root.join("mv2");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("manifest.json"),json!({"name":"Legacy","manifest_version":2,"version":"1","background":{"page":"bg.htm","persistent":true}}).to_string()).unwrap();
    fs::write(src.join("bg.htm"), "<head></head>").unwrap();
    let inst = install::install_from_path(&src, &f.root.join("extensions")).unwrap();
    f.h = host(&f.root);
    let key = f.h.key_for_host(&inst.host).unwrap();
    f.h.startup(&mut f.b);
    assert_eq!(
        f.b.starts,
        vec![format!("ren-extension://{}/bg.htm", inst.host)]
    );
    let page = f.h.resources().load(&inst.host, "/bg.htm", None).unwrap();
    assert!(
        String::from_utf8(page.body)
            .unwrap()
            .contains("/__ren/background.js")
    );
    f.h.background_loaded(key, &mut f.b);
    assert!(f.last().contains("runtime.onStartup"));
    f.h.tick(Instant::now() + IDLE + IDLE, &mut f.b);
    assert_eq!(f.b.stops, 0);
}
#[test]
fn reset_during_background_startup() {
    let mut f = fixture();
    f.call(0, "runtime.sendMessage", json!(["stale"]));
    f.h.view_reset(TAB, true, &mut f.b);
    f.hello(2);
    f.h.background_loaded(KEY, &mut f.b);
    assert!(f.b.eval.is_empty());
}
