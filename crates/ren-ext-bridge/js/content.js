/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// `fns[i]` is entry i's code as a real function (or null), inlined by the Rust generator so
// that nothing is compiled at runtime: pages whose CSP forbids 'unsafe-eval' still work.
(function (entries, name, init, fns) {
    entries.forEach((entry, i) => { entry.fn = fns[i]; });
    if (location.protocol === "ren-extension:" || location.href.startsWith("ren-extension:")) return;
    const top = window.top === window;
    function glob(pattern, text, question = false) {
        let i = 0, j = 0, star = -1, retry = 0;
        while (j < text.length) {
            if (pattern[i] === "*") { star = i++; retry = j; }
            else if (pattern[i] === text[j] || (question && pattern[i] === "?")) { i++; j++; }
            else if (star >= 0) { i = star + 1; j = ++retry; }
            else return false;
        }
        while (pattern[i] === "*") i++;
        return i === pattern.length;
    }
    function matches(pattern, url) {
        if (pattern === "<all_urls>") return /^(https?|wss?|ftp|file|data):$/.test(url.protocol);
        const parts = /^([^:]+):\/\/([^/]*)(\/.*)$/.exec(pattern);
        if (!parts) return false;
        const scheme = parts[1].toLowerCase(), host = parts[2].toLowerCase();
        if (scheme === "*" ? !/^(https?|wss?):$/.test(url.protocol) : scheme + ":" !== url.protocol) return false;
        const domain = url.hostname.toLowerCase();
        if (host !== "*" && host !== domain &&
            !(host.startsWith("*.") && (domain === host.slice(2) || domain.endsWith(host.slice(1))))) return false;
        return glob(parts[3], url.pathname + url.search);
    }
    const selected = entries.filter(e => {
        if (!top && !e.all_frames) return false;
        let href = location.href;
        if (!top && e.match_about_blank && /^about:(blank|srcdoc)([?#]|$)/.test(href)) {
            try { href = window.parent.location.href; } catch { return false; }
        }
        const url = new URL(href);
        url.hash = "";
        const pattern = p => matches(p, url), filter = p => glob(p, url.href, true);
        return e.matches.some(pattern) && !e.exclude_matches.some(pattern) &&
            (!e.include_globs.length || e.include_globs.some(filter)) && !e.exclude_globs.some(filter);
    });
    if (!selected.length) return;
    const { chrome } = init(), later = window.setTimeout.bind(window);
    const report = err => console.error(name, err);
    function styles() {
        for (const entry of selected) for (const [, css] of entry.css) {
            try {
                const style = document.createElement("style");
                style.textContent = css;
                document.documentElement.appendChild(style);
            } catch (err) { report(err); }
        }
    }
    if (selected.some(e => e.css.length)) {
        if (document.documentElement) styles();
        else {
            const observer = new MutationObserver(() => {
                if (document.documentElement) { observer.disconnect(); styles(); }
            });
            observer.observe(document, { childList: true });
        }
    }
    function run(phase) {
        for (const entry of selected) {
            if (entry.run_at !== phase || typeof entry.fn !== "function") continue;
            try {
                if (entry.main_world) entry.fn.call(window);
                else entry.fn.call(window, chrome, chrome);
            } catch (err) { report(err); }
        }
    }
    function ready() {
        run("DocumentEnd");
        if (document.readyState === "complete") run("DocumentIdle");
        else later(() => run("DocumentIdle"), 0);
    }
    run("DocumentStart");
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", ready, { once: true });
    else ready();
})
