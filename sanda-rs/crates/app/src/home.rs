//! 로그인과 문서 목록. 서버로 열면 작업공간이, 파일로 열면 이 브라우저의 보관함이 보인다.

use crate::canvas::peer_color;
use crate::export::file_name;
use crate::js;
use crate::state::*;
use crate::ui::*;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use sanda_core::svg::{Poster, Shot, DARK, LIGHT};
use sanda_core::*;
use sanda_wire as wire;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

type Failure = (u16, String);

/// 서버에 부탁한다. 실패하면 (상태 코드, 사람이 읽을 까닭)을 돌려준다.
pub async fn call(method: &str, path: &str, body: Option<String>) -> Result<String, Failure> {
    let offline = |_| (0, "서버에 연결하지 못했어요. 잠시 뒤 다시 해 주세요".to_string());
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    if let Some(b) = body {
        let h = web_sys::Headers::new().map_err(offline)?;
        h.set("content-type", "application/json").map_err(offline)?;
        init.set_headers(&h);
        init.set_body(&b.into());
    }
    let r = JsFuture::from(js::window().fetch_with_str_and_init(path, &init)).await.map_err(offline)?;
    let r: web_sys::Response = r.unchecked_into();
    let text = JsFuture::from(r.text().map_err(offline)?).await.map_err(offline)?.as_string().unwrap_or_default();
    if r.ok() { Ok(text) } else { Err((r.status(), text)) }
}

fn json<T: serde::Serialize>(v: &T) -> Option<String> {
    serde_json::to_string(v).ok()
}

// ───────────────────────── 보관하는 곳 ─────────────────────────

#[derive(Clone, PartialEq, Debug)]
pub enum Shelf {
    /// 이 브라우저
    Local,
    /// 서버의 작업공간
    Space(String),
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Kept {
    id: String,
    updated: i64,
}

fn kept() -> Vec<Kept> {
    js::load("sanda.docs").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn keep(list: &[Kept]) -> bool {
    serde_json::to_string(list).is_ok_and(|t| js::save("sanda.docs", &t))
}

fn now_secs() -> i64 {
    (js::now() / 1000.0) as i64
}

fn local_key(id: &str) -> String {
    format!("sanda.doc.{id}")
}

pub fn local_text(id: &str) -> Option<String> {
    js::load(&local_key(id))
}

pub fn save_local(id: &str, text: &str) -> bool {
    let mut list = kept();
    list.retain(|k| k.id != id);
    list.insert(0, Kept { id: id.into(), updated: now_secs() });
    js::save(&local_key(id), text) && keep(&list)
}

/// 처음 연 사람에게는 예제를 채워 둔다.
fn seed() {
    if js::load("sanda.docs").is_none() {
        for (i, e) in examples::ALL.iter().enumerate().rev() {
            save_local(&format!("ex{i}"), e.script);
        }
    }
}

fn new_id() -> String {
    format!("{:x}{:x}", js::now() as u64, (js_sys::Math::random() * 1e9) as u64)
}

fn local_list() -> Vec<wire::DocInfo> {
    seed();
    let title = |id: &str| local_text(id).map(|t| script::parse(&t).0.title);
    kept().into_iter().filter_map(|k| Some(wire::DocInfo { title: title(&k.id)?, id: k.id, updated: k.updated, updated_by: String::new() })).collect()
}

async fn create(shelf: &Shelf, text: String) -> Result<String, Failure> {
    match shelf {
        Shelf::Local => {
            let id = new_id();
            if save_local(&id, &text) {
                Ok(id)
            } else {
                js::forget(&local_key(&id));
                Err((0, "이 브라우저에 저장할 자리가 없어요. 안 쓰는 문서를 지우거나 파일로 내려받아 주세요".into()))
            }
        }
        Shelf::Space(s) => {
            let r = call("POST", &format!("/api/spaces/{s}/docs"), json(&wire::Text { text })).await?;
            Ok(serde_json::from_str::<wire::Created>(&r).map_err(|e| (0, e.to_string()))?.id)
        }
    }
}

pub async fn read_doc(server: bool, id: &str) -> Result<String, Failure> {
    if server {
        let r = call("GET", &format!("/api/docs/{id}"), None).await?;
        Ok(serde_json::from_str::<wire::Text>(&r).map_err(|e| (0, e.to_string()))?.text)
    } else {
        local_text(id).ok_or((404, "이 브라우저에 없는 문서예요".into()))
    }
}

/// 산다 파일이나, 내보낸 HTML에서 문서를 꺼낸다.
pub fn from_file(text: &str) -> Option<String> {
    let text = match text.find("id=\"sanda-doc\"") {
        Some(at) => {
            let rest = &text[at..];
            page::decode(&rest[rest.find('>')? + 1..rest.find("</script>")?])
        }
        None => text.to_string(),
    };
    let d = script::parse(&text).0;
    (!d.nodes.is_empty() || !d.procs.is_empty() || !d.title.is_empty()).then_some(text)
}

// ───────────────────────── 로그인 ─────────────────────────

#[component]
pub fn Login(done: Callback<()>) -> impl IntoView {
    let id = RwSignal::new(String::new());
    let pw = RwSignal::new(String::new());
    let wrong = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let submit = move |e: ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        wrong.set(String::new());
        spawn_local(async move {
            let body = json(&wire::Login { id: id.get_untracked().trim().into(), password: pw.get_untracked() });
            let r = call("POST", "/api/login", body).await;
            busy.set(false);
            match r {
                Ok(_) => done.run(()),
                Err((_, m)) => wrong.set(m),
            }
        });
    };
    let art = {
        let d = script::parse(examples::ALL[0].script).0;
        move || picture(&d, ui().dark.get(), true, false)
    };
    view! {
        <main class="login">
            <form on:submit=submit>
                <h1 class="brand">"산다"</h1>
                <p>"절차를 그리고, 움직이고, 함께 고쳐요."</p>
                <label>"아이디"<input name="username" autocomplete="username" autofocus prop:value=move || id.get() on:input=move |e| id.set(event_target_value(&e)) /></label>
                <label>"비밀번호"<input name="password" type="password" autocomplete="current-password" prop:value=move || pw.get() on:input=move |e| pw.set(event_target_value(&e)) /></label>
                <p class="wrong" role="alert">{move || wrong.get()}</p>
                <button class="b primary big" type="submit" prop:disabled=move || busy.get()>"로그인"</button>
            </form>
            <img class="demo" alt="카페 주문 절차가 움직이는 예시" src=art />
        </main>
    }
}

// ───────────────────────── 목록 ─────────────────────────

/// 문서를 그림 하나로. 다른 그림과 섞이지 않게 data URI로 만든다.
fn picture(d: &Document, dark: bool, animated: bool, title: bool) -> String {
    let scene = Scene::build(d);
    let plan = Plan::build(d, &scene, Scope::All);
    let shot = Shot { look: if dark { DARK } else { LIGHT }, scope: Scope::All, title, captions: false, numbers: None };
    let p = Poster::new(d, &scene, &plan, &shot);
    let svg = if animated && plan.total > 0.0 { p.animated() } else { p.still(None) };
    format!("data:image/svg+xml,{}", String::from(js_sys::encode_uri_component(&svg)))
}

fn ago(t: i64) -> String {
    let s = (now_secs() - t).max(0);
    match s {
        0..60 => "방금".into(),
        60..3600 => format!("{}분 전", s / 60),
        3600..86400 => format!("{}시간 전", s / 3600),
        _ => format!("{}일 전", s / 86400),
    }
}

pub async fn load_home(home: RwSignal<Option<wire::Home>>) -> Result<(), Failure> {
    let r = call("GET", "/api/home", None).await?;
    let h = serde_json::from_str::<wire::Home>(&r).map_err(|e| (0, e.to_string()))?;
    if home.try_get_untracked().flatten().as_ref() != Some(&h) {
        home.try_set(Some(h));
    }
    Ok(())
}

/// 문서 목록 화면. `home` 이 있으면 서버, 없으면 이 브라우저.
#[component]
pub fn Library(server: bool, home: RwSignal<Option<wire::Home>>, open_doc: Callback<String>, log_out: Callback<()>) -> impl IntoView {
    let ui = ui();
    let picked = RwSignal::new(js::load("sanda.space").unwrap_or_default());
    let local = RwSignal::new(if server { vec![] } else { local_list() });
    let space = Memo::new(move |_| {
        home.with(|h| {
            let s = &h.as_ref()?.spaces;
            s.iter().find(|s| s.id == picked.get()).or(s.first()).cloned()
        })
    });
    let shelf = move || match space.get_untracked() {
        Some(s) if server => Shelf::Space(s.id),
        _ => Shelf::Local,
    };
    let docs = Memo::new(move |_| if server { space.get().map(|s| s.docs).unwrap_or_default() } else { local.get() });
    let can_edit = move || !server || space.with(|s| s.as_ref().is_some_and(|s| s.role.can_edit()));
    let owner = move || space.with(|s| s.as_ref().is_some_and(|s| s.role == wire::Role::Owner));
    let sharing = RwSignal::new(false);
    let share_id = RwSignal::new(String::new());

    let refresh = move || {
        if picked.try_get_untracked().is_none() {
            return;
        }
        if !server {
            return local.set(local_list());
        }
        spawn_local(async move {
            if let Err((401, _)) = load_home(home).await {
                log_out.run(());
            }
        });
    };
    let act = move |method: &'static str, path: String, body: Option<String>, said: &'static str| {
        spawn_local(async move {
            match call(method, &path, body).await {
                Ok(_) if !said.is_empty() => ui.say(said),
                Ok(_) => {}
                Err((_, m)) => ui.say(m),
            }
            refresh();
        });
    };
    if server {
        refresh();
        // 방금 고친 문서는 서버가 곧(1초 안에) 저장하므로 한 번 더 본다.
        js::after(1300, refresh);
        // 다른 사람이 문서를 더하거나 나를 초대하면 곧 보이게 한다.
        let timer = set_interval_with_handle(refresh, std::time::Duration::from_secs(5)).ok();
        on_cleanup(move || if let Some(t) = timer { t.clear() });
    }

    let add = move |text: String| {
        let s = shelf();
        spawn_local(async move {
            match create(&s, text).await {
                Ok(id) => open_doc.run(id),
                Err((_, m)) => ui.say(m),
            }
        });
    };
    let import = move |f: web_sys::File| {
        spawn_local(async move {
            match js::read_text(&f).await.as_deref().and_then(from_file) {
                Some(t) => add(t),
                None => ui.say("산다 파일(.sanda)이나 산다에서 내보낸 HTML만 열 수 있어요"),
            }
        });
    };
    let new_space = move |_| {
        spawn_local(async move {
            match call("POST", "/api/spaces", json(&wire::Named { name: "새 작업공간".into() })).await {
                Ok(r) => {
                    if let Ok(c) = serde_json::from_str::<wire::Created>(&r) {
                        picked.set(c.id.clone());
                        js::save("sanda.space", &c.id);
                    }
                    refresh();
                }
                Err((_, m)) => ui.say(m),
            }
        });
    };
    let copy_to = move |id: String, to: Shelf, said: &'static str| {
        close_pops();
        spawn_local(async move {
            let r = match read_doc(server, &id).await {
                Ok(t) => create(&to, t).await,
                Err(e) => Err(e),
            };
            match r {
                Ok(_) => ui.say(said),
                Err((_, m)) => ui.say(m),
            }
            refresh();
        });
    };
    let save_file = move |id: String| {
        close_pops();
        spawn_local(async move {
            if let Ok(t) = read_doc(server, &id).await {
                let title = script::parse(&t).0.title;
                if let Ok(b) = js::blob(t.as_bytes(), "text/plain") {
                    let _ = js::download(b, &file_name(&title, "sanda")).await;
                }
            }
        });
    };
    let delete = move |d: wire::DocInfo| {
        close_pops();
        let id = d.id.clone();
        ui.ask.set(Some((format!("‘{}’ 문서를 지울까요? 되돌릴 수 없어요.", if d.title.is_empty() { "제목 없음" } else { &d.title }), Callback::new(move |_| {
            if server {
                act("DELETE", format!("/api/docs/{id}"), None, "지웠어요");
            } else {
                let mut l = kept();
                l.retain(|k| k.id != id);
                keep(&l);
                js::forget(&local_key(&id));
                refresh();
            }
        }))));
    };
    let mine = move || home.with(|h| h.as_ref().map(|h| h.me.clone()));
    let over = RwSignal::new(false);
    view! {
        <main class="library" class:dropping=over
            on:dragover=move |e: ev::DragEvent| { e.prevent_default(); over.set(true) }
            on:dragleave=move |_| over.set(false)
            on:drop=move |e: ev::DragEvent| {
                e.prevent_default();
                over.set(false);
                if let Some(f) = e.data_transfer().and_then(|d| d.files()).and_then(|f| f.get(0)) { import(f) }
            }>
            <aside class="nav">
                <h1 class="brand">"산다"</h1>
                <Show when=move || server fallback=|| view! { <p class="hint">"문서는 이 브라우저에만 저장돼요. 다른 곳에서 쓰려면 파일로 내려받으세요."</p> }>
                    <h2>"작업공간"</h2>
                    <ul>
                        {move || home.with(|h| h.as_ref().map(|h| h.spaces.clone())).unwrap_or_default().into_iter().map(|s| {
                            let id = s.id.clone();
                            let me = s.id.clone();
                            view! {
                                <li><button class:on=move || space.with(|x| x.as_ref().is_some_and(|x| x.id == me)) on:click=move |_| { picked.set(id.clone()); js::save("sanda.space", &id); }>
                                    <span>{s.name.clone()}</span>{(s.members.len() > 1).then(|| view! { <small>{format!("{}명", s.members.len())}</small> })}
                                </button></li>
                            }
                        }).collect_view()}
                    </ul>
                    <button class="b" on:click=new_space>{icon("plus")}"작업공간 만들기"</button>
                </Show>
                <span class="grow"></span>
                <div class="row me">
                    {move || mine().map(|u| view! { <Avatar user=u /> })}
                    <span class="grow">{move || mine().map(|u| u.name)}</span>
                    <IconButton name="sun" tip="밝게 / 어둡게" on_click=move |_| ui.toggle_dark() />
                    <Show when=move || server><button class="link" on:click=move |_| log_out.run(())>"로그아웃"</button></Show>
                </div>
            </aside>
            <section class="shelf">
                <header>
                    {move || match (server, space.with(|s| s.as_ref().map(|s| s.id.clone())), owner()) {
                        (true, Some(id), true) => {
                            let name = Memo::new(move |_| space.get().map(|s| s.name).unwrap_or_default());
                            let draft = StoredValue::new(None::<String>);
                            view! { <Field class="space-name" label="작업공간 이름" value=name on_input=move |v: String| draft.set_value(Some(v))
                                on_done=move |_| if let Some(n) = draft.get_value() { draft.set_value(None); act("PUT", format!("/api/spaces/{id}"), json(&wire::Named { name: n }), "") } /> }.into_any()
                        }
                        (true, ..) => view! { <h2>{move || space.get().map(|s| s.name)}</h2> }.into_any(),
                        _ => view! { <h2>"내 문서"</h2> }.into_any(),
                    }}
                    <Show when=move || server && space.with(|s| s.is_some())>
                        <span class="people">{move || space.get().map(|s| s.members.into_iter().take(6).map(|m| view! { <Avatar user=m.user /> }).collect_view())}</span>
                        <button class="b" on:click=move |_| { share_id.set(space.get_untracked().map(|s| s.id).unwrap_or_default()); sharing.set(true) }>{icon("share")}"공유"</button>
                        <Pop glyph="more" label="" tip="작업공간 메뉴" button="ib">
                            {move || space.get().map(|s| if s.role == wire::Role::Owner {
                                view! { <button class="item danger" on:click=move |_| {
                                    close_pops();
                                    let path = format!("/api/spaces/{}", s.id);
                                    ui.ask.set(Some((format!("‘{}’ 작업공간과 그 안의 문서 {}개를 모두 지울까요? 되돌릴 수 없어요.", s.name, s.docs.len()), Callback::new(move |_| act("DELETE", path.clone(), None, "작업공간을 지웠어요")))));
                                }>"작업공간 지우기"</button> }.into_any()
                            } else {
                                view! { <button class="item danger" on:click=move |_| {
                                    close_pops();
                                    let Some(me) = mine() else { return };
                                    let path = format!("/api/spaces/{}/members/{}", s.id, me.id);
                                    ui.ask.set(Some((format!("‘{}’ 작업공간에서 나갈까요?", s.name), Callback::new(move |_| act("DELETE", path.clone(), None, "나왔어요")))));
                                }>"이 작업공간에서 나가기"</button> }.into_any()
                            })}
                        </Pop>
                    </Show>
                    <span class="grow"></span>
                    <Show when=can_edit fallback=|| view! { <span class="muted">"보기만 할 수 있는 작업공간이에요"</span> }>
                        <button class="b" on:click=move |_| js::pick_file(".sanda,.txt,.html", import)>{icon("file")}"파일 열기"</button>
                        <Pop label="예제로 시작" tip="예제를 새 문서로 만들기" button="b">
                            {examples::ALL.map(|e| view! { <button class="item two" on:click=move |_| { close_pops(); add(e.script.into()) }><b>{e.name}</b><small>{e.about}</small></button> }).collect_view()}
                        </Pop>
                        <button class="b primary" on:click=move |_| add(String::new())>{icon("plus")}"새 문서"</button>
                    </Show>
                </header>
                <div class="cards">
                    <For each=move || docs.get() key=|d| (d.id.clone(), d.updated, d.title.clone()) children=move |d| {
                        let id = StoredValue::new(d.id.clone());
                        let info = StoredValue::new(d.clone());
                        let title = if d.title.is_empty() { "제목 없음".to_string() } else { d.title.clone() };
                        view! {
                            <article class="card">
                                <button class="open" aria-label=format!("{title} 열기") on:click=move |_| open_doc.run(id.get_value())><Thumb server id=d.id.clone() /></button>
                                <div class="row">
                                    <div class="grow"><h3>{title.clone()}</h3><small>{ago(d.updated)}{(!d.updated_by.is_empty()).then(|| format!(" · {}", d.updated_by))}</small></div>
                                    <Pop glyph="more" label="" tip="문서 메뉴" button="ib">
                                        <Show when=can_edit><button class="item" on:click=move |_| copy_to(id.get_value(), shelf(), "복제했어요")>"복제"</button></Show>
                                        {move || home.with(|h| h.as_ref().map(|h| h.spaces.iter().filter(|s| s.role.can_edit() && space.with(|x| x.as_ref().is_none_or(|x| x.id != s.id))).map(|s| {
                                            let to = Shelf::Space(s.id.clone());
                                            view! { <button class="item" on:click=move |_| copy_to(id.get_value(), to.clone(), "복사했어요")>{format!("‘{}’에 복사", s.name)}</button> }
                                        }).collect_view()))}
                                        <button class="item" on:click=move |_| save_file(id.get_value())>"파일로 내려받기"</button>
                                        <Show when=can_edit><button class="item danger" on:click=move |_| delete(info.get_value())>"지우기"</button></Show>
                                    </Pop>
                                </div>
                            </article>
                        }
                    } />
                </div>
                <Show when=move || docs.with(|d| d.is_empty()) && (!server || home.with(|h| h.is_some()))>
                    <div class="empty"><h3>"아직 문서가 없어요"</h3><p>"새 문서를 만들거나, 산다 파일을 여기에 끌어다 놓으세요."</p></div>
                </Show>
            </section>
            <ShareDialog home id=share_id open=sharing />
        </main>
    }
}

#[component]
pub fn Avatar(user: wire::User) -> impl IntoView {
    let n = user.id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    // user1~10은 이름이 비슷하므로 끝의 숫자까지 보여 준다.
    let digits: String = user.name.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    let short = format!("{}{digits}", user.name.chars().next().unwrap_or('?'));
    view! { <span class="avatar" title=user.name.clone() style=format!("--c:{}", peer_color(n % 97))>{short}</span> }
}

#[component]
fn Thumb(server: bool, id: String) -> impl IntoView {
    let ui = ui();
    let doc = RwSignal::new(None::<Document>);
    let hover = RwSignal::new(false);
    spawn_local(async move {
        if let Ok(t) = read_doc(server, &id).await {
            doc.try_set(Some(script::parse(&t).0));
        }
    });
    view! {
        <span class="thumb" on:pointerenter=move |_| hover.set(true) on:pointerleave=move |_| hover.set(false)>
            {move || doc.with(|d| d.as_ref().map(|d| if d.nodes.is_empty() {
                view! { <i>"빈 문서"</i> }.into_any()
            } else {
                view! { <img alt="" draggable="false" src=picture(d, ui.dark.get(), hover.get(), false) /> }.into_any()
            }))}
        </span>
    }
}

/// 작업공간에 사람을 부르고 권한을 정한다.
#[component]
pub fn ShareDialog(home: RwSignal<Option<wire::Home>>, id: RwSignal<String>, open: RwSignal<bool>) -> impl IntoView {
    let ui = ui();
    let space = Memo::new(move |_| home.with(|h| h.as_ref()?.spaces.iter().find(|s| s.id == id.get()).cloned()));
    let owner = move || space.with(|s| s.as_ref().is_some_and(|s| s.role == wire::Role::Owner));
    let role = RwSignal::new(wire::Role::Editor);
    let who = RwSignal::new(String::new());
    let act = move |method: &'static str, path: String, body: Option<String>| {
        let path = format!("/api/spaces/{}/members{path}", id.get_untracked());
        spawn_local(async move {
            if let Err((_, m)) = call(method, &path, body).await {
                ui.say(m);
            }
            let _ = load_home(home).await;
        });
    };
    let rest = move || {
        let inside: Vec<String> = space.get().map(|s| s.members.into_iter().map(|m| m.user.id).collect()).unwrap_or_default();
        home.with(|h| h.as_ref().map(|h| h.people.iter().filter(|p| !inside.contains(&p.id)).cloned().collect::<Vec<_>>())).unwrap_or_default()
    };
    let invite = move |_| {
        let user = who.get_untracked();
        if user.is_empty() {
            return ui.say("초대할 사람을 골라 주세요");
        }
        act("POST", String::new(), json(&wire::Invite { user, role: role.get_untracked() }));
        who.set(String::new());
    };
    let as_role = |v: String| if v == "viewer" { wire::Role::Viewer } else { wire::Role::Editor };
    view! {
        <Dialog open title="작업공간 공유" class="share">
            <p class="muted">{move || space.get().map(|s| format!("‘{}’ 안의 모든 문서를 함께 볼 수 있어요. 같은 문서를 동시에 고칠 수도 있어요.", s.name))}</p>
            <Show when=owner>
                <div class="row invite">
                    <select class="grow" aria-label="초대할 사람" prop:value=move || who.get() on:change=move |e| who.set(event_target_value(&e))>
                        <option value="">"초대할 사람 고르기"</option>
                        {move || rest().into_iter().map(|u| view! { <option value=u.id.clone()>{u.name.clone()}</option> }).collect_view()}
                    </select>
                    <select aria-label="권한" on:change=move |e| role.set(as_role(event_target_value(&e)))>
                        <option value="editor">"편집 가능"</option><option value="viewer">"보기만"</option>
                    </select>
                    <button class="b primary" on:click=invite>"초대"</button>
                </div>
            </Show>
            <ul class="members">
                {move || space.get().map(|s| s.members.into_iter().map(|m| {
                    let (a, b) = (m.user.id.clone(), m.user.id.clone());
                    let fixed = m.role == wire::Role::Owner || !owner();
                    view! {
                        <li><Avatar user=m.user.clone() /><span class="grow">{m.user.name.clone()}</span>
                            {if fixed { view! { <span class="muted">{m.role.label()}</span> }.into_any() } else { view! {
                                <select aria-label="권한" on:change=move |e| act("POST", String::new(), json(&wire::Invite { user: a.clone(), role: as_role(event_target_value(&e)) }))>
                                    <option value="editor" selected=m.role == wire::Role::Editor>"편집 가능"</option><option value="viewer" selected=m.role == wire::Role::Viewer>"보기만"</option>
                                </select>
                                <button class="link danger" on:click=move |_| act("DELETE", format!("/{b}"), None)>"내보내기"</button>
                            }.into_any() }}
                        </li>
                    }
                }).collect_view())}
            </ul>
        </Dialog>
    }
}
