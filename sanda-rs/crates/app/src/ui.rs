//! 여러 화면이 함께 쓰는 작은 부품들.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use sanda_core::{Rgb, PALETTE};
use wasm_bindgen::JsCast;

/// 20×20 선 그림 아이콘.
pub fn icon(name: &str) -> impl IntoView {
    let d = match name {
        "play" => "<path d='M6 4.2v11.6a.6.6 0 0 0 .9.5l9.4-5.8a.6.6 0 0 0 0-1L6.900 3.700a.6.6 0 0 0-.9.5z' fill='currentColor' stroke='none'/>",
        "pause" => "<rect x='5' y='4' width='3.6' height='12' rx='1' fill='currentColor' stroke='none'/><rect x='11.4' y='4' width='3.6' height='12' rx='1' fill='currentColor' stroke='none'/>",
        "stop" => "<rect x='5' y='5' width='10' height='10' rx='2' fill='currentColor' stroke='none'/>",
        "next" => "<path d='M5 4.800v10.400l7.500-5.200z' fill='currentColor' stroke='none'/><path d='M15 4.500v11'/>",
        "prev" => "<path d='M15 4.800v10.400L7.500 10z' fill='currentColor' stroke='none'/><path d='M5 4.500v11'/>",
        "record" => "<circle cx='10' cy='10' r='5' fill='currentColor' stroke='none'/><circle cx='10' cy='10' r='7.500'/>",
        "loop" => "<path d='M4 9a5 5 0 0 1 5-4.500h6M13 2l2.500 2.500L13 7M16 11a5 5 0 0 1-5 4.500H5M7 18l-2.500-2.500L7 13'/>",
        "steps" => "<path d='M3 16h4v-4h4V8h4V4h3'/>",
        "undo" => "<path d='M7 4 3.500 7.500 7 11M4 7.500h7.500a4.500 4.500 0 0 1 0 9H8'/>",
        "redo" => "<path d='m13 4 3.500 3.500L13 11M16 7.500H8.500a4.500 4.500 0 0 0 0 9H12'/>",
        "plus" => "<path d='M10 4v12M4 10h12'/>",
        "close" => "<path d='m5 5 10 10M15 5 5 15'/>",
        "trash" => "<path d='M4 6h12M8 6V4h4v2M6 6l.7 10h6.600L14 6M8.500 9v4M11.500 9v4'/>",
        "more" => "<circle cx='4.500' cy='10' r='1.300' fill='currentColor' stroke='none'/><circle cx='10' cy='10' r='1.300' fill='currentColor' stroke='none'/><circle cx='15.500' cy='10' r='1.300' fill='currentColor' stroke='none'/>",
        "down" => "<path d='m5 8 5 5 5-5'/>",
        "right" => "<path d='m8 5 5 5-5 5'/>",
        "back" => "<path d='M12.500 4.500 7 10l5.500 5.500'/>",
        "share" => "<circle cx='7' cy='7' r='3'/><path d='M2 16.500c.5-3 2.500-4.500 5-4.500s4.500 1.500 5 4.500M15 6v6M12 9h6'/>",
        "export" => "<path d='M10 12.500V3M6.500 6 10 2.800 13.500 6M4 11v5h12v-5'/>",
        "sun" => "<circle cx='10' cy='10' r='3.200'/><path d='M10 2.500v2M10 15.500v2M2.500 10h2M15.500 10h2M4.700 4.700l1.400 1.400M13.900 13.900l1.400 1.400M4.700 15.300l1.400-1.400M13.900 6.100l1.400-1.400'/>",
        "fit" => "<path d='M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4'/>",
        "arrange" => "<rect x='2.500' y='7.500' width='5' height='5' rx='1'/><rect x='12.500' y='2.500' width='5' height='5' rx='1'/><rect x='12.500' y='12.500' width='5' height='5' rx='1'/><path d='M7.500 10h2.500M10 5v10M10 5h2.500M10 15h2.500'/>",
        "full" => "<path d='M12 3h5v5M17 3l-5.500 5.500M8 17H3v-5M3 17l5.500-5.500'/>",
        "list" => "<path d='M7.500 5H17M7.500 10H17M7.500 15H17M3.500 5h.01M3.500 10h.01M3.500 15h.01' stroke-width='2'/>",
        "help" => "<circle cx='10' cy='10' r='7.500'/><path d='M7.800 7.800a2.200 2.200 0 1 1 3 2c-.6.3-.8.7-.8 1.500M10 14h.01'/>",
        "image" => "<rect x='3' y='4' width='14' height='12' rx='2'/><circle cx='7.500' cy='8.500' r='1.300'/><path d='m4 14.500 4-3.500 2.500 2 3-3 3 3'/>",
        "group" => "<rect x='2.500' y='2.500' width='15' height='15' rx='3' stroke-dasharray='3 2.200'/><rect x='6' y='7.500' width='3.500' height='5' rx='1'/><rect x='11' y='7.500' width='3.500' height='5' rx='1'/>",
        "copy" => "<rect x='7' y='7' width='10' height='10' rx='2'/><path d='M13 7V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h2'/>",
        "pen" => "<path d='m4 16 .8-3.500L13.500 3.800l2.700 2.700L7.500 15.200z'/>",
        "file" => "<path d='M5 2.500h6.500L16 7v10.500H5zM11.500 2.500V7H16'/>",
        _ => "",
    };
    view! {
        <svg class="icon" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" inner_html=d></svg>
    }
}

/// 아이콘 단추. `tip` 은 화면 읽기 프로그램에도 전해진다.
#[component]
pub fn IconButton(
    #[prop(into)] name: Signal<&'static str>,
    #[prop(into)] tip: Signal<String>,
    #[prop(into)] on_click: Callback<()>,
    #[prop(optional, into)] on: Signal<bool>,
    #[prop(optional, into)] off: Signal<bool>,
) -> impl IntoView {
    view! {
        <button class="ib" class:on=on title=tip aria-label=tip prop:disabled=off on:click=move |_| on_click.run(())>
            {move || icon(name.get())}
        </button>
    }
}

/// 이 안의 입력 칸을 고칠 수 있는가. 보기 권한만 있는 사람에게는 읽기 전용이 된다.
#[derive(Clone, Copy)]
pub struct Editable(pub RwSignal<bool>);

/// 한글 조합을 방해하지 않는 입력 칸. 바깥 값이 정말 달라졌을 때만 칸을 고친다.
#[component]
pub fn Field(
    #[prop(into)] value: Signal<String>,
    #[prop(into)] on_input: Callback<String>,
    /// 다 적고 나갈 때 (Enter 또는 다른 곳을 누름)
    #[prop(optional, into)] on_done: Option<Callback<()>>,
    #[prop(optional, into)] on_focus: Option<Callback<()>>,
    #[prop(optional, into)] placeholder: String,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] label: String,
    #[prop(optional)] multiline: bool,
) -> impl IntoView {
    let editable = use_context::<Editable>();
    let locked = move || editable.is_some_and(|e| !e.0.try_get().unwrap_or(true));
    let label = if label.is_empty() { placeholder.clone() } else { label };
    let done = move || {
        if let Some(d) = on_done {
            // 칸이 사라지면서 생긴 blur는 이미 저장된 뒤다.
            let _ = d.try_run(());
        }
    };
    let focus = move |_: ev::FocusEvent| {
        if let Some(f) = on_focus {
            f.run(())
        }
    };
    if multiline {
        let r = NodeRef::<html::Textarea>::new();
        let grow = move || {
            if let Some(e) = r.try_get_untracked().flatten() {
                let s = web_sys::HtmlElement::style(&e);
                let _ = s.set_property("height", "auto");
                let _ = s.set_property("height", &format!("{}px", e.scroll_height()));
            }
        };
        Effect::new(move |_| {
            let v = value.get();
            if let Some(e) = r.get() {
                if e.value() != v {
                    e.set_value(&v);
                }
                request_animation_frame(grow);
            }
        });
        view! {
            <textarea node_ref=r rows="1" class=class placeholder=placeholder aria-label=label spellcheck="false" prop:readOnly=locked
                on:input=move |e| { on_input.run(event_target_value(&e)); grow() }
                on:focus=focus on:blur=move |_| done()></textarea>
        }
        .into_any()
    } else {
        let r = NodeRef::<html::Input>::new();
        Effect::new(move |_| {
            let v = value.get();
            if let Some(e) = r.get() {
                if e.value() != v {
                    e.set_value(&v);
                }
            }
        });
        view! {
            <input node_ref=r class=class placeholder=placeholder aria-label=label spellcheck="false" autocomplete="off" prop:readOnly=locked
                on:input=move |e| on_input.run(event_target_value(&e))
                on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Enter" && !e.is_composing() {
                    if let Some(t) = e.target() { let _ = t.unchecked_into::<web_sys::HtmlElement>().blur(); }
                }
                on:focus=focus on:blur=move |_| done() />
        }
        .into_any()
    }
}

/// 색 고르기. `none` 이 참이면 "색 없음"도 고를 수 있다.
#[component]
pub fn Swatches(#[prop(into)] value: Signal<Option<Rgb>>, #[prop(into)] on_pick: Callback<Option<Rgb>>, #[prop(optional)] none: bool) -> impl IntoView {
    view! {
        <div class="swatches" role="group" aria-label="색">
            {none.then(|| view! {
                <button class="sw none" class:on=move || value.get().is_none() title="색 없음" aria-label="색 없음" on:click=move |_| on_pick.run(None)></button>
            })}
            {PALETTE.map(|(ko, _, c)| view! {
                <button class="sw" class:on=move || value.get() == Some(c) style=format!("--c:{}", c.hex()) title=ko aria-label=ko on:click=move |_| on_pick.run(Some(c))></button>
            }).collect_view()}
        </div>
    }
}

const EMOJI: &[&str] = &[
    "👤", "🙋", "🧑‍💻", "🧑‍🏫", "🧑‍⚕️", "🧑‍🍳", "👥", "🤖", "✉️", "📨", "📦", "📄", "📋", "🧾", "📝", "📁", "🔑", "🔐", "🎫", "💳",
    "💰", "🛒", "🎁", "🚚", "☕", "🍱", "💻", "📱", "🖥️", "🗄️", "🌐", "☁️", "⚙️", "🔧", "🔍", "🔔", "💬", "📞", "📊", "📚",
    "🏠", "🏢", "🏥", "🏫", "🏪", "🚗", "✈️", "🌱", "🌊", "☀️", "💧", "🔥", "⚡", "❤️", "🧪", "🧬", "⭐", "🎯", "⏳", "🚀",
];
const MARKS: &[&str] = &["✅", "❌", "⚠️", "⏳", "🔒", "🔓", "❓", "❗", "💡", "⭐", "🎉", "완료", "대기", "실패"];

/// 그림 글자를 고르는 단추. 목록에 없으면 직접 적을 수 있다.
#[component]
pub fn EmojiPick(
    #[prop(into)] value: Signal<Option<String>>,
    #[prop(into)] on_pick: Callback<Option<String>>,
    #[prop(into)] tip: String,
    #[prop(optional)] marks: bool,
    #[prop(optional, into)] empty: String,
) -> impl IntoView {
    let choices = if marks { MARKS } else { EMOJI };
    let empty = if empty.is_empty() { "＋".to_string() } else { empty };
    view! {
        <Pop class="emoji-pop" tip=tip label=move || value.get().unwrap_or(empty.clone()) filled=Signal::derive(move || value.get().is_some())>
            <div class="emoji-grid">
                {choices.iter().map(|e| view! {
                    <button class:word=e.is_ascii() || e.chars().next().is_some_and(char::is_alphabetic) class:on=move || value.get().as_deref() == Some(e)
                        on:click=move |_| { on_pick.run(Some(e.to_string())); close_pops() }>{*e}</button>
                }).collect_view()}
            </div>
            <div class="row">
                <Field class="grow" placeholder="직접 적기" value=Signal::derive(move || value.get().unwrap_or_default())
                    on_input=move |s: String| on_pick.run(Some(s.trim().chars().take(12).collect::<String>()).filter(|s| !s.is_empty())) />
                <button class="b small" on:click=move |_| { on_pick.run(None); close_pops() }>"없애기"</button>
            </div>
        </Pop>
    }
}

#[derive(Clone, Copy)]
pub struct OpenPop(pub RwSignal<u32>);

pub fn close_pops() {
    if let Some(p) = use_context::<OpenPop>() {
        p.0.set(0);
    }
}

/// 누르면 열리는 작은 창. 화면에 하나만 열리고, 바깥을 누르거나 Esc를 누르면 닫힌다.
#[component]
pub fn Pop(
    #[prop(into)] label: TextProp,
    #[prop(into)] tip: String,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] button: String,
    #[prop(optional, into)] filled: Signal<bool>,
    /// 글자 대신 보여 줄 아이콘
    #[prop(optional)] glyph: &'static str,
    children: ChildrenFn,
) -> impl IntoView {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let me = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let open = expect_context::<OpenPop>().0;
    let btn = NodeRef::<html::Button>::new();
    let pop = NodeRef::<html::Div>::new();
    // 화면 끝에서 잘리지 않게 자리를 잡는다.
    Effect::new(move |_| {
        let (Some(b), Some(p)) = (btn.get(), pop.get()) else { return };
        request_animation_frame(move || {
            let (b, r) = (b.get_bounding_client_rect(), p.get_bounding_client_rect());
            let w = crate::js::window();
            let size = |v: Result<wasm_bindgen::JsValue, _>| v.ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
            let (vw, vh) = (size(w.inner_width()), size(w.inner_height()));
            let x = b.left().min(vw - r.width() - 8.0).max(8.0);
            let below = b.bottom() + 6.0;
            let y = if below + r.height() > vh - 8.0 { (b.top() - r.height() - 6.0).max(8.0) } else { below };
            let s = web_sys::HtmlElement::style(&p);
            let _ = s.set_property("left", &format!("{x}px"));
            let _ = s.set_property("top", &format!("{y}px"));
            let _ = s.set_property("visibility", "visible");
        });
    });
    let children = StoredValue::new(children);
    let class = StoredValue::new(format!("pop {class}"));
    view! {
        <button node_ref=btn class=format!("pop-btn {button}") class:on=move || open.get() == me class:filled=filled title=tip.clone() aria-label=tip aria-haspopup="true"
            aria-expanded=move || (open.get() == me).to_string()
            on:pointerdown=|e| e.stop_propagation()
            on:click=move |e| { e.stop_propagation(); open.update(|o| *o = if *o == me { 0 } else { me }) }>
            {if glyph.is_empty() { None } else { Some(icon(glyph)) }}
            <span>{move || label.get()}</span>
        </button>
        <Show when=move || open.get() == me>
            <div node_ref=pop class=class.get_value() style="visibility:hidden" on:pointerdown=|e| e.stop_propagation()>
                {children.with_value(|c| c())}
            </div>
        </Show>
    }
}

/// 가운데 뜨는 창.
#[component]
pub fn Dialog(open: RwSignal<bool>, #[prop(into)] title: String, #[prop(optional, into)] class: String, children: ChildrenFn) -> impl IntoView {
    let children = StoredValue::new(children);
    let esc = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" && open.get_untracked() {
            open.set(false);
        }
    });
    on_cleanup(move || esc.remove());
    let (title, class) = (StoredValue::new(title), StoredValue::new(format!("dialog {class}")));
    view! {
        <Show when=move || open.get()>
            <div class="veil" on:pointerdown=move |_| open.set(false)>
                <div class=class.get_value() role="dialog" aria-modal="true" aria-label=title.get_value() on:pointerdown=|e| e.stop_propagation()>
                    <header><h2>{title.get_value()}</h2><IconButton name="close" tip="닫기" on_click=move |_| open.set(false) /></header>
                    {children.with_value(|c| c())}
                </div>
            </div>
        </Show>
    }
}
