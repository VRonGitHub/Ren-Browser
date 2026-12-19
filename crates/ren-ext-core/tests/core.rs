/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use ren_ext_core::{dnr::*, i18n::Messages, install::*, manifest::*, patterns::*};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Write},
    time::Instant,
};
use url::Url;
fn req(url: &Url) -> RequestInfo<'_> {
    RequestInfo {
        url,
        method: "get",
        resource_type: ResourceType::Script,
        initiator: None,
        third_party: true,
        tab_id: Some(1),
        allow_all: &[],
    }
}
fn rule(id: u32, kind: &str, condition: Value) -> Rule {
    serde_json::from_value(json!({"id":id,"action":{"type":kind},"condition":condition})).unwrap()
}
fn engine(rules: Vec<Rule>) -> Engine {
    let mut e = Engine::new();
    assert!(e.set_static_ruleset("x", "s", rules, true).is_empty());
    e
}
#[test]
#[ignore = "release timing"]
fn bench_100k() {
    let rules = (1..=100_000)
        .map(|id| {
            let mut c = RuleCondition {
                resource_types: Some(vec![ResourceType::Script, ResourceType::Image]),
                ..Default::default()
            };
            match id % 100 {
                0 => c.regex_filter = Some(format!("tracker{id}/[0-9]+")),
                1..=15 => c.url_filter = Some(format!("/ads/banner-{id}.js")),
                _ => c.url_filter = Some(format!("||ad{id}.example.org^")),
            }
            Rule {
                id,
                priority: None,
                condition: c,
                action: RuleAction {
                    r#type: ActionType::Block,
                    redirect: None,
                    request_headers: None,
                    response_headers: None,
                },
            }
        })
        .collect();
    let t = Instant::now();
    let e = engine(rules);
    let index = t.elapsed();
    assert_eq!(e.rule_count(), 100000);
    let mut times = Vec::new();
    let mut hits = 0;
    for i in 0..50000 {
        let n = (i * 7919) % 100000;
        let url = Url::parse(&match (i / 100) % 5 {
            0 => format!("https://sub.ad{n}.example.org/images/hero.png"),
            1 => format!("https://cdn.example.com/ads/banner-{n}.js"),
            2 => format!("https://cdn.example.com/tracker{n}/1234"),
            _ => format!("https://news.example.net/static/js/app.{n}.js?ref=home&v=1234"),
        })
        .unwrap();
        let now = Instant::now();
        let r = e.evaluate(&req(&url));
        times.push(now.elapsed().as_nanos() as u64);
        hits += u32::from(matches!(r, Outcome::Block { .. }))
    }
    times.sort_unstable();
    println!(
        "index {index:?}, hits {hits}, mean {} ns, p99 {} ns",
        times.iter().sum::<u64>() / times.len() as u64,
        times[times.len() * 99 / 100]
    );
    assert!(hits > 5000);
}

#[test]
fn anchors_and_separators() {
    for (filter, url, case, want) in [
        ("||example.org^", "https://a.example.org:88/", false, true),
        ("||example.org^", "https://fakeexample.org/", false, false),
        ("||example.org^", "https://example.org.evil/", false, false),
        (
            "||example.org^",
            "https://evil/a.example.org/",
            false,
            false,
        ),
        ("|https://EXAMPLE.*x|", "https://example.org/x", false, true),
        ("|https://EXAMPLE.*x|", "https://example.org/x", true, false),
        ("|http://", "https://x/http://", false, false),
        ("abc^", "https://x/abc%20", false, false),
        ("abc^", "https://x/abc-", false, false),
        ("abc^", "https://x/abc", false, true),
        ("abc^", "https://x/abc?q", false, true),
        ("abc|", "https://x/abcd", false, false),
    ] {
        let e = engine(vec![rule(
            1,
            "block",
            json!({"urlFilter":filter,"isUrlFilterCaseSensitive":case}),
        )]);
        assert_eq!(
            matches!(
                e.evaluate(&req(&Url::parse(url).unwrap())),
                Outcome::Block { .. }
            ),
            want,
            "{filter} {url}"
        )
    }
}
#[test]
fn priority_and_frames() {
    let url = Url::parse("http://a.example.com").unwrap();
    let mut q = req(&url);
    let mut e = engine(vec![
        rule(1, "block", json!({})),
        rule(2, "allow", json!({})),
        rule(
            3,
            "allowAllRequests",
            json!({"resourceTypes":["main_frame","sub_frame"]}),
        ),
    ]);
    assert!(matches!(e.evaluate(&q), Outcome::Allow { rule_id: 2, .. }));
    q.resource_type = ResourceType::MainFrame;
    assert!(matches!(
        e.evaluate(&q),
        Outcome::AllowAllRequests { priority: 1, .. }
    ));
    q.resource_type = ResourceType::Script;
    let floor = [("x".into(), 1)];
    q.allow_all = &floor;
    assert_eq!(e.evaluate(&q), Outcome::None);
    let mut r = rule(4, "block", json!({}));
    r.priority = Some(2);
    e.update_session_rules("x", &[], vec![r]).unwrap();
    assert!(matches!(e.evaluate(&q), Outcome::Block { .. }));
    e.set_extension_enabled("x", false);
    assert_eq!(e.rule_count(), 0);
    e.set_extension_enabled("x", true);
    e.disable_static_rules("x", "s", &[1, 2], &[]);
    assert_eq!(e.rule_count(), 2);
    e.set_ruleset_enabled("x", "s", false);
    assert_eq!(e.rule_count(), 1);
}
#[test]
fn atomic_and_cross_extension() {
    let url = Url::parse("http://example.com").unwrap();
    let q = req(&url);
    let mut e = engine(vec![rule(1, "allow", json!({}))]);
    let up = rule(1, "upgradeScheme", json!({}));
    e.update_dynamic_rules("y", &[], vec![up.clone()]).unwrap();
    assert!(e.update_dynamic_rules("y", &[], vec![up]).is_err());
    assert!(
        e.update_dynamic_rules(
            "y",
            &[1],
            vec![rule(2, "block", json!({"regexFilter":"(?=foo)"}))]
        )
        .is_err()
    );
    assert!(matches!(e.evaluate(&q), Outcome::UpgradeScheme { .. }));
    e.update_dynamic_rules("z", &[], vec![rule(5, "block", json!({}))])
        .unwrap();
    assert!(matches!(e.evaluate(&q), Outcome::Block { rule_id: 5, .. }));
    e.remove_extension("z");
    assert_eq!(e.dynamic_rules("y")[0].id, 1);
}
#[test]
fn domains_methods_and_tabs() {
    let e = engine(vec![rule(
        1,
        "block",
        json!({"requestDomains":["example.org"],"excludedRequestDomains":["bad.example.org"],"initiatorDomains":["site.org"],"domainType":"thirdParty","tabIds":[1],"requestMethods":["get"]}),
    )]);
    let url = Url::parse("https://a.example.org").unwrap();
    let mut q = req(&url);
    assert_eq!(e.evaluate(&q), Outcome::None);
    let init = Url::parse("https://sub.site.org").unwrap();
    q.initiator = Some(&init);
    assert!(matches!(e.evaluate(&q), Outcome::Block { .. }));
    q.tab_id = Some(2);
    assert_eq!(e.evaluate(&q), Outcome::None);
    q.tab_id = Some(1);
    let bad = Url::parse("https://bad.example.org").unwrap();
    q.url = &bad;
    assert_eq!(e.evaluate(&q), Outcome::None)
}
#[test]
fn redirects() {
    let url = Url::parse("https://x.com/a123?r=0").unwrap();
    for (condition, redirect, want) in [
        (
            json!({"regexFilter":"^https://x[.]com/a([0-9]+)"}),
            json!({"regexSubstitution":r"https://b.org/\1"}),
            "https://b.org/123?r=0",
        ),
        (
            json!({}),
            json!({"transform":{"host":"b.org","queryTransform":{"removeParams":["r"],"addOrReplaceParams":[{"key":"id","value":"1"}]}}}),
            "https://b.org/a123?id=1",
        ),
    ] {
        let v =
            json!({"id":1,"action":{"type":"redirect","redirect":redirect},"condition":condition});
        let (rules, errors) = Engine::parse_rules(&json!([v,{"id":2}]).to_string());
        assert_eq!(errors.len(), 1);
        assert_eq!(serde_json::to_value(&rules[0]).unwrap(), v);
        assert_eq!(
            engine(rules).evaluate(&req(&url)),
            Outcome::Redirect {
                ext: "x".into(),
                rule_id: 1,
                target: RedirectTarget::Url(want.into())
            }
        )
    }
}
#[test]
fn patterns() {
    let m = MatchPattern::parse("*://*.example.com:80/p*?x=*").unwrap();
    assert!(m.matches_str("https://example.com:42/path?x=1#ignore"));
    assert!(!m.matches_str("https://example.com/pathax=1"));
    assert!(glob_matches("*?z", "éz"));
    assert!(!glob_matches("?z", "abz"));
    assert!(
        MatchPattern::parse("file:///*")
            .unwrap()
            .matches_str("file:///a")
    );
    assert!(MatchPattern::parse("http://bad*host/*").is_err())
}
#[test]
fn mv2() {
    let m=parse_manifest(r#"/* hi */{"manifest_version":2,"name":"//","version":"1", //hi
"permissions":["tabs","https://x/*"],"browser_action":{"default_icon":"a.png"},"background":{"scripts":["a.js"],"page":"p"},"content_scripts":[{"matches":["<all_urls>"],"js":true}],"options_page":"p","web_accessible_resources":["p"]}"#).unwrap();
    assert_eq!(m.permissions, ["tabs"]);
    assert_eq!(m.host_permissions, ["https://x/*"]);
    assert_eq!(m.best_icon(24), Some("a.png"));
    assert!(m.options_open_in_tab);
    assert_eq!(m.content_scripts[0].run_at, RunAt::DocumentIdle);
    assert!(matches!(
        m.background,
        Some(Background::Scripts {
            persistent: true,
            ..
        })
    ))
}
fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, body) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap()
    }
    zip.finish().unwrap().into_inner()
}
#[test]
fn install_and_localize() {
    let root = std::env::temp_dir().join(format!(
        "ren-ext-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let files = [
        (
            "wrap/manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_app__","version":"1","default_locale":"de","action":{"default_title":"__msg_APP__"}}"#,
        ),
        (
            "wrap/_locales/de/messages.json",
            r#"{"APP":{"message":"Test App"}}"#,
        ),
        (
            "wrap/_locales/fr/messages.json",
            "\u{feff}/*hi*/{\"hi\":{\"message\":\"$WHO$ $$ $2\",\"placeholders\":{\"who\":{\"content\":\"$1\"}}}}",
        ),
        ("wrap/a b.js", ""),
    ];
    let mut bytes = b"Cr24\x03\0\0\0\0\0\0\0".to_vec();
    bytes.extend(archive(&files));
    let a = install_from_bytes(&bytes, "x.crx", &root).unwrap();
    assert_eq!(a.id, "test-app@ren.local");
    assert_eq!(a.manifest.raw["action"]["default_title"], "Test App");
    let m = Messages::load(&a.dir, Some("de"), "fr_CA");
    assert_eq!(m.locale(), "fr");
    assert_eq!(m.get("HI", &["A".into(), "B".into()]).unwrap(), "A $ B");
    assert!(resolve_extension_file(&a.dir, "/a%20b.js").is_some());
    assert!(resolve_extension_file(&a.dir, "/%2e%2e/manifest.json").is_none());
    for bad in ["../a", "a\\b", "C:/x", "/abs"] {
        assert!(install_from_bytes(&archive(&[files[0], (bad, "x")]), "x.zip", &root).is_err())
    }
    assert_eq!(load_installed(&root).pop().unwrap().unwrap().id, a.id);
    install_from_bytes(&archive(&files[..2]), "x.zip", &root).unwrap();
    assert!(!a.dir.join("a b.js").exists());
    uninstall(&root, &a.host).unwrap();
    fs::remove_dir(root).unwrap()
}

#[test]
fn indexed_domain_conditions() {
    let e = engine(vec![
        rule(1, "block", json!({"requestDomains": []})),
        rule(
            2,
            "block",
            json!({
                "requestDomains": ["EXAMPLE.org", "other.org", "x".repeat(300)],
                "excludedRequestDomains": ["safe.example.org"],
                "initiatorDomains": ["SOURCE.org"],
                "domains": ["ignored.org"],
                "excludedInitiatorDomains": ["private.source.org"]
            }),
        ),
        rule(
            3,
            "block",
            json!({"requestDomains": ["example.org"], "domains": ["source.org"],
            "excludedDomains": ["private.source.org"], "excludedRequestDomains": ["safe.example.org"]}),
        ),
    ]);
    let check = |host: &str, source: Option<&str>| {
        let url = Url::parse(&format!("https://{host}/")).unwrap();
        let initiator = source.map(|s| Url::parse(&format!("https://{s}/")).unwrap());
        let mut q = req(&url);
        q.initiator = initiator.as_ref();
        e.evaluate(&q)
    };
    assert!(matches!(
        check("cdn.example.org", Some("a.source.org")),
        Outcome::Block { rule_id: 2, .. }
    ));
    assert_eq!(
        check("cdn.safe.example.org", Some("source.org")),
        Outcome::None
    );
    assert_eq!(
        check("example.org", Some("a.private.source.org")),
        Outcome::None
    );
    assert_eq!(check("notexample.org", Some("source.org")), Outcome::None);
    assert_eq!(check("other.org", Some("ignored.org")), Outcome::None);
    assert_eq!(check("example.org", None), Outcome::None);
}
