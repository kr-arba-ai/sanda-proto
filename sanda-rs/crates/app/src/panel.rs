//! 왼쪽 판: 절차 목록과 스크립트. 오른쪽 판: 고른 것의 속성.

use crate::js;
use crate::state::*;
use crate::ui::*;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use sanda_core::merge::merge;
use sanda_core::*;

#[component]
pub fn Side(ed: Ed) -> impl IntoView {
    let script = RwSignal::new(js::load("sanda.tab").as_deref() == Some("script"));
    let pick = move |s: bool| {
        script.set(s);
        js::save("sanda.tab", if s { "script" } else { "procs" });
    };
    view! {
        <aside class="side">
            <div class="tabs" role="tablist">
                <button role="tab" aria-selected=move || (!script.get()).to_string() on:click=move |_| pick(false)>"절차"</button>
                <button role="tab" aria-selected=move || script.get().to_string() on:click=move |_| pick(true)>"스크립트"</button>
            </div>
            {move || if script.get() { view! { <Script ed /> }.into_any() } else { view! { <Procs ed /> }.into_any() }}
        </aside>
    }
}

// ───────────────────────── 절차 ─────────────────────────

#[component]
fn Procs(ed: Ed) -> impl IntoView {
    let ids = Memo::new(move |_| ed.doc.with(|d| d.procs.iter().map(|p| p.id).collect::<Vec<_>>()));
    view! {
        <div class="scroll procs">
            <For each=move || ids.get() key=|id| *id children=move |id| view! { <Proc ed id /> } />
            <Show when=move || ids.with(|i| i.is_empty())>
                <p class="hint">"절차는 그림 위를 지나가는 순서예요. 하나를 만들고 "<b>"기록"</b>"을 누른 다음, 노드를 차례로 눌러 보세요."</p>
            </Show>
            <Show when=move || ed.can_edit.get()>
                <button class="b add" on:click=move |_| { ed.add_proc(); }>{icon("plus")}"절차 추가"</button>
            </Show>
        </div>
    }
}

/// 이 절차에서 값 하나를 읽는 신호.
fn read<T: Clone + PartialEq + Send + Sync + 'static>(ed: Ed, id: u32, f: impl Fn(&Document, &Procedure) -> T + Send + Sync + 'static, none: T) -> Memo<T> {
    Memo::new(move |_| ed.doc.with(|d| d.proc(id).map_or(none.clone(), |p| f(d, p))))
}

fn start_text(d: &Document, p: &Procedure) -> String {
    match p.start {
        Start::Time(t) if t <= 0.0 => "처음부터".into(),
        Start::Time(t) => format!("{t}초 뒤"),
        Start::After(id) => format!("‘{}’ 다음", d.proc(id).map_or("?", |p| &p.name)),
    }
}

#[component]
fn Proc(ed: Ed, id: u32) -> impl IntoView {
    let name = read(ed, id, |_, p| p.name.clone(), String::new());
    let color = read(ed, id, |_, p| p.color, Rgb(0, 0, 0));
    let token = read(ed, id, |_, p| p.icon.clone(), None);
    let start = read(ed, id, start_text, String::new());
    let count = read(ed, id, |_, p| p.steps.len(), 0);
    let open = move || ed.proc.get() == Some(id);
    let set = move |tag: &str, f: Box<dyn FnOnce(&mut Procedure)>| {
        ed.edit(&format!("{tag}{id}"), |d| {
            if let Some(p) = d.proc_mut(id) {
                f(p)
            }
        })
    };
    let shift = move |by: i32| {
        ed.edit("", |d| {
            if let Some(i) = d.procs.iter().position(|p| p.id == id) {
                let j = (i as i32 + by).clamp(0, d.procs.len() as i32 - 1) as usize;
                let p = d.procs.remove(i);
                d.procs.insert(j, p);
            }
        });
        close_pops();
    };
    let others = move || ed.doc.with(|d| d.procs.iter().filter(|p| !d.would_cycle(id, p.id)).map(|p| (p.id, p.name.clone())).collect::<Vec<_>>());
    let secs = read(ed, id, |_, p| match p.start { Start::Time(t) => t, _ => 0.0 }, 0.0);
    view! {
        <section class="proc" class:open=open style=move || format!("--c:{}", ed.ui.look().accent(color.get()).hex())>
            <header on:click=move |_| if !open() { ed.proc.set(Some(id)); ed.step.set(None); }>
                <button class="round" title="이 절차만 재생" aria-label="이 절차만 재생" on:click=move |e| { e.stop_propagation(); ed.solo(id) }>{icon("play")}</button>
                <Field class="name" label="절차 이름" value=name
                    on_focus=move |_| if !open() { ed.proc.set(Some(id)); ed.step.set(None); }
                    on_input=move |v: String| set("name", Box::new(move |p| p.name = v))
                    on_done=move |_| ed.edit("name", |d| {
                        if let Some(n) = d.proc(id).map(|p| p.name.clone()) {
                            let unique = d.unique_proc_name(&n, Some(id));
                            if let Some(p) = d.proc_mut(id) { p.name = unique }
                        }
                    }) />
                <span class="count">{move || format!("{}단계", count.get())}</span>
                <Pop glyph="more" label="" tip="절차 설정" button="ib proc-pop-btn" class="proc-pop">
                    <h4>"색"</h4>
                    <Swatches value=Signal::derive(move || Some(color.get())) on_pick={move |c: Option<Rgb>| if let Some(c) = c { set("", Box::new(move |p| p.color = c)) }} />
                    <h4>"움직이는 물건"</h4>
                    <div class="row">
                        <Field class="grow" placeholder="예: 📦" value=Signal::derive(move || token.get().unwrap_or_default())
                            on_input=move |s: String| set("token", Box::new(move |p| p.icon = Some(s.trim().to_string()).filter(|s| !s.is_empty()))) />
                    </div>
                    <div class="emoji-grid few">
                        {["📦", "📨", "📄", "🔑", "💳", "☕", "🚚", "💧", "💬", "⭐"].map(|e| view! {
                            <button on:click=move |_| set("", Box::new(move |p| p.icon = Some(e.into())))>{e}</button>
                        }).collect_view()}
                    </div>
                    <h4>"언제 시작할까요?"</h4>
                    <div class="starts">
                        <button class:on=move || ed.doc.with(|d| d.proc(id).is_some_and(|p| matches!(p.start, Start::Time(_)))) on:click=move |_| set("", Box::new(|p| if matches!(p.start, Start::After(_)) { p.start = Start::Time(0.0) }))>
                            "재생하고 "
                            <input type="number" min="0" max="600" step="0.5" aria-label="초" prop:value=move || secs.get().to_string() on:click=|e| e.stop_propagation()
                                on:change=move |e| { let v = event_target_value(&e).parse::<f32>().unwrap_or(0.0).clamp(0.0, 600.0); set("", Box::new(move |p| p.start = Start::Time(v))) } />
                            "초 뒤"
                        </button>
                        {move || others().into_iter().map(|(o, n)| view! {
                            <button class:on=move || ed.doc.with(|d| d.proc(id).is_some_and(|p| p.start == Start::After(o))) on:click=move |_| set("", Box::new(move |p| p.start = Start::After(o)))>{format!("‘{n}’ 다음에 이어서")}</button>
                        }).collect_view()}
                    </div>
                    <hr/>
                    <button class="item" on:click=move |_| shift(-1)>"위로 옮기기"</button>
                    <button class="item" on:click=move |_| shift(1)>"아래로 옮기기"</button>
                    <button class="item danger" on:click=move |_| { close_pops(); ed.edit("", |d| d.remove_proc(id)); ed.ui.say("절차를 지웠어요. Ctrl+Z로 되돌릴 수 있어요") }>"절차 지우기"</button>
                </Pop>
            </header>
            <Show when=open>
                <div class="when">
                    <span>{move || token.get().map(|t| format!("{t} "))}{move || start.get()}" 시작"</span>
                </div>
                <ol class="steps">
                    <For each=move || 0..count.get() key=|i| *i children=move |i| view! { <StepRow ed id i /> } />
                </ol>
                <Show when=move || ed.can_edit.get()><AddSteps ed id /></Show>
            </Show>
        </section>
    }
}

fn names(d: &Document, ids: &[String]) -> String {
    let one = |id: &String| {
        let n = d.node(id);
        n.and_then(|n| n.label.lines().next()).filter(|l| !l.is_empty()).map(str::to_string).or_else(|| n.and_then(|n| n.icon.clone())).unwrap_or_else(|| id.clone())
    };
    ids.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// 설명이 있으면 설명, 없으면 어디서 어디로 가는지.
pub fn step_text(d: &Document, s: &Step) -> String {
    if s.caption.is_empty() { target(d, s) } else { s.caption.clone() }
}

fn target(d: &Document, s: &Step) -> String {
    match &s.act {
        Act::Move { from, to } => format!("{} → {}", names(d, from), names(d, to)),
        Act::At(n) => names(d, n),
        Act::Wait => "잠시 멈춤".into(),
    }
}

thread_local! {
    /// 끌고 있는 단계 (절차, 순서)
    static DRAGGED: std::cell::Cell<Option<(u32, usize)>> = const { std::cell::Cell::new(None) };
}

#[component]
fn StepRow(ed: Ed, id: u32, i: usize) -> impl IntoView {
    fn get<T: Clone + PartialEq + Send + Sync + 'static>(ed: Ed, id: u32, i: usize, none: T, f: impl Fn(&Document, &Step) -> T + Send + Sync + 'static) -> Memo<T> {
        read(ed, id, { let none = none.clone(); move |d, p| p.steps.get(i).map_or(none.clone(), |s| f(d, s)) }, none)
    }
    let title = get(ed, id, i, String::new(), target);
    let caption = get(ed, id, i, String::new(), |_, s| s.caption.clone());
    let mark = get(ed, id, i, None, |_, s| s.mark.clone());
    let token = get(ed, id, i, None, |_, s| s.icon.clone());
    let kind = get(ed, id, i, 2, |_, s| match s.act { Act::Move { .. } => 0, Act::At(_) => 1, Act::Wait => 2 });
    let dur = get(ed, id, i, (None, 0.0), |_, s| (s.dur, s.duration()));
    let chosen = move || ed.proc.get() == Some(id) && ed.step.get() == Some(i);
    let live = Memo::new(move |_| {
        ed.showing() && ed.plan.with(|p| p.current(ed.t.get())).iter().any(|(p, s)| *s == i && ed.doc.with(|d| d.procs.get(*p).is_some_and(|p| p.id == id)))
    });
    let over = RwSignal::new(false);
    let row = NodeRef::<html::Li>::new();
    Effect::new(move |_| {
        if live.get() || chosen() {
            if let Some(e) = row.get_untracked() {
                let o = web_sys::ScrollIntoViewOptions::new();
                o.set_block(web_sys::ScrollLogicalPosition::Nearest);
                e.scroll_into_view_with_scroll_into_view_options(&o);
            }
        }
    });
    let remove = move |_| {
        ed.edit("", |d| {
            if let Some(p) = d.proc_mut(id) {
                if i < p.steps.len() {
                    p.steps.remove(i);
                }
            }
        });
        ed.step.set(None);
    };
    view! {
        <li node_ref=row class="step" class:on=chosen class:live=live class:over=over draggable=move || (ed.can_edit.get()).to_string()
            on:dragstart=move |e: ev::DragEvent| {
                // 글을 끌어 고르는 중이면 줄을 옮기지 않는다.
                if js::typing() { return e.prevent_default() }
                DRAGGED.set(Some((id, i)));
                if let Some(t) = e.data_transfer() { let _ = t.set_data("text/plain", ""); }
            }
            on:dragover=move |e: ev::DragEvent| if DRAGGED.get().is_some_and(|d| d.0 == id) { e.prevent_default(); over.set(true) }
            on:dragleave=move |_| over.set(false)
            on:dragend=move |_| { DRAGGED.set(None); over.set(false) }
            on:drop=move |e: ev::DragEvent| {
                over.set(false);
                let Some((_, from)) = DRAGGED.take().filter(|d| d.0 == id) else { return };
                e.prevent_default();
                e.stop_propagation();
                ed.edit("", |d| if let Some(p) = d.proc_mut(id) {
                    if from < p.steps.len() {
                        let s = p.steps.remove(from);
                        p.steps.insert(i.min(p.steps.len()), s);
                    }
                });
                ed.step.set(Some(i));
            }>
            <button class="no" title="이 단계만 보기" aria-label=move || format!("{}단계만 보기", i + 1) on:click=move |_| ed.preview_step(id, i)>{i + 1}</button>
            <div class="body">
                <button class="target" class:at=move || kind.get() == 1 class:wait=move || kind.get() == 2 on:click=move |_| ed.preview_step(id, i)>
                    {move || title.get()}{move || mark.get().map(|m| view! { <i>{m}</i> })}
                </button>
                <Field multiline=true class="caption" placeholder="무슨 일이 일어나나요?" value=caption
                    on_focus=move |_| { ed.proc.set(Some(id)); ed.step.set(Some(i)) }
                    on_input=move |v: String| ed.edit_step(id, i, "caption", |s| s.caption = v.replace('\n', " ")) />
                <Show when=move || chosen() && ed.can_edit.get()>
                    <div class="more">
                        <Show when=move || kind.get() != 2>
                            <Ends ed id i />
                            <div class="row">
                                <Show when=move || kind.get() == 0>
                                    <EmojiPick tip="이 단계에서 움직이는 물건" empty="물건" value=token on_pick=move |v| ed.edit_step(id, i, "token", |s| s.icon = v) />
                                </Show>
                                <EmojiPick marks=true tip="끝나면 노드에 남길 표시" empty="표시" value=mark on_pick=move |v| ed.edit_step(id, i, "mark", |s| s.mark = v) />
                            </div>
                        </Show>
                        <div class="row">
                            <label class="dur">
                                <input type="number" min="0.2" max="600" step="0.1" aria-label="길이(초)" class:auto=move || dur.get().0.is_none() prop:value=move || dur.get().1.to_string()
                                    on:change=move |e| { let v = event_target_value(&e).parse::<f32>().ok().map(|v| v.clamp(0.2, 600.0)); ed.edit_step(id, i, "dur", |s| s.dur = v) } />
                                "초"
                            </label>
                            <Show when=move || dur.get().0.is_some() fallback=|| view! { <span class="muted">"글 길이에 맞춤"</span> }>
                                <button class="link" on:click=move |_| ed.edit_step(id, i, "", |s| s.dur = None)>"자동으로"</button>
                            </Show>
                            <span class="grow"></span>
                            <IconButton name="trash" tip="단계 지우기" on_click=remove />
                        </div>
                    </div>
                </Show>
            </div>
        </li>
    }
}

/// 단계의 출발·도착 노드를 바꾸는 칸들.
#[component]
fn Ends(ed: Ed, id: u32, i: usize) -> impl IntoView {
    // 0: 출발, 1: 도착 (강조 단계는 도착만 있다)
    let list = move |end: usize| {
        ed.doc.with(|d| {
            let Some(s) = d.proc(id).and_then(|p| p.steps.get(i)) else { return vec![] };
            let ids = match (&s.act, end) {
                (Act::Move { from, .. }, 0) => from,
                (Act::Move { to, .. }, _) | (Act::At(to), 1) => to,
                _ => return vec![],
            };
            ids.iter().map(|n| (n.clone(), names(d, std::slice::from_ref(n)))).collect::<Vec<_>>()
        })
    };
    let change = move |end: usize, f: Box<dyn FnOnce(&mut Vec<String>)>| {
        ed.edit_step(id, i, "", |s| match (&mut s.act, end) {
            (Act::Move { from, .. }, 0) => f(from),
            (Act::Move { to, .. }, _) | (Act::At(to), 1) => f(to),
            _ => {}
        })
    };
    let picker = move |end: usize, label: &'static str| {
        let title = move || if list(0).is_empty() { "곳" } else { label };
        view! {
            <div class="ends">
                <span class="muted">{title}</span>
                {move || {
                    let here = list(end);
                    let alone = here.len() == 1;
                    here.into_iter().map(|(n, name)| view! {
                        <span class="tag">{name}
                            {(!alone).then(|| view! { <button aria-label="빼기" title="빼기" on:click=move |_| { let n = n.clone(); change(end, Box::new(move |v| v.retain(|x| *x != n))) }>"×"</button> })}
                        </span>
                    }).collect_view()
                }}
                <select aria-label=format!("{label} 바꾸기") prop:value="" on:change=move |e| {
                    let v = event_target_value(&e);
                    if let Some(n) = v.strip_prefix('=') { let n = n.to_string(); change(end, Box::new(move |x| *x = vec![n])) }
                    if let Some(n) = v.strip_prefix('+') { let n = n.to_string(); change(end, Box::new(move |x| x.push(n))) }
                    if let Some(s) = e.target() { use wasm_bindgen::JsCast; s.unchecked_into::<web_sys::HtmlSelectElement>().set_value(""); }
                }>
                    <option value="">"바꾸기"</option>
                    {move || {
                        let here: Vec<String> = list(end).into_iter().map(|x| x.0).collect();
                        let rest = ed.doc.with(|d| d.nodes.iter().filter(|n| !here.contains(&n.id)).map(|n| (n.id.clone(), names(d, std::slice::from_ref(&n.id)))).collect::<Vec<_>>());
                        let group = |sign: &str| rest.iter().map(|(n, name)| view! { <option value=format!("{sign}{n}")>{name.clone()}</option> }).collect_view();
                        view! { <optgroup label="이곳으로 바꾸기">{group("=")}</optgroup><optgroup label="동시에 더하기">{group("+")}</optgroup> }
                    }}
                </select>
            </div>
        }
    };
    view! {
        <Show when=move || !list(0).is_empty()>{picker(0, "출발")}</Show>
        {picker(1, "도착")}
    }
}

/// 단계를 더하는 세 가지 길: 노드를 눌러 기록, 한 줄 적기, 강조와 멈춤.
#[component]
fn AddSteps(ed: Ed, id: u32) -> impl IntoView {
    let line = RwSignal::new(String::new());
    let wrong = RwSignal::new(String::new());
    let mine = move || ed.recording.get() && ed.proc.get() == Some(id);
    let submit = move || {
        let text = line.get_untracked();
        if text.trim().is_empty() {
            return;
        }
        let mut result = Ok(0);
        ed.edit("", |d| result = script::append_steps(d, id, &text));
        match result {
            Ok(_) => {
                line.set(String::new());
                wrong.set(String::new());
                ed.step.set(None);
            }
            Err(e) => wrong.set(e),
        }
    };
    let push = move |s: Step| {
        let mut at = 0;
        ed.edit("", |d| if let Some(p) = d.proc_mut(id) {
            at = p.steps.len();
            p.steps.push(s);
        });
        ed.step.set(Some(at));
    };
    let highlight = move |_| {
        // 고른 노드가 있으면 그곳, 없으면 지금 머무는 곳을 강조한다.
        let sel = ed.sel.get_untracked().node_ids().to_vec();
        let at = if sel.is_empty() { ed.doc.with_untracked(|d| ed.here(d)) } else { sel };
        if at.is_empty() { ed.ui.say("강조할 노드를 먼저 골라 주세요") } else { push(Step::new(Act::At(at))) }
    };
    view! {
        <div class="add-steps">
            <button class="b record" class:on=mine on:click=move |_| if mine() { ed.recording.set(false) } else { ed.proc.set(Some(id)); ed.start_recording() }>
                {icon("record")}{move || if mine() { "기록 끝내기" } else { "노드를 눌러 기록" }}
            </button>
            <button class="b" title="노드에서 일어나는 일을 단계로 넣기" on:click=highlight>"강조"</button>
            <button class="b" title="설명만 보여 주며 멈추기" on:click=move |_| push(Step::new(Act::Wait))>"멈춤"</button>
            <input class="quick" placeholder="또는 적기: 손님 -> 계산대 \"주문해요\"" aria-label="단계를 글로 적기" spellcheck="false"
                prop:value=move || line.get()
                on:input=move |e| { line.set(event_target_value(&e)); wrong.set(String::new()) }
                on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Enter" && !e.is_composing() { submit() } />
            <Show when=move || !wrong.with(|w| w.is_empty())><p class="wrong">{move || wrong.get()}</p></Show>
        </div>
    }
}

/// 기록 중에 그림 아래쪽에 뜨는 안내. 설명을 바로 적을 수 있다.
#[component]
pub fn RecordBar(ed: Ed) -> impl IntoView {
    let last = move || {
        let id = ed.proc.get()?;
        ed.doc.with(|d| {
            let p = d.proc(id)?;
            let i = p.steps.len().checked_sub(1)?;
            Some((id, i, target(d, &p.steps[i])))
        })
    };
    let made = Memo::new(move |_| ed.recording.get().then(|| ed.step.get()).flatten().and_then(|_| last()));
    let caption = Memo::new(move |_| {
        let (id, i, _) = made.get()?;
        ed.doc.with(|d| d.proc(id)?.steps.get(i).map(|s| s.caption.clone()))
    });
    let name = move || ed.proc.get().and_then(|id| ed.doc.with(|d| d.proc(id).map(|p| p.name.clone()))).unwrap_or_default();
    view! {
        <Show when=move || ed.recording.get()>
            <div class="record-bar" on:pointerdown=|e| e.stop_propagation()>
                <span class="dot"></span>
                <div class="grow">
                    <strong>{move || match made.get() {
                        Some((_, i, t)) => format!("{}. {t}", i + 1),
                        None if ed.record_from.get().is_some() => "이제 다음 노드를 누르세요".into(),
                        None => format!("‘{}’ 기록 중: 노드를 차례로 누르세요", name()),
                    }}</strong>
                    <Show when=move || made.get().is_some() fallback=|| view! { <small>"같은 노드를 한 번 더 누르면 강조, Shift를 누르고 누르면 동시에 이동해요"</small> }>
                        <Field class="caption" placeholder="설명을 적고, 다음 노드를 누르세요" value=Signal::derive(move || caption.get().unwrap_or_default())
                            on_input=move |v: String| if let Some((id, i, _)) = made.get_untracked() { ed.edit_step(id, i, "caption", |s| s.caption = v) } />
                    </Show>
                </div>
                <IconButton name="undo" tip="마지막 단계 취소" on_click=move |_| { ed.undo(); ed.step.set(None) } />
                <button class="b primary" on:click=move |_| ed.recording.set(false)>"끝내기"</button>
            </div>
        </Show>
    }
}

// ───────────────────────── 스크립트 ─────────────────────────

#[component]
fn Script(ed: Ed) -> impl IntoView {
    let area = NodeRef::<html::Textarea>::new();
    let paint = NodeRef::<html::Pre>::new();
    let text = RwSignal::new(ed.doc.with_untracked(script::write_body));
    /// 지금 글과 짝이 되는 문서
    type Base = StoredValue<Document>;
    let base: Base = StoredValue::new(ed.doc.get_untracked());
    let diags = Memo::new(move |_| text.with(|t| script::parse(t).1));
    let focused = StoredValue::new(false);

    // 그림이나 다른 사람 때문에 문서가 바뀌면 글을 다시 쓴다. 적던 줄이 덜 끝났으면 기다린다.
    let refresh = move || {
        let doc = ed.doc.get_untracked();
        if base.with_value(|b| b.same(&doc)) || (focused.get_value() && !diags.get_untracked().is_empty()) {
            return;
        }
        let (old, new) = (text.get_untracked(), script::write_body(&doc));
        base.set_value(doc);
        if old == new {
            return;
        }
        if let Some(e) = area.get_untracked() {
            let caret = e.selection_start().ok().flatten().unwrap_or(0);
            e.set_value(&new);
            let moved = keep_caret(&old, &new, caret);
            let _ = e.set_selection_range(moved, moved);
        }
        text.set(new);
    };
    Effect::new(move |_| {
        ed.doc.track();
        refresh();
    });
    Effect::new(move |_| {
        if let Some(e) = area.get() {
            e.set_value(&text.get_untracked());
        }
    });
    let typed = move |v: String| {
        text.set(v.clone());
        let mut mine = script::parse(&v).0;
        let was = base.get_value();
        script::carry_over(&mut mine, &was);
        let before = ed.scene.with_untracked(|s| s.bounds);
        // 글이 갈라져 나온 문서를 기준으로 합치므로, 그 사이 생긴 다른 변경을 덮어쓰지 않는다.
        ed.edit("script", |d| *d = merge(&was, &mine, d));
        base.set_value(mine);
        let now = ed.scene.with_untracked(|s| s.bounds);
        if (now.w() - before.w()).abs() > 60.0 || (now.h() - before.h()).abs() > 60.0 {
            ed.refit.update(|n| *n += 1);
        }
    };
    let copied = move |s: String, msg: &'static str| {
        leptos::task::spawn_local(async move {
            let ok = wasm_bindgen_futures::JsFuture::from(js::window().navigator().clipboard().write_text(&s)).await.is_ok();
            ed.ui.say(if ok { msg } else { "복사하지 못했어요. 브라우저의 클립보드 권한을 확인해 주세요" });
        });
    };
    view! {
        <div class="script">
            <div class="code">
                <pre node_ref=paint aria-hidden="true" inner_html=move || text.with(|t| colored(t, &diags.get()))></pre>
                <textarea node_ref=area spellcheck="false" aria-label="스크립트" autocapitalize="off" prop:readOnly=move || !ed.can_edit.get()
                    placeholder="절차 \"주문\"\n  손님 -> 계산대 \"주문해요\"\n  계산대 -> 주방, 음료대 \"동시에 전달해요\""
                    on:focus=move |_| focused.set_value(true)
                    on:blur=move |_| { focused.set_value(false); refresh() }
                    on:scroll=move |_| if let (Some(a), Some(p)) = (area.get_untracked(), paint.get_untracked()) { p.set_scroll_top(a.scroll_top()); p.set_scroll_left(a.scroll_left()) }
                    on:keydown=move |e: ev::KeyboardEvent| {
                        // Tab은 들여쓰기. Esc를 먼저 누르면 다음 칸으로 나갈 수 있다.
                        if e.key() == "Escape" { js::blur() }
                        if e.key() == "Tab" && !e.shift_key() && !e.is_composing() {
                            e.prevent_default();
                            if let Some(a) = area.get_untracked() { let _ = a.set_range_text("  "); let c = a.selection_start().ok().flatten().unwrap_or(0) + 2; let _ = a.set_selection_range(c, c); typed(a.value()) }
                        }
                    }
                    on:input=move |e| typed(event_target_value(&e))></textarea>
            </div>
            <Show when=move || !diags.with(|d| d.is_empty())>
                <ul class="diags">
                    {move || diags.get().into_iter().take(4).map(|d| view! { <li><b>{format!("{}줄", d.line)}</b>{d.msg}</li> }).collect_view()}
                </ul>
            </Show>
            <div class="script-foot">
                <button class="b" title="ChatGPT, Claude 등에 붙여 넣을 안내문을 복사합니다" on:click=move |_| copied(script::AI_PROMPT.into(), "안내문을 복사했어요. AI에게 붙여 넣고 절차를 설명한 뒤, 받은 답을 여기에 붙여 넣으세요")>{icon("copy")}"AI에게 부탁할 글 복사"</button>
                <button class="b" on:click=move |_| copied(text.get_untracked(), "스크립트를 복사했어요")>"전체 복사"</button>
            </div>
        </div>
    }
}

/// 글이 바뀌어도 커서가 보던 자리에 남게 한다. 위치는 UTF-16 단위다.
fn keep_caret(old: &str, new: &str, caret: u32) -> u32 {
    let (a, b): (Vec<u16>, Vec<u16>) = (old.encode_utf16().collect(), new.encode_utf16().collect());
    let caret = (caret as usize).min(a.len());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if caret <= head {
        return caret as u32;
    }
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let from_end = (a.len() - caret).min(tail);
    (b.len() - from_end) as u32
}

fn colored(text: &str, diags: &[script::Diag]) -> String {
    let mut out = String::new();
    for (n, line) in text.split('\n').enumerate() {
        let bad = diags.iter().any(|d| d.line == n + 1);
        out += if bad { "<div class='bad'>" } else { "<div>" };
        let mut at = 0;
        for (r, class) in script::highlight(line) {
            out += &svg::esc(&line[at..r.start]);
            out += &format!("<span class='{class}'>{}</span>", svg::esc(&line[r.clone()]));
            at = r.end;
        }
        out += &svg::esc(&line[at..]);
        out += "\n</div>";
    }
    out
}

// ───────────────────────── 속성 ─────────────────────────

#[component]
pub fn Inspector(ed: Ed) -> impl IntoView {
    let kind = Memo::new(move |_| match ed.sel.get() {
        Sel::Nodes(v) if v.len() == 1 => 1,
        Sel::Nodes(_) => 2,
        Sel::Edge(..) => 3,
        Sel::Group(_) => 4,
        Sel::None => 0,
    });
    move || {
        if !ed.can_edit.get() || ed.recording.get() || ed.editing.get().is_some() {
            return None;
        }
        let inner = match kind.get() {
            1 => view! { <NodeProps ed /> }.into_any(),
            2 => view! { <ManyProps ed /> }.into_any(),
            3 => view! { <EdgeProps ed /> }.into_any(),
            4 => view! { <GroupProps ed /> }.into_any(),
            _ => return None,
        };
        Some(view! { <aside class="inspector" on:pointerdown=|e| e.stop_propagation()>{inner}</aside> })
    }
}

fn each_node(ed: Ed, tag: &str, f: impl Fn(&mut Node)) {
    let ids = ed.sel.get_untracked().node_ids().to_vec();
    ed.edit(&if tag.is_empty() { String::new() } else { format!("{tag}{}", ids.join(",")) }, |d| {
        d.nodes.iter_mut().filter(|n| ids.contains(&n.id)).for_each(&f)
    });
}

#[component]
fn Shapes(ed: Ed, #[prop(into)] value: Signal<Option<Kind>>) -> impl IntoView {
    view! {
        <div class="shapes">
            {Kind::ALL.map(|(k, name, _)| view! {
                <button class:on=move || value.get() == Some(k) title=name aria-label=name on:click=move |_| each_node(ed, "", |n| n.kind = k)>{shape_icon(k)}</button>
            }).collect_view()}
        </div>
    }
}

pub fn shape_icon(k: Kind) -> impl IntoView {
    let d = match k {
        Kind::Box => "<rect x='2.500' y='5' width='19' height='14' rx='3'/>",
        Kind::Pill => "<rect x='2' y='6' width='20' height='12' rx='6'/>",
        Kind::Diamond => "<path d='M12 3.500 22 12l-10 8.500L2 12z'/>",
        Kind::Circle => "<ellipse cx='12' cy='12' rx='9' ry='8'/>",
        Kind::Db => "<path d='M4 6.500v11c0 1.700 3.600 3 8 3s8-1.300 8-3v-11'/><ellipse cx='12' cy='6.500' rx='8' ry='3'/>",
        Kind::Doc => "<path d='M4 4h16v14c-4-3-7 3.500-16 1z'/>",
        Kind::Note => "<path d='M4 4h11.500L20 8.500V20H4zM15 4v5h5'/>",
    };
    view! { <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" aria-hidden="true" inner_html=d></svg> }
}

/// 그림 파일을 노드에 넣는다.
pub fn put_image(ed: Ed, blob: web_sys::Blob, node: Option<String>, at: Option<Pt>) {
    leptos::task::spawn_local(async move {
        match js::shrink_image(&blob).await {
            Ok(data) if safe_image(&data) => {
                // 내용으로 이름을 지어, 같은 그림은 한 번만 저장되고 두 사람이 동시에 넣어도 겹치지 않는다.
                let hash = data.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
                let name = format!("그림{:08x}", hash >> 32);
                let mut made = None;
                ed.edit("", |d| {
                    d.assets.insert(name.clone(), data);
                    let id = node.unwrap_or_else(|| {
                        ed.pin(d);
                        let id = d.add_node("그림", Kind::Box, at.map(|p| pt(p.x.round(), p.y.round())));
                        if let Some(n) = d.node_mut(&id) {
                            n.label = String::new();
                        }
                        id
                    });
                    if let Some(n) = d.node_mut(&id) {
                        n.image = Some(name);
                    }
                    made = Some(id);
                });
                if let Some(id) = made {
                    ed.sel.set(Sel::Nodes(vec![id]));
                }
            }
            _ => ed.ui.say("그림을 읽지 못했어요. PNG, JPG, SVG, WebP 파일인지 확인해 주세요"),
        }
    });
}

#[component]
fn NodeProps(ed: Ed) -> impl IntoView {
    let node = Memo::new(move |_| {
        let id = ed.sel.with(|s| s.node_ids().first().cloned())?;
        ed.doc.with(|d| d.node(&id).cloned())
    });
    let old = StoredValue::new(None::<(String, String)>);
    let link_draft = RwSignal::new(None::<String>);
    view! {
        <h3>"노드"</h3>
        <Field multiline=true class="big" placeholder="이름 (둘째 줄은 작은 설명)" value=Signal::derive(move || node.get().map(|n| n.label).unwrap_or_default())
            on_focus=move |_| old.set_value(node.get_untracked().map(|n| (n.id, n.label)))
            on_input=move |v: String| each_node(ed, "label", |n| n.label = v.clone())
            on_done=move |_| if let Some((id, was)) = old.get_value() {
                old.set_value(None);
                let mut now = id.clone();
                ed.edit(&format!("label{id}"), |d| now = d.settle_id(&id, &was));
                if now != id && ed.sel.get_untracked().node_ids() == [id] { ed.sel.set(Sel::Nodes(vec![now])) }
            } />
        <Shapes ed value=Signal::derive(move || node.get().map(|n| n.kind)) />
        <Swatches none=true value=Signal::derive(move || node.get().and_then(|n| n.color)) on_pick=move |c| each_node(ed, "", |n| n.color = c) />
        <div class="row">
            <EmojiPick tip="아이콘" empty="아이콘" value=Signal::derive(move || node.get().and_then(|n| n.icon)) on_pick={move |v: Option<String>| each_node(ed, "icon", |n| n.icon = v.clone())} />
            <button class="b" on:click=move |_| { let id = node.get_untracked().map(|n| n.id); js::pick_file("image/*", move |f| put_image(ed, f.into(), id.clone(), None)) }>{icon("image")}"그림"</button>
            <Show when=move || node.get().is_some_and(|n| n.image.is_some())>
                <button class="link" on:click=move |_| each_node(ed, "", |n| n.image = None)>"그림 빼기"</button>
            </Show>
        </div>
        <Field placeholder="링크 https://…" value=Signal::derive(move || link_draft.get().or_else(|| node.get().and_then(|n| n.link)).unwrap_or_default())
            on_input=move |v: String| { let ok = v.is_empty() || safe_link(&v); link_draft.set((!ok).then(|| v.clone())); if ok { each_node(ed, "link", |n| n.link = Some(v.clone()).filter(|v| !v.is_empty())) } }
            on_done=move |_| if link_draft.get_untracked().is_some() { link_draft.set(None); ed.ui.say("링크는 http:// 또는 https:// 로 시작해야 해요") } />
        <Show when=move || node.get().is_some_and(|n| n.size.is_some())>
            <button class="link" on:click=move |_| each_node(ed, "", |n| n.size = None)>"크기를 글에 맞추기"</button>
        </Show>
        <Foot ed />
    }
}

#[component]
fn Foot(ed: Ed) -> impl IntoView {
    let nodes = move || ed.sel.with(|s| !s.node_ids().is_empty());
    view! {
        <div class="foot">
            <Show when=nodes>
                <button class="b" on:click=move |_| ed.make_group()>{icon("group")}"그룹으로"</button>
                <IconButton name="copy" tip="복제 (Ctrl+D)" on_click=move |_| crate::editor::duplicate(ed) />
            </Show>
            <IconButton name="trash" tip="지우기 (Delete)" on_click=move |_| ed.delete_selection() />
        </div>
    }
}

#[component]
fn ManyProps(ed: Ed) -> impl IntoView {
    let picked = move || ed.sel.with(|s| s.node_ids().to_vec());
    let same = move || {
        let ids = picked();
        ed.doc.with(|d| {
            let mut c = ids.iter().filter_map(|i| d.node(i)).map(|n| n.color);
            let first = c.next().flatten();
            c.all(|x| x == first).then_some(first).flatten()
        })
    };
    let align = move |x: bool| {
        let ids = ed.sel.get_untracked().node_ids().to_vec();
        ed.edit("", |d| {
            ed.pin(d);
            let v: Vec<f32> = ids.iter().filter_map(|i| d.node(i)?.pos).map(|p| if x { p.x } else { p.y }).collect();
            let mid = (v.iter().sum::<f32>() / v.len().max(1) as f32 / 10.0).round() * 10.0;
            for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                if let Some(p) = &mut n.pos {
                    if x { p.x = mid } else { p.y = mid }
                }
            }
        })
    };
    view! {
        <h3>{move || format!("노드 {}개", picked().len())}</h3>
        <Shapes ed value=Signal::derive(|| None) />
        <Swatches none=true value=Signal::derive(same) on_pick=move |c| each_node(ed, "", |n| n.color = c) />
        <div class="row">
            <button class="b" on:click=move |_| align(false)>"가로로 맞춤"</button>
            <button class="b" on:click=move |_| align(true)>"세로로 맞춤"</button>
        </div>
        <Foot ed />
    }
}

#[component]
fn EdgeProps(ed: Ed) -> impl IntoView {
    let edge = Memo::new(move |_| ed.doc.with(|d| ed.sel.with(|s| s.edge(d)).map(|i| d.edges[i].clone())));
    let set = move |tag: &str, f: Box<dyn FnOnce(&mut Edge)>| {
        let sel = ed.sel.get_untracked();
        ed.edit(tag, |d| {
            if let Some(i) = sel.edge(d) {
                f(&mut d.edges[i])
            }
        })
    };
    let has = move |f: fn(&Edge) -> bool| Signal::derive(move || edge.get().is_some_and(|e| f(&e)));
    let (dashed, both) = (has(|e| e.dashed), has(|e| e.both));
    view! {
        <h3>"선"</h3>
        <Field placeholder="선 위에 적을 말 (예: 예, 아니요)" value=Signal::derive(move || edge.get().map(|e| e.label).unwrap_or_default()) on_input=move |v: String| set("edge", Box::new(move |e| e.label = v)) />
        <div class="row">
            <button class="b" class:on=dashed on:click=move |_| set("", Box::new(|e| e.dashed = !e.dashed))>"점선"</button>
            <button class="b" class:on=both on:click=move |_| set("", Box::new(|e| e.both = !e.both))>"양쪽 화살표"</button>
        </div>
        <Swatches none=true value=Signal::derive(move || edge.get().and_then(|e| e.color)) on_pick=move |c| set("", Box::new(move |e| e.color = c)) />
        <Foot ed />
    }
}

#[component]
fn GroupProps(ed: Ed) -> impl IntoView {
    let group = Memo::new(move |_| ed.doc.with(|d| ed.sel.with(|s| s.group(d)).map(|i| d.groups[i].clone())));
    view! {
        <h3>"그룹"</h3>
        <button class="b" on:click=move |_| ed.editing.set(Some(ed.sel.get_untracked()))>{icon("pen")}{move || group.get().map(|g| g.label)}</button>
        <Swatches none=true value=Signal::derive(move || group.get().and_then(|g| g.color)) on_pick=move |c| {
            let sel = ed.sel.get_untracked();
            ed.edit("", |d| if let Some(i) = sel.group(d) { d.groups[i].color = c })
        } />
        <button class="b" on:click=move |_| if let Some(g) = group.get_untracked() { ed.sel.set(Sel::Nodes(g.members)) }>"안의 노드 모두 고르기"</button>
        <div class="foot"><button class="b" on:click=move |_| ed.delete_selection()>"그룹 풀기"</button></div>
    }
}
