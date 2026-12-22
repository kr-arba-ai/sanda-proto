//! 편집기의 상태와, 문서를 고치는 모든 길.

use crate::js;
use crate::live::Live;
use leptos::prelude::*;
use sanda_core::merge::merge;
use sanda_core::*;
use sanda_wire::Peer;
use std::sync::Arc;

/// 화면 전체가 함께 쓰는 것.
#[derive(Clone, Copy)]
pub struct Ui {
    pub dark: RwSignal<bool>,
    toast: RwSignal<Option<(u32, String)>>,
    /// 되돌릴 수 없는 일을 하기 전에 묻는 말과, 그렇다고 했을 때 할 일
    pub ask: RwSignal<Option<(String, Callback<()>)>>,
}

impl Ui {
    pub fn new() -> Ui {
        let system = js::window().match_media("(prefers-color-scheme: dark)").ok().flatten().is_some_and(|m| m.matches());
        let dark = RwSignal::new(js::load("sanda.dark").map_or(system, |v| v == "1"));
        Effect::new(move |_| {
            if let Some(e) = js::document().document_element() {
                let _ = e.set_attribute("data-look", if dark.get() { "dark" } else { "light" });
            }
        });
        Ui { dark, toast: RwSignal::new(None), ask: RwSignal::new(None) }
    }
    pub fn toggle_dark(&self) {
        self.dark.update(|d| *d = !*d);
        js::save("sanda.dark", if self.dark.get_untracked() { "1" } else { "0" });
    }
    pub fn say(&self, msg: impl Into<String>) {
        let id = self.toast.get_untracked().map_or(1, |t| t.0 + 1);
        self.toast.set(Some((id, msg.into())));
        let toast = self.toast;
        js::after(3600, move || {
            if toast.try_get_untracked().flatten().is_some_and(|t| t.0 == id) {
                toast.set(None);
            }
        });
    }
    pub fn toast_text(&self) -> Option<String> {
        self.toast.get().map(|t| t.1)
    }
    pub fn look(&self) -> svg::Look {
        if self.dark.get() { svg::DARK } else { svg::LIGHT }
    }
}

pub fn ui() -> Ui {
    expect_context::<Ui>()
}

/// 고른 것. 문서가 바뀌어도 가리키는 대상이 어긋나지 않도록 번호 대신 이름으로 기억한다.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Sel {
    #[default]
    None,
    Nodes(Vec<String>),
    /// 출발, 도착, 같은 쌍 가운데 몇 번째
    Edge(String, String, usize),
    Group(String),
}

impl Sel {
    pub fn node_ids(&self) -> &[String] {
        match self {
            Sel::Nodes(v) => v,
            _ => &[],
        }
    }
    pub fn of_edge(d: &Document, i: usize) -> Sel {
        let e = &d.edges[i];
        let nth = d.edges[..i].iter().filter(|o| o.from == e.from && o.to == e.to).count();
        Sel::Edge(e.from.clone(), e.to.clone(), nth)
    }
    pub fn edge(&self, d: &Document) -> Option<usize> {
        let Sel::Edge(a, b, nth) = self else { return None };
        d.edges.iter().enumerate().filter(|(_, e)| e.from == *a && e.to == *b).nth(*nth).map(|e| e.0)
    }
    pub fn group(&self, d: &Document) -> Option<usize> {
        let Sel::Group(l) = self else { return None };
        d.groups.iter().position(|g| g.label == *l)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

#[derive(Clone)]
struct Change {
    tag: String,
    at: f64,
    before: Document,
    after: Document,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Edit,
    Present,
}

/// 문서를 어디에 두고 있는가.
#[derive(Clone, PartialEq, Debug)]
pub enum Home {
    /// 이 브라우저
    Local(String),
    /// 서버의 문서 id
    Server(String),
    /// 내보낸 HTML 안에 담긴 문서
    Embedded,
}

#[derive(Clone, Copy)]
pub struct Ed {
    pub ui: Ui,
    pub home: StoredValue<Home>,
    pub doc: RwSignal<Document>,
    pub scene: Memo<Arc<Scene>>,
    pub plan: Memo<Arc<Plan>>,
    pub can_edit: RwSignal<bool>,
    pub mode: RwSignal<Mode>,

    pub sel: RwSignal<Sel>,
    /// 고른 절차와 단계
    pub proc: RwSignal<Option<u32>>,
    pub step: RwSignal<Option<usize>>,
    /// 노드를 눌러 단계를 만드는 중
    pub recording: RwSignal<bool>,
    /// 기록을 시작할 때 처음 누른 노드
    pub record_from: RwSignal<Option<String>>,
    pub editing: RwSignal<Option<Sel>>,

    pub scope: RwSignal<Scope>,
    pub t: RwSignal<f32>,
    pub playing: RwSignal<bool>,
    pub speed: RwSignal<f32>,
    pub looped: RwSignal<bool>,
    /// 단계마다 멈춘다 (수업용)
    pub stepping: RwSignal<bool>,
    stop_at: StoredValue<Option<f32>>,
    loop_id: StoredValue<u32>,

    pub view: RwSignal<View>,
    /// 화면을 문서에 맞추라는 신호
    pub refit: RwSignal<u32>,

    undo: RwSignal<Vec<Change>>,
    redo: RwSignal<Vec<Change>>,

    pub live: StoredValue<Option<Live>, LocalStorage>,
    pub peers: RwSignal<Vec<Peer>>,
    /// 문서 좌표로 본 내 커서. 함께 보는 사람에게 보낸다.
    pub cursor: RwSignal<Option<Pt>>,
    /// 저장 상태를 알리는 짧은 글
    pub status: RwSignal<String>,
}

impl Ed {
    pub fn new(ui: Ui, home: Home, doc: Document) -> Ed {
        let first = doc.procs.first().map(|p| p.id);
        let doc = RwSignal::new(doc);
        let scope = RwSignal::new(Scope::All);
        let scene = Memo::new(move |_| Arc::new(doc.with(Scene::build)));
        let plan = Memo::new(move |_| {
            let s = scene.get();
            Arc::new(doc.with(|d| Plan::build(d, &s, scope.get())))
        });
        Ed {
            ui,
            home: StoredValue::new(home),
            doc,
            scene,
            plan,
            can_edit: RwSignal::new(true),
            mode: RwSignal::new(Mode::Edit),
            sel: RwSignal::new(Sel::None),
            proc: RwSignal::new(first),
            step: RwSignal::new(None),
            recording: RwSignal::new(false),
            record_from: RwSignal::new(None),
            editing: RwSignal::new(None),
            scope,
            t: RwSignal::new(0.0),
            playing: RwSignal::new(false),
            speed: RwSignal::new(1.0),
            looped: RwSignal::new(false),
            stepping: RwSignal::new(false),
            stop_at: StoredValue::new(None),
            loop_id: StoredValue::new(0),
            view: RwSignal::new(View { x: 0.0, y: 0.0, k: 1.0 }),
            refit: RwSignal::new(0),
            undo: RwSignal::new(vec![]),
            redo: RwSignal::new(vec![]),
            live: StoredValue::new_local(None),
            peers: RwSignal::new(vec![]),
            cursor: RwSignal::new(None),
            status: RwSignal::new(String::new()),
        }
    }

    // ───────── 고치기 ─────────

    /// 문서를 고치는 유일한 길. `tag` 가 같은 변경이 잇따르면 실행 취소 한 번으로 묶는다.
    pub fn edit(&self, tag: &str, f: impl FnOnce(&mut Document)) {
        if !self.can_edit.get_untracked() {
            return self.ui.say("보기만 할 수 있는 문서예요");
        }
        let before = self.doc.get_untracked();
        let mut after = before.clone();
        f(&mut after);
        after.normalize();
        if after == before {
            return;
        }
        let at = js::now();
        self.undo.update(|u| match u.last_mut() {
            Some(c) if !tag.is_empty() && c.tag == tag && at - c.at < 1200.0 => {
                c.after = after.clone();
                c.at = at;
            }
            _ => {
                u.push(Change { tag: tag.into(), at, before, after: after.clone() });
                if u.len() > 200 {
                    u.remove(0);
                }
            }
        });
        self.redo.update(|r| r.clear());
        self.doc.set(after);
        self.keep_selection();
    }

    /// 다른 사람의 변경이 합쳐진 문서를 받는다. 실행 취소는 내 변경만 되돌린다.
    pub fn receive(&self, d: Document) {
        self.undo.update(|u| {
            if let Some(c) = u.last_mut() {
                c.tag.clear();
            }
        });
        if self.doc.with_untracked(|cur| *cur != d) {
            self.doc.set(d);
            self.keep_selection();
        }
    }

    /// 사라진 것을 가리키는 선택을 정리한다.
    fn keep_selection(&self) {
        self.doc.with_untracked(|d| {
            let sel = self.sel.get_untracked();
            let next = match &sel {
                Sel::Nodes(v) => {
                    let v: Vec<String> = v.iter().filter(|n| d.node(n).is_some()).cloned().collect();
                    if v.is_empty() { Sel::None } else { Sel::Nodes(v) }
                }
                Sel::Edge(..) if sel.edge(d).is_none() => Sel::None,
                Sel::Group(_) if sel.group(d).is_none() => Sel::None,
                s => s.clone(),
            };
            if next != sel {
                self.sel.set(next);
            }
            let alive = |id: &u32| d.proc(*id).is_some();
            if !self.proc.get_untracked().as_ref().is_some_and(alive) {
                let first = d.procs.first().map(|p| p.id);
                if self.proc.get_untracked() != first {
                    self.proc.set(first);
                }
                self.step.set(None);
                if first.is_none() {
                    self.recording.set(false);
                }
            }
            if let Scope::Only(id) = self.scope.get_untracked() {
                if !alive(&id) {
                    self.scope.set(Scope::All);
                }
            }
        });
        let total = self.plan.with_untracked(|p| p.total);
        if self.t.get_untracked() > total {
            self.t.set(total);
        }
    }

    pub fn can_undo(&self) -> bool {
        self.undo.with(|u| !u.is_empty())
    }
    pub fn can_redo(&self) -> bool {
        self.redo.with(|u| !u.is_empty())
    }
    pub fn undo(&self) {
        self.travel(self.undo, self.redo, |c, now| merge(&c.after, &c.before, now));
    }
    pub fn redo(&self) {
        self.travel(self.redo, self.undo, |c, now| merge(&c.before, &c.after, now));
    }
    /// 그 사이 다른 사람이 고친 것은 두고, 내 변경만 되돌리거나 되살린다.
    fn travel(&self, from: RwSignal<Vec<Change>>, to: RwSignal<Vec<Change>>, f: impl Fn(&Change, &Document) -> Document) {
        if !self.can_edit.get_untracked() {
            return;
        }
        if let Some(mut c) = from.try_update(|v| v.pop()).flatten() {
            let next = self.doc.with_untracked(|d| f(&c, d));
            self.doc.set(next);
            c.tag.clear();
            to.update(|v| v.push(c));
            self.keep_selection();
        }
    }

    /// 자동 배치된 자리를 그대로 굳힌다. 하나를 옮겨도 나머지가 움직이지 않는다.
    pub fn pin(&self, d: &mut Document) {
        self.scene.with_untracked(|s| {
            for (n, b) in d.nodes.iter_mut().zip(&s.nodes) {
                n.pos.get_or_insert(pt(b.c.x.round(), b.c.y.round()));
            }
        });
    }

    pub fn arrange(&self) {
        self.edit("", |d| d.nodes.iter_mut().for_each(|n| n.pos = None));
        self.refit.update(|n| *n += 1);
    }

    pub fn delete_selection(&self) {
        let sel = self.sel.get_untracked();
        match &sel {
            Sel::None => {}
            Sel::Nodes(ids) => self.edit("", |d| {
                self.pin(d);
                ids.iter().for_each(|id| d.remove_node(id))
            }),
            Sel::Edge(..) => {
                let mut lost = 0;
                self.edit("", |d| {
                    if let Some(i) = sel.edge(d) {
                        lost = d.remove_edge(i)
                    }
                });
                if lost > 0 {
                    self.ui.say(format!("선과 함께 그 선을 지나던 단계 {lost}개도 지웠어요. Ctrl+Z로 되돌릴 수 있어요"));
                }
            }
            Sel::Group(_) => self.edit("", |d| {
                if let Some(i) = sel.group(d) {
                    d.groups.remove(i);
                }
            }),
        }
    }

    pub fn make_group(&self) {
        let ids = self.sel.get_untracked().node_ids().to_vec();
        if ids.is_empty() {
            return;
        }
        let mut label = String::new();
        self.edit("", |d| {
            self.pin(d);
            for g in &mut d.groups {
                g.members.retain(|m| !ids.contains(m));
            }
            d.groups.retain(|g| !g.members.is_empty());
            label = (1..).map(|i| if i == 1 { "그룹".into() } else { format!("그룹 {i}") }).find(|l| d.groups.iter().all(|g| g.label != *l)).unwrap_or_default();
            d.groups.push(Group { label: label.clone(), members: ids, ..Default::default() });
        });
        self.sel.set(Sel::Group(label.clone()));
        self.editing.set(Some(Sel::Group(label)));
    }

    /// 새 노드를 만들고 바로 이름을 적게 한다. `from` 이 있으면 선으로 잇는다.
    pub fn create_node(&self, at: Pt, kind: Kind, from: Option<&str>) {
        if !self.can_edit.get_untracked() {
            return;
        }
        let mut id = String::new();
        self.edit("", |d| {
            self.pin(d);
            id = d.add_node("", kind, Some(pt(at.x.round(), at.y.round())));
            if let Some(from) = from {
                d.edges.push(Edge::new_plain(from, &id));
            }
        });
        self.sel.set(Sel::Nodes(vec![id.clone()]));
        self.editing.set(Some(Sel::Nodes(vec![id])));
    }

    /// `from` 의 한쪽 옆 빈자리에 이어지는 노드를 만든다.
    pub fn create_next(&self, from: &str, side: scene::Side) {
        let spot = self.scene.with_untracked(|s| {
            let i = self.doc.with_untracked(|d| d.index(from))?;
            let me = &s.nodes[i];
            let n = side.normal();
            let across = pt(n.y.abs(), n.x.abs());
            let size = pt(110.0, 48.0);
            let far = me.c + pt(n.x * (me.s.x / 2.0 + 90.0 + size.x / 2.0), n.y * (me.s.y / 2.0 + 64.0 + size.y / 2.0));
            [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, 5.0, 6.0]
                .into_iter()
                .map(|k| far + pt(across.x * k * 150.0, across.y * k * 84.0))
                .find(|c| {
                    let r = Rect::from_center(*c, size).grow(14.0);
                    s.nodes.iter().all(|o| !o.rect().intersects(&r))
                })
                .or(Some(far))
        });
        if let Some(p) = spot {
            self.create_node(p, Kind::Box, Some(from));
        }
    }

    // ───────── 절차 ─────────

    pub fn add_proc(&self) -> u32 {
        let mut id = 0;
        self.edit("", |d| {
            let name = if d.procs.is_empty() { "절차".into() } else { format!("절차 {}", d.procs.len() + 1) };
            id = d.add_proc(&name)
        });
        self.proc.set(Some(id));
        self.step.set(None);
        id
    }

    pub fn start_recording(&self) {
        if self.proc.get_untracked().is_none() {
            self.add_proc();
        }
        self.stop();
        self.sel.set(Sel::None);
        self.editing.set(None);
        self.record_from.set(None);
        self.recording.set(true);
    }

    /// 절차가 지금 있는 곳 (마지막 단계가 끝난 노드들).
    pub fn here(&self, d: &Document) -> Vec<String> {
        let p = self.proc.get().and_then(|id| d.proc(id));
        p.and_then(|p| p.steps.iter().rev().map(|s| s.ends_at()).find(|e| !e.is_empty()))
            .map(|e| e.to_vec())
            .or_else(|| self.record_from.get().map(|n| vec![n]))
            .unwrap_or_default()
    }

    /// 기록 중에 노드를 눌렀다. `also` 는 앞 단계에 동시에 가는 곳으로 더하라는 뜻.
    pub fn record(&self, id: &str, also: bool) {
        let Some(pid) = self.proc.get_untracked() else { return };
        let here = untrack(|| self.doc.with(|d| self.here(d)));
        if here.is_empty() {
            return self.record_from.set(Some(id.to_string()));
        }
        let mut at = 0;
        self.edit("", |d| {
            self.pin(d);
            let Some(p) = d.proc_mut(pid) else { return };
            match p.steps.last_mut().map(|s| &mut s.act) {
                Some(Act::Move { to: v, .. } | Act::At(v)) if also => {
                    if !v.iter().any(|n| n == id) {
                        v.push(id.to_string());
                    }
                }
                _ if here == [id] => p.steps.push(Step::new(Act::At(vec![id.into()]))),
                _ => p.steps.push(Step::new(Act::Move { from: here, to: vec![id.into()] })),
            }
            at = p.steps.len() - 1;
        });
        self.record_from.set(None);
        self.step.set(Some(at));
    }

    pub fn edit_step(&self, proc: u32, step: usize, tag: &str, f: impl FnOnce(&mut Step)) {
        self.edit(&format!("{tag}{proc}.{step}"), |d| {
            if let Some(s) = d.proc_mut(proc).and_then(|p| p.steps.get_mut(step)) {
                f(s)
            }
        });
    }

    /// 단계를 골라 그 구간만 보여 준다.
    pub fn preview_step(&self, proc: u32, step: usize) {
        self.proc.set(Some(proc));
        self.step.set(Some(step));
        if !matches!(self.scope.get_untracked(), Scope::All) && self.scope.get_untracked() != Scope::Only(proc) {
            self.scope.set(Scope::Only(proc));
        }
        let span = self.plan.with_untracked(|p| {
            p.procs.iter().find(|p| p.id == proc).and_then(|p| p.steps.get(step)).map(|s| (s.t0, s.t1))
        });
        if let Some((a, b)) = span {
            self.t.set(a);
            self.run(Some(b - 0.01));
        }
    }

    // ───────── 재생 ─────────

    pub fn total(&self) -> f32 {
        self.plan.with(|p| p.total)
    }

    /// 움직이는 그림을 보여 주고 있는가 (멈춰 있어도 처음이 아니면 그렇다).
    pub fn showing(&self) -> bool {
        self.playing.get() || self.t.get() > 0.0
    }

    fn run(&self, until: Option<f32>) {
        self.recording.set(false);
        self.stop_at.set_value(until);
        self.playing.set(true);
        self.loop_id.update_value(|i| *i += 1);
        self.tick(self.loop_id.get_value(), js::now(), 0.0);
    }

    fn tick(self, id: u32, last: f64, rest: f32) {
        request_animation_frame(move || {
            // 화면을 떠났으면 신호가 사라져 있다.
            if self.loop_id.try_get_value() != Some(id) || self.playing.try_get_untracked() != Some(true) {
                return;
            }
            let now = js::now();
            let dt = ((now - last) / 1000.0).min(0.1) as f32 * self.speed.get_untracked();
            let total = self.plan.with_untracked(|p| p.total);
            let t = self.t.get_untracked();
            let end = self.stop_at.get_value().unwrap_or(total).min(total);
            let mut rest = rest;
            if t + dt < end {
                self.t.set(t + dt);
            } else {
                self.t.set(end);
                if end < total || !self.looped.get_untracked() || self.stop_at.get_value().is_some() {
                    return self.playing.set(false);
                }
                rest += dt;
                if rest > 1.3 {
                    rest = 0.0;
                    self.t.set(0.0);
                }
            }
            self.tick(id, now, rest);
        });
    }

    pub fn play(&self) {
        let (total, next) = self.plan.with_untracked(|p| {
            let t = self.t.get_untracked();
            (p.total, p.next_stop(if t >= p.total - 0.02 { 0.0 } else { t }))
        });
        if total <= 0.0 {
            return self.ui.say("아직 재생할 단계가 없어요. 절차에 단계를 넣어 주세요");
        }
        if self.t.get_untracked() >= total - 0.02 {
            self.t.set(0.0);
        }
        self.run(self.stepping.get_untracked().then_some(next));
    }
    pub fn toggle(&self) {
        if self.playing.get_untracked() { self.playing.set(false) } else { self.play() }
    }
    pub fn stop(&self) {
        self.playing.set(false);
        self.t.set(0.0);
    }
    pub fn seek(&self, t: f32) {
        self.playing.set(false);
        self.t.set(t.clamp(0.0, self.plan.with_untracked(|p| p.total)));
    }
    /// 다음 단계를 재생하고 그 끝에서 멈춘다. 재생 중이면 바로 단계 끝으로 간다.
    pub fn next(&self) {
        let t = self.t.get_untracked();
        let (stop, total) = self.plan.with_untracked(|p| (p.next_stop(t), p.total));
        if total <= 0.0 || t >= total {
            return;
        }
        if self.playing.get_untracked() {
            self.seek(stop);
        } else {
            self.run(Some(stop));
        }
    }
    pub fn prev(&self) {
        self.seek(self.plan.with_untracked(|p| p.prev_stop(self.t.get_untracked())));
    }
    pub fn solo(&self, id: u32) {
        self.scope.set(Scope::Only(id));
        self.proc.set(Some(id));
        self.t.set(0.0);
        self.play();
    }
    pub fn set_scope(&self, s: Scope) {
        self.playing.set(false);
        self.scope.set(s);
        self.t.set(0.0);
    }

    // ───────── 보기 ─────────

    pub fn fit(&self, w: f32, h: f32, pad: [f32; 4]) {
        let b = self.scene.with_untracked(|s| s.bounds);
        let [top, right, bottom, left] = pad;
        let (aw, ah) = ((w - left - right).max(80.0), (h - top - bottom).max(80.0));
        let max = if self.mode.get_untracked() == Mode::Present { 2.2 } else { 1.35 };
        let k = (aw / b.w().max(1.0)).min(ah / b.h().max(1.0)).clamp(0.08, max);
        let c = b.center();
        self.view.set(View { x: left + aw / 2.0 - c.x * k, y: top + ah / 2.0 - c.y * k, k });
    }
    pub fn zoom_at(&self, x: f32, y: f32, factor: f32) {
        self.view.update(|v| {
            let k = (v.k * factor).clamp(0.08, 5.0);
            let f = k / v.k;
            *v = View { x: x - (x - v.x) * f, y: y - (y - v.y) * f, k };
        });
    }
}
