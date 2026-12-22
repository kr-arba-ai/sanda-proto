//! 재생 계획: 절차들을 시간 위에 펼치고, 어느 순간의 장면이든 계산한다.
//!
//! 장면([`Frame`])은 그 순간 보이는 조각([`Prim`])의 목록이다. 편집기, 발표 화면, GIF, 움직이는 SVG가
//! 모두 이 함수 하나로 그림을 만들기 때문에 어디서 봐도 같은 애니메이션이 나온다.

use crate::model::*;
use crate::scene::Scene;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Scope {
    #[default]
    All,
    /// 절차 하나만 처음부터.
    Only(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leg {
    pub edge: usize,
    /// 양방향 선을 거꾸로 탄다.
    pub reverse: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanStep {
    pub t0: f32,
    pub t1: f32,
    /// 이동에 쓰는 시간. 나머지는 도착한 채로 설명을 읽는 시간이다.
    travel: f32,
    pub legs: Vec<Leg>,
    from: Vec<usize>,
    to: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanProc {
    /// `Document::procs` 의 인덱스
    pub proc: usize,
    pub id: u32,
    pub t0: f32,
    pub t1: f32,
    pub steps: Vec<PlanStep>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plan {
    pub procs: Vec<PlanProc>,
    pub total: f32,
    /// 한 단계씩 넘길 때 멈추는 시각들
    pub stops: Vec<f32>,
}

/// 조각의 정체. 시간이 지나도 같은 조각은 같은 키를 가진다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// 지나간 길 (절차, 단계, 갈래)
    Trail(usize, usize, usize),
    /// 절차가 머무는 노드 (절차, 노드)
    Glow(usize, usize),
    /// 강조 단계의 물결 (절차, 단계, 노드)
    Pulse(usize, usize, usize),
    /// 단계가 남긴 표시 (절차, 단계, 노드)
    Badge(usize, usize, usize),
    /// 움직이는 물건 (절차, 단계, 갈래)
    Token(usize, usize, usize),
    /// 설명 (절차, 단계)
    Caption(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prim {
    pub key: Key,
    pub opacity: f32,
    /// 물건의 위치 (Token 에서만 쓴다)
    pub pos: Pt,
    /// 길을 그린 비율, 또는 물결이 퍼진 비율
    pub progress: f32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Frame {
    pub prims: Vec<Prim>,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

const TRAIL: f32 = 0.42;

impl Plan {
    pub fn build(doc: &Document, scene: &Scene, scope: Scope) -> Plan {
        let steps_of = |p: &Procedure, start: f32| {
            let mut t = start;
            let mut out = vec![];
            for s in &p.steps {
                let ids = |v: &[String]| v.iter().filter_map(|n| doc.index(n)).collect::<Vec<_>>();
                let legs: Vec<Leg> = s
                    .legs()
                    .into_iter()
                    .filter(|(a, b)| a != b)
                    .filter_map(|(a, b)| doc.find_edge(a, b))
                    .map(|(edge, reverse)| Leg { edge, reverse })
                    .collect();
                let dur = s.duration();
                // 먼 길은 조금 더 오래 걸리되, 설명을 읽을 틈은 항상 남긴다.
                let far = legs.iter().map(|l| scene.edges[l.edge].len()).fold(0.0, f32::max);
                let travel = if legs.is_empty() { 0.0 } else { (0.65 + far / 620.0).clamp(0.8, 1.9).min(dur * 0.78) };
                let (from, to) = match &s.act {
                    Act::Move { from, to } => (ids(from), ids(to)),
                    Act::At(n) => (vec![], ids(n)),
                    Act::Wait => (vec![], vec![]),
                };
                out.push(PlanStep { t0: t, t1: t + dur, travel, legs, from, to });
                t += dur;
            }
            (out, t)
        };
        let length = |p: &Procedure| p.steps.iter().map(|s| s.duration()).sum::<f32>();
        let start_of = |p: &Procedure| {
            let (mut t, mut cur) = (0.0, p);
            for _ in 0..=doc.procs.len() {
                match cur.start {
                    Start::Time(s) => return t + s.max(0.0),
                    Start::After(id) => match doc.proc(id) {
                        Some(prev) => {
                            t += length(prev);
                            cur = prev;
                        }
                        None => return t,
                    },
                }
            }
            t
        };
        let mut procs = vec![];
        for (i, p) in doc.procs.iter().enumerate() {
            let t0 = match scope {
                Scope::All => start_of(p),
                Scope::Only(id) if id == p.id => 0.0,
                Scope::Only(_) => continue,
            };
            let (steps, t1) = steps_of(p, t0);
            procs.push(PlanProc { proc: i, id: p.id, t0, t1, steps });
        }
        let total = procs.iter().map(|p| p.t1).fold(0.0, f32::max);
        let mut stops: Vec<f32> = procs.iter().flat_map(|p| &p.steps).map(|s| s.t1).collect();
        stops.sort_by(f32::total_cmp);
        // 여러 절차의 단계가 거의 동시에 끝나면 한 번만 멈춘다. 늦은 쪽에 맞춰야 설명이 잘리지 않는다.
        let mut merged: Vec<f32> = vec![];
        for s in stops {
            match merged.last_mut() {
                Some(m) if s - *m < 0.35 => *m = s,
                _ => merged.push(s),
            }
        }
        Plan { procs, total, stops: merged }
    }

    pub fn next_stop(&self, t: f32) -> f32 {
        self.stops.iter().copied().find(|s| *s > t + 0.02).unwrap_or(self.total)
    }
    /// 지금 단계의 처음, 이미 처음 가까이면 앞 단계의 처음.
    pub fn prev_stop(&self, t: f32) -> f32 {
        let marks = std::iter::once(0.0).chain(self.stops.iter().copied());
        marks.filter(|s| *s < t - 0.4 && *s < self.total - 0.02).last().unwrap_or(0.0)
    }
    /// 이 순간 진행 중인 (절차 인덱스, 단계 인덱스)들.
    pub fn current(&self, t: f32) -> Vec<(usize, usize)> {
        self.procs
            .iter()
            .filter_map(|p| {
                let last = t >= self.total;
                let i = p.steps.iter().position(|s| t >= s.t0 && (t < s.t1 || (last && t <= s.t1 + 0.001)))?;
                Some((p.proc, i))
            })
            .collect()
    }

    pub fn frame(&self, doc: &Document, scene: &Scene, t: f32) -> Frame {
        let mut f = Frame::default();
        let t = t.clamp(0.0, self.total);
        for p in self.procs.iter().filter(|p| t >= p.t0 && !p.steps.is_empty()) {
            p.draw(doc, scene, t, self.total, &mut f);
        }
        self.badges(doc, t, &mut f);
        f.prims.retain(|p| p.opacity > 0.004);
        f
    }

    fn badges(&self, doc: &Document, t: f32, f: &mut Frame) {
        let mut shown: Vec<(usize, f32, Prim)> = vec![];
        for p in &self.procs {
            for (i, s) in p.steps.iter().enumerate() {
                let at = s.t0 + s.travel;
                if doc.procs[p.proc].steps[i].mark.is_none() || t < at {
                    continue;
                }
                let pop = smooth((t - at) / 0.25);
                for &node in &s.to {
                    let prim = Prim { key: Key::Badge(p.proc, i, node), opacity: pop, pos: Pt::default(), progress: 1.0 };
                    match shown.iter_mut().find(|b| b.0 == node) {
                        Some(b) if b.1 <= at => *b = (node, at, prim),
                        Some(_) => {}
                        None => shown.push((node, at, prim)),
                    }
                }
            }
        }
        f.prims.extend(shown.into_iter().map(|b| b.2));
    }
}

impl PlanProc {
    fn draw(&self, doc: &Document, scene: &Scene, t: f32, total: f32, f: &mut Frame) {
        let proc = &doc.procs[self.proc];
        let now = self.steps.iter().rposition(|s| t >= s.t0).unwrap_or(0);
        let s = &self.steps[now];
        let since = t - s.t0;
        let after_end = (t - self.t1).max(0.0);
        let ended = after_end > 0.0;
        let prim = |key, opacity, progress| Prim { key, opacity, pos: Pt::default(), progress };

        // 지나온 길. 같은 선은 마지막에 지난 것만 남긴다.
        let mut seen: Vec<usize> = vec![];
        for i in (0..now).rev() {
            for (k, l) in self.steps[i].legs.iter().enumerate() {
                if seen.contains(&l.edge) {
                    continue;
                }
                seen.push(l.edge);
                let fresh = if i + 1 == now { 1.0 - smooth(since / 0.4) } else { 0.0 };
                f.prims.push(prim(Key::Trail(self.proc, i, k), TRAIL + (1.0 - TRAIL) * fresh, 1.0));
            }
        }
        let raw = if s.travel > 0.0 { (since / s.travel).min(1.0) } else { 1.0 };
        let go = smooth(raw);
        let calm = if ended { 1.0 - (1.0 - TRAIL) * smooth(after_end / 0.4) } else { 1.0 };
        for k in 0..s.legs.len() {
            f.prims.push(prim(Key::Trail(self.proc, now, k), calm, go));
        }

        // 머무는 노드의 빛. 앞 단계의 자리에서 이어받는다.
        let here = self.steps[..now].iter().rev().find(|s| !s.to.is_empty()).map_or(&[][..], |s| &s.to[..]);
        let mut glow: Vec<(usize, f32)> = vec![];
        let mut add = |n: usize, o: f32| match glow.iter_mut().find(|g| g.0 == n) {
            Some(g) => g.1 = g.1.max(o),
            None => glow.push((n, o)),
        };
        let quick = smooth(since / 0.25);
        if s.to.is_empty() {
            here.iter().for_each(|&n| add(n, 1.0));
        } else {
            let leave = 1.0 - smooth(raw * 2.5);
            for &n in here {
                add(n, if s.from.contains(&n) { leave } else { 1.0 - quick });
            }
            if !s.legs.is_empty() {
                for &n in &s.from {
                    add(n, if here.contains(&n) { leave } else { quick * leave });
                }
            }
            for &n in &s.to {
                let arrive = if s.legs.is_empty() { quick } else { smooth((raw - 0.8) / 0.2) };
                add(n, if s.legs.is_empty() && here.contains(&n) { 1.0 } else { arrive });
            }
        }
        // 먼저 끝난 절차는 한발 물러난다.
        let rest = if ended { 1.0 - 0.55 * smooth(after_end / 0.6) } else { 1.0 };
        f.prims.extend(glow.into_iter().map(|(n, o)| prim(Key::Glow(self.proc, n), o * rest, 1.0)));

        if s.legs.is_empty() && !ended {
            let wave = since / 1.1;
            for &n in &s.to {
                f.prims.push(prim(Key::Pulse(self.proc, now, n), (1.0 - wave).clamp(0.0, 1.0) * 0.7, wave.min(1.0)));
            }
        }
        if raw < 1.0 {
            for (k, l) in s.legs.iter().enumerate() {
                let at = if l.reverse { 1.0 - go } else { go };
                f.prims.push(Prim {
                    key: Key::Token(self.proc, now, k),
                    opacity: smooth(raw / 0.1) * smooth((1.0 - raw) / 0.12),
                    pos: scene.edges[l.edge].at(at),
                    progress: go,
                });
            }
        }

        // 설명. 앞뒤 단계의 설명이 같으면 깜빡이지 않게 이어 보인다.
        let text = |i: usize| proc.steps.get(i).map(|s| s.caption.as_str());
        if text(now).is_some_and(|c| !c.is_empty()) {
            let fade_in = if now > 0 && text(now - 1) == text(now) { 1.0 } else { smooth(since / 0.2) };
            let last = now + 1 == self.steps.len();
            let fade_out = match () {
                _ if last && self.t1 >= total - 0.001 => 1.0,
                _ if last => 1.0 - smooth(after_end / 0.5),
                _ if text(now + 1) == text(now) => 1.0,
                _ => smooth((s.t1 - t) / 0.12),
            };
            f.prims.push(prim(Key::Caption(self.proc, now), fade_in * fade_out, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::parse;

    fn plan(t: &str, scope: Scope) -> (Document, Scene, Plan) {
        let (d, diags) = parse(t);
        assert!(diags.is_empty(), "{diags:?}");
        let s = Scene::build(&d);
        let p = Plan::build(&d, &s, scope);
        (d, s, p)
    }

    #[test]
    fn procedures_run_together_or_one_after_another() {
        let t = "절차 a\n x->y 2초\n y->z 1초\n절차 b 시작 0.5초\n x->z 1초\n절차 c 이후 a\n z->x 1초";
        let (d, s, p) = plan(t, Scope::All);
        let spans: Vec<_> = p.procs.iter().map(|p| (p.t0, p.t1)).collect();
        assert_eq!(spans, [(0.0, 3.0), (0.5, 1.5), (3.0, 4.0)]);
        assert_eq!(p.total, 4.0);
        assert_eq!(p.stops, [1.5, 2.0, 3.0, 4.0]);
        let solo = Plan::build(&d, &s, Scope::Only(d.procs[2].id));
        assert_eq!((solo.procs.len(), solo.procs[0].t0, solo.total), (1, 0.0, 1.0));
    }

    #[test]
    fn token_travels_from_start_to_end() {
        let (d, s, p) = plan("절차 a\n x -> y, z 3초", Scope::All);
        let at = |t: f32| {
            let f = p.frame(&d, &s, t);
            f.prims.iter().filter(|p| matches!(p.key, Key::Token(..))).map(|p| p.pos).collect::<Vec<_>>()
        };
        let (early, late) = (at(0.1), at(0.8));
        assert_eq!((early.len(), late.len()), (2, 2));
        assert!(early[0].dist(s.edges[0].ctrl[0]) < 12.0);
        assert!(late[0].dist(s.edges[0].ctrl[3]) < late[0].dist(s.edges[0].ctrl[0]));
        assert!(at(2.9).is_empty(), "도착한 뒤에는 노드가 대신 빛난다");
    }

    #[test]
    fn every_moment_is_calm() {
        // 어느 순간에도 값이 갑자기 튀지 않아야 눈이 편하다.
        let t = "절차 a\n x->y \"가\"\n y->z \"가\"\n 강조 z \"나\" 표시 ✅\n 대기 \"다\"\n z->x\n 강조 y\n절차 b 시작 1초\n y->z\n z->y";
        let (d, s, p) = plan(t, Scope::All);
        let mut prev = p.frame(&d, &s, 0.0);
        let dt = 0.01;
        for i in 1..=(p.total / dt) as usize {
            let f = p.frame(&d, &s, i as f32 * dt);
            for a in &f.prims {
                if matches!(a.key, Key::Glow(..) | Key::Caption(..) | Key::Token(..)) {
                    // 설명이 같은 다음 단계는 같은 글을 이어 보여 주는 것이다.
                    let same = |b: &&Prim| match (a.key, b.key) {
                        (Key::Caption(p, i), Key::Caption(q, j)) => d.procs[p].steps[i].caption == d.procs[q].steps[j].caption,
                        _ => a.key == b.key,
                    };
                    let before = prev.prims.iter().find(same);
                    let o = before.map_or(0.0, |b| b.opacity);
                    assert!((a.opacity - o).abs() < 0.25, "{:?} {o} -> {} at {}", a.key, a.opacity, i as f32 * dt);
                }
            }
            prev = f;
        }
    }

    #[test]
    fn badges_replace_each_other() {
        let (d, s, p) = plan("절차 a\n 강조 x 표시 ⏳\n x->y\n y->x 표시 ✅", Scope::All);
        let end = p.frame(&d, &s, p.total);
        let badges: Vec<_> = end.prims.iter().filter(|p| matches!(p.key, Key::Badge(..))).map(|p| p.key).collect();
        assert_eq!(badges, [Key::Badge(0, 2, 0)]);
    }

    #[test]
    fn stepping_visits_every_stop() {
        let (_, _, p) = plan("절차 a\n x->y\n y->z\n z->x", Scope::All);
        let mut t = 0.0;
        let mut n = 0;
        while t < p.total {
            t = p.next_stop(t);
            n += 1;
        }
        assert_eq!(n, 3);
        assert_eq!(p.prev_stop(p.total), p.stops[1]);
        assert_eq!(p.prev_stop(p.stops[0] + 0.1), 0.0);
        assert_eq!(p.current(p.total), [(0, 2)]);
        assert_eq!(p.current(0.0), [(0, 0)]);
    }
}
