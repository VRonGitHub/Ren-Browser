/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

(function bridge(cfg, prefix, replyOnly) {
    "use strict";
    const prompt = window.prompt.bind(window), { stringify, parse } = JSON;
    const P = Promise, later = window.setTimeout.bind(window);
    const define = Object.defineProperty, slice = Function.call.bind(Array.prototype.slice);
    const frame = window.top === window ? 0 : 1;
    const iid = globalThis.crypto?.getRandomValues
        ? Array.from(crypto.getRandomValues(new Uint8Array(8)), n => n.toString(16).padStart(2, "0")).join("")
        : Math.random().toString(16).slice(2);
    const pending = new Map(), ports = new Map(), events = new Map();
    const unavailable = "Extension API unavailable in this frame";
    const errorText = e => String(e?.message ?? e);
    const report = e => console.error(cfg.manifest.name || cfg.id, e);
    const warn = e => console.warn("Unchecked runtime.lastError: " + errorText(e));
    function wire(c, a) {
        // Like Chrome's messaging: undefined arguments become null, undefined properties vanish.
        const request = stringify({ t: cfg.token, i: iid, f: frame, c, a });
        let r;
        try { r = parse(prompt(prefix + request)); } catch {}
        if (r && typeof r === "object" && ("ok" in r || "err" in r || Number.isInteger(r.pending))) return r;
        return { err: unavailable };
    }
    function sync(name, args) {
        const r = wire(name, args);
        if ("err" in r) throw new Error(r.err);
        return r.ok;
    }
    // MAIN-world execution only needs transport for asynchronous completions.
    if (replyOnly) return { reply };
    // Register eagerly, once per instance, before any extension code runs.
    const hello = wire("__hello", [location.href]).ok;
    function settle(r, pair) {
        if ("err" in r) pair.reject(new Error(r.err));
        else pair.resolve(r.ok);
    }
    let polling = false;
    function poll(delay) {
        polling = true;
        later(() => {
            try {
                for (const event of sync("__poll", [])) if (event.type === "reply") dispatch(event);
            } catch (e) {
                for (const pair of pending.values()) pair.reject(e);
                pending.clear();
            }
            if (pending.size) poll(Math.min(100, delay * 2));
            else polling = false;
        }, delay);
    }
    function request(name, args) {
        return new P((resolve, reject) => {
            const r = wire(name, args), pair = { resolve, reject };
            if ("pending" in r) {
                pending.set(r.pending, pair);
                if (frame && !polling) poll(15);
            } else settle(r, pair);
        });
    }
    let lastError, checked;
    function finish(promise, cb) {
        if (!cb) return promise;
        promise.then(cb, e => {
            lastError = { message: errorText(e) };
            checked = false;
            try { cb(); } finally {
                const unchecked = !checked;
                lastError = undefined;
                if (unchecked) warn(e);
            }
        }).catch(report);
    }
    const callback = a => typeof a.at(-1) === "function" ? a.pop() : undefined;
    function method(name, normalize = a => a, transform) {
        return function () {
            const a = slice(arguments), cb = callback(a);
            let p;
            try { p = request(name, normalize(a)); } catch (e) { p = P.reject(e); }
            return finish(transform ? p.then(transform) : p, cb);
        };
    }
    const local = fn => (...a) => {
        const cb = callback(a);
        return finish(P.resolve().then(() => fn(...a)), cb);
    };
    function makeEvent(name) {
        const listeners = new Set();
        if (name) events.set(name, listeners);
        return {
            addListener: fn => { listeners.add(fn); },
            removeListener: fn => { listeners.delete(fn); },
            hasListener: fn => listeners.has(fn),
            hasListeners: () => listeners.size > 0,
            ...(!name && { fire: (...a) => emit(listeners, a) })
        };
    }
    function emit(set, args) {
        for (const fn of [...(set || [])]) {
            try { fn(...args); } catch (e) { report(e); }
        }
    }
    const content = cfg.context === "content";
    function namespace(name, methods = "", data = {}) {
        for (const key of methods.split(" ").filter(Boolean)) {
            data[key] = key.startsWith("on") ? makeEvent(name + "." + key) : method(name + "." + key);
        }
        if (content) return data;
        return new Proxy(data, {
            get(obj, key) {
                if (typeof key !== "string" || key in obj || key === "then") return obj[key];
                const path = name + "." + key;
                return obj[key] = /^on[A-Z]/.test(key) ? makeEvent(path) : method(path);
            }
        });
    }
    function port(id, name, sender) {
        const p = {
            name, sender, onMessage: makeEvent(), onDisconnect: makeEvent(),
            postMessage(message) {
                if (!ports.has(id)) throw new Error("Attempting to use a disconnected port object");
                sync("port.post", [id, message]);
            },
            disconnect() {
                if (ports.delete(id)) sync("port.disconnect", [id]);
            }
        };
        ports.set(id, p);
        return p;
    }
    function connect(name, args, label) {
        return port(sync(name, args).portId, label);
    }
    function messageResult(v) {
        if (typeof v?.__renError === "string") throw new Error(v.__renError);
        return v;
    }
    function messageArgs(a) {
        const options = a[1];
        const internal = a.length < 2 || (a.length === 2 && (options == null ||
            (typeof options === "object" && !Array.isArray(options) &&
             Object.keys(options).every(k => k === "includeTlsChannelId"))));
        return internal ? [a[0], null] : [a[1], a[0] || null];
    }
    const runtime = namespace("runtime", "onMessage onConnect", {
        id: cfg.id,
        get lastError() { checked = true; return lastError; },
        getURL: (path = "") => cfg.base + String(path).replace(/^\/+/, ""),
        getManifest: () => parse(stringify(cfg.manifest)),
        sendMessage: method("runtime.sendMessage", messageArgs, messageResult),
        connect(id, info) {
            if (typeof id !== "string") { info = id ?? info; id = null; }
            const name = info?.name || "";
            return connect("runtime.connect", [name, id], name);
        }
    });
    const storage = namespace("storage", "onChanged");
    for (const area of ["local", "sync", "session", "managed"]) {
        const path = "storage." + area;
        storage[area] = namespace(path, "set remove clear onChanged", {
            get(...a) {
                const cb = callback(a), keys = a[0] ?? null;
                const defaults = keys && typeof keys === "object" && !Array.isArray(keys);
                const p = request(path + ".get", [defaults ? Object.keys(keys) : keys]);
                return finish(defaults ? p.then(values => ({ ...keys, ...values })) : p, cb);
            },
            getBytesInUse: method(path + ".getBytesInUse", ([keys]) => [keys ?? null])
        });
    }
    const language = cfg.uiLocale.replaceAll("_", "-");
    const builtins = { "@@extension_id": cfg.id, "@@ui_locale": cfg.uiLocale,
        "@@bidi_dir": "ltr", "@@bidi_reversed_dir": "rtl",
        "@@bidi_start_edge": "left", "@@bidi_end_edge": "right" };
    const i18n = namespace("i18n", "detectLanguage", {
        getUILanguage: () => language,
        getAcceptLanguages: local(() => [language]),
        getMessage(name, substitutions = []) {
            const key = name.toLowerCase();
            if (Object.hasOwn(builtins, key)) return builtins[key];
            const entry = cfg.messages[key];
            if (!entry?.message) return "";
            const args = Array.isArray(substitutions) ? substitutions : [substitutions];
            const expand = (_, n) => n === "$" ? "$" : args[n - 1] ?? "";
            return entry.message.replace(/\$(\$|[1-9]|[a-z_]\w*\$)/gi, (s, n) => {
                if (n.length === 1) return expand(s, n);
                const value = entry.placeholders?.[n.slice(0, -1).toLowerCase()]?.content || "";
                return value.replace(/\$(\$|[1-9])/g, expand);
            });
        }
    });
    const extension = namespace("extension", "", { getURL: runtime.getURL });
    const api = { runtime, extension, storage, i18n };
    const clicks = new Map();
    let menuId = 0;
    if (!content) {
        Object.assign(runtime, {
            getPlatformInfo: local(() => ({ ...cfg.platform })),
            getBrowserInfo: local(() => ({ ...cfg.browserInfo })),
            getBackgroundPage: local(() => null),
            openOptionsPage: method("runtime.openOptionsPage"),
            reload: method("runtime.reload"),
            setUninstallURL: method("runtime.setUninstallURL")
        });
        Object.assign(extension, { inIncognitoContext: false, getBackgroundPage: () => null });
        api.tabs = namespace("tabs", "query get create remove duplicate onActivated onUpdated onCreated onRemoved", {
            TAB_ID_NONE: -1,
            getCurrent: (...a) => finish(hello?.tabId == null ? P.resolve(undefined)
                : request("tabs.get", [hello.tabId]), callback(a)),
            sendMessage: method("tabs.sendMessage", ([id, msg, opts]) => [id, msg, opts || {}], messageResult),
            connect(id, info) {
                const name = info?.name || "";
                return connect("tabs.connect", [id, name], name);
            }
        });
        for (const name of ["update", "reload", "executeScript", "insertCSS", "removeCSS"]) {
            api.tabs[name] = method("tabs." + name, ([id, props]) =>
                typeof id === "number" ? [id, props ?? {}] : [null, id ?? props ?? {}]);
        }
        api.scripting = namespace("scripting", "insertCSS removeCSS registerContentScripts updateContentScripts", {
            executeScript: method("scripting.executeScript", ([inj]) =>
                [inj.func ? { ...inj, func: inj.func.toString() } : inj])
        });
        for (const key of ["unregisterContentScripts", "getRegisteredContentScripts"]) {
            api.scripting[key] = method("scripting." + key, ([filter]) => [filter || {}]);
        }
        for (const ns of ["action", "browserAction", "pageAction"]) {
            api[ns] = namespace(ns, "setBadgeText getBadgeText setBadgeBackgroundColor getBadgeBackgroundColor setBadgeTextColor setTitle getTitle setIcon setPopup getPopup enable disable isEnabled openPopup getUserSettings onClicked");
        }
        const enums = values => Object.fromEntries(values.split(" ").map(v =>
            [v.replace(/[A-Z]/g, "_$&").toUpperCase(), v]));
        api.declarativeNetRequest = namespace("declarativeNetRequest",
            "updateDynamicRules getDynamicRules updateSessionRules getSessionRules updateEnabledRulesets getEnabledRulesets updateStaticRules getDisabledRuleIds getAvailableStaticRuleCount isRegexSupported setExtensionActionOptions getMatchedRules testMatchOutcome onRuleMatchedDebug", {
            MAX_NUMBER_OF_DYNAMIC_RULES: 30000, MAX_NUMBER_OF_SESSION_RULES: 5000,
            GUARANTEED_MINIMUM_STATIC_RULES: 30000, MAX_NUMBER_OF_REGEX_RULES: 1000,
            DYNAMIC_RULESET_ID: "_dynamic", SESSION_RULESET_ID: "_session",
            ResourceType: enums("main_frame sub_frame stylesheet script image font object xmlhttprequest ping csp_report media websocket webtransport webbundle other"),
            RuleActionType: enums("block redirect allow upgradeScheme modifyHeaders allowAllRequests")
        });
        const optionalId = a => a.length === 1 ? [null, a[0]] : a;
        api.alarms = namespace("alarms", "getAll clearAll onAlarm", {
            create: method("alarms.create", optionalId),
            get: method("alarms.get", ([name]) => [name ?? ""]),
            clear: method("alarms.clear", ([name]) => [name ?? ""])
        });
        api.permissions = namespace("permissions", "contains getAll request remove onAdded onRemoved");
        api.notifications = namespace("notifications", "clear onClicked onClosed onButtonClicked", {
            create: method("notifications.create", optionalId)
        });
        api.menus = api.contextMenus = namespace("contextMenus", "onClicked", {
            ContextType: enums("all page frame selection link editable image video audio launcher browser_action page_action action tab password"),
            create(props, cb) {
                const { onclick, id = ++menuId, ...rest } = props;
                if (onclick) clicks.set(id, onclick);
                finish(request("contextMenus.create", [{ ...rest, id }]), cb || (() => {}));
                return id;
            },
            update(id, props, cb) {
                const { onclick, ...rest } = props;
                if ("onclick" in props) onclick ? clicks.set(id, onclick) : clicks.delete(id);
                return finish(request("contextMenus.update", [id, rest]), cb);
            },
            remove(id, cb) {
                clicks.delete(id);
                return finish(request("contextMenus.remove", [id]), cb);
            },
            removeAll(cb) {
                clicks.clear();
                return finish(request("contextMenus.removeAll", []), cb);
            }
        });
        api.commands = namespace("commands", "getAll onCommand");
        const current = () => ({ id: 1, focused: true, type: "normal", state: "normal" });
        api.windows = namespace("windows", "onCreated onRemoved onFocusChanged", {
            WINDOW_ID_CURRENT: -2, getCurrent: local(current),
            getLastFocused: local(current), getAll: local(() => [current()])
        });
    }

    function reply(id, value, handled = true) {
        try { sync("__reply", [id, value, handled]); }
        catch (e) {
            try { sync("__reply", [id, { __renError: errorText(e) }, true]); }
            catch (err) { report(err); }
        }
    }
    function dispatch(e, channel) {
        if (e.type === "reply") {
            const pair = pending.get(e.id);
            if (pair) { pending.delete(e.id); settle(e, pair); }
        } else if (e.type === "message") {
            for (const listener of [...events.get("runtime.onMessage")]) {
                try {
                    const result = listener(e.message, e.sender, channel.respond);
                    if (result === true) channel.open = true;
                    else if (typeof result?.then === "function") {
                        channel.open = true;
                        P.resolve(result).then(channel.respond, err => channel.respond({ __renError: errorText(err) }));
                    }
                } catch (err) { report(err); }
            }
        } else if (e.type === "event") {
            emit(events.get(e.name), e.args);
            if (e.name === "storage.onChanged") {
                emit(events.get("storage." + e.args[1] + ".onChanged"), [e.args[0]]);
            } else if (e.name === "contextMenus.onClicked") {
                const fn = clicks.get(e.args[0].menuItemId);
                if (fn) emit([fn], e.args);
            }
        } else if (e.type === "port") {
            const p = ports.get(e.portId);
            if (e.op === "connect") emit(events.get("runtime.onConnect"), [port(e.portId, e.name, e.sender)]);
            else if (p && e.op === "message") p.onMessage.fire(e.message, p);
            else if (p && e.op === "disconnect") {
                ports.delete(e.portId);
                p.onDisconnect.fire(p);
            }
        }
    }
    if (!frame) {
        const key = "__ren_" + cfg.token;
        if (Object.hasOwn(globalThis, key)) globalThis[key](dispatch);
        else {
            const instances = [dispatch];
            define(globalThis, key, { enumerable: false, configurable: false, writable: false,
                value(e) {
                    if (typeof e === "function") { instances.push(e); return; }
                    let done = e.id == null;
                    const channel = {
                        open: false,
                        respond(value) {
                            if (!done) { done = true; reply(e.id, value); }
                        }
                    };
                    emit(instances, [e, channel]);
                    if (e.type === "message" && !done && !channel.open) {
                        done = true;
                        reply(e.id, null, false);
                    }
                }
            });
        }
    }
    const chrome = content ? api : new Proxy(api, {
        get(obj, key) {
            if (typeof key !== "string" || key in obj || key === "then") return obj[key];
            return obj[key] = namespace(key);
        }
    });
    if (!content) window.browser = window.chrome = chrome;
    if (cfg.context === "background") {
        self.importScripts = (...paths) => {
            for (const path of paths) {
                const url = new URL(path, cfg.base).href;
                const xhr = new XMLHttpRequest();
                xhr.open("GET", url, false);
                xhr.send();
                if (xhr.status && (xhr.status < 200 || xhr.status >= 300)) throw new Error("Cannot load " + url);
                (0, eval)(xhr.responseText + "\n//# sourceURL=" + url);
            }
        };
        self.skipWaiting = () => P.resolve();
        self.clients = { claim: () => P.resolve(), matchAll: () => P.resolve([]), openWindow: local(() => null) };
        self.registration = { scope: cfg.base, unregister: () => P.resolve(false), update: () => P.resolve() };
        const start = () => {
            for (const type of ["install", "activate"]) {
                const event = new Event(type);
                event.waitUntil = p => P.resolve(p).catch(report);
                self.dispatchEvent(event);
            }
        };
        if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
        else later(start, 0);
    }
    return { chrome, reply };
})
