/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Generates the JavaScript that gives WebExtensions their `chrome.*` / `browser.*` APIs in Ren.
//! See `PROTOCOL.md` for the wire protocol between this JavaScript and the browser.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Marker used to distinguish bridge requests from ordinary prompt dialogs.
pub const PROMPT_PREFIX: &str = "\u{1}REN-EXT\u{1}";
const SHIM: &str = include_str!("../js/shim.js");
const CONTENT: &str = include_str!("../js/content.js");
const TAG: &str = r#"<script src="/__ren/shim.js"></script>"#;

/// Browser-provided configuration for one extension context.
#[derive(Debug, Clone)]
pub struct ExtensionConfig<'a> {
    /// Public runtime identifier.
    pub id: &'a str,
    /// Extension URL host.
    pub host: &'a str,
    /// Session secret specific to this extension and context kind.
    pub token: &'a str,
    /// Raw manifest.
    pub manifest: &'a Value,
    /// Localized messages keyed by lowercase names.
    pub messages: &'a Value,
    /// UI locale, e.g. en_US.
    pub ui_locale: &'a str,
    /// Ren version.
    pub browser_version: &'a str,
}

/// Injection phase for a content script.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum RunAt {
    /// Immediately on injection.
    DocumentStart,
    /// At DOMContentLoaded.
    DocumentEnd,
    /// After the document is ready.
    DocumentIdle,
}

/// One manifest content script entry with its files loaded in order.
#[derive(Debug, Clone, Serialize)]
pub struct ContentScriptSource {
    /// Required match patterns.
    pub matches: Vec<String>,
    /// Excluded match patterns.
    pub exclude_matches: Vec<String>,
    /// Optional glob allowlist.
    pub include_globs: Vec<String>,
    /// Glob exclusions.
    pub exclude_globs: Vec<String>,
    /// Include matching subframes.
    pub all_frames: bool,
    /// Match accessible parent URLs for blank and srcdoc frames.
    pub match_about_blank: bool,
    /// JavaScript injection phase.
    pub run_at: RunAt,
    /// Omit extension API parameters.
    pub main_world: bool,
    /// JavaScript path and source pairs.
    #[serde(skip)]
    pub js: Vec<(String, String)>,
    /// CSS path and source pairs.
    pub css: Vec<(String, String)>,
}

/// Context for a global extension shim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageContext {
    /// Popup, options or other extension document.
    Page,
    /// Background page with worker emulation.
    Background,
}

/// Scripts to load in the generated background document.
#[derive(Clone, Debug)]
pub enum BackgroundSpec {
    /// Ordered background scripts.
    Scripts {
        /// Extension-relative paths.
        scripts: Vec<String>,
        /// Load as ES modules.
        module: bool,
    },
    /// MV3 worker hosted in a document.
    ServiceWorker {
        /// Extension-relative path.
        path: String,
        /// Load as an ES module.
        module: bool,
    },
}

// Encode JSON as a JS string, then parse it to preserve own "__proto__" keys.
fn literal(value: &str) -> String {
    serde_json::to_string(value)
        .unwrap()
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}
fn data(value: &Value) -> String {
    format!("JSON.parse({})", literal(&value.to_string()))
}
fn shim(cfg: &ExtensionConfig, context: &str) -> String {
    let config = json!({
        "id":cfg.id,"host":cfg.host,"base":format!("ren-extension://{}/",cfg.host),
        "token":cfg.token,"context":context,"manifest":cfg.manifest,"messages":cfg.messages,
        "uiLocale":cfg.ui_locale,
        "platform":{"os":"win","arch":"x86-64","nacl_arch":"x86-64"},
        "browserInfo":{"name":"Ren","vendor":"Ren","version":cfg.browser_version,"buildID":"0"}
    });
    format!("{SHIM}({}, {})", data(&config), literal(PROMPT_PREFIX))
}
fn join_files(cfg: &ExtensionConfig, files: &[(String, String)]) -> String {
    let mut result = String::new();
    for (path, source) in files {
        let path = path
            .trim_start_matches('/')
            .replace(['\r', '\n', '\u{2028}', '\u{2029}'], "");
        result.push_str(source);
        result.push_str(&format!(
            "\n;\n//# sourceURL=ren-extension://{}/{path}\n",
            cfg.host
        ));
    }
    result
}

/// Build a self-filtering user script for every document and frame.
pub fn content_script_bundle(cfg: &ExtensionConfig, scripts: &[ContentScriptSource]) -> String {
    let entries = scripts.iter().map(|script| json!(script)).collect();
    // Each entry's files become the body of a real function, so no eval/Function is needed
    // at runtime (pages with a strict CSP forbid those). The extension's code is trusted to
    // be syntactically valid JavaScript, as it would be in any browser.
    let fns: Vec<String> = scripts
        .iter()
        .map(|script| {
            if script.js.is_empty() {
                "null".to_owned()
            } else if script.main_world {
                format!("function(){{\n{}\n}}", join_files(cfg, &script.js))
            } else {
                format!("function(chrome,browser){{\n{}\n}}", join_files(cfg, &script.js))
            }
        })
        .collect();
    let name = cfg.manifest["name"].as_str().unwrap_or(cfg.id);
    format!(
        ";{CONTENT}({}, {}, () => {}, [{}]);",
        data(&Value::Array(entries)),
        literal(name),
        shim(cfg, "content"),
        fns.join(",\n")
    )
}

/// Generate the extension document's global API and optional worker stubs.
pub fn page_shim(cfg: &ExtensionConfig, context: PageContext) -> String {
    let kind = match context {
        PageContext::Page => "page",
        PageContext::Background => "background",
    };
    format!(";void {};", shim(cfg, kind))
}

/// Generate the background page, loading the shim before any extension scripts.
pub fn background_page_html(spec: &BackgroundSpec) -> String {
    let (paths, module) = match spec {
        BackgroundSpec::Scripts { scripts, module } => (scripts.as_slice(), *module),
        BackgroundSpec::ServiceWorker { path, module } => (std::slice::from_ref(path), *module),
    };
    let mut html = format!("<!doctype html><html><head>{TAG}<meta charset=\"utf-8\">");
    let kind = if module { " type=\"module\"" } else { "" };
    for path in paths {
        let path = path
            .replace('\\', "/")
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\n', "%0A")
            .replace('\r', "%0D");
        html.push_str(&format!(
            "<script{kind} src=\"/{}\"></script>",
            path.trim_start_matches('/')
        ));
    }
    html.push_str("</head><body></body></html>");
    html
}

/// Insert the shim before extension scripts, preferring an explicit head.
pub fn inject_shim(html: &str) -> String {
    let mut pos = 0;
    let mut fallback = 0;
    let html_bytes = html.as_bytes();
    while let Some(offset) = html[pos..].find('<') {
        let start = pos + offset;
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else { break };
            pos = start + end + 3;
            continue;
        }
        let name = rest[1..]
            .split([' ', '\t', '\n', '\r', '\x0c', '/', '>'])
            .next()
            .unwrap();
        let mut quote = None;
        let mut end = start + 1;
        while end < html.len() {
            let b = html_bytes[end];
            end += 1;
            match quote {
                Some(q) if q == b => quote = None,
                None if b == b'\'' || b == b'"' => quote = Some(b),
                None if b == b'>' => break,
                _ => {}
            }
        }
        if html_bytes[end - 1] != b'>' {
            break;
        }
        pos = end;
        if name.eq_ignore_ascii_case("head") {
            fallback = end;
            break;
        }
        if name.eq_ignore_ascii_case("html")
            || (name.eq_ignore_ascii_case("!doctype")
                && html[..start]
                    .trim_start_matches('\u{feff}')
                    .trim()
                    .is_empty())
        {
            fallback = end;
        } else if !name.starts_with('!') {
            break;
        }
    }
    let mut result = html.to_owned();
    result.insert_str(fallback, TAG);
    result
}

/// Deliver one browser event through the token-specific hook.
pub fn dispatch_script(token: &str, event: &Value) -> String {
    format!(
        r#"(function(){{var h=globalThis[{}];if(typeof h==="function")h({});}})()"#,
        literal(&format!("__ren_{token}")),
        data(event)
    )
}

/// Evaluate an injection, returning serialized completion or relaying asynchronous settlement.
pub fn execute_script_code(
    cfg: &ExtensionConfig,
    reply_id: u64,
    files: &[(String, String)],
    func: Option<(&str, &Value)>,
    code: Option<&str>,
    main_world: bool,
) -> String {
    // `func` injections are inlined and called directly: no runtime compilation, so a strict
    // page CSP can't block them. Files and `code` want the completion value of the script,
    // which only eval provides; when the page's CSP forbids eval (EvalError, thrown before
    // anything runs) the inlined copy runs instead and the result is null.
    let (source, inlined) = if let Some((func, args)) = func {
        (None, format!("return ({func}\n)(...{});", data(args)))
    } else if let Some(code) = code {
        (Some(code.to_owned()), format!("{code}\n;return undefined;"))
    } else {
        let joined = join_files(cfg, files);
        (Some(joined.clone()), format!("{joined}\n;return undefined;"))
    };
    let params = if main_world { "" } else { "chrome,browser" };
    let args = if main_world {
        ""
    } else {
        ",bridge.chrome,bridge.chrome"
    };
    let init = if main_world {
        format!(
            "{SHIM}({}, {}, true)",
            data(&json!({"token":cfg.token,"manifest":{},"id":cfg.id})),
            literal(PROMPT_PREFIX)
        )
    } else {
        shim(cfg, "content")
    };
    let evaluated = match &source {
        Some(source) => format!(
            "try {{ return (function({params}){{ return eval({}); }}).call(window{args}); }} \
             catch (e) {{ if (!(e instanceof EvalError)) throw e; }}",
            literal(source)
        ),
        None => String::new(),
    };
    format!(
        r#"(function(){{
        const stringify = JSON.stringify, P = Promise;
        const error = e => String(e?.message ?? e);
        try {{
            const bridge = {init};
            const value = (function() {{
                {evaluated}
                return (function({params}){{
{inlined}
                }}).call(window{args});
            }})();
            if (typeof value?.then === "function") {{
                P.resolve(value).then(v => bridge.reply({reply_id}, v),
                    e => bridge.reply({reply_id}, {{__renError:error(e)}}));
                return stringify({{pendingPromise:true}});
            }}
            return stringify({{ok:value === undefined ? null : value}});
        }} catch(e) {{ return stringify({{err:error(e)}}); }}
    }})()"#
    )
}

/// Validated bridge request.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// Context authentication token.
    pub token: String,
    /// Per-instance identifier.
    pub iid: String,
    /// True for frame flag zero.
    pub top_frame: bool,
    /// Fully qualified API or internal call name.
    pub name: String,
    /// Positional arguments.
    pub args: Vec<Value>,
}

/// Decode a bridge prompt, rejecting unrelated or malformed messages.
pub fn parse_call(prompt_message: &str) -> Option<Call> {
    #[derive(Deserialize)]
    struct Wire {
        t: String,
        i: String,
        f: u8,
        c: String,
        a: Vec<Value>,
    }
    let w: Wire = serde_json::from_str(prompt_message.strip_prefix(PROMPT_PREFIX)?).ok()?;
    (w.f <= 1).then_some(Call {
        token: w.t,
        iid: w.i,
        top_frame: w.f == 0,
        name: w.c,
        args: w.a,
    })
}
/// Encode an immediate success.
pub fn ok_reply(value: &Value) -> String {
    json!({"ok":value}).to_string()
}
/// Encode an immediate error.
pub fn err_reply(message: &str) -> String {
    json!({"err":message}).to_string()
}
/// Tell the caller to await a later reply event.
pub fn pending_reply(id: u64) -> String {
    json!({"pending":id}).to_string()
}
