/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const tick = () => new Promise(resolve => setImmediate(resolve));
const plain = v => JSON.parse(JSON.stringify(v));
const url = "https://example.com/abc?x=1#deny";
const payload = "</script>\u2028\u2029";
function environment(href = url, frame = false) {
    const calls = [], queue = [], warnings = [], errors = [], styles = [], order = [];
    const data = {}, listeners = {}, lifecycle = new EventTarget();
    const document = {
        documentElement: { appendChild: el => styles.push(el.textContent) },
        readyState: "loading", createElement: () => ({}),
        addEventListener: (name, fn) => (listeners[name] ??= []).push(fn)
    };
    function prompt(raw) {
        assert.ok(raw.startsWith("\x01REN-EXT\x01"));
        const call = JSON.parse(raw.slice(9));
        calls.push(call);
        const { c, a } = call;
        let ok = null;
        if (c === "__hello") ok = { tabId: 4 };
        if (c === "__poll") ok = queue.splice(0);
        if (c === "storage.local.set") Object.assign(data, a[0]);
        if (c === "storage.local.get") ok = data;
        if (c === "runtime.sendMessage" || c === "tabs.sendMessage") return '{"pending":7}';
        if (c === "runtime.connect" || c === "tabs.connect") ok = { portId: 5 };
        if (c === "test.fail") return '{"err":"broken"}';
        if (c === "test.unavailable") return "invalid";
        return JSON.stringify({ ok });
    }
    const ctx = vm.createContext({
        URL, Event, prompt, location: new URL(href), document, order, setTimeout,
        console: { error: (...a) => errors.push(a), warn: msg => warnings.push(msg) },
        dispatchEvent: lifecycle.dispatchEvent.bind(lifecycle),
        addEventListener: lifecycle.addEventListener.bind(lifecycle)
    });
    ctx.self = ctx.window = ctx;
    ctx.top = ctx.parent = frame ? { location: new URL(url) } : ctx;
    const run = name => vm.runInContext(fs.readFileSync(path.join(process.argv[2], name + ".js"), "utf8"), ctx);
    const send = event => ctx.__ren_secret(event);
    const ready = () => {
        document.readyState = "interactive";
        for (const fn of listeners.DOMContentLoaded || []) fn();
    };
    return { ctx, run, ready, calls, queue, warnings, errors, styles, order, send };
}
async function content() {
    for (const href of [url, "ws://a.example.com/a?x=1", "wss://example.com/a?x=3", "http://example.com/a?x=4"]) {
        const e = environment(href);
        e.run("content");
        assert.deepEqual(e.order, ["start"]);
        assert.deepEqual(e.styles, ["body{}"]);
        assert.equal(e.errors.length, 1);
        assert.equal(e.ctx.payload, payload);
        assert.equal(e.ctx.same, true);
        assert.equal(e.ctx.chrome, undefined);
        assert.equal(e.ctx.api.tabs, undefined);
        e.ready();
        assert.deepEqual(e.order, ["start", "end"]);
        await new Promise(r => setTimeout(r, 5));
        assert.deepEqual(e.order, ["start", "end", "undefined"]);
    }
    for (const href of ["https://private.example.com/a?x=1", "https://example.com/a?x=deny",
        "https://badexample.com/a?x=1", "https://example.com/a", "ftp://example.com/a?x=1"]) {
        const e = environment(href);
        e.run("content");
        assert.equal(e.calls.length, 0);
    }
    for (const href of ["file:///a", "ftp://example.com/a", "ren-extension://abc/a"]) {
        const e = environment(href);
        e.run("all");
        assert.equal(!!e.ctx.all, !href.startsWith("ren-extension:"));
    }
    for (const href of ["about:blank", "about:srcdoc", url]) {
        const e = environment(href, true);
        e.run("content");
        e.ready();
        const p = e.ctx.api.runtime.sendMessage("hey");
        e.queue.push({ type: "reply", id: 7, ok: 42 });
        assert.equal(await p, 42);
        assert.deepEqual(e.order, ["start", "undefined"]);
        assert.equal(e.calls.at(-1).c, "__poll");
        assert.ok(e.calls.every(c => c.f === 1));
    }
    const e = environment();
    e.run("content");
    e.ctx.api.runtime.onMessage.addListener((m,s,respond) => respond(1));
    e.run("content");
    e.ctx.api.runtime.onMessage.addListener(() => Promise.resolve(2));
    e.send({ type: "message", id: 55 });
    await tick();
    assert.equal(e.calls.filter(c => c.c === "__reply").length, 1);
    assert.deepEqual(e.calls.at(-1).a, [55,1,true]);
}
async function page() {
    const {ctx, calls, run, send, warnings} = environment();
    run("page");
    const api = ctx.chrome, { runtime, storage, i18n } = api;
    assert.equal(api, ctx.browser);
    assert.equal(runtime.getManifest().name, payload);
    assert.equal(Object.getOwnPropertyDescriptor(ctx, "__ren_secret").enumerable, false);
    assert.equal(calls[0].t, "secret");
    assert.equal(calls[0].f, 0);
    assert.ok(calls[0].i);
    ctx.prompt = () => null;
    await storage.local.set({ a: 3, gone: undefined });
    assert.deepEqual(calls.at(-1).a, [{ a: 3 }]);
    assert.deepEqual(plain(await storage.local.get({ a: 0, b: 2 })), { a: 3, b: 2 });
    assert.deepEqual(calls.at(-1).a, [["a","b"]]);
    assert.equal((await new Promise(resolve => storage.local.get(resolve))).a, 3);
    await assert.rejects(api.test.fail(), /broken/);
    await assert.rejects(api.test.unavailable(), /unavailable/);
    assert.equal(await new Promise(resolve => api.test.fail(() => resolve(runtime.lastError.message))), "broken");
    assert.equal(runtime.lastError, undefined);
    assert.equal(warnings.length, 0);
    api.test.fail(() => {});
    await tick();
    assert.deepEqual(warnings, ["Unchecked runtime.lastError: broken"]);
    const results = [];
    storage.onChanged.addListener((v, area) => results.push(area));
    storage.local.onChanged.addListener(v => results.push(v.a));
    send({type:"event", name:"storage.onChanged", args:[{a:1},"local"]});
    assert.deepEqual(results, ["local",1]);
    assert.equal(await api.test.future(2), null);
    assert.equal(calls.at(-1).c, "test.future");
    const event = api.test.onFuture, fn = v => results.push(v);
    event.addListener(fn);
    assert.ok(event.hasListener(fn));
    send({type:"event",name:"test.onFuture",args:[8]});
    assert.equal(results.at(-1),8);
    event.removeListener(fn);
    assert.equal(event.hasListeners(),false);
    const response = runtime.sendMessage("request",{});
    assert.deepEqual(calls.at(-1).a, ["request",null]);
    run("dispatch");
    assert.equal(await response,payload);
    const other = runtime.sendMessage("other",{x:1});
    assert.deepEqual(calls.at(-1).a,[{x:1},"other"]);
    send({type:"reply",id:7,ok:{__renError:"oops"}});
    await assert.rejects(other,/oops/);
    async function check(listener, value, handled = true) {
        if (listener) runtime.onMessage.addListener(listener);
        send({type:"message",message:"msg",sender:{},id:9});
        await tick();
        assert.equal(calls.at(-1).c,"__reply");
        assert.deepEqual(calls.at(-1).a,[9,value,handled]);
        runtime.onMessage.removeListener(listener);
    }
    await check(null,null,false);
    await check((m,s,respond) => respond(m),"msg");
    await check((m,s,respond) => { setImmediate(() => respond(5)); return true; },5);
    await check(async () => 6,6);
    await check(async () => { throw Error("bad"); },{__renError:"bad"});
    const before = calls.length;
    send({type:"message",id:null});
    assert.equal(calls.length,before);
    const p = runtime.connect({name:"test"});
    p.postMessage("out");
    assert.deepEqual(calls.at(-1).a,[5,"out"]);
    p.onMessage.addListener(fn);
    p.onDisconnect.addListener(() => fn("gone"));
    send({type:"port",op:"message",portId:5,message:"in"});
    send({type:"port",op:"disconnect",portId:5});
    assert.deepEqual(results.slice(-2),["in","gone"]);
    runtime.onConnect.addListener(p => p.disconnect());
    send({type:"port",op:"connect",portId:6,name:"new",sender:{}});
    assert.equal(calls.at(-1).c,"port.disconnect");
    const id = api.menus.create({title:"item",onclick:info => fn(info.menuItemId)});
    assert.deepEqual(calls.at(-1).a,[{title:"item",id}]);
    send({type:"event",name:"contextMenus.onClicked",args:[{menuItemId:id},{}]});
    assert.equal(results.at(-1),id);
    assert.equal(i18n.getMessage("HELLO",["you","now"]),"Hi you now $");
    assert.equal(i18n.getUILanguage(),"en-US");
    await api.scripting.executeScript({func:x=>x,args:[1]});
    assert.equal(calls.at(-1).a[0].func,"x=>x");
    await api.tabs.reload();
    assert.deepEqual(calls.at(-1).a,[null,{}]);
}
async function injections() {
    const {run,calls} = environment();
    assert.deepEqual(JSON.parse(run("files")),{ok:7});
    const before = calls.length;
    assert.deepEqual(JSON.parse(run("main")),{ok:"undefined"});
    assert.equal(calls.length,before);
    assert.deepEqual(JSON.parse(run("throw")),{err:"fail"});
    assert.deepEqual(JSON.parse(run("func")),{pendingPromise:true});
    await tick();
    assert.deepEqual(calls.at(-1).a,[8,"example5",true]);
    run("reject");
    await tick();
    assert.deepEqual(calls.at(-1).a,[10,{__renError:"no"},true]);
    const bg = environment();
    bg.run("background");
    bg.ctx.XMLHttpRequest = class {
        open(method,url,async) {
            assert.equal(method,"GET");
            assert.equal(url,bg.ctx.chrome.runtime.getURL("lib.js"));
            assert.equal(async,false);
        }
        send() { this.status = 200; this.responseText = "var imported = 42"; }
    };
    bg.ctx.importScripts("lib.js");
    assert.equal(bg.ctx.imported,42);
    const events = [];
    for (const type of ["install","activate"]) bg.ctx.addEventListener(type,e => {
        events.push(e.type);
        e.waitUntil(bg.ctx.skipWaiting());
    });
    bg.ready();
    assert.deepEqual(events,["install","activate"]);
}
const timeout = setTimeout(() => { throw Error("Bridge tests stalled"); }, 10000);
Promise.resolve().then(content).then(page).then(injections).finally(() => clearTimeout(timeout)).catch(e => {
    console.error(e);
    process.exitCode = 1;
});
