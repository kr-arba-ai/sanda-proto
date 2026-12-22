//! 로그인, 작업공간, 문서 목록을 다루는 HTTP API와 화면 제공.

use crate::{db, live, App};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Request, State, WebSocketUpgrade};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use sanda_wire::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_BODY: usize = 16 * 1024 * 1024;
const COOKIE: &str = "sanda";

/// 사용자에게 보여 줄 수 있는 실패.
pub struct Fail(StatusCode, &'static str);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Fail {
        eprintln!("DB 오류: {e}");
        Fail(StatusCode::INTERNAL_SERVER_ERROR, "저장소에 문제가 생겼어요. 잠시 뒤 다시 해 주세요")
    }
}

type Res<T> = Result<T, Fail>;
type S = State<Arc<App>>;

const NOT_FOUND: Fail = Fail(StatusCode::NOT_FOUND, "찾을 수 없거나 볼 권한이 없어요");
const FORBIDDEN: Fail = Fail(StatusCode::FORBIDDEN, "이 일을 할 권한이 없어요");

fn token(h: &HeaderMap) -> Option<&str> {
    h.get(header::COOKIE)?.to_str().ok()?.split(';').find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

/// 로그인한 사용자.
struct Me(User);

impl FromRequestParts<Arc<App>> for Me {
    type Rejection = Fail;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Res<Me> {
        let user = match token(&parts.headers) {
            Some(t) => app.db.lock().unwrap().user_of(t)?,
            None => None,
        };
        user.map(Me).ok_or(Fail(StatusCode::UNAUTHORIZED, "로그인이 필요해요"))
    }
}

fn name_ok(s: &str) -> Res<String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 60 {
        return Err(Fail(StatusCode::BAD_REQUEST, "이름은 1~60자로 적어 주세요"));
    }
    Ok(s.to_string())
}

fn set_cookie(value: &str, age: i64) -> [(header::HeaderName, String); 1] {
    [(header::SET_COOKIE, format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}"))]
}

async fn login(State(app): S, Json(l): Json<Login>) -> Res<Response> {
    {
        let mut tries = app.tries.lock().unwrap();
        tries.retain(|_, t| t.1.elapsed() < Duration::from_secs(60));
        let t = tries.entry(l.id.clone()).or_insert((0, Instant::now()));
        t.0 += 1;
        if t.0 > 10 {
            return Err(Fail(StatusCode::TOO_MANY_REQUESTS, "시도가 너무 많아요. 1분 뒤 다시 해 주세요"));
        }
    }
    let hash = app.db.lock().unwrap().password_hash(&l.id)?;
    let password = l.password;
    let ok = tokio::task::spawn_blocking(move || db::verify(hash.as_deref(), &password)).await.unwrap_or(false);
    if !ok {
        return Err(Fail(StatusCode::UNAUTHORIZED, "아이디나 비밀번호가 맞지 않아요"));
    }
    app.tries.lock().unwrap().remove(&l.id);
    let t = app.db.lock().unwrap().start_session(&l.id)?;
    Ok((set_cookie(&t, 30 * 24 * 3600), StatusCode::NO_CONTENT).into_response())
}

async fn logout(State(app): S, h: HeaderMap) -> Res<Response> {
    if let Some(t) = token(&h) {
        app.db.lock().unwrap().end_session(t)?;
    }
    Ok((set_cookie("", 0), StatusCode::NO_CONTENT).into_response())
}

async fn home(State(app): S, Me(me): Me) -> Res<Json<Home>> {
    app.flush();
    Ok(Json(app.db.lock().unwrap().home(&me)?))
}

impl App {
    fn space_role(&self, space: &str, me: &User) -> Res<Role> {
        self.db.lock().unwrap().role_in_space(space, &me.id)?.ok_or(NOT_FOUND)
    }
    fn own_space(&self, space: &str, me: &User) -> Res<()> {
        if self.space_role(space, me)? == Role::Owner { Ok(()) } else { Err(FORBIDDEN) }
    }
    fn kick_space(&self, space: &str, user: Option<&str>, deleted: bool) -> Res<()> {
        let docs = self.db.lock().unwrap().docs_in(space)?;
        docs.iter().for_each(|d| self.kick(d, user, deleted));
        Ok(())
    }
}

async fn create_space(State(app): S, Me(me): Me, Json(n): Json<Named>) -> Res<Json<Created>> {
    let id = app.db.lock().unwrap().create_space(&me.id, &name_ok(&n.name)?)?;
    Ok(Json(Created { id }))
}

async fn rename_space(State(app): S, Me(me): Me, Path(id): Path<String>, Json(n): Json<Named>) -> Res<StatusCode> {
    app.own_space(&id, &me)?;
    app.db.lock().unwrap().rename_space(&id, &name_ok(&n.name)?)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_space(State(app): S, Me(me): Me, Path(id): Path<String>) -> Res<StatusCode> {
    app.own_space(&id, &me)?;
    let docs = app.db.lock().unwrap().docs_in(&id)?;
    app.db.lock().unwrap().delete_space(&id)?;
    docs.iter().for_each(|d| app.kick(d, None, true));
    Ok(StatusCode::NO_CONTENT)
}

async fn set_member(State(app): S, Me(me): Me, Path(id): Path<String>, Json(i): Json<Invite>) -> Res<StatusCode> {
    app.own_space(&id, &me)?;
    if i.user == me.id || i.role == Role::Owner {
        return Err(Fail(StatusCode::BAD_REQUEST, "소유자는 바꿀 수 없어요"));
    }
    if !app.db.lock().unwrap().set_member(&id, &i.user, i.role)? {
        return Err(Fail(StatusCode::NOT_FOUND, "그런 사용자가 없어요"));
    }
    app.kick_space(&id, Some(&i.user), false)?;
    Ok(StatusCode::NO_CONTENT)
}

/// 소유자가 내보내거나, 본인이 나간다.
async fn remove_member(State(app): S, Me(me): Me, Path((id, user)): Path<(String, String)>) -> Res<StatusCode> {
    let role = app.space_role(&id, &me)?;
    match (role, user == me.id) {
        (Role::Owner, true) => return Err(Fail(StatusCode::BAD_REQUEST, "소유자는 나갈 수 없어요")),
        (Role::Owner, false) | (_, true) => {}
        _ => return Err(FORBIDDEN),
    }
    app.db.lock().unwrap().remove_member(&id, &user)?;
    app.kick_space(&id, Some(&user), false)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_doc(State(app): S, Me(me): Me, Path(id): Path<String>, Json(t): Json<Text>) -> Res<Json<Created>> {
    if !app.space_role(&id, &me)?.can_edit() {
        return Err(FORBIDDEN);
    }
    let id = app.db.lock().unwrap().create_doc(&id, &me.id, &t.text)?;
    Ok(Json(Created { id }))
}

async fn read_doc(State(app): S, Me(me): Me, Path(id): Path<String>) -> Res<Json<Text>> {
    app.db.lock().unwrap().role_in_doc(&id, &me.id)?.ok_or(NOT_FOUND)?;
    let text = match app.live_text(&id) {
        Some(t) => t,
        None => app.db.lock().unwrap().load_doc(&id)?.ok_or(NOT_FOUND)?.0,
    };
    Ok(Json(Text { text }))
}

async fn delete_doc(State(app): S, Me(me): Me, Path(id): Path<String>) -> Res<StatusCode> {
    let role = app.db.lock().unwrap().role_in_doc(&id, &me.id)?.ok_or(NOT_FOUND)?;
    if !role.can_edit() {
        return Err(FORBIDDEN);
    }
    app.db.lock().unwrap().delete_doc(&id)?;
    app.kick(&id, None, true);
    Ok(StatusCode::NO_CONTENT)
}

async fn socket(State(app): S, Me(me): Me, Path(id): Path<String>, ws: WebSocketUpgrade) -> Res<Response> {
    app.db.lock().unwrap().role_in_doc(&id, &me.id)?.ok_or(NOT_FOUND)?;
    Ok(ws.max_message_size(MAX_BODY).on_upgrade(move |s| live::serve(app, id, me, s)))
}

/// 같은 컴퓨터의 `sanda start / stop / status` 가 쓴다.
async fn control(State(app): S, Path((key, what)): Path<(String, String)>) -> Res<StatusCode> {
    match (key == app.key, what.as_str()) {
        (true, "ping") => {}
        (true, "stop") => app.stop.notify_one(),
        _ => return Err(NOT_FOUND),
    }
    Ok(StatusCode::OK)
}

/// 다른 사이트가 로그인된 브라우저를 빌려 요청하지 못하게 한다.
async fn same_origin(req: Request, next: Next) -> Response {
    let h = req.headers();
    let guarded = req.method() != Method::GET || req.uri().path().starts_with("/ws/");
    let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let host = h.get(header::HOST).and_then(|o| o.to_str().ok());
    let same = origin.is_none_or(|o| o.split_once("://").map(|o| o.1) == host);
    if guarded && !same {
        return Fail(StatusCode::FORBIDDEN, "다른 사이트에서 온 요청이에요").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut HeaderMap, k: &'static str, v: &'static str| h.insert(k, HeaderValue::from_static(v));
    set(h, "x-content-type-options", "nosniff");
    set(h, "referrer-policy", "same-origin");
    set(h, "cache-control", "no-cache");
    set(
        h,
        "content-security-policy",
        "default-src 'none'; script-src 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; \
         img-src data: blob:; connect-src 'self'; font-src data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
    );
    res
}

pub fn router(app: Arc<App>, page: String) -> Router {
    // 같은 HTML이 파일로도 열리고 서버로도 열린다. 이 표시가 있으면 로그인 화면부터 시작한다.
    let page = page.replacen("<html lang=\"ko\">", "<html lang=\"ko\" data-sanda=\"server\">", 1);
    Router::new()
        .route("/", get(move || std::future::ready(Html(page.clone()))))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/home", get(home))
        .route("/api/spaces", post(create_space))
        .route("/api/spaces/{id}", put(rename_space).delete(delete_space))
        .route("/api/spaces/{id}/members", post(set_member))
        .route("/api/spaces/{id}/members/{user}", delete(remove_member))
        .route("/api/spaces/{id}/docs", post(create_doc))
        .route("/api/docs/{id}", get(read_doc).delete(delete_doc))
        .route("/api/control/{key}/{what}", post(control))
        .route("/ws/{id}", get(socket))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(same_origin))
        .with_state(app)
}
