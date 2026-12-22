//! 그림판: 보기, 고르기, 옮기기, 잇기, 이름 적기.

use crate::js;
use crate::state::*;
use crate::state::View;
use crate::ui::*;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use sanda_core::scene::Side;
use sanda_core::svg::{esc, Art};
use sanda_core::*;
use std::fmt::Write;
use web_sys::{PointerEvent, WheelEvent};

const GRID: f32 = 10.0;

#[derive(Clone, Debug)]
enum Drag {
    None,
    Pan { from: Pt, view: View },
    Nodes { from: Pt, origin: Vec<(String, Pt)>, tag: String, moved: bool },
    Box { from: Pt, to: Pt, keep: Vec<String> },
    Link { node: String, side: Side, to: Pt, moved: bool },
    Size { id: String, from: Pt, c: Pt, s: Pt, tag: String },
    Pinch { dist: f32, mid: Pt, view: View },
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::Right => "오른쪽",
        Side::Left => "왼쪽",
        Side::Bottom => "아래쪽",
        Side::Top => "위쪽",
    }
}

/// 문서 좌표의 상자를 화면에 붙이는 CSS.
fn place(v: View, c: Pt, w: f32) -> String {
    format!("left:{}px;top:{}px;width:{}px;transform:translate(-50%,-50%) scale({})", c.x * v.k + v.x, c.y * v.k + v.y, w, v.k)
}

#[component]
pub fn Canvas(ed: Ed, #[prop(optional)] show_only: bool) -> impl IntoView {
    let root = NodeRef::<html::Div>::new();
    let drag = RwSignal::new(Drag::None);
    let hover = RwSignal::new(None::<String>);
    let guides = RwSignal::new((None::<f32>, None::<f32>));
    let fingers = StoredValue::new(Vec::<(i32, Pt)>::new());
    let space = RwSignal::new(false);
    let pressed = StoredValue::new(Pt::default());
    let look = Memo::new(move |_| ed.ui.look());

    let local = move |x: i32, y: i32| {
        let r = root.get_untracked().map(|e| e.get_bounding_client_rect());
        r.map_or(Pt::default(), |r| pt(x as f32 - r.left() as f32, y as f32 - r.top() as f32))
    };
    let world = move |p: Pt| {
        let v = ed.view.get_untracked();
        pt((p.x - v.x) / v.k, (p.y - v.y) / v.k)
    };
    let editable = move || !show_only && ed.can_edit.get();

    // 화면 크기가 바뀌거나 맞추라는 신호가 오면 문서 전체가 보이게 한다.
    let fit = move || {
        if let Some(e) = root.get_untracked() {
            let pad = if show_only { [76.0, 40.0, 190.0, 40.0] } else { [84.0, 60.0, 90.0, 60.0] };
            ed.fit(e.client_width() as f32, e.client_height() as f32, pad);
        }
    };
    Effect::new(move |_| {
        ed.refit.track();
        root.track();
        request_animation_frame(fit);
    });
    if show_only {
        let h = window_event_listener(ev::resize, move |_| fit());
        on_cleanup(move || h.remove());
    }

    // ── 그림 ── 바뀐 층만 다시 그린다.
    let focus = Memo::new(move |_| if show_only || ed.showing() { ed.scope.get() } else { Scope::All });
    let art = move |f: &dyn Fn(&Art) -> String| {
        let (scene, look) = (ed.scene.get(), look.get());
        ed.doc.with(|doc| {
            // 장면은 문서에서 계산되므로 둘은 늘 짝이 맞는다. 혹시 어긋난 순간이면 그리지 않는다.
            if scene.nodes.len() != doc.nodes.len() || scene.edges.len() != doc.edges.len() || scene.groups.len() != doc.groups.len() {
                return String::new();
            }
            f(&Art { doc, scene: &scene, look: &look, scope: focus.get() })
        })
    };
    let under = Memo::new(move |_| art(&|a| a.under()));
    let over = Memo::new(move |_| art(&|a| a.over()));
    let moving = Memo::new(move |_| {
        if !ed.showing() && !show_only {
            return (String::new(), String::new());
        }
        let (plan, t) = (ed.plan.get(), ed.t.get());
        let trails = art(&|a| a.trails(&plan, &plan.frame(a.doc, a.scene, t)));
        (trails, art(&|a| a.live(&plan.frame(a.doc, a.scene, t))))
    });
    let numbers = Memo::new(move |_| match ed.proc.get() {
        Some(id) if !show_only && !ed.showing() => art(&|a| a.numbers(id)),
        _ => String::new(),
    });

    // 고른 것과 도우미 선
    let marks = Memo::new(move |_| {
        if show_only {
            return String::new();
        }
        let (scene, l, k) = (ed.scene.get(), look.get(), ed.view.with(|v| v.k));
        let ink = l.ink.hex();
        let mut o = String::new();
        let frame = |r: Rect, color: &str, w: f32, dash: &str| {
            format!(
                "<rect x='{}' y='{}' width='{}' height='{}' rx='14' fill='none' stroke='{color}' stroke-width='{}' {dash}/>",
                r.min.x, r.min.y, r.w(), r.h(), w / k
            )
        };
        ed.doc.with(|d| {
            let boxed = |id: &String| d.index(id).and_then(|i| scene.nodes.get(i)).map(|b| b.rect().grow(7.0));
            for p in ed.peers.get() {
                let c = peer_color(p.conn);
                p.selected.iter().filter_map(boxed).for_each(|r| o += &frame(r.grow(3.0), &c, 2.0, ""));
            }
            let sel = ed.sel.get();
            sel.node_ids().iter().filter_map(boxed).for_each(|r| o += &frame(r, &ink, 1.8, ""));
            if let Some(g) = sel.group(d).and_then(|i| scene.groups.get(i)) {
                o += &frame(g.grow(4.0), &ink, 1.8, "");
            }
            if ed.recording.get() {
                let c = ed.proc.get().and_then(|id| d.proc(id)).map_or(ink.clone(), |p| l.accent(p.color).hex());
                ed.here(d).iter().filter_map(boxed).for_each(|r| o += &frame(r, &c, 3.0, "stroke-dasharray='7 5'"));
            }
            if let Some(r) = sel.edge(d).and_then(|i| scene.edges.get(i)) {
                let c = r.ctrl;
                let _ = write!(
                    o,
                    "<path d='M{} {}C{} {} {} {} {} {}' fill='none' stroke='{ink}' stroke-width='{}' stroke-opacity='.28' stroke-linecap='round'/>",
                    c[0].x, c[0].y, c[1].x, c[1].y, c[2].x, c[2].y, c[3].x, c[3].y, 11.0
                );
            }
        });
        let (gx, gy) = guides.get();
        let b = scene.bounds.grow(400.0);
        if let Some(x) = gx {
            let _ = write!(o, "<path d='M{x} {}V{}' stroke='#e0457b' stroke-width='{}'/>", b.min.y, b.max.y, 1.0 / k);
        }
        if let Some(y) = gy {
            let _ = write!(o, "<path d='M{} {y}H{}' stroke='#e0457b' stroke-width='{}'/>", b.min.x, b.max.x, 1.0 / k);
        }
        match drag.get() {
            Drag::Box { from, to, .. } => {
                let r = Rect::from_corners(from, to);
                let _ = write!(
                    o,
                    "<rect x='{}' y='{}' width='{}' height='{}' fill='{ink}' fill-opacity='.05' stroke='{ink}' stroke-width='{}'/>",
                    r.min.x, r.min.y, r.w(), r.h(), 1.0 / k
                );
            }
            Drag::Link { node, side, to, moved: true } => {
                if let Some(i) = ed.doc.with(|d| d.index(&node)) {
                    let a = scene.nodes[i].c + pt(side.normal().x * scene.nodes[i].s.x, side.normal().y * scene.nodes[i].s.y) * 0.5;
                    let _ = write!(
                        o,
                        "<path d='M{} {}L{} {}' stroke='{ink}' stroke-width='2' stroke-dasharray='6 5'/><circle cx='{}' cy='{}' r='5' fill='{ink}'/>",
                        a.x, a.y, to.x, to.y, to.x, to.y
                    );
                }
            }
            _ => {}
        }
        for p in ed.peers.get() {
            if let Some((x, y)) = p.cursor {
                let (c, s) = (peer_color(p.conn), 1.0 / k);
                let w = scene::text_width(&p.user.name, 12.0) + 14.0;
                let _ = write!(
                    o,
                    "<g transform='translate({x} {y}) scale({s})'><path d='M0 0 4.500 15 8 9 14.500 7z' fill='{c}' stroke='#fff' stroke-width='1.200'/>\
                     <rect x='11' y='13' width='{w}' height='20' rx='10' fill='{c}'/><text x='{}' y='27' font-size='12' font-weight='600' fill='#fff' text-anchor='middle'>{}</text></g>",
                    11.0 + w / 2.0, esc(&p.user.name)
                );
            }
        }
        o
    });

    // ── 손짓 ──
    let begin_nodes = move |p: Pt, ids: Vec<String>| {
        if !ed.can_edit.get_untracked() {
            return;
        }
        let origin = ed.scene.with_untracked(|s| {
            ed.doc.with_untracked(|d| ids.iter().filter_map(|id| Some((id.clone(), s.nodes[d.index(id)?].c))).collect::<Vec<_>>())
        });
        drag.set(Drag::Nodes { from: p, origin, tag: format!("move{}", js::now()), moved: false });
    };

    let down = move |e: PointerEvent| {
        close_pops();
        let s = local(e.client_x(), e.client_y());
        let p = world(s);
        pressed.set_value(s);
        js::blur();
        if let Some(r) = root.get_untracked() {
            let _ = r.set_pointer_capture(e.pointer_id());
        }
        fingers.update_value(|f| {
            f.retain(|f| f.0 != e.pointer_id());
            f.push((e.pointer_id(), s));
        });
        if let [a, b] = fingers.get_value()[..] {
            drag.set(Drag::Pinch { dist: a.1.dist(b.1).max(1.0), mid: a.1.lerp(b.1, 0.5), view: ed.view.get_untracked() });
            return;
        }
        let pan = Drag::Pan { from: s, view: ed.view.get_untracked() };
        if e.button() != 0 || space.get_untracked() || show_only {
            return drag.set(pan);
        }
        let more = e.shift_key() || e.ctrl_key() || e.meta_key();
        let scene = ed.scene.get_untracked();
        let k = ed.view.with_untracked(|v| v.k);
        let doc = ed.doc.get_untracked();
        if ed.recording.get_untracked() {
            match scene.node_at(p) {
                Some(i) => ed.record(&doc.nodes[i].id, e.shift_key()),
                None => drag.set(pan),
            }
            return;
        }
        if let Some(i) = scene.node_at(p) {
            let id = doc.nodes[i].id.clone();
            let mut ids = ed.sel.get_untracked().node_ids().to_vec();
            match (ids.iter().position(|x| *x == id), more) {
                (Some(at), true) => {
                    ids.remove(at);
                }
                (None, true) => ids.push(id),
                (None, false) => ids = vec![id],
                (Some(_), false) => {}
            }
            ed.sel.set(if ids.is_empty() { Sel::None } else { Sel::Nodes(ids.clone()) });
            return begin_nodes(p, ids);
        }
        if let Some(i) = scene.edge_at(&doc, p, 8.0 / k) {
            return ed.sel.set(Sel::of_edge(&doc, i));
        }
        if let Some(i) = scene.group_at(p, 7.0 / k) {
            ed.sel.set(Sel::Group(doc.groups[i].label.clone()));
            return begin_nodes(p, doc.groups[i].members.clone());
        }
        let keep = if more { ed.sel.get_untracked().node_ids().to_vec() } else { vec![] };
        if !more {
            ed.sel.set(Sel::None);
        }
        // 손가락으로는 빈 곳을 밀어 화면을 옮긴다.
        drag.set(if e.pointer_type() == "touch" { pan } else { Drag::Box { from: p, to: p, keep } });
    };

    let moved = move |e: PointerEvent| {
        let s = local(e.client_x(), e.client_y());
        let p = world(s);
        ed.cursor.set(Some(p));
        fingers.update_value(|f| f.iter_mut().filter(|f| f.0 == e.pointer_id()).for_each(|f| f.1 = s));
        let scene = ed.scene.get_untracked();
        match drag.get_untracked() {
            Drag::None => {
                if show_only {
                    return;
                }
                // 손잡이로 옮겨 가는 동안에도 사라지지 않게 조금 넓게 본다.
                let k = ed.view.with_untracked(|v| v.k);
                let over = scene.node_at(p).or_else(|| {
                    let now = hover.get_untracked()?;
                    let i = ed.doc.with_untracked(|d| d.index(&now))?;
                    scene.nodes[i].rect().grow(34.0 / k).contains(p).then_some(i)
                });
                let id = over.and_then(|i| ed.doc.with_untracked(|d| d.nodes.get(i).map(|n| n.id.clone())));
                if hover.get_untracked() != id {
                    hover.set(id);
                }
            }
            Drag::Pan { from, view } => ed.view.set(View { x: view.x + s.x - from.x, y: view.y + s.y - from.y, k: view.k }),
            Drag::Pinch { dist, mid, view } => {
                if let [a, b] = fingers.get_value()[..] {
                    let k = (view.k * a.1.dist(b.1) / dist).clamp(0.08, 5.0);
                    let (f, m) = (k / view.k, a.1.lerp(b.1, 0.5));
                    ed.view.set(View { x: m.x - (mid.x - view.x) * f, y: m.y - (mid.y - view.y) * f, k });
                }
            }
            Drag::Nodes { from, origin, tag, moved } => {
                let k = ed.view.with_untracked(|v| v.k);
                if !moved && (p - from).len() * k < 4.0 {
                    return;
                }
                let mut d = p - from;
                let mut guide = (None, None);
                if !(e.ctrl_key() || e.meta_key()) && !origin.is_empty() {
                    // 다른 노드의 가운데와 맞추고, 아니면 격자에 맞춘다.
                    let lead = origin[0].1;
                    let want = lead + d;
                    let ids: Vec<usize> = ed.doc.with_untracked(|doc| origin.iter().filter_map(|o| doc.index(&o.0)).collect());
                    let others = || scene.nodes.iter().enumerate().filter(|(i, _)| !ids.contains(i)).map(|(_, n)| n.c);
                    let near = |v: f32, all: Vec<f32>| {
                        all.into_iter().map(|x| (x - v, x)).filter(|x| x.0.abs() < 7.0 / k).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                    };
                    let snap = |v: f32| (v / GRID).round() * GRID;
                    let (nx, ny) = (near(want.x, others().map(|c| c.x).collect()), near(want.y, others().map(|c| c.y).collect()));
                    d.x = nx.map_or(snap(want.x), |n| n.1) - lead.x;
                    d.y = ny.map_or(snap(want.y), |n| n.1) - lead.y;
                    guide = (nx.map(|n| n.1), ny.map(|n| n.1));
                }
                guides.set(guide);
                ed.edit(&tag, |doc| {
                    ed.pin(doc);
                    for (id, c) in &origin {
                        if let Some(n) = doc.node_mut(id) {
                            n.pos = Some(pt((c.x + d.x).round(), (c.y + d.y).round()));
                        }
                    }
                });
                if !moved {
                    drag.set(Drag::Nodes { from, origin, tag, moved: true });
                }
            }
            Drag::Box { from, keep, .. } => {
                let r = Rect::from_corners(from, p);
                let mut ids = keep.clone();
                ed.doc.with_untracked(|d| {
                    for (n, b) in d.nodes.iter().zip(&scene.nodes) {
                        if r.intersects(&b.rect()) && !ids.contains(&n.id) {
                            ids.push(n.id.clone());
                        }
                    }
                });
                let next = if ids.is_empty() { Sel::None } else { Sel::Nodes(ids) };
                if ed.sel.get_untracked() != next {
                    ed.sel.set(next);
                }
                drag.set(Drag::Box { from, to: p, keep });
            }
            Drag::Link { node, side, moved, .. } => {
                let far = moved || s.dist(pressed.get_value()) > 5.0;
                hover.set(scene.node_at(p).and_then(|i| ed.doc.with_untracked(|d| d.nodes.get(i).map(|n| n.id.clone()))));
                drag.set(Drag::Link { node, side, to: p, moved: far });
            }
            Drag::Size { id, from, c, s, tag } => {
                let free = e.ctrl_key() || e.meta_key();
                let snap = |v: f32| if free { v.round() } else { (v / GRID).round() * GRID };
                let size = pt(snap(s.x + p.x - from.x).max(60.0), snap(s.y + p.y - from.y).max(36.0));
                ed.edit(&tag, |d| {
                    ed.pin(d);
                    if let Some(n) = d.node_mut(&id) {
                        n.size = Some(size);
                        // 왼쪽 위 모서리는 그대로 둔다.
                        n.pos = Some(c + (size - s) * 0.5);
                    }
                });
            }
        }
    };

    let up = move |e: PointerEvent| {
        fingers.update_value(|f| f.retain(|f| f.0 != e.pointer_id()));
        guides.set((None, None));
        let was = drag.get_untracked();
        drag.set(Drag::None);
        let s = local(e.client_x(), e.client_y());
        let p = world(s);
        let still = s.dist(pressed.get_value()) < 5.0;
        match was {
            Drag::Link { node, side, moved, .. } => {
                if !moved {
                    return ed.create_next(&node, side);
                }
                match ed.scene.get_untracked().node_at(p) {
                    None => ed.create_node(p, Kind::Box, Some(&node)),
                    Some(i) => {
                        let mut made = Sel::None;
                        ed.edit("", |d| {
                            let to = d.nodes[i].id.clone();
                            if to != node {
                                d.edges.push(Edge::new_plain(&node, &to));
                                made = Sel::of_edge(d, d.edges.len() - 1);
                            }
                        });
                        if made != Sel::None {
                            ed.sel.set(made);
                        }
                    }
                }
            }
            Drag::Pan { .. } if show_only && still && e.button() == 0 => {
                let link = ed.scene.get_untracked().node_at(p).and_then(|i| ed.doc.with_untracked(|d| d.nodes[i].link.clone()));
                match link {
                    Some(url) => {
                        let _ = js::window().open_with_url_and_target_and_features(&url, "_blank", "noopener");
                    }
                    None => ed.next(),
                }
            }
            _ => {}
        }
    };

    let double = move |e: ev::MouseEvent| {
        if show_only || ed.recording.get_untracked() || !ed.can_edit.get_untracked() {
            return;
        }
        let p = world(local(e.client_x(), e.client_y()));
        let (scene, doc) = (ed.scene.get_untracked(), ed.doc.get_untracked());
        let k = ed.view.with_untracked(|v| v.k);
        if let Some(i) = scene.node_at(p) {
            ed.editing.set(Some(Sel::Nodes(vec![doc.nodes[i].id.clone()])));
        } else if let Some(i) = scene.edge_at(&doc, p, 8.0 / k) {
            ed.editing.set(Some(Sel::of_edge(&doc, i)));
        } else if let Some(i) = scene.group_at(p, 7.0 / k) {
            ed.editing.set(Some(Sel::Group(doc.groups[i].label.clone())));
        } else {
            ed.create_node(p, Kind::Box, None);
        }
    };

    let wheel = move |e: WheelEvent| {
        e.prevent_default();
        let unit = if e.delta_mode() == 1 { 32.0 } else { 1.0 };
        let (dx, dy) = (e.delta_x() as f32 * unit, e.delta_y() as f32 * unit);
        if e.shift_key() {
            ed.view.update(|v| v.x -= if dx != 0.0 { dx } else { dy });
        } else {
            let s = local(e.client_x(), e.client_y());
            let speed = if e.ctrl_key() { 0.01 } else { 0.0015 };
            ed.zoom_at(s.x, s.y, (-dy * speed).clamp(-0.6, 0.6).exp());
            ed.view.update(|v| v.x -= dx);
        }
    };

    // 스페이스를 누른 채 끌면 화면을 옮기고, 짧게 누르면 재생한다.
    if !show_only {
        let used = StoredValue::new(false);
        let a = window_event_listener(ev::keydown, move |e| {
            if e.code() == "Space" && !js::typing() && ed.mode.get_untracked() == Mode::Edit {
                e.prevent_default();
                if !e.repeat() {
                    space.set(true);
                    used.set_value(false);
                }
            }
        });
        let b = window_event_listener(ev::keyup, move |e| {
            if e.code() == "Space" && space.get_untracked() {
                space.set(false);
                if !used.get_value() {
                    ed.toggle();
                }
            }
        });
        Effect::new(move |_| {
            if matches!(drag.get(), Drag::Pan { .. }) {
                used.set_value(true);
            }
        });
        on_cleanup(move || {
            a.remove();
            b.remove();
        });
    }

    // ── 손잡이 ──
    let handles = move || {
        if !editable() || ed.recording.get() || ed.editing.get().is_some() || ed.playing.get() {
            return None;
        }
        if matches!(drag.get(), Drag::Nodes { moved: true, .. } | Drag::Link { .. } | Drag::Box { .. } | Drag::Pan { .. } | Drag::Pinch { .. }) {
            return None;
        }
        let single = match ed.sel.get() {
            Sel::Nodes(v) if v.len() == 1 => Some(v[0].clone()),
            _ => None,
        };
        let id = hover.get().or(single.clone())?;
        let i = ed.doc.with(|d| d.index(&id))?;
        let b = ed.scene.with(|s| s.nodes.get(i).cloned())?;
        let k = ed.view.with(|v| v.k);
        let r = b.rect();
        let sides = Side::ALL.map(|side| {
            let n = side.normal();
            let c = b.c + pt(n.x * (b.s.x / 2.0 + 19.0 / k), n.y * (b.s.y / 2.0 + 19.0 / k));
            let node = id.clone();
            view! {
                <g class="handle" transform=format!("translate({} {}) scale({})", c.x, c.y, 1.0 / k)
                    on:pointerdown=move |e: PointerEvent| {
                        if e.button() != 0 { return }
                        e.stop_propagation();
                        js::blur();
                        if let Some(r) = root.get_untracked() { let _ = r.set_pointer_capture(e.pointer_id()); }
                        pressed.set_value(local(e.client_x(), e.client_y()));
                        drag.set(Drag::Link { node: node.clone(), side, to: c, moved: false });
                    }>
                    <title>{format!("{}에 이어 만들기. 끌어서 다른 노드와 잇기", side_name(side))}</title>
                    <circle r="13" fill="transparent"/><circle class="dot" r="8.500"/><path d="M-3.600 0h7.200M0-3.600v7.200"/>
                </g>
            }
        });
        let grip = (single.as_ref() == Some(&id)).then(|| {
            let (node, c, s) = (id.clone(), b.c, b.s);
            view! {
                <rect class="grip" x=r.max.x + 7.0 - 5.0 / k y=r.max.y + 7.0 - 5.0 / k width=10.0 / k height=10.0 / k rx=3.0 / k
                    on:pointerdown=move |e: PointerEvent| {
                        e.stop_propagation();
                        if let Some(r) = root.get_untracked() { let _ = r.set_pointer_capture(e.pointer_id()); }
                        let from = world(local(e.client_x(), e.client_y()));
                        drag.set(Drag::Size { id: node.clone(), from, c, s, tag: format!("size{}", js::now()) });
                    }>
                    <title>"끌어서 크기 바꾸기"</title>
                </rect>
            }
        });
        Some(view! { <g>{sides.into_iter().collect_view()}{grip}</g> })
    };

    let transform = move || ed.view.with(|v| format!("translate({} {}) scale({})", v.x, v.y, v.k));
    let grid = move || {
        let v = ed.view.get();
        let step = GRID * 2.0 * v.k * if v.k < 0.5 { 4.0 } else { 1.0 };
        format!("background-size:{step}px {step}px;background-position:{}px {}px", v.x, v.y)
    };
    view! {
        <div node_ref=root class="canvas" class:panning=move || space.get() || matches!(drag.get(), Drag::Pan { .. }) class:recording=move || ed.recording.get()
            class:clean=show_only style=grid
            on:pointerdown=down on:pointermove=moved on:pointerup=up on:pointercancel=up on:dblclick=double
            on:pointerleave=move |_| { ed.cursor.set(None); hover.set(None) }
            on:contextmenu=|e| e.prevent_default()
            on:wheel=wheel>
            <svg class="art" font-family=svg::FONT>
                <g transform=transform>
                    <g inner_html=move || under.get()></g>
                    <g inner_html=move || moving.with(|m| m.0.clone())></g>
                    <g inner_html=move || over.get()></g>
                    <g inner_html=move || numbers.get()></g>
                    <g inner_html=move || moving.with(|m| m.1.clone())></g>
                    <g inner_html=move || marks.get()></g>
                    {handles}
                </g>
            </svg>
            {(!show_only).then(|| view! { <LabelEditor ed /> })}
        </div>
    }
}

pub fn peer_color(conn: u32) -> String {
    Rgb::auto(conn as usize + 2).hex()
}

/// 그림 위에서 바로 이름을 적는 칸.
#[component]
fn LabelEditor(ed: Ed) -> impl IntoView {
    let input = NodeRef::<html::Textarea>::new();
    move || {
        let target = ed.editing.get()?;
        let doc = ed.doc.get_untracked();
        let scene = ed.scene.get_untracked();
        let (text, c, w) = match &target {
            Sel::Nodes(v) => {
                let i = doc.index(v.first()?)?;
                (doc.nodes[i].label.clone(), scene.nodes[i].c, scene.nodes[i].s.x.max(150.0))
            }
            Sel::Edge(..) => {
                let i = target.edge(&doc)?;
                (doc.edges[i].label.clone(), scene.edges[i].label, 160.0)
            }
            Sel::Group(_) => {
                let i = target.group(&doc)?;
                (doc.groups[i].label.clone(), scene.groups[i].min + pt(100.0, 17.0), 180.0)
            }
            Sel::None => return None,
        };
        let fresh = matches!(target, Sel::Nodes(_)) && text.is_empty();
        let is_node = matches!(target, Sel::Nodes(_));
        let old = StoredValue::new(text.clone());
        let target = StoredValue::new(target);
        let finished = StoredValue::new(false);
        let read = move || input.try_get_untracked().flatten().map(|e| e.value().trim().to_string()).unwrap_or_default();

        // 저장하고, 필요하면 이어지는 노드를 만든다.
        let finish = move |keep: bool, then_next: bool| {
            if finished.try_get_value() != Some(false) {
                return;
            }
            finished.set_value(true);
            let text = read();
            ed.editing.set(None);
            match target.get_value() {
                Sel::Nodes(v) => {
                    let id = v[0].clone();
                    if fresh && (!keep || text.is_empty()) {
                        return ed.undo();
                    }
                    let mut now = id.clone();
                    if keep {
                        ed.edit("", |d| {
                            if let Some(n) = d.node_mut(&id) {
                                n.label = text;
                            }
                            now = d.settle_id(&id, &old.get_value());
                        });
                        ed.sel.set(Sel::Nodes(vec![now.clone()]));
                    }
                    if then_next {
                        let side = if ed.doc.with_untracked(|d| d.dir) == Dir::Down { Side::Bottom } else { Side::Right };
                        ed.create_next(&now, side);
                    }
                }
                t @ Sel::Edge(..) if keep => ed.edit("", |d| {
                    if let Some(i) = t.edge(d) {
                        d.edges[i].label = text;
                    }
                }),
                t @ Sel::Group(_) if keep && !text.is_empty() => {
                    ed.edit("", |d| {
                        if let Some(i) = t.group(d) {
                            d.groups[i].label = text.clone();
                        }
                    });
                    ed.sel.set(Sel::Group(text));
                }
                _ => {}
            }
        };
        let grow = move || {
            if let Some(e) = input.try_get_untracked().flatten() {
                let s = web_sys::HtmlElement::style(&e);
                let _ = s.set_property("height", "auto");
                let _ = s.set_property("height", &format!("{}px", e.scroll_height()));
            }
        };
        request_animation_frame(move || {
            if let Some(e) = input.try_get_untracked().flatten() {
                e.set_value(&old.try_get_value().unwrap_or_default());
                let _ = e.focus();
                e.select();
                grow();
            }
        });
        Some(view! {
            <div class="label-edit" style=move || place(ed.view.get(), c, w) on:pointerdown=|e| e.stop_propagation() on:dblclick=|e| e.stop_propagation()>
                <textarea node_ref=input rows="1" spellcheck="false" aria-label="이름"
                    placeholder=if is_node { "이름" } else { "선 설명" }
                    on:input=move |_| grow()
                    on:blur=move |_| finish(true, false)
                    on:keydown=move |e: ev::KeyboardEvent| {
                        e.stop_propagation();
                        // 한글 조합 중의 Enter는 글자를 확정하는 키다.
                        if e.is_composing() { return }
                        match e.key().as_str() {
                            "Enter" if !e.shift_key() || !is_node => { e.prevent_default(); finish(true, false) }
                            "Tab" if is_node => { e.prevent_default(); finish(true, true) }
                            "Escape" => finish(false, false),
                            _ => {}
                        }
                    }></textarea>
                {is_node.then(|| view! { <small><b>"Enter"</b>" 완료 "<b>"Tab"</b>" 이어서 만들기 "<b>"Shift+Enter"</b>" 설명 줄"</small> })}
            </div>
        })
    }
}
