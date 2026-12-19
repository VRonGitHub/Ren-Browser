/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use ren_ext_bridge::*;
use serde_json::json;
use std::{fs, process::Command};

#[test]
fn wire() {
    let msg = r#"{"t":"secret","i":"iid","f":0,"c":"__hello","a":["url"]}"#;
    assert!(parse_call(msg).is_none());
    let msg = format!("{PROMPT_PREFIX}{msg}");
    let call = parse_call(&msg).unwrap();
    assert!(call.top_frame);
    assert_eq!(call.args, vec![json!("url")]);
    assert!(!parse_call(&msg.replace(":0", ":1")).unwrap().top_frame);
    assert!(parse_call(&msg.replace(":0", ":2")).is_none());
    assert!(parse_call(PROMPT_PREFIX).is_none());
    assert_eq!(ok_reply(&json!(null)), r#"{"ok":null}"#);
    assert_eq!(err_reply("bad"), r#"{"err":"bad"}"#);
    assert_eq!(pending_reply(3), r#"{"pending":3}"#);
}

#[test]
fn html() {
    for (prefix, suffix) in [
        (
            "<!DOCTYPE html><HTML><HeAd data-a='>'>",
            "<script></script>",
        ),
        ("<html lang=en>", "<body>"),
        (" \n<!doctype HTML>", "<p>"),
        ("", "<header>"),
        ("<!--<head>--><head>", "hi"),
        ("", "<script>let x='<head>'</script>"),
    ] {
        assert_eq!(
            inject_shim(&format!("{prefix}{suffix}")),
            format!("{prefix}<script src=\"/__ren/shim.js\"></script>{suffix}")
        );
    }
    let html = background_page_html(&BackgroundSpec::Scripts {
        scripts: vec!["/a.js".into(), "b\"><script>.js".into()],
        module: true,
    });
    assert!(html.contains(r#"<script src="/__ren/shim.js"></script>"#));
    assert!(html.contains(r#"<script type="module" src="/a.js"></script><script type="module" src="/b&quot;&gt;&lt;script&gt;.js">"#));
    let worker = background_page_html(&BackgroundSpec::ServiceWorker {
        path: "worker.js".into(),
        module: false,
    });
    assert!(worker.contains(r#"<script src="/worker.js"></script>"#));
}

#[test]
fn generated_programs() {
    let dangerous = "</script>\u{2028}\u{2029}";
    let cfg = ExtensionConfig {
        id: "example",
        host: "0123456789abcdef0123456789abcdef",
        token: "secret",
        manifest: &json!({"name":dangerous}),
        messages: &json!({"hello":{"message":"Hi $USER$ $2 $$", "placeholders":{"user":{"content":"$1"}}}}),
        ui_locale: "en_US",
        browser_version: "0.1.0",
    };
    let entry = |phase, source: &str| ContentScriptSource {
        matches: vec!["*://*.example.com/a*?x=*".into()],
        exclude_matches: vec!["https://private.example.com/*".into()],
        include_globs: vec!["*/a?*".into()],
        exclude_globs: vec!["*deny*".into()],
        all_frames: true,
        match_about_blank: true,
        run_at: phase,
        main_world: false,
        js: vec![("main.js".into(), source.into())],
        css: vec![],
    };
    use RunAt::*;
    let mut start = entry(
        DocumentStart,
        "window.api=chrome; window.same=browser===chrome; order.push(shared)",
    );
    start.js.insert(
        0,
        (
            "first.js".into(),
            format!("const shared='start'; window.payload=\x60{dangerous}\x60"),
        ),
    );
    let mut end = entry(DocumentEnd, "order.push('end')");
    end.all_frames = false;
    let mut idle = entry(DocumentIdle, "order.push(typeof chrome)");
    idle.main_world = true;
    idle.css.push(("test.css".into(), "body{}".into()));
    let mut all = entry(DocumentStart, "window.all=true");
    all.matches = vec!["<all_urls>".into()];
    all.include_globs.clear();
    let files = vec![
        ("1.js".into(), "let n=3".into()),
        ("2.js".into(), "n+4".into()),
    ];
    let programs = [
        ("page", page_shim(&cfg, PageContext::Page)),
        ("background", page_shim(&cfg, PageContext::Background)),
        (
            "content",
            content_script_bundle(
                &cfg,
                &[
                    idle,
                    entry(DocumentStart, "throw Error('test')"),
                    end,
                    start,
                ],
            ),
        ),
        ("all", content_script_bundle(&cfg, &[all])),
        (
            "dispatch",
            dispatch_script(cfg.token, &json!({"type":"reply","id":7,"ok":dangerous})),
        ),
        (
            "files",
            execute_script_code(&cfg, 6, &files, None, None, false),
        ),
        (
            "func",
            execute_script_code(
                &cfg,
                8,
                &[],
                Some(("async x=>chrome.runtime.id+x", &json!([5]))),
                None,
                false,
            ),
        ),
        (
            "main",
            execute_script_code(&cfg, 9, &[], None, Some("typeof chrome"), true),
        ),
        (
            "reject",
            execute_script_code(
                &cfg,
                10,
                &[],
                None,
                Some("Promise.reject(Error('no'))"),
                false,
            ),
        ),
        (
            "throw",
            execute_script_code(&cfg, 11, &[], None, Some("throw Error('fail')"), false),
        ),
    ];
    let dir = std::env::temp_dir().join(format!("ren-ext-bridge-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // Extension code is inlined verbatim as real functions (so a strict page CSP can't block
    // it), and its own text may contain anything. Everything the generator embeds as data
    // (config, manifest, messages, events) must still be escaped.
    let inlined_source = format!("window.payload=\x60{dangerous}\x60");
    for (name, script) in programs {
        let checked = script.replace(&inlined_source, "");
        assert!(
            !checked.contains("</script>") && !checked.contains(['\u{2028}', '\u{2029}']),
            "{name}"
        );
        assert!(
            name != "content" || !script.contains("Function("),
            "content bundles must not compile code at runtime"
        );
        fs::write(dir.join(format!("{name}.js")), script).unwrap();
    }
    let result = Command::new("node")
        .arg("tests/js/bridge.cjs")
        .arg(&dir)
        .status();
    fs::remove_dir_all(dir).unwrap();
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("Skipping bridge JS tests: node unavailable")
        }
        status => assert!(status.unwrap().success()),
    }
}
