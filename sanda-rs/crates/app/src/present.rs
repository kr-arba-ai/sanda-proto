//! 발표 화면이자, 내보낸 HTML을 열었을 때 보이는 화면.

use crate::canvas::Canvas;
use crate::dock::{clock, PlayOptions, Transport};
use crate::js;
use crate::panel::step_text;
use crate::state::*;
use crate::ui::*;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use sanda_core::*;

/// 지금 보여 줄 설명들: (절차, 이름, 색, 단계/전체, 글)
#[derive(Clone, PartialEq)]
struct Line {
    proc: usize,
    name: String,
    color: String,
    at: String,
    text: String,
}

fn lines(ed: Ed) -> Memo<Vec<Line>> {
    Memo::new(move |_| {
        if !ed.showing() {
            return vec![];
        }
        let look = ed.ui.look();
        let now = ed.plan.with(|p| p.current(ed.t.get()));
        ed.doc.with(|d| {
            let line = |(p, s): (usize, usize)| {
                let proc = d.procs.get(p)?;
                let step = proc.steps.get(s)?;
                (!step.caption.is_empty()).then(|| Line {
                    proc: p,
                    name: proc.name.clone(),
                    color: look.accent(proc.color).hex(),
                    at: format!("{}/{}", s + 1, proc.steps.len()),
                    text: step.caption.clone(),
                })
            };
            now.into_iter().filter_map(line).collect()
        })
    })
}

/// 그림 아래에 깔리는 자막. 여러 절차가 함께 돌면 줄마다 하나씩.
#[component]
pub fn Captions(ed: Ed) -> impl IntoView {
    let lines = lines(ed);
    view! {
        <div class="captions" aria-live="polite">
            {move || lines.get().into_iter().map(|l| view! {
                <p style=format!("--c:{}", l.color) data-proc=l.proc><b>{l.name}" "<small>{l.at}</small></b><span>{l.text}</span></p>
            }).collect_view()}
        </div>
    }
}

#[component]
pub fn Present(ed: Ed) -> impl IntoView {
    let embedded = ed.home.with_value(|h| *h == Home::Embedded);
    let list = RwSignal::new(false);
    let track = NodeRef::<html::Div>::new();
    let seeking = RwSignal::new(false);
    ed.refit.update(|n| *n += 1);
    let leave = move || {
        ed.playing.set(false);
        ed.mode.set(Mode::Edit);
        ed.refit.update(|n| *n += 1);
    };
    let keys = window_event_listener(ev::keydown, move |e| {
        if js::typing() || e.ctrl_key() || e.meta_key() || e.alt_key() {
            return;
        }
        match e.key().as_str() {
            " " => {
                e.prevent_default();
                ed.toggle()
            }
            "ArrowRight" | "PageDown" | "Enter" => ed.next(),
            "ArrowLeft" | "PageUp" => ed.prev(),
            "Home" => ed.stop(),
            "End" => ed.seek(f32::MAX),
            "f" | "F" | "ㄹ" => js::fullscreen(),
            "Escape" if !embedded => leave(),
            _ => {}
        }
    });
    on_cleanup(move || keys.remove());
    let seek = move |e: &web_sys::PointerEvent| {
        if let Some(r) = track.get_untracked().map(|t| t.get_bounding_client_rect()) {
            let f = (e.client_x() as f32 - r.left() as f32) / r.width().max(1.0) as f32;
            ed.seek(f * ed.plan.with_untracked(|p| p.total));
        }
    };
    let procs = Memo::new(move |_| ed.doc.with(|d| d.procs.iter().filter(|p| !p.steps.is_empty()).map(|p| (p.id, p.name.clone(), p.color)).collect::<Vec<_>>()));
    view! {
        <div class="present">
            <Canvas ed show_only=true />
            <header>
                <h1>{move || ed.doc.with(|d| d.title.clone())}</h1>
                <Show when=move || procs.with(|p| p.len() > 1)>
                    <div class="scope" role="group" aria-label="볼 절차">
                        <button class:on=move || ed.scope.get() == Scope::All on:click=move |_| ed.set_scope(Scope::All)>"모두"</button>
                        {move || procs.get().into_iter().map(|(id, name, c)| view! {
                            <button class:on=move || ed.scope.get() == Scope::Only(id) style=move || format!("--c:{}", ed.ui.look().accent(c).hex()) on:click=move |_| ed.set_scope(Scope::Only(id))><i></i>{name}</button>
                        }).collect_view()}
                    </div>
                </Show>
                <span class="grow"></span>
                <IconButton name="list" tip="순서 보기" on=list on_click=move |_| list.update(|l| *l = !*l) />
                <IconButton name="sun" tip="밝게 / 어둡게" on_click=move |_| ed.ui.toggle_dark() />
                <IconButton name="full" tip="전체 화면 (F)" on_click=move |_| js::fullscreen() />
                <button class="b" on:click=move |_| leave()>{if embedded { "편집해 보기" } else { "편집으로" }}</button>
            </header>
            <Show when=move || list.get()>
                <nav class="outline">
                    {move || {
                        let now = ed.plan.with(|p| p.current(ed.t.get()));
                        let showing = ed.showing();
                        ed.doc.with(|d| d.procs.iter().enumerate().filter(|(_, p)| !p.steps.is_empty()).map(|(pi, p)| {
                            let id = p.id;
                            view! {
                                <section style=format!("--c:{}", ed.ui.look().accent(p.color).hex())>
                                    <h4>{p.name.clone()}</h4>
                                    <ol>{p.steps.iter().enumerate().map(|(i, s)| {
                                        let text = step_text(d, s);
                                        view! { <li class:on=showing && now.contains(&(pi, i))><button on:click=move |_| ed.preview_step(id, i)>{text}</button></li> }
                                    }).collect_view()}</ol>
                                </section>
                            }
                        }).collect_view())
                    }}
                </nav>
            </Show>
            <div class="deck">
                <Show when=move || ed.showing() fallback=move || view! {
                    <div class="captions ready"><button class="b primary big" on:click=move |_| ed.play()>{icon("play")}"시작하기"</button></div>
                }><Captions ed /></Show>
                <div class="controls">
                    <Transport ed />
                    <div class="track" node_ref=track role="slider" aria-label="재생 위치" aria-valuenow=move || ed.t.get() as i32 aria-valuemax=move || ed.total() as i32
                        on:pointerdown=move |e| { if let Some(t) = track.get_untracked() { let _ = t.set_pointer_capture(e.pointer_id()); } seeking.set(true); seek(&e) }
                        on:pointermove=move |e| if seeking.get_untracked() { seek(&e) }
                        on:pointerup=move |_| seeking.set(false)>
                        <i style=move || format!("width:{}%", ed.t.get() / ed.total().max(0.01) * 100.0)></i>
                        {move || ed.plan.with(|p| p.stops.iter().map(|s| view! { <u style=format!("left:{}%", s / p.total.max(0.01) * 100.0)></u> }).collect_view())}
                    </div>
                    <output class="time">{move || clock(ed.t.get())}<i>" / "{move || clock(ed.total())}</i></output>
                    <PlayOptions ed />
                </div>
            </div>
        </div>
    }
}
