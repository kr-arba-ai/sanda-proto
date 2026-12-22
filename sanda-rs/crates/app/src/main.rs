//! 산다 화면. 서버로 열면 로그인과 함께 쓰기가, 파일로 열면 혼자 쓰기가, 문서가 담겨 있으면 재생기가 된다.

mod canvas;
mod dock;
mod editor;
mod export;
mod home;
mod js;
mod live;
mod panel;
mod present;
mod state;
mod ui;

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use sanda_core::*;
use sanda_wire as wire;
use state::*;
use ui::*;
use wasm_bindgen::JsCast;

#[derive(Clone)]
enum Screen {
    Wait,
    Login,
    Library,
    Doc(Home, Document),
}

fn main() {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));
    leptos::mount::mount_to_body(App);
}

fn hash_doc() -> Option<String> {
    js::window().location().hash().ok()?.strip_prefix("#doc-").map(str::to_string)
}

#[component]
fn App() -> impl IntoView {
    let ui = Ui::new();
    provide_context(ui);
    let pops = OpenPop(RwSignal::new(0));
    provide_context(pops);
    let shut = window_event_listener(ev::pointerdown, move |e| {
        // 창 안을 누른 것은 창이 스스로 처리한다.
        let inside = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()?.closest(".pop,.pop-btn").ok()?);
        if inside.is_none() {
            pops.0.set(0);
        }
    });
    on_cleanup(move || shut.remove());

    let server = js::document().document_element().is_some_and(|e| e.get_attribute("data-sanda").as_deref() == Some("server"));
    let home = RwSignal::new(None::<wire::Home>);
    let screen = RwSignal::new(Screen::Wait);
    // 서버에 아직 보내지 못한 변경이 남았는지 묻는 길
    let busy = StoredValue::new(None::<Ed>);

    // 주소의 #doc-… 를 보고 화면을 정한다. 그래서 뒤로 가기와 링크 보내기가 된다.
    let route = move || {
        spawn_local(async move {
            if let Some(ed) = busy.get_value() {
                for _ in 0..60 {
                    if !live::unsaved(ed) {
                        break;
                    }
                    js::pause(50).await;
                }
            }
            if server && home.get_untracked().is_none() {
                match home::load_home(home).await {
                    Ok(()) => {}
                    Err((401, _)) => return screen.set(Screen::Login),
                    Err((_, m)) => {
                        ui.say(m);
                        return screen.set(Screen::Login);
                    }
                }
            }
            let Some(id) = hash_doc() else { return screen.set(Screen::Library) };
            match home::read_doc(server, &id).await {
                Ok(text) => {
                    let place = if server { Home::Server(id) } else { Home::Local(id) };
                    screen.set(Screen::Doc(place, script::parse(&text).0));
                }
                Err((401, _)) => {
                    home.set(None);
                    screen.set(Screen::Login);
                }
                Err((_, m)) => {
                    ui.say(m);
                    screen.set(Screen::Library);
                }
            }
        });
    };
    let go = move |id: Option<String>| {
        let hash = id.map(|i| format!("doc-{i}")).unwrap_or_default();
        let _ = js::window().location().set_hash(&hash);
    };
    let packed = js::element_text("sanda-doc");
    if packed.is_empty() {
        let h = window_event_listener(ev::hashchange, move |_| route());
        on_cleanup(move || h.remove());
        route();
    } else {
        screen.set(Screen::Doc(Home::Embedded, script::parse(&page::decode(&packed)).0));
    }
    let log_out = move |_| {
        spawn_local(async move {
            let _ = home::call("POST", "/api/logout", None).await;
            home.set(None);
            screen.set(Screen::Login);
        });
    };
    let leaving = window_event_listener(ev::beforeunload, move |e| {
        if busy.get_value().is_some_and(live::unsaved) {
            e.prevent_default();
        }
    });
    on_cleanup(move || leaving.remove());
    view! {
        {move || match screen.get() {
            Screen::Wait => ().into_any(),
            Screen::Login => view! { <home::Login done=Callback::new(move |_| route()) /> }.into_any(),
            Screen::Library => {
                js::document().set_title("산다");
                view! { <home::Library server home open_doc=Callback::new(move |id| go(Some(id))) log_out=Callback::new(log_out) /> }.into_any()
            }
            Screen::Doc(place, doc) => view! { <Doc place doc busy back=Callback::new(move |_| go(None)) /> }.into_any(),
        }}
        <Toast ui />
    }
}

#[component]
fn Doc(place: Home, doc: Document, busy: StoredValue<Option<Ed>>, back: Callback<()>) -> impl IntoView {
    let ed = Ed::new(ui(), place.clone(), doc);
    match place {
        Home::Embedded => ed.mode.set(Mode::Present),
        Home::Local(_) => ed.status.set("저장됨".into()),
        Home::Server(id) => {
            let ended = RwSignal::new(false);
            live::connect(ed, id, ended);
            busy.set_value(Some(ed));
            Effect::new(move |_| if ended.get() { back.run(()) });
            on_cleanup(move || {
                busy.set_value(None);
                live::disconnect(ed);
            });
        }
    }
    Effect::new(move |_| {
        let name = ed.doc.with(|d| if d.title.is_empty() { "제목 없음".into() } else { d.title.clone() });
        js::document().set_title(&format!("{name} - 산다"));
    });
    view! { <editor::Editor ed back /> }
}

#[component]
fn Toast(ui: Ui) -> impl IntoView {
    view! {
        {
            let esc = window_event_listener(ev::keydown, move |e| if e.key() == "Escape" && ui.ask.with_untracked(|a| a.is_some()) { ui.ask.set(None) });
            on_cleanup(move || esc.remove());
        }
        <div class="toast" role="status" class:show=move || ui.toast_text().is_some()>{move || ui.toast_text()}</div>
        {move || ui.ask.get().map(|(text, yes)| view! {
            <div class="veil" on:pointerdown=move |_| ui.ask.set(None)>
                <div class="dialog ask" role="alertdialog" aria-modal="true" on:pointerdown=|e| e.stop_propagation()>
                    <p>{text}</p>
                    <div class="row end">
                        <button class="b" autofocus on:click=move |_| ui.ask.set(None)>"취소"</button>
                        <button class="b danger-fill" on:click=move |_| { ui.ask.set(None); yes.run(()) }>"네, 그렇게 할게요"</button>
                    </div>
                </div>
            </div>
        })}
    }
}
