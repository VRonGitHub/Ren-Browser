use super::*;
const MISSING: &str = "Could not establish connection. Receiving end does not exist.";
impl Ext {
    pub(super) fn background(&self) -> Target {
        Target {
            view: ViewId::Background(self.key),
            kind: 2,
            frame: None,
        }
    }
    pub(super) fn wake(&mut self, ops: Ops) {
        if self.live.bg.replace(Instant::now()).is_none() {
            let path = match &self.manifest.background {
                Some(Background::Page { page, .. }) => page,
                _ => "__ren/background.html",
            };
            ops.start_background(self.key, &self.url(path))
        }
    }
    pub(super) fn send(&mut self, t: &Target, v: Value, ops: Ops) {
        if t.view == ViewId::Background(self.key) {
            self.wake(ops);
            if !self.live.ready && v["type"] != "reply" {
                self.live.queue.push((t.clone(), v));
                return;
            }
        }
        if let Some(i) = &t.frame {
            if let Some(ins) = self.live.instances.get_mut(i) {
                // The shim only polls while it has pending calls. Bound unsolicited events.
                if ins.queue.len() >= 256
                    && let Some(n) = ins.queue.iter().position(|v| v["type"] != "reply")
                {
                    ins.queue.remove(n);
                }
                ins.queue.push_back(v)
            }
        } else {
            ops.evaluate(
                t.view,
                bridge::dispatch_script(&self.tokens[t.kind], &v),
                None,
            )
        }
    }
    fn receivers(&self, all: bool) -> HashSet<Target> {
        let mut r: HashSet<_> = self
            .live
            .instances
            .values()
            .filter(|i| all || i.target.kind != 0)
            .map(|i| i.target.clone())
            .collect();
        if self.manifest.background.is_some() {
            r.insert(self.background());
        }
        r
    }
    pub(super) fn event(&mut self, name: &str, args: Value, ops: Ops) {
        let event = json!({"type":"event","name":name,"args":args});
        for t in self.receivers(name == "storage.onChanged") {
            self.send(&t, event.clone(), ops)
        }
    }
    fn finish(&mut self, t: &Target, id: u64, v: Answer, ops: Ops) {
        let event = match v {
            Ok(v) => json!({"type":"reply","id":id,"ok":v}),
            Err(m) => json!({"type":"reply","id":id,"err":m}),
        };
        self.send(t, event, ops)
    }
    pub(super) fn script_done(&mut self, id: u64, r: Answer, ops: Ops) {
        let result = r.and_then(|v| {
            let v = if let Some(s) = v.as_str() {
                serde_json::from_str(s).unwrap_or(v)
            } else {
                v
            };
            if let Some(m) = v["err"].as_str() {
                return Err(m.into());
            }
            Ok(v)
        });
        if result.as_ref().is_ok_and(|v| v["pendingPromise"] == true) {
            return;
        }
        if let Some(s) = self.live.scripts.remove(&id) {
            self.finish(
                &s.from,
                id,
                result.map(|v| {
                    let value = v.get("ok").unwrap_or(&v);
                    if s.mv3 {
                        json!([{"frameId":0,"result":value}])
                    } else {
                        json!([value])
                    }
                }),
                ops,
            )
        }
    }
    fn respond(&mut self, t: &Target, a: &Value, ops: Ops) -> Answer {
        let id = a[0].as_u64().ok_or(BAD)?;
        let answer = if let Some(m) = a[1]["__renError"].as_str() {
            Err(m.into())
        } else {
            Ok(a[1].clone())
        };
        if self
            .live
            .scripts
            .get(&id)
            .is_some_and(|s| t.kind == 0 && t.view == ViewId::Tab(s.tab))
        {
            self.script_done(id, answer.map(|v| json!({"ok":v})), ops)
        } else if let Some(c) = self.live.messages.get_mut(&id)
            && c.to.contains(t)
        {
            c.to.retain(|x| x != t);
            if a[2] == true || c.to.is_empty() {
                let from = c.from.clone();
                self.live.messages.remove(&id);
                self.finish(&from, id, if a[2] == true { answer } else { Ok(Null) }, ops)
            }
        }
        Ok(Null)
    }
    pub(super) fn call(
        &mut self,
        t: Target,
        url: &str,
        c: bridge::Call,
        id: u64,
        engine: &mut Engine,
        ops: Ops,
    ) -> Answer {
        let a = Value::Array(c.args);
        let name = c.name.as_str();
        let tab = match t.view {
            ViewId::Tab(n) => Some(n),
            _ => None,
        };
        if name == "__reply" {
            return self.respond(&t, &a, ops);
        }
        if self
            .live
            .instances
            .get(&c.iid)
            .is_some_and(|i| i.target != t)
        {
            return Err(BAD.into());
        }
        if name == "__hello" {
            let frame_id = if c.top_frame {
                0
            } else {
                self.live
                    .instances
                    .values()
                    .map(|i| i.frame_id)
                    .max()
                    .unwrap_or(0)
                    + 1
            };
            let href = if c.top_frame {
                url
            } else {
                a[0].as_str().unwrap_or(url)
            };
            self.live.instances.insert(
                c.iid,
                Instance {
                    target: t,
                    url: href.into(),
                    queue: Default::default(),
                    frame_id,
                },
            );
            return Ok(json!({"tabId":tab,"frameId":c.top_frame.then_some(0)}));
        }
        let instance = self
            .live
            .instances
            .get_mut(&c.iid)
            .ok_or("Unknown shim instance")?;
        match name {
            "__poll" => Ok(json!(std::mem::take(&mut instance.queue))),
            "runtime.sendMessage" | "tabs.sendMessage" | "runtime.connect" | "tabs.connect" => {
                let href = &instance.url;
                let origin = if href.starts_with(&format!("ren-extension://{}/", self.inst.host)) {
                    format!("ren-extension://{}", self.inst.host)
                } else {
                    Url::parse(href)
                        .map_or_else(|_| "null".into(), |u| u.origin().ascii_serialization())
                };
                let sender = json!({"id":self.inst.id,"url":href,"origin":origin,"tab":tab.and_then(|n|ops.tabs().into_iter().find(|x|x.id==n)),"frameId":instance.frame_id});
                let tabs = name.starts_with("tabs.");
                let payload = &a[usize::from(tabs)];
                let to: Vec<_> = if tabs {
                    let view = ViewId::Tab(a[0].as_i64().ok_or(BAD)?);
                    let frame = a[2]["frameId"].as_i64().unwrap_or(0);
                    self.live
                        .instances
                        .values()
                        .filter(|i| {
                            i.target.view == view
                                && i.target.kind == 0
                                && i.frame_id == frame
                                && i.target != t
                        })
                        .map(|i| i.target.clone())
                        .take(1)
                        .collect()
                } else {
                    if !a[1].is_null() && a[1] != self.id {
                        return Err(MISSING.into());
                    }
                    self.receivers(false)
                        .into_iter()
                        .filter(|x| x != &t)
                        .collect()
                };
                if to.is_empty() {
                    return Err(MISSING.into());
                }
                let port = name.ends_with("connect");
                let event = if port {
                    json!({"type":"port","op":"connect","portId":id,"name":payload.as_str().unwrap_or_default(),"sender":sender})
                } else {
                    json!({"type":"message","id":id,"message":payload,"sender":sender})
                };
                for target in &to {
                    self.send(target, event.clone(), ops)
                }
                let channel = Channel { from: t, to };
                if port {
                    self.live.ports.insert(id, channel);
                    Ok(json!({"portId":id}))
                } else {
                    self.live.messages.insert(id, channel);
                    Ok(Null)
                }
            }
            "port.disconnect" | "port.post" => {
                let n = a[0].as_u64().ok_or(BAD)?;
                let p = self.live.ports.get(&n).ok_or("Port closed")?;
                let disconnect = name == "port.disconnect";
                let mut targets = if p.from == t {
                    p.to.clone()
                } else if p.to.contains(&t) {
                    vec![p.from.clone()]
                } else {
                    return Err(BAD.into());
                };
                if disconnect {
                    targets =
                        p.to.iter()
                            .chain([&p.from])
                            .filter(|x| **x != t)
                            .cloned()
                            .collect();
                    self.live.ports.remove(&n);
                }
                for target in targets {
                    self.send(
                        &target,
                        if disconnect {
                            disconnect_event(n)
                        } else {
                            json!({"type":"port","op":"message","portId":n,"message":a[1]})
                        },
                        ops,
                    )
                }
                Ok(Null)
            }
            _ => self.api(t, name, &a, id, engine, ops),
        }
    }
    pub(super) fn reset(&mut self, view: ViewId, closed: bool, ops: Ops) {
        let bg = view == ViewId::Background(self.key);
        let existed = self.live.instances.values().any(|i| i.target.view == view);
        self.live.instances.retain(|_, i| i.target.view != view);
        if bg {
            self.live.ready = false;
            if closed {
                self.live.bg = None;
                self.live.queue.clear()
            } else if !existed {
                return;
            }
        }
        let mut failed = vec![];
        self.live.messages.retain(|id, c| {
            if c.from.view == view {
                return false;
            }
            c.to.retain(|t| t.view != view);
            if c.to.is_empty() {
                failed.push((*id, c.from.clone()));
                false
            } else {
                true
            }
        });
        self.live.scripts.retain(|id, s| {
            if s.from.view == view {
                return false;
            }
            if ViewId::Tab(s.tab) == view {
                failed.push((*id, s.from.clone()));
                false
            } else {
                true
            }
        });
        for (id, t) in failed {
            self.finish(&t, id, Err("Document unloaded".into()), ops)
        }
        let mut gone = vec![];
        self.live.ports.retain(|id, c| {
            if c.from.view == view || c.to.iter().any(|x| x.view == view) {
                gone.extend(
                    c.to.iter()
                        .chain([&c.from])
                        .filter(|x| x.view != view)
                        .map(|x| (*id, x.clone())),
                );
                false
            } else {
                true
            }
        });
        // If the sender disappeared during lazy startup, discard undelivered
        // channel traffic before the background can observe a stale connection.
        self.live
            .queue
            .retain(|(_, event)| match event["type"].as_str() {
                Some("message") => event["id"]
                    .as_u64()
                    .is_some_and(|id| self.live.messages.contains_key(&id)),
                Some("port") if event["op"] != "disconnect" => event["portId"]
                    .as_u64()
                    .is_some_and(|id| self.live.ports.contains_key(&id)),
                _ => true,
            });
        for (id, t) in gone {
            self.send(&t, disconnect_event(id), ops)
        }
    }
}
fn disconnect_event(id: u64) -> Value {
    json!({"type":"port","op":"disconnect","portId":id})
}
