//! 서버와의 연결. 합치는 규칙은 `sanda_core::sync` 에 있고, 여기서는 주고받기만 한다.

use crate::js;
use crate::state::Ed;
use leptos::prelude::*;
use sanda_core::sync::Replica;
use sanda_core::{script, Document};
use sanda_wire::*;
use std::collections::BTreeSet;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CloseEvent, MessageEvent, WebSocket};

/// 변경을 보내는 최소 간격 (밀리초). 끌어서 옮기는 동안에도 상대에게 부드럽게 보인다.
const EVERY: f64 = 70.0;

pub struct Live {
    id: String,
    ws: Option<WebSocket>,
    ready: bool,
    replica: Replica,
    /// 서버가 이미 가진 이미지
    known: BTreeSet<String>,
    last: f64,
    waiting: bool,
    here_waiting: bool,
    tries: u32,
    /// 권한이 없어지는 등 더는 다시 접속하지 않을 때
    pub ended: RwSignal<bool>,
}

fn read(body: Body) -> Document {
    let mut d = script::parse(&body.text).0;
    d.assets = body.assets;
    d
}

/// 편집기를 서버 문서에 잇는다. `ended` 가 켜지면 화면이 목록으로 돌아간다.
pub fn connect(ed: Ed, id: String, ended: RwSignal<bool>) {
    let doc = ed.doc.get_untracked();
    ed.live.set_value(Some(Live {
        id,
        ws: None,
        ready: false,
        known: doc.assets.keys().cloned().collect(),
        replica: Replica::new(doc, 0),
        last: 0.0,
        waiting: false,
        here_waiting: false,
        tries: 0,
        ended,
    }));
    open(ed);
    Effect::new(move |_| {
        ed.doc.track();
        pump(ed);
    });
    Effect::new(move |_| {
        ed.cursor.track();
        ed.sel.track();
        here(ed);
    });
}

/// 화면을 떠날 때. 아직 보내지 못한 변경이 있으면 보내고 끊는다.
pub fn disconnect(ed: Ed) {
    ed.live.try_update_value(|l| {
        if let Some(l) = l.take() {
            if let Some(ws) = l.ws {
                ws.set_onclose(None);
                ws.set_onmessage(None);
                let _ = ws.close();
            }
        }
    });
}

pub fn unsaved(ed: Ed) -> bool {
    ed.live.with_value(|l| l.as_ref().is_some_and(|l| !ed.doc.with_untracked(|d| l.replica.is_saved(d))))
}

fn open(ed: Ed) {
    let Some(id) = ed.live.try_with_value(|l| l.as_ref().map(|l| l.id.clone())).flatten() else { return };
    let loc = js::window().location();
    let scheme = if loc.protocol().as_deref() == Ok("https:") { "wss" } else { "ws" };
    let url = format!("{scheme}://{}/ws/{id}", loc.host().unwrap_or_default());
    let Ok(ws) = WebSocket::new(&url) else { return };
    let on_message = Closure::<dyn Fn(MessageEvent)>::new(move |e: MessageEvent| {
        if let Some(m) = e.data().as_string().and_then(|t| serde_json::from_str(&t).ok()) {
            receive(ed, m);
        }
    });
    let on_close = Closure::<dyn Fn(CloseEvent)>::new(move |_: CloseEvent| lost(ed));
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    on_message.forget();
    on_close.forget();
    ed.live.update_value(|l| {
        if let Some(l) = l {
            l.ws = Some(ws);
            l.ready = false;
        }
    });
}

fn lost(ed: Ed) {
    let tries = ed.live.try_update_value(|l| {
        l.as_mut().map(|l| {
            l.ready = false;
            l.tries += 1;
            l.tries
        })
    });
    let Some(tries) = tries.flatten() else { return };
    ed.peers.set(vec![]);
    ed.status.set("연결이 끊겼어요. 다시 연결하는 중…".into());
    // 끊긴 까닭이 권한 때문인지 먼저 확인한다.
    leptos::task::spawn_local(async move {
        js::pause((300 * tries.min(12)) as i32).await;
        let Some(Some((id, ended))) = ed.live.try_with_value(|l| l.as_ref().map(|l| (l.id.clone(), l.ended))) else { return };
        match crate::home::call("GET", &format!("/api/docs/{id}"), None).await {
            Err((code @ (401 | 404), _)) => {
                ed.ui.say(if code == 401 { "로그인이 풀렸어요. 다시 로그인해 주세요" } else { "문서가 지워졌거나 볼 권한이 없어졌어요" });
                disconnect(ed);
                ended.set(true);
            }
            _ => open(ed),
        }
    });
}

fn receive(ed: Ed, m: ToClient) {
    let local = match ed.doc.try_get_untracked() {
        Some(d) => d,
        None => return,
    };
    match m {
        ToClient::Welcome { role, rev, body, .. } => {
            let doc = read(body);
            let next = ed.live.try_update_value(|l| {
                l.as_mut().map(|l| {
                    l.ready = true;
                    l.tries = 0;
                    l.known = doc.assets.keys().cloned().collect();
                    l.replica.rejoin(rev, doc, &local)
                })
            });
            ed.can_edit.set(role.can_edit());
            if let Some(Some(d)) = next {
                ed.receive(d);
            }
            here(ed);
            pump(ed);
        }
        ToClient::Doc { rev, ack, body } => {
            let mut doc = read(body);
            let next = ed.live.try_update_value(|l| {
                l.as_mut().map(|l| {
                    l.known.extend(doc.assets.keys().cloned());
                    // 이미지는 처음 한 번만 오므로 가진 것과 합친다.
                    for (k, v) in l.replica.assets().iter().chain(&local.assets) {
                        if l.known.contains(k) {
                            doc.assets.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                    }
                    l.replica.receive(rev, doc, ack, &local)
                })
            });
            if let Some(Some(d)) = next {
                ed.receive(d);
            }
            pump(ed);
        }
        ToClient::Peers { peers } => ed.peers.set(peers),
        ToClient::Changed => {}
    }
}

/// 보낼 변경이 있으면 보낸다. 앞서 보낸 것의 답을 기다리는 중이면 모아 둔다.
fn pump(ed: Ed) {
    let Some(local) = ed.doc.try_get_untracked() else { return };
    let mut again = false;
    let status = ed.live.try_update_value(|l| {
        let l = l.as_mut()?;
        if l.ready && !l.replica.busy() && !l.replica.is_saved(&local) {
            let now = js::now();
            if now - l.last < EVERY {
                again = !std::mem::replace(&mut l.waiting, true);
            } else if let Some((base, doc)) = l.replica.send(&local) {
                l.last = now;
                let assets = doc.assets.iter().filter(|(k, _)| !l.known.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
                let mut light = doc;
                light.assets.clear();
                l.known.extend(local.assets.keys().cloned());
                post(l, &ToServer::Edit { base, body: Body { text: script::write(&light), assets } });
            }
        }
        l.ready.then(|| if l.replica.is_saved(&local) { "저장됨" } else { "저장하는 중…" })
    });
    if let Some(Some(s)) = status {
        if ed.status.with_untracked(|c| c != s) {
            ed.status.set(s.into());
        }
    }
    if again {
        js::after(EVERY as i32, move || {
            ed.live.try_update_value(|l| {
                if let Some(l) = l {
                    l.waiting = false
                }
            });
            pump(ed);
        });
    }
}

fn post(l: &Live, m: &ToServer) {
    if let (Some(ws), Ok(text)) = (&l.ws, serde_json::to_string(m)) {
        let _ = ws.send_with_str(&text);
    }
}

/// 내 커서와 고른 노드를 알린다.
fn here(ed: Ed) {
    let first = ed.live.try_update_value(|l| l.as_mut().is_some_and(|l| l.ready && !std::mem::replace(&mut l.here_waiting, true)));
    if first != Some(true) {
        return;
    }
    js::after(50, move || {
        let (Some(c), Some(sel)) = (ed.cursor.try_get_untracked(), ed.sel.try_get_untracked()) else { return };
        ed.live.try_update_value(|l| {
            if let Some(l) = l {
                l.here_waiting = false;
                if l.ready {
                    post(l, &ToServer::Here { cursor: c.map(|c| (c.x, c.y)), selected: sel.node_ids().to_vec() });
                }
            }
        });
    });
}
