//! 아래쪽 시간표: 재생 단추와, 절차마다 한 줄씩 놓인 단계 막대.

use crate::panel::step_text;
use crate::state::*;
use crate::ui::*;
use leptos::html;
use leptos::prelude::*;
use sanda_core::*;
use web_sys::PointerEvent;

pub fn clock(t: f32) -> String {
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

/// 재생 단추들. 편집기와 발표 화면이 함께 쓴다.
#[component]
pub fn Transport(ed: Ed) -> impl IntoView {
    view! {
        <div class="transport">
            <IconButton name="stop" tip="처음으로 (Home)" on_click=move |_| ed.stop() />
            <IconButton name="prev" tip="이전 단계 (←)" on_click=move |_| ed.prev() />
            <button class="play" title="재생 / 일시정지 (Space)" aria-label=move || if ed.playing.get() { "일시정지" } else { "재생" } on:click=move |_| ed.toggle()>
                {move || icon(if ed.playing.get() { "pause" } else { "play" })}
            </button>
            <IconButton name="next" tip="다음 단계 (→)" on_click=move |_| ed.next() />
        </div>
    }
}

/// 재생 방식: 단계마다 멈춤, 반복, 빠르기.
#[component]
pub fn PlayOptions(ed: Ed) -> impl IntoView {
    let toggle = |s: RwSignal<bool>| move |_| s.update(|v| *v = !*v);
    view! {
        <div class="options">
            <button class="b" class:on=move || ed.stepping.get() title="설명하며 한 단계씩 넘길 때 켜세요" on:click=toggle(ed.stepping)>{icon("steps")}<span>"단계마다 멈춤"</span></button>
            <button class="b" class:on=move || ed.looped.get() title="끝나면 처음부터 다시" on:click=toggle(ed.looped)>{icon("loop")}<span>"반복"</span></button>
            <select aria-label="빠르기" title="빠르기" prop:value=move || ed.speed.get().to_string() on:change=move |e| ed.speed.set(event_target_value(&e).parse().unwrap_or(1.0))>
                {["0.5", "0.75", "1", "1.5", "2", "3"].map(|v| view! { <option value=v selected=v == "1">{format!("{v}×")}</option> }).collect_view()}
            </select>
        </div>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Seek,
    /// 단계 길이 바꾸기 (절차, 단계, 처음 길이)
    Length(u32, usize, f32),
    /// 절차 시작 옮기기 (절차, 처음 시작)
    Shift(u32, f32),
}

#[component]
pub fn Dock(ed: Ed) -> impl IntoView {
    let lanes = NodeRef::<html::Div>::new();
    let grab = RwSignal::new(None::<(Grab, f32)>);
    // 막대를 끄는 동안 눈금이 따라 늘어나면 손을 놓치므로 잠시 고정한다.
    let frozen = RwSignal::new(None::<f32>);
    let span = Memo::new(move |_| frozen.get().unwrap_or_else(|| ed.total().max(6.0) * 1.04));
    let ids = Memo::new(move |_| ed.doc.with(|d| d.procs.iter().map(|p| p.id).collect::<Vec<_>>()));
    let at = move |e: &PointerEvent| {
        let r = lanes.get_untracked().map(|l| l.get_bounding_client_rect());
        r.map_or(0.0, |r| (e.client_x() as f32 - r.left() as f32) / r.width().max(1.0) as f32 * span.get_untracked())
    };
    let start = move |e: PointerEvent, g: Grab| {
        if e.button() != 0 {
            return;
        }
        e.stop_propagation();
        if let Some(l) = lanes.get_untracked() {
            let _ = l.set_pointer_capture(e.pointer_id());
        }
        let t = at(&e);
        if g == Grab::Seek {
            ed.recording.set(false);
            ed.seek(t);
        } else {
            frozen.set(Some(span.get_untracked()));
        }
        grab.set(Some((g, t)));
    };
    let drag = move |e: PointerEvent| {
        let Some((g, from)) = grab.get_untracked() else { return };
        let t = at(&e);
        let round = |v: f32| (v * 10.0).round() / 10.0;
        match g {
            Grab::Seek => ed.seek(t),
            Grab::Length(p, s, d) => ed.edit_step(p, s, "len", |st| st.dur = Some(round(d + t - from).max(0.3))),
            Grab::Shift(p, d) => ed.edit(&format!("start{p}"), |doc| {
                if let Some(p) = doc.proc_mut(p) {
                    p.start = Start::Time(round(d + t - from).max(0.0));
                }
            }),
        }
    };
    let release = move |_| {
        grab.set(None);
        frozen.set(None);
    };
    let ticks = move || {
        let s = span.get();
        let step = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0].into_iter().find(|x| s / x <= 14.0).unwrap_or(600.0);
        (0..=(s / step) as usize).map(|i| i as f32 * step).map(|t| view! { <span style=format!("left:{}%", t / s * 100.0)>{format!("{t}초")}</span> }).collect_view()
    };
    view! {
        <footer class="dock">
            <div class="bar">
                <Transport ed />
                <output class="time">{move || clock(ed.t.get())}<i>" / "{move || clock(ed.total())}</i></output>
                <div class="scope" role="group" aria-label="재생할 절차">
                    <button class:on=move || ed.scope.get() == Scope::All on:click=move |_| ed.set_scope(Scope::All)>"모든 절차"</button>
                    {move || match ed.scope.get() {
                        Scope::Only(id) => ed.doc.with(|d| d.proc(id).map(|p| view! { <button class="on">{format!("‘{}’만", p.name)}</button> })),
                        _ => None,
                    }}
                </div>
                <span class="grow"></span>
                <PlayOptions ed />
            </div>
            <div class="timeline">
                <div class="heads">
                    <div class="ruler"></div>
                    <For each=move || ids.get() key=|id| *id children=move |id| {
                        let info = Memo::new(move |_| ed.doc.with(|d| d.proc(id).map(|p| (p.name.clone(), p.color))));
                        view! {
                            <button class="head" class:on=move || ed.proc.get() == Some(id) style=move || info.get().map(|i| format!("--c:{}", ed.ui.look().accent(i.1).hex()))
                                title="이 절차만 재생" on:click=move |_| ed.solo(id)>
                                {icon("play")}<span>{move || info.get().map(|i| i.0)}</span>
                            </button>
                        }
                    } />
                </div>
                <div class="lanes" node_ref=lanes on:pointerdown=move |e| start(e, Grab::Seek) on:pointermove=drag on:pointerup=release on:pointercancel=release>
                    <div class="ruler">{ticks}</div>
                    <For each=move || ids.get() key=|id| *id children=move |id| view! { <Lane ed id span start=Callback::new(move |(e, g)| start(e, g)) /> } />
                    <div class="head-line" style=move || format!("left:{}%", ed.t.get() / span.get() * 100.0)></div>
                </div>
            </div>
        </footer>
    }
}

#[component]
fn Lane(ed: Ed, id: u32, span: Memo<f32>, start: Callback<(PointerEvent, Grab)>) -> impl IntoView {
    let bars = Memo::new(move |_| {
        ed.plan.with(|p| p.procs.iter().find(|p| p.id == id).map(|p| p.steps.iter().map(|s| (s.t0, s.t1)).collect::<Vec<_>>())).unwrap_or_default()
    });
    let free = Memo::new(move |_| {
        ed.can_edit.get() && ed.scope.get() == Scope::All && ed.doc.with(|d| d.proc(id).is_some_and(|p| matches!(p.start, Start::Time(_))))
    });
    let color = Memo::new(move |_| ed.doc.with(|d| d.proc(id).map(|p| p.color)));
    let text = move |i: usize| ed.doc.with(|d| d.proc(id).and_then(|p| p.steps.get(i)).map(|s| step_text(d, s))).unwrap_or_default();
    view! {
        <div class="lane" style=move || color.get().map(|c| format!("--c:{}", ed.ui.look().accent(c).hex()))>
            {move || free.get().then(|| {
                let t0 = bars.with(|b| b.first().map(|b| b.0));
                t0.map(|t0| view! {
                    <i class="grip" style=format!("left:calc({}% - 7px)", t0 / span.get() * 100.0) title="끌어서 시작 시각 바꾸기" on:pointerdown=move |e| start.run((e, Grab::Shift(id, t0)))></i>
                })
            })}
            <For each=move || 0..bars.with(|b| b.len()) key=|i| *i children=move |i| {
                let span_of = move || bars.with(|b| b.get(i).copied()).unwrap_or_default();
                view! {
                    <div class="bar-step" class:on=move || ed.proc.get() == Some(id) && ed.step.get() == Some(i)
                        style=move || { let (a, b) = span_of(); format!("left:{}%;width:{}%", a / span.get() * 100.0, (b - a) / span.get() * 100.0) }
                        title=move || text(i)
                        on:pointerdown=move |e: PointerEvent| { ed.proc.set(Some(id)); ed.step.set(Some(i)); start.run((e, Grab::Seek)) }>
                        <b>{i + 1}</b><span>{move || text(i)}</span>
                        <Show when=move || ed.can_edit.get()>
                            <i title="끌어서 길이 바꾸기" on:pointerdown=move |e: PointerEvent| { let (a, b) = span_of(); start.run((e, Grab::Length(id, i, b - a))) }></i>
                        </Show>
                    </div>
                }
            } />
        </div>
    }
}
