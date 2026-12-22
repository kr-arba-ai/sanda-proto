//! 진짜 포트를 열고, 브라우저처럼 요청해 본다.

use super::*;
use futures_util::{SinkExt, StreamExt};
use sanda_wire::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

struct Server {
    port: u16,
    app: Arc<App>,
}

struct Client<'a> {
    s: &'a Server,
    cookie: String,
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

impl Server {
    async fn start() -> Server {
        let app = App::new(db::Db::open(":memory:").unwrap());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let r = api::router(app.clone(), "<html lang=\"ko\">".into());
        tokio::spawn(async move { axum::serve(l, r).await });
        Server { port, app }
    }
    async fn raw(&self, method: &str, path: &str, headers: &str, body: &str) -> (u16, String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            self.port,
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        let (head, body) = out.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), head.to_string(), body.to_string())
    }
    async fn login(&self, user: &str) -> Client<'_> {
        let (code, head, _) = self.raw("POST", "/api/login", "", &format!("{{\"id\":\"{user}\",\"password\":\"1234\"}}")).await;
        assert_eq!(code, 204);
        let line = head.lines().find(|l| l.starts_with("set-cookie")).unwrap();
        assert!(line.contains("HttpOnly") && line.contains("SameSite=Strict"));
        let cookie = line.split_once(": ").unwrap().1.split(';').next().unwrap().to_string();
        Client { s: self, cookie }
    }
}

impl Client<'_> {
    async fn call(&self, method: &str, path: &str, body: &str) -> (u16, String) {
        let (c, _, b) = self.s.raw(method, path, &format!("Cookie: {}\r\n", self.cookie), body).await;
        (c, b)
    }
    async fn home(&self) -> Home {
        serde_json::from_str(&self.call("GET", "/api/home", "").await.1).unwrap()
    }
    async fn open(&self, doc: &str) -> Result<Ws, u16> {
        let mut r = format!("ws://localhost:{}/ws/{doc}", self.s.port).into_client_request().unwrap();
        r.headers_mut().insert("cookie", self.cookie.parse().unwrap());
        match tokio_tungstenite::connect_async(r).await {
            Ok(w) => Ok(w.0),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
            Err(e) => panic!("{e}"),
        }
    }
}

/// 조건에 맞는 메시지가 올 때까지 받는다.
async fn until<T>(ws: &mut Ws, f: impl Fn(ToClient) -> Option<T>) -> T {
    let wait = async {
        loop {
            if let Message::Text(t) = ws.next().await.expect("끊김").expect("오류") {
                if let Some(v) = f(serde_json::from_str(&t).unwrap()) {
                    return v;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait).await.expect("메시지가 오지 않는다")
}

async fn hello(ws: &mut Ws) -> (u64, String, Role) {
    until(ws, |m| match m {
        ToClient::Welcome { rev, body, role, .. } => Some((rev, body.text, role)),
        _ => None,
    })
    .await
}

async fn edit(ws: &mut Ws, base: u64, text: String) {
    let m = ToServer::Edit { base, body: Body { text, ..Default::default() } };
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
}

fn shared(h: &Home) -> &Space {
    h.spaces.iter().find(|s| s.name == "함께 쓰는 공간").unwrap()
}

#[tokio::test]
async fn login_and_permissions() {
    let s = Server::start().await;
    assert_eq!(s.raw("GET", "/api/home", "", "").await.0, 401);
    assert_eq!(s.raw("POST", "/api/login", "", r#"{"id":"user1","password":"0000"}"#).await.0, 401);
    assert_eq!(s.raw("POST", "/api/login", "", r#"{"id":"user99","password":"1234"}"#).await.0, 401);
    assert_eq!(s.raw("POST", "/api/login", "Origin: http://evil.example\r\n", r#"{"id":"user1","password":"1234"}"#).await.0, 403);
    assert!(s.raw("GET", "/", "", "").await.2.contains("data-sanda=\"server\""));

    let (one, two, three, ten) = (s.login("user1").await, s.login("user2").await, s.login("user3").await, s.login("user10").await);
    let h = one.home().await;
    assert_eq!((h.me.id.as_str(), h.people.len(), h.spaces.len()), ("user1", 10, 2));
    let space = shared(&h).id.clone();
    let doc = shared(&h).docs[0].id.clone();
    let (path, docs) = (format!("/api/docs/{doc}"), format!("/api/spaces/{space}/docs"));
    let text = r#"{"text":"제목 \"새 문서\""}"#;
    // 보기만 가능한 사람은 읽을 수만 있다.
    assert_eq!(three.call("GET", &path, "").await.0, 200);
    assert_eq!(three.call("POST", &docs, text).await.0, 403);
    assert_eq!(three.call("DELETE", &path, "").await.0, 403);
    // 초대받지 않은 사람에게는 있다는 사실도 알리지 않는다.
    assert_eq!(ten.call("GET", &path, "").await.0, 404);
    assert_eq!(ten.call("POST", &docs, text).await.0, 404);
    assert_eq!(ten.open(&doc).await.err(), Some(404));
    // 편집자는 문서를 만들지만 사람을 초대하지는 못한다.
    assert_eq!(two.call("POST", &docs, text).await.0, 200);
    let members = format!("/api/spaces/{space}/members");
    let invite = r#"{"user":"user10","role":"editor"}"#;
    assert_eq!(two.call("POST", &members, invite).await.0, 403);
    assert_eq!(one.call("POST", &members, invite).await.0, 204);
    assert_eq!(ten.call("GET", &path, "").await.0, 200);
    assert_eq!(one.call("POST", &members, r#"{"user":"nobody","role":"editor"}"#).await.0, 404);
    assert_eq!(one.call("DELETE", &format!("{members}/user1"), "").await.0, 400);
    // 스스로 나가기, 다른 사람 내보내기
    assert_eq!(two.call("DELETE", &format!("{members}/user3"), "").await.0, 403);
    assert_eq!(ten.call("DELETE", &format!("{members}/user10"), "").await.0, 204);
    assert_eq!(ten.call("GET", &path, "").await.0, 404);
    assert_eq!(two.call("DELETE", &format!("/api/spaces/{space}"), "").await.0, 403);
    // 로그아웃하면 쿠키가 남아 있어도 들어올 수 없다.
    assert_eq!(two.call("POST", "/api/logout", "").await.0, 204);
    assert_eq!(two.call("GET", "/api/home", "").await.0, 401);
}

#[tokio::test]
async fn two_people_edit_at_once() {
    let s = Server::start().await;
    let (one, two, three) = (s.login("user1").await, s.login("user2").await, s.login("user3").await);
    let doc = shared(&one.home().await).docs[0].id.clone();
    let (mut a, mut b, mut c) = (one.open(&doc).await.unwrap(), two.open(&doc).await.unwrap(), three.open(&doc).await.unwrap());
    let (rev, text, role) = hello(&mut a).await;
    assert_eq!((hello(&mut b).await.0, hello(&mut c).await.2, role), (rev, Role::Viewer, Role::Owner));
    until(&mut a, |m| matches!(m, ToClient::Peers { peers } if peers.len() == 2).then_some(())).await;

    // 같은 판을 보고 서로 다른 곳을 고친다. 보기 전용인 사람의 변경은 무시된다.
    edit(&mut c, rev, "제목 \"망치기\"".into()).await;
    edit(&mut a, rev, text.replace("카페 주문", "우리 카페")).await;
    edit(&mut b, rev, text.replace("주문서를 넘겨요", "주문서를 전달해요")).await;
    let both = |m| match m {
        ToClient::Doc { body, .. } if body.text.contains("우리 카페") && body.text.contains("주문서를 전달해요") => Some(body.text),
        _ => None,
    };
    let (x, y, z) = (until(&mut a, both).await, until(&mut b, both).await, until(&mut c, both).await);
    assert!(x == y && y == z && !x.contains("망치기"));

    // 커서와 고른 노드가 상대에게 보인다.
    let here = ToServer::Here { cursor: Some((3.0, 4.0)), selected: vec!["손님".into()] };
    a.send(Message::Text(serde_json::to_string(&here).unwrap().into())).await.unwrap();
    until(&mut b, |m| match m {
        ToClient::Peers { peers } => peers.iter().any(|p| p.user.id == "user1" && p.cursor == Some((3.0, 4.0))).then_some(()),
        _ => None,
    })
    .await;

    // 저장된 뒤 다시 열어도 그대로다.
    s.app.flush();
    let saved = s.app.db.lock().unwrap().load_doc(&doc).unwrap().unwrap().0;
    assert_eq!(saved, x);
    assert_eq!(shared(&one.home().await).docs[0].title, "우리 카페");

    // 권한을 거두면 바로 끊긴다.
    let space = shared(&one.home().await).id.clone();
    assert_eq!(one.call("DELETE", &format!("/api/spaces/{space}/members/user2"), "").await.0, 204);
    until(&mut b, |m| matches!(m, ToClient::Changed).then_some(())).await;
    assert_eq!(two.open(&doc).await.err(), Some(404));
}

#[tokio::test]
async fn repeated_wrong_passwords_are_slowed() {
    let s = Server::start().await;
    for _ in 0..10 {
        assert_eq!(s.raw("POST", "/api/login", "", r#"{"id":"user5","password":"x"}"#).await.0, 401);
    }
    assert_eq!(s.raw("POST", "/api/login", "", r#"{"id":"user5","password":"1234"}"#).await.0, 429);
    s.login("user6").await;
}

#[test]
fn unknown_user_costs_the_same_as_wrong_password() {
    let t = Instant::now();
    assert!(!db::verify(None, "1234"));
    assert!(t.elapsed() > Duration::from_micros(500), "가짜 해시가 계산되지 않았다");
}
