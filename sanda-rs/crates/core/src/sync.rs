//! 동시 수정. 서버 쪽 [`Hub`] 와 접속한 화면 쪽 [`Replica`] 의 약속을 순수한 계산으로 적었다.
//!
//! 화면은 한 번에 한 묶음의 변경만 보내고(응답을 기다리는 동안 생긴 변경은 모아 둔다), 서버는
//! 보낸 쪽이 보고 있던 판(rev)을 기준으로 병합한다. 통신이 잦아들면 모든 화면이 같은 문서가 된다.

use crate::merge::merge;
use crate::model::Document;
use std::collections::VecDeque;

const HISTORY: usize = 256;

pub struct Hub {
    pub doc: Document,
    pub rev: u64,
    /// 지난 판들. 마지막이 지금 판이다.
    past: VecDeque<(u64, Document)>,
}

impl Hub {
    pub fn new(doc: Document, rev: u64) -> Hub {
        Hub { past: VecDeque::from([(rev, doc.clone())]), doc, rev }
    }
    /// 변경을 합치고 새 판 번호를 매긴다. 기준 판이 너무 오래되어 모르면 `None`.
    pub fn apply(&mut self, base_rev: u64, edit: Document) -> Option<()> {
        let base = &self.past.iter().find(|p| p.0 == base_rev)?.1;
        self.doc = merge(base, &edit, &self.doc);
        self.rev += 1;
        self.past.push_back((self.rev, self.doc.clone()));
        if self.past.len() > HISTORY {
            self.past.pop_front();
        }
        Some(())
    }
}

/// 한 화면이 들고 있는 문서의 사본. 지금 편집 중인 문서(`local`)는 화면이 직접 관리한다.
#[derive(Clone, Default)]
pub struct Replica {
    pub rev: u64,
    server: Document,
    /// 보냈지만 아직 답을 받지 못한 문서
    sent: Option<Document>,
}

impl Replica {
    pub fn new(doc: Document, rev: u64) -> Replica {
        Replica { rev, server: doc, sent: None }
    }
    pub fn assets(&self) -> &std::collections::BTreeMap<String, String> {
        &self.server.assets
    }
    pub fn busy(&self) -> bool {
        self.sent.is_some()
    }
    pub fn is_saved(&self, local: &Document) -> bool {
        self.sent.is_none() && local.same(&self.server)
    }
    /// 보낼 것이 있으면 기준 판 번호와 함께 돌려준다.
    pub fn send(&mut self, local: &Document) -> Option<(u64, Document)> {
        if self.sent.is_some() || local.same(&self.server) {
            return None;
        }
        self.sent = Some(local.clone());
        Some((self.rev, local.clone()))
    }
    /// 서버의 새 판을 받아 `local` 을 갱신한다. `ack` 는 내가 보낸 변경의 답인지 여부.
    pub fn receive(&mut self, rev: u64, doc: Document, ack: bool, local: &Document) -> Document {
        let next = match (self.sent.take(), ack) {
            (Some(sent), true) => merge(&sent, local, &doc),
            (Some(sent), false) => {
                let next = merge(&self.server, local, &doc);
                self.sent = Some(merge(&self.server, &sent, &doc));
                next
            }
            (None, _) => merge(&self.server, local, &doc),
        };
        self.server = doc;
        self.rev = rev;
        next
    }
    /// 끊겼다 다시 이어졌거나 서버가 기준 판을 잊었을 때. 못 보낸 변경은 새 판 위에 얹는다.
    pub fn rejoin(&mut self, rev: u64, doc: Document, local: &Document) -> Document {
        self.sent = None;
        self.receive(rev, doc, false, local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::script::{parse, write};

    /// 통신 지연이 제멋대로인 세 사람이 동시에 고친다. 끝나면 모두 같은 문서여야 하고,
    /// 각자 더한 노드와 단계는 하나도 사라지지 않아야 한다.
    #[test]
    fn everyone_converges_and_nothing_added_is_lost() {
        let mut seed = 11u32;
        let mut rnd = move |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % n
        };
        // 통신에서는 글로 바뀌어 오가므로 여기서도 그렇게 한다.
        let wire = |d: &Document| parse(&write(d)).0;
        for round in 0..60 {
            let start = wire(&parse("절차 \"주문\"\n a -> b \"0\"\n b -> c \"1\"\n절차 \"배달\"\n c -> a").0);
            let mut hub = Hub::new(start.clone(), 1);
            let mut peers: Vec<(Document, Replica)> = (0..3).map(|_| (start.clone(), Replica::new(start.clone(), 1))).collect();
            let mut up: Vec<VecDeque<(u64, Document)>> = vec![VecDeque::new(); 3];
            let mut down: Vec<VecDeque<(u64, Document, bool)>> = vec![VecDeque::new(); 3];
            let mut added: Vec<String> = vec![];
            let mut tick = 0;
            loop {
                tick += 1;
                let quiet = tick > 150;
                let who = rnd(3) as usize;
                match if quiet { 1 + rnd(3) } else { rnd(5) } {
                    0 | 4 => {
                        let tag = format!("새{round}_{tick}");
                        let d = &mut peers[who].0;
                        match rnd(4) {
                            0 => {
                                let id = d.add_node(&tag, Kind::Box, Some(pt(tick as f32, 0.0)));
                                added.push(id);
                            }
                            1 => {
                                let i = rnd(d.procs.len() as u32) as usize;
                                let mut s = Step::new(Act::At(vec!["a".into()]));
                                s.caption = tag.clone();
                                let at = rnd(d.procs[i].steps.len() as u32 + 1) as usize;
                                d.procs[i].steps.insert(at, s);
                                added.push(tag);
                            }
                            2 => {
                                let i = rnd(d.nodes.len() as u32) as usize;
                                d.nodes[i].pos = Some(pt(rnd(500) as f32, rnd(500) as f32));
                            }
                            _ => {
                                let i = rnd(d.nodes.len() as u32) as usize;
                                d.nodes[i].color = Some(Rgb::auto(rnd(7) as usize));
                            }
                        }
                        d.normalize();
                    }
                    1 => {
                        let (local, r) = &mut peers[who];
                        if let Some((rev, d)) = r.send(local) {
                            up[who].push_back((rev, wire(&d)));
                        }
                    }
                    2 => {
                        if let Some((rev, d)) = up[who].pop_front() {
                            hub.apply(rev, d).unwrap();
                            for (i, q) in down.iter_mut().enumerate() {
                                q.push_back((hub.rev, wire(&hub.doc), i == who));
                            }
                        }
                    }
                    _ => {
                        if let Some((rev, d, ack)) = down[who].pop_front() {
                            let (local, r) = &mut peers[who];
                            *local = r.receive(rev, d, ack, local);
                        }
                    }
                }
                let idle = up.iter().all(|q| q.is_empty()) && down.iter().all(|q| q.is_empty());
                if quiet && idle && peers.iter().all(|(l, r)| r.is_saved(l)) {
                    break;
                }
                assert!(tick < 5000, "끝나지 않는다");
            }
            let text = write(&hub.doc);
            for (l, _) in &peers {
                assert_eq!(write(l), text);
            }
            for a in &added {
                assert!(text.contains(a.as_str()), "{a} 가 사라졌다\n{text}");
            }
            // 두 번 들어가지도 않는다.
            for a in added.iter().filter(|a| text.contains(&format!("강조 a \"{a}\""))) {
                assert_eq!(text.matches(&format!("\"{a}\"")).count(), 1, "{a}\n{text}");
            }
        }
    }

    #[test]
    fn work_done_offline_is_kept() {
        let d = parse("절차 \"p\"\n a -> b").0;
        let mut r = Replica::new(d.clone(), 3);
        let mut local = d.clone();
        local.add_node("오프라인", Kind::Box, None);
        local.normalize();
        assert!(r.send(&local).is_some());
        let server = parse("절차 \"p\"\n a -> b\n b -> c").0;
        let merged = r.rejoin(9, server, &local);
        assert!(merged.node("오프라인").is_some() && merged.node("c").is_some());
        assert_eq!(r.send(&merged).map(|s| s.0), Some(9));
    }
}
