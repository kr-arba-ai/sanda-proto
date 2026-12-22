//! 실시간 동시 수정. 열려 있는 문서마다 방([`Room`])이 하나 있고, 합치는 일은 `sanda_core::sync` 가 한다.

use crate::App;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use sanda_core::script;
use sanda_core::sync::Hub;
use sanda_wire::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tokio::sync::mpsc;

/// 받지 못하고 쌓인 메시지가 이보다 많으면 끊는다. 화면이 알아서 다시 접속한다.
const BACKLOG: usize = 512;

struct Conn {
    tx: mpsc::Sender<Message>,
    peer: Peer,
    role: Role,
}

pub struct Room {
    hub: Hub,
    conns: BTreeMap<u32, Conn>,
    /// 아직 저장하지 않은 변경을 한 사람
    unsaved: Option<String>,
}

#[derive(Default)]
pub struct Rooms {
    open: HashMap<String, Room>,
    next: u32,
}

fn send(conns: &mut BTreeMap<u32, Conn>, to: impl Fn(u32) -> Option<ToClient>) {
    conns.retain(|id, c| match to(*id) {
        Some(m) => {
            let text = serde_json::to_string(&m).expect("메시지는 항상 JSON이 된다");
            c.tx.try_send(Message::Text(text.into())).is_ok()
        }
        None => true,
    });
}

fn body_text(doc: &sanda_core::Document) -> String {
    // 이미지는 따로 보내므로 글에서 뺀다.
    let mut light = doc.clone();
    light.assets.clear();
    script::write(&light)
}

fn read_body(body: Body, known: &BTreeMap<String, String>) -> sanda_core::Document {
    let mut doc = script::parse(&body.text).0;
    doc.assets = known.clone();
    doc.assets.extend(body.assets.into_iter().filter(|(_, v)| sanda_core::safe_image(v)));
    doc
}

impl Room {
    fn everyone(&mut self) {
        let peers: Vec<Peer> = self.conns.values().map(|c| c.peer.clone()).collect();
        send(&mut self.conns, |me| {
            Some(ToClient::Peers { peers: peers.iter().filter(|p| p.conn != me).cloned().collect() })
        });
    }
    fn welcome(&self, conn: u32, role: Role) -> ToClient {
        let body = Body { text: body_text(&self.hub.doc), assets: self.hub.doc.assets.clone() };
        ToClient::Welcome { conn, role, rev: self.hub.rev, body }
    }
}

impl App {
    /// 저장하지 않은 문서를 디스크에 쓴다. 빈 방은 닫는다.
    pub fn flush(&self) {
        let mut rooms = self.rooms.lock().unwrap();
        for (id, room) in &mut rooms.open {
            if let Some(user) = room.unsaved.take() {
                let mut doc = room.hub.doc.clone();
                doc.prune_assets();
                let saved = self.db.lock().unwrap().save_doc(id, &doc.title, &script::write(&doc), room.hub.rev, &user);
                if let Err(e) = saved {
                    eprintln!("문서 {id} 를 저장하지 못했습니다. 잠시 뒤 다시 시도합니다: {e}");
                    room.unsaved = Some(user);
                }
            }
        }
        rooms.open.retain(|_, r| !r.conns.is_empty() || r.unsaved.is_some());
    }

    pub fn live_text(&self, doc: &str) -> Option<String> {
        self.rooms.lock().unwrap().open.get(doc).map(|r| script::write(&r.hub.doc))
    }

    /// 권한이 바뀌었거나 지워진 문서의 접속을 끊어 다시 확인하게 한다.
    pub fn kick(&self, doc: &str, user: Option<&str>, deleted: bool) {
        let mut rooms = self.rooms.lock().unwrap();
        let Some(room) = rooms.open.get_mut(doc) else { return };
        let hit = |p: &Peer| user.is_none_or(|u| u == p.user.id);
        let ids: Vec<u32> = room.conns.values().filter(|c| hit(&c.peer)).map(|c| c.peer.conn).collect();
        send(&mut room.conns, |id| ids.contains(&id).then_some(ToClient::Changed));
        room.conns.retain(|id, _| !ids.contains(id));
        room.everyone();
        if deleted {
            rooms.open.remove(doc);
        }
    }

    fn join(&self, doc: &str, user: User) -> Option<(u32, mpsc::Receiver<Message>)> {
        let mut rooms = self.rooms.lock().unwrap();
        // 방 잠금 안에서 권한을 다시 본다. 그 사이 권한이 바뀌었으면 `kick` 을 놓칠 수 있기 때문이다.
        let db = self.db.lock().unwrap();
        let role = db.role_in_doc(doc, &user.id).ok()??;
        if !rooms.open.contains_key(doc) {
            let (text, rev) = db.load_doc(doc).ok()??;
            let hub = Hub::new(script::parse(&text).0, rev);
            rooms.open.insert(doc.to_string(), Room { hub, conns: BTreeMap::new(), unsaved: None });
        }
        drop(db);
        rooms.next += 1;
        let id = rooms.next;
        let room = rooms.open.get_mut(doc)?;
        let (tx, rx) = mpsc::channel(BACKLOG);
        let peer = Peer { conn: id, user, cursor: None, selected: vec![] };
        room.conns.insert(id, Conn { tx, peer, role });
        let hello = room.welcome(id, role);
        send(&mut room.conns, |c| (c == id).then(|| hello.clone()));
        room.everyone();
        Some((id, rx))
    }

    fn leave(&self, doc: &str, conn: u32) {
        let mut rooms = self.rooms.lock().unwrap();
        if let Some(room) = rooms.open.get_mut(doc) {
            if room.conns.remove(&conn).is_some() {
                room.everyone();
            }
        }
    }

    /// 접속이 이미 끊겼으면 `false`.
    fn receive(&self, doc: &str, conn: u32, msg: ToServer) -> bool {
        let mut rooms = self.rooms.lock().unwrap();
        let Some(room) = rooms.open.get_mut(doc) else { return false };
        let Some(c) = room.conns.get_mut(&conn) else { return false };
        match msg {
            ToServer::Here { cursor, selected } => {
                c.peer.cursor = cursor.filter(|(x, y)| x.is_finite() && y.is_finite());
                c.peer.selected = selected.into_iter().take(200).collect();
                room.everyone();
            }
            ToServer::Edit { base, body } => {
                let (role, user) = (c.role, c.peer.user.id.clone());
                if !role.can_edit() {
                    return true;
                }
                let assets = body.assets.clone();
                let edit = read_body(body, &room.hub.doc.assets);
                if room.hub.apply(base, edit).is_none() {
                    let hello = room.welcome(conn, role);
                    send(&mut room.conns, |id| (id == conn).then(|| hello.clone()));
                    return true;
                }
                room.unsaved = Some(user);
                let (rev, text) = (room.hub.rev, body_text(&room.hub.doc));
                send(&mut room.conns, |id| {
                    let ack = id == conn;
                    let assets = if ack { BTreeMap::new() } else { assets.clone() };
                    Some(ToClient::Doc { rev, ack, body: Body { text: text.clone(), assets } })
                });
            }
        }
        true
    }
}

pub async fn serve(app: Arc<App>, doc: String, user: User, socket: WebSocket) {
    let Some((conn, mut rx)) = app.join(&doc, user) else { return };
    let (mut out, mut inp) = socket.split();
    let writer = tokio::spawn(async move {
        let mut beat = tokio::time::interval(std::time::Duration::from_secs(25));
        loop {
            let msg = tokio::select! {
                m = rx.recv() => match m { Some(m) => m, None => break },
                _ = beat.tick() => Message::Ping(Default::default()),
            };
            if out.send(msg).await.is_err() {
                break;
            }
        }
        let _ = out.close().await;
    });
    while let Some(Ok(msg)) = inp.next().await {
        let Message::Text(t) = msg else { continue };
        let Ok(m) = serde_json::from_str::<ToServer>(&t) else { break };
        if !app.receive(&doc, conn, m) {
            break;
        }
    }
    app.leave(&doc, conn);
    let _ = writer.await;
}
