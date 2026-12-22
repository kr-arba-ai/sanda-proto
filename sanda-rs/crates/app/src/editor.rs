//! 편집 화면 전체: 위쪽 막대, 그림판, 양옆 판, 시간표, 단축키.

use crate::canvas::{peer_color, Canvas};
use crate::dock::Dock;
use crate::export::{file_name, ExportDialog};
use crate::home::{self, ShareDialog};
use crate::js;
use crate::panel::{put_image, shape_icon, Inspector, RecordBar, Side};
use crate::present::{Captions, Present};
use crate::state::*;
use crate::ui::*;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use sanda_core::*;
use sanda_wire as wire;
use std::collections::HashMap;

// ───────────────────────── 복사와 붙여넣기 ─────────────────────────

/// 고른 노드와 그 사이의 선만 담은 문서.
fn cut_out(ed: Ed) -> Option<Document> {
    let ids = ed.sel.get_untracked().node_ids().to_vec();
    if ids.is_empty() {
        return None;
    }
    let mut d = ed.doc.get_untracked();
    ed.pin(&mut d);
    d.title = String::new();
    d.tail.clear();
    d.procs.clear();
    d.nodes.retain(|n| ids.contains(&n.id));
    d.edges.retain(|e| ids.contains(&e.from) && ids.contains(&e.to));
    d.groups.retain(|g| g.members.iter().all(|m| ids.contains(m)));
    d.prune_assets();
    Some(d)
}

/// 다른 문서를 지금 문서에 더한다. 이름이 겹쳐도 새 노드로 들어온다.
pub fn insert(ed: Ed, src: Document, shift: Pt, center: Option<Pt>) {
    let scene = Scene::build(&src);
    let mid = scene.bounds.center();
    let by = center.map_or(shift, |c| pt(((c.x - mid.x) / 10.0).round() * 10.0, ((c.y - mid.y) / 10.0).round() * 10.0));
    let mut made = vec![];
    ed.edit("", |d| {
        ed.pin(d);
        let mut names: HashMap<String, String> = HashMap::new();
        d.assets.extend(src.assets.clone());
        for (n, b) in src.nodes.iter().zip(&scene.nodes) {
            let id = d.add_node(&n.label, n.kind, Some(pt((b.c.x + by.x).round(), (b.c.y + by.y).round())));
            if let Some(m) = d.node_mut(&id) {
                let pos = m.pos;
                *m = n.clone();
                m.id = id.clone();
                m.pos = pos;
            }
            names.insert(n.id.clone(), id.clone());
            made.push(id);
        }
        let to = |v: &[String]| v.iter().filter_map(|x| names.get(x).cloned()).collect::<Vec<_>>();
        for e in &src.edges {
            if let (Some(a), Some(b)) = (names.get(&e.from), names.get(&e.to)) {
                d.edges.push(Edge { from: a.clone(), to: b.clone(), ..e.clone() });
            }
        }
        for g in &src.groups {
            let label = (1..).map(|i| if i == 1 { g.label.clone() } else { format!("{} {i}", g.label) }).find(|l| d.groups.iter().all(|x| x.label != *l)).unwrap_or_default();
            d.groups.push(Group { label, members: to(&g.members), ..g.clone() });
        }
        let mut procs = HashMap::new();
        for p in &src.procs {
            let id = d.add_proc(&d.unique_proc_name(&p.name, None));
            procs.insert(p.id, id);
            let steps = p.steps.iter().map(|s| {
                let mut s = s.clone();
                match &mut s.act {
                    Act::Move { from, to: t } => (*from, *t) = (to(from), to(t)),
                    Act::At(v) => *v = to(v),
                    Act::Wait => {}
                }
                s
            });
            let steps: Vec<Step> = steps.collect();
            if let Some(q) = d.proc_mut(id) {
                (q.steps, q.icon) = (steps, p.icon.clone());
                q.start = match p.start {
                    Start::After(o) => procs.get(&o).map_or(Start::Time(0.0), |o| Start::After(*o)),
                    t => t,
                };
            }
        }
        d.ensure_edges();
    });
    if !made.is_empty() {
        ed.sel.set(Sel::Nodes(made));
    }
}

pub fn duplicate(ed: Ed) {
    if let Some(d) = cut_out(ed) {
        insert(ed, d, pt(30.0, 30.0), None);
    }
}

fn middle(ed: Ed) -> Pt {
    let size = js::document().query_selector(".canvas").ok().flatten().map(|e| (e.client_width() as f32, e.client_height() as f32)).unwrap_or((800.0, 600.0));
    let v = ed.view.get_untracked();
    pt((size.0 / 2.0 - v.x) / v.k, (size.1 / 2.0 - v.y) / v.k)
}

/// 화면 가운데 근처의 빈자리.
fn free_spot(ed: Ed) -> Pt {
    let m = middle(ed);
    let m = pt((m.x / 10.0).round() * 10.0, (m.y / 10.0).round() * 10.0);
    ed.scene.with_untracked(|s| {
        (0..40)
            .map(|i| m + pt((i % 5) as f32 * 40.0, (i / 5) as f32 * 80.0 + (i % 5) as f32 * 20.0))
            .find(|p| s.nodes.iter().all(|n| !n.rect().intersects(&Rect::from_center(*p, pt(130.0, 60.0)))))
            .unwrap_or(m)
    })
}

// ───────────────────────── 단축키 ─────────────────────────

fn keyboard(ed: Ed, help: RwSignal<bool>) {
    let down = window_event_listener(ev::keydown, move |e| {
        // 창이 떠 있으면 그 창의 일이다.
        if ed.mode.get_untracked() == Mode::Present || matches!(js::document().query_selector(".veil"), Ok(Some(_))) {
            return;
        }
        let ctrl = e.ctrl_key() || e.meta_key();
        let code = e.code();
        // 저장과 실행 취소는 글을 적는 중에도 같은 뜻이어야 한다.
        if ctrl && code == "KeyS" {
            e.prevent_default();
            return ed.ui.say("고칠 때마다 저절로 저장돼요");
        }
        if ctrl && code == "KeyZ" && ed.editing.get_untracked().is_none() {
            e.prevent_default();
            return if e.shift_key() { ed.redo() } else { ed.undo() };
        }
        if js::typing() {
            return;
        }
        let picked = ed.sel.get_untracked();
        match code.as_str() {
            "KeyY" if ctrl => {
                e.prevent_default();
                ed.redo()
            }
            "KeyA" if ctrl => {
                e.prevent_default();
                ed.sel.set(Sel::Nodes(ed.doc.with_untracked(|d| d.nodes.iter().map(|n| n.id.clone()).collect())))
            }
            "KeyD" if ctrl => {
                e.prevent_default();
                duplicate(ed)
            }
            _ if ctrl || e.alt_key() => {}
            "Delete" | "Backspace" => ed.delete_selection(),
            "Escape" => {
                if ed.recording.get_untracked() {
                    ed.recording.set(false)
                } else if ed.showing() {
                    ed.stop()
                } else {
                    ed.sel.set(Sel::None)
                }
                close_pops();
            }
            "Enter" | "F2" if picked != Sel::None => {
                e.prevent_default();
                ed.editing.set(Some(picked))
            }
            "Tab" => {
                if let [id] = picked.node_ids() {
                    e.prevent_default();
                    let side = if ed.doc.with_untracked(|d| d.dir) == Dir::Down { scene::Side::Bottom } else { scene::Side::Right };
                    ed.create_next(id, side)
                }
            }
            "KeyG" => ed.make_group(),
            "KeyR" => if ed.recording.get_untracked() { ed.recording.set(false) } else if ed.can_edit.get_untracked() { ed.start_recording() },
            "KeyN" if ed.can_edit.get_untracked() => {
                e.prevent_default();
                ed.create_node(free_spot(ed), Kind::Box, None)
            }
            "KeyP" => ed.mode.set(Mode::Present),
            "KeyF" => ed.refit.update(|n| *n += 1),
            "Home" => ed.stop(),
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => {
                let ids = picked.node_ids().to_vec();
                if ids.is_empty() {
                    match code.as_str() {
                        "ArrowRight" => ed.next(),
                        "ArrowLeft" => ed.prev(),
                        _ => {}
                    }
                    return;
                }
                e.prevent_default();
                let k = if e.shift_key() { 1.0 } else { 10.0 };
                let by = match code.as_str() {
                    "ArrowLeft" => pt(-k, 0.0),
                    "ArrowRight" => pt(k, 0.0),
                    "ArrowUp" => pt(0.0, -k),
                    _ => pt(0.0, k),
                };
                ed.edit("nudge", |d| {
                    ed.pin(d);
                    for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                        n.pos = n.pos.map(|p| p + by);
                    }
                })
            }
            _ if e.key() == "?" => help.set(true),
            _ => {}
        }
    });
    let copy = move |cut: bool| {
        move |e: web_sys::ClipboardEvent| {
            if js::typing() || ed.mode.get_untracked() == Mode::Present {
                return;
            }
            if let (Some(d), Some(c)) = (cut_out(ed), e.clipboard_data()) {
                e.prevent_default();
                let _ = c.set_data("text/plain", &script::write(&d));
                if cut {
                    ed.delete_selection()
                }
            }
        }
    };
    let copying = window_event_listener(ev::copy, copy(false));
    let cutting = window_event_listener(ev::cut, copy(true));
    let pasting = window_event_listener(ev::paste, move |e| {
        if js::typing() || ed.mode.get_untracked() == Mode::Present {
            return;
        }
        let Some(c) = e.clipboard_data() else { return };
        if let Some(f) = c.files().and_then(|f| f.get(0)).filter(|f| f.type_().starts_with("image/")) {
            e.prevent_default();
            // 노드를 골라 두었으면 그 안에 넣는다.
            let into = match ed.sel.get_untracked().node_ids() {
                [id] => Some(id.clone()),
                _ => None,
            };
            return put_image(ed, f.into(), into, Some(free_spot(ed)));
        }
        let text = c.get_data("text/plain").unwrap_or_default();
        let (d, _) = script::parse(&text);
        if !d.nodes.is_empty() {
            e.prevent_default();
            insert(ed, d, Pt::default(), Some(ed.cursor.get_untracked().unwrap_or_else(|| middle(ed))));
        }
    });
    on_cleanup(move || {
        down.remove();
        copying.remove();
        cutting.remove();
        pasting.remove();
    });
}

// ───────────────────────── 화면 ─────────────────────────

#[component]
pub fn Editor(ed: Ed, back: Callback<()>) -> impl IntoView {
    let export = RwSignal::new(false);
    let help = RwSignal::new(false);
    provide_context(Editable(ed.can_edit));
    keyboard(ed, help);
    if let Home::Local(id) = ed.home.get_value() {
        save_locally(ed, id);
    }
    view! {
        {move || match ed.mode.get() {
            Mode::Present => view! { <Present ed /> }.into_any(),
            Mode::Edit => view! { <Workbench ed back export help /> }.into_any(),
        }}
        <ExportDialog ed open=export />
        <Help open=help />
    }
}

/// 이 브라우저에 저절로 저장한다.
fn save_locally(ed: Ed, id: String) {
    let saved = StoredValue::new(ed.doc.get_untracked());
    let waiting = StoredValue::new(false);
    let id = StoredValue::new(id);
    let flush = move || {
        let (Some(doc), Some(id)) = (ed.doc.try_get_untracked(), id.try_get_value()) else { return };
        waiting.set_value(false);
        if saved.with_value(|s| *s != doc) {
            let ok = home::save_local(&id, &script::write(&doc));
            ed.status.set(if ok { "저장됨" } else { "저장할 자리가 없어요. 산다 파일로 내보내 주세요" }.into());
            if ok {
                saved.set_value(doc);
            }
        }
    };
    Effect::new(move |_| {
        ed.doc.track();
        if !waiting.get_value() && saved.with_value(|s| ed.doc.with_untracked(|d| s != d)) {
            waiting.set_value(true);
            js::after(400, flush);
        }
    });
    let leaving = window_event_listener(ev::pagehide, move |_| flush());
    on_cleanup(move || {
        flush();
        leaving.remove();
    });
}

#[component]
fn Workbench(ed: Ed, back: Callback<()>, export: RwSignal<bool>, help: RwSignal<bool>) -> impl IntoView {
    let home = ed.home.get_value();
    let embedded = home == Home::Embedded;
    let on_server = matches!(home, Home::Server(..));
    let sharing = RwSignal::new(false);
    let people = RwSignal::new(None::<wire::Home>);
    let space = RwSignal::new(String::new());
    let share = move |_| {
        let Home::Server(doc) = ed.home.get_value() else { return };
        spawn_local(async move {
            if let Err((_, m)) = home::load_home(people).await {
                return ed.ui.say(m);
            }
            let id = people.with_untracked(|h| h.as_ref()?.spaces.iter().find(|s| s.docs.iter().any(|d| d.id == doc)).map(|s| s.id.clone()));
            space.set(id.unwrap_or_default());
            sharing.set(true);
        });
    };
    let title = Memo::new(move |_| ed.doc.with(|d| d.title.clone()));
    let empty = Memo::new(move |_| ed.doc.with(|d| d.nodes.is_empty()));
    let drop_file = move |e: ev::DragEvent| {
        e.prevent_default();
        let Some(f) = e.data_transfer().and_then(|d| d.files()).and_then(|f| f.get(0)) else { return };
        if f.type_().starts_with("image/") {
            return put_image(ed, f.into(), None, Some(ed.cursor.get_untracked().unwrap_or_else(|| free_spot(ed))));
        }
        spawn_local(async move {
            match js::read_text(&f).await.as_deref().and_then(home::from_file) {
                Some(t) => insert(ed, script::parse(&t).0, Pt::default(), Some(middle(ed))),
                None => ed.ui.say("그림이나 산다 파일을 놓아 주세요"),
            }
        });
    };
    let arrange = move |dir: Dir| {
        close_pops();
        ed.edit("", |d| {
            d.dir = dir;
            d.nodes.iter_mut().for_each(|n| n.pos = None);
        });
        ed.refit.update(|n| *n += 1);
    };
    let save_copy = move |_| {
        spawn_local(async move {
            let d = ed.doc.get_untracked();
            if let Ok(b) = js::blob(script::write(&d).as_bytes(), "text/plain") {
                let _ = js::download(b, &file_name(&d.title, "sanda")).await;
            }
        });
    };
    view! {
        <div class="editor" class:locked=move || !ed.can_edit.get()>
            <header class="top">
                {(!embedded).then(|| view! { <IconButton name="back" tip="문서 목록" on_click=move |_| back.run(()) /> })}
                <Field class="title" placeholder="제목 없음" label="문서 제목" value=title on_input=move |v: String| ed.edit("title", |d| d.title = v) />
                <span class="status" role="status">{move || if ed.can_edit.get() { ed.status.get() } else { "보기만 할 수 있어요".into() }}</span>
                <span class="grow"></span>
                <span class="people">
                    {move || ed.peers.get().into_iter().map(|p| {
                        let c = peer_color(p.conn);
                        let name = p.user.name.clone();
                        view! { <button class="avatar wide" title=format!("{name} 님이 보는 곳으로 가기") style=format!("--c:{c}") on:click=move |_| if let Some((x, y)) = p.cursor {
                            let m = middle(ed);
                            ed.view.update(|v| { v.x += (m.x - x) * v.k; v.y += (m.y - y) * v.k });
                        }>{name.clone()}</button> }
                    }).collect_view()}
                </span>
                <IconButton name="undo" tip="되돌리기 (Ctrl+Z)" off=Signal::derive(move || !ed.can_undo()) on_click=move |_| ed.undo() />
                <IconButton name="redo" tip="다시 하기 (Ctrl+Y)" off=Signal::derive(move || !ed.can_redo()) on_click=move |_| ed.redo() />
                <IconButton name="sun" tip="밝게 / 어둡게" on_click=move |_| ed.ui.toggle_dark() />
                <IconButton name="help" tip="사용법과 단축키 (?)" on_click=move |_| help.set(true) />
                {on_server.then(|| view! { <button class="b" on:click=share>{icon("share")}<span>"공유"</span></button> })}
                {embedded.then(|| view! { <button class="b" title="고친 내용은 이 파일에 저장되지 않아요" on:click=save_copy>"산다 파일로 저장"</button> })}
                <button class="b" on:click=move |_| { ed.playing.set(false); export.set(true) }>{icon("export")}<span>"내보내기"</span></button>
                <button class="b primary" title="발표 화면 (P)" on:click=move |_| { ed.recording.set(false); ed.stop(); ed.mode.set(Mode::Present) }>{icon("play")}<span>"발표"</span></button>
            </header>
            <Side ed />
            <div class="stage" on:dragover=|e: ev::DragEvent| e.prevent_default() on:drop=drop_file>
                <Canvas ed />
                <Show when=move || ed.can_edit.get() && !ed.recording.get()>
                    <div class="tools" role="toolbar" aria-label="노드 만들기">
                        {Kind::ALL.map(|(k, name, _)| view! { <button title=format!("{name} 만들기") aria-label=format!("{name} 만들기") on:click=move |_| ed.create_node(free_spot(ed), k, None)>{shape_icon(k)}</button> }).collect_view()}
                        <i></i>
                        <Pop glyph="arrange" label="" tip="자동으로 정리" button="ib">
                            <button class="item" on:click=move |_| arrange(Dir::Right)>"왼쪽에서 오른쪽으로 정리"</button>
                            <button class="item" on:click=move |_| arrange(Dir::Down)>"위에서 아래로 정리"</button>
                        </Pop>
                    </div>
                </Show>
                <Show when=move || empty.get() && ed.can_edit.get() && ed.editing.get().is_none()>
                    <div class="welcome">
                        <h2>"빈 곳을 두 번 눌러 첫 노드를 만드세요"</h2>
                        <p>"이름을 적고 "<b>"Tab"</b>"을 누르면 다음 노드가 이어져요."<br/>"다 그렸으면 "<b>"노드를 눌러 기록"</b>"으로 움직임을 만드세요."</p>
                        <div class="row">
                            <button class="b primary" on:click=move |_| ed.create_node(middle(ed), Kind::Box, None)>"첫 노드 만들기"</button>
                            <button class="b" on:click=move |_| { insert(ed, script::parse(examples::ALL[0].script).0, Pt::default(), None); ed.sel.set(Sel::None); ed.refit.update(|n| *n += 1) }>"예제 넣어 보기"</button>
                        </div>
                    </div>
                </Show>
                <Inspector ed />
                <RecordBar ed />
                <Show when=move || ed.showing()><Captions ed /></Show>
                <div class="zoom">
                    <IconButton name="fit" tip="전체 보기 (F)" on_click=move |_| ed.refit.update(|n| *n += 1) />
                    <button title="원래 크기" on:click=move |_| { let k = ed.view.get_untracked().k; let v = ed.view.get_untracked(); let m = middle(ed); ed.zoom_at(m.x * v.k + v.x, m.y * v.k + v.y, 1.0 / k) }>{move || format!("{}%", (ed.view.with(|v| v.k) * 100.0).round())}</button>
                </div>
            </div>
            <Dock ed />
            {on_server.then(|| view! { <ShareDialog home=people id=space open=sharing /> })}
        </div>
    }
}

#[component]
fn Help(open: RwSignal<bool>) -> impl IntoView {
    const KEYS: [(&str, &str); 16] = [
        ("빈 곳 두 번 누르기, N", "노드 만들기"),
        ("Tab", "고른 노드에 이어 만들기"),
        ("노드 옆 + 끌기", "다른 노드와 잇기"),
        ("두 번 누르기, Enter", "이름 고치기"),
        ("R", "절차 기록 시작 / 끝"),
        ("Space", "재생 / 일시정지"),
        ("← →", "이전 / 다음 단계"),
        ("P", "발표 화면"),
        ("휠", "확대 / 축소"),
        ("Space 누르고 끌기, 오른쪽 단추로 끌기", "화면 옮기기"),
        ("F", "전체 보기"),
        ("G", "고른 노드를 그룹으로"),
        ("Ctrl+D, Ctrl+C, Ctrl+V", "복제, 복사, 붙여넣기"),
        ("그림 붙여넣기 / 끌어다 놓기", "그림 노드 만들기"),
        ("Ctrl 누르고 끌기", "맞춤 없이 자유롭게 옮기기"),
        ("Ctrl+Z, Ctrl+Y", "되돌리기, 다시 하기"),
    ];
    view! {
        <Dialog open title="사용법" class="help">
            <ol class="how">
                <li><b>"그리기"</b>"노드를 만들고 이어요. 순서가 필요 없는 그림이면 여기서 끝나요."</li>
                <li><b>"기록하기"</b>"절차에서 ‘노드를 눌러 기록’을 켜고, 일이 흘러가는 차례대로 노드를 누르며 설명을 적어요."</li>
                <li><b>"보여 주기"</b>"발표 화면에서 한 단계씩 넘기거나, 웹페이지와 GIF로 내보내요."</li>
            </ol>
            <p class="muted">"절차는 여러 개를 만들 수 있어요. 함께 시작하거나, 한 절차가 끝나면 이어서 시작하게 할 수 있어요."</p>
            <dl>{KEYS.map(|(k, v)| view! { <div><dt>{k}</dt><dd>{v}</dd></div> }).collect_view()}</dl>
        </Dialog>
    }
}
