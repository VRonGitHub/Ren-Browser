use super::*;
use bridge::{BackgroundSpec, ContentScriptSource, PageContext, RunAt};
pub(super) struct Entry {
    dir: PathBuf,
    war: Vec<manifest::WebAccessibleResource>,
    page: String,
    bg: String,
    html: Option<String>,
    custom: Option<PathBuf>,
}
impl Resources {
    pub(super) fn remove(&self, h: &str) {
        self.entries
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(h);
    }
    pub(super) fn refresh(&self, e: &Ext) {
        if !e.enabled() {
            return self.remove(&e.host);
        }
        let mut custom = None;
        let spec = match &e.manifest.background {
            Some(Background::Scripts {
                scripts, module, ..
            }) => Some(BackgroundSpec::Scripts {
                scripts: scripts.clone(),
                module: *module,
            }),
            Some(Background::ServiceWorker { path, module }) => {
                Some(BackgroundSpec::ServiceWorker {
                    path: path.clone(),
                    module: *module,
                })
            }
            Some(Background::Page { page, .. }) => {
                custom = e.file(page.split(['?', '#']).next().unwrap_or_default());
                None
            }
            None => None,
        };
        let entry = Entry {
            dir: e.inst.dir.clone(),
            war: e.manifest.web_accessible_resources.clone(),
            page: bridge::page_shim(&e.cfg(1), PageContext::Page),
            bg: bridge::page_shim(&e.cfg(2), PageContext::Background),
            html: spec.map(|s| background(bridge::background_page_html(&s))),
            custom,
        };
        self.entries
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(e.host.clone(), Arc::new(entry));
    }
    pub(super) fn serve(
        &self,
        h: &str,
        path: &str,
        initiator: Option<&Url>,
    ) -> Result<Served, LoadError> {
        use LoadError::*;
        let e = self
            .entries
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(h)
            .cloned()
            .ok_or(NotFound)?;
        let path = path.split(['?', '#']).next().ok_or(NotFound)?;
        let outside = initiator.filter(|u| {
            u.scheme() != "ren-extension" || u.host_str() != Some(h) || u.port().is_some()
        });
        if path.starts_with("/__ren/") && outside.is_some() {
            return Err(Forbidden);
        }
        let generated = match path {
            "/__ren/shim.js" => Some((&e.page, "js")),
            "/__ren/background.js" => Some((&e.bg, "js")),
            "/__ren/background.html" => Some((e.html.as_ref().ok_or(NotFound)?, "html")),
            _ => None,
        };
        if let Some((s, ext)) = generated {
            return Ok(Served {
                body: s.as_bytes().to_vec(),
                mime: mime(ext).into(),
            });
        }
        let file = resolve_extension_file(&e.dir, path).ok_or(if outside.is_some() {
            Forbidden
        } else {
            NotFound
        })?;
        if let Some(u) = outside {
            let rel = file
                .strip_prefix(e.dir.canonicalize().map_err(|_| Forbidden)?)
                .map_err(|_| Forbidden)?
                .to_string_lossy()
                .replace('\\', "/");
            if !e.war.iter().any(|w| {
                w.resources
                    .iter()
                    .any(|p| glob_matches(p.trim_start_matches('/'), &rel))
                    && w.matches
                        .iter()
                        .any(|p| MatchPattern::parse(p).is_ok_and(|p| p.matches(u)))
            }) {
                return Err(Forbidden);
            }
        }
        let ext = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut body = fs::read(&file).map_err(|_| NotFound)?;
        if matches!(ext.as_str(), "htm" | "html") {
            let html = bridge::inject_shim(&String::from_utf8_lossy(&body));
            body = if Some(&file) == e.custom.as_ref() {
                background(html)
            } else {
                html
            }
            .into_bytes()
        }
        Ok(Served {
            body,
            mime: mime(&ext).into(),
        })
    }
}
fn background(s: String) -> String {
    s.replacen("/__ren/shim.js", "/__ren/background.js", 1)
}
fn mime(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml; charset=utf-8",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
impl Ext {
    pub(super) fn cfg(&self, k: usize) -> bridge::ExtensionConfig<'_> {
        bridge::ExtensionConfig {
            id: &self.id,
            host: &self.host,
            token: &self.tokens[k],
            manifest: &self.manifest.raw,
            messages: &self.messages,
            ui_locale: &self.locale,
            browser_version: &self.version,
        }
    }
    pub(super) fn files(&self, paths: &[String]) -> Result<Vec<(String, String)>, String> {
        paths
            .iter()
            .map(|p| Ok((p.clone(), self.text(p)?)))
            .collect()
    }
    pub(super) fn source(&self, v: &Value) -> Result<ContentScriptSource, String> {
        let matches = strings(&v["matches"])?;
        if matches.is_empty() || matches.iter().any(|m| MatchPattern::parse(m).is_err()) {
            return Err(BAD.into());
        }
        Ok(ContentScriptSource {
            matches,
            exclude_matches: strings(&v["excludeMatches"])?,
            include_globs: strings(&v["includeGlobs"])?,
            exclude_globs: strings(&v["excludeGlobs"])?,
            all_frames: v["allFrames"] == true,
            match_about_blank: v["matchAboutBlank"] == true || v["matchOriginAsFallback"] == true,
            main_world: v["world"] == "MAIN",
            run_at: match v["runAt"].as_str() {
                Some("document_start") => RunAt::DocumentStart,
                Some("document_end") => RunAt::DocumentEnd,
                _ => RunAt::DocumentIdle,
            },
            js: self.files(&strings(&v["js"])?)?,
            css: self.files(&strings(&v["css"])?)?,
        })
    }
    pub(super) fn bundle(&self) -> Option<String> {
        let mut scripts: Vec<_> = self
            .manifest
            .content_scripts
            .iter()
            .filter_map(|c| {
                Some(ContentScriptSource {
                    matches: c.matches.clone(),
                    exclude_matches: c.exclude_matches.clone(),
                    include_globs: c.include_globs.clone(),
                    exclude_globs: c.exclude_globs.clone(),
                    all_frames: c.all_frames,
                    match_about_blank: c.match_about_blank,
                    main_world: c.world == manifest::World::Main,
                    run_at: match c.run_at {
                        manifest::RunAt::DocumentStart => RunAt::DocumentStart,
                        manifest::RunAt::DocumentEnd => RunAt::DocumentEnd,
                        manifest::RunAt::DocumentIdle => RunAt::DocumentIdle,
                    },
                    js: self.files(&c.js).ok()?,
                    css: self.files(&c.css).ok()?,
                })
            })
            .collect();
        scripts.extend(
            self.state
                .scripts
                .iter()
                .chain(&self.live.temporary)
                .filter_map(|v| self.source(v).ok()),
        );
        (!scripts.is_empty()).then(|| bridge::content_script_bundle(&self.cfg(0), &scripts))
    }
}
