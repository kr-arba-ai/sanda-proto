//! `sanda` 명령. 인자 없이 실행하면 서버를 켜고 브라우저를 연다.

mod api;
mod db;
mod live;
mod service;

use sanda_core::svg::{Poster, Shot, DARK, LIGHT};
use sanda_core::{page, script, Plan, Scene, Scope};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `cargo bundle` 이 만든, 화면 전체가 담긴 HTML.
const APP: &str = include_str!("../../../dist/sanda.html");

pub struct App {
    pub db: Mutex<db::Db>,
    pub rooms: Mutex<live::Rooms>,
    pub tries: Mutex<HashMap<String, (u32, Instant)>>,
    /// 이 열쇠를 아는 `sanda stop` 만 서버를 끌 수 있다.
    pub key: String,
    pub stop: tokio::sync::Notify,
}

impl App {
    pub fn new(db: db::Db) -> Arc<App> {
        Arc::new(App {
            db: Mutex::new(db),
            rooms: Default::default(),
            tries: Default::default(),
            key: db::random_hex(),
            stop: Default::default(),
        })
    }
}

const HELP: &str = "산다: 절차를 움직이는 그림으로 보여 주는 도구

  sanda                          서버를 켜고 브라우저를 엽니다
      --port 8787                포트 (쓰는 중이면 다음 번호를 찾습니다)
      --db sanda.db              SQLite 파일 위치
      --lan                      같은 네트워크의 다른 컴퓨터에서도 접속할 수 있게 엽니다
      --no-open                  브라우저를 열지 않습니다
  sanda start | stop | restart   뒤에서 켜기, 끄기, 다시 켜기 (옵션은 위와 같습니다)
  sanda status                   켜져 있는지 봅니다
  sanda check 문서.sanda         스크립트에서 고칠 곳을 찾습니다
  sanda svg 문서.sanda [결과]    움직이는 SVG로 바꿉니다  (--dark 어둡게, --at 3.5 그 순간의 정지 그림)
  sanda html 문서.sanda [결과]   혼자서 재생되는 HTML로 바꿉니다";

struct Args {
    words: Vec<String>,
    options: HashMap<String, String>,
}

impl Args {
    fn read() -> Result<Args, String> {
        let mut a = Args { words: vec![], options: HashMap::new() };
        let mut it = std::env::args().skip(1);
        while let Some(s) = it.next() {
            match s.strip_prefix("--") {
                Some(k @ ("port" | "db" | "at")) => {
                    let v = it.next().ok_or(format!("--{k} 뒤에 값이 필요합니다"))?;
                    a.options.insert(k.into(), v);
                }
                Some(k @ ("lan" | "no-open" | "dark" | "help")) => {
                    a.options.insert(k.into(), String::new());
                }
                Some(k) => return Err(format!("모르는 옵션입니다: --{k}")),
                None => a.words.push(s),
            }
        }
        Ok(a)
    }
    fn db(&self) -> &str {
        self.options.get("db").map_or("sanda.db", |s| s.as_str())
    }
    fn number<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.options.get(k).map(|v| v.parse().map_err(|_| format!("--{k} 는 숫자여야 합니다: {v}"))).transpose()
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = Args::read()?;
    let words: Vec<&str> = args.words.iter().map(|s| s.as_str()).collect();
    if args.options.contains_key("help") {
        println!("{HELP}");
        return Ok(());
    }
    match words[..] {
        [] | ["serve"] => serve(&args),
        ["start"] => start(&args),
        ["restart"] => {
            service::stop(args.db())?;
            start(&args)
        }
        ["stop"] => service::stop(args.db()),
        ["status"] => match service::Running::find(args.db()) {
            Some(r) => Ok(println!("켜져 있습니다: {}", r.url())),
            None => Err("꺼져 있습니다".into()),
        },
        ["check", file] => {
            let (_, diags) = script::parse(&read(file)?);
            for d in &diags {
                println!("{file}:{}: {}", d.line, d.msg);
            }
            if diags.is_empty() { Ok(println!("고칠 곳이 없습니다")) } else { Err(format!("고칠 곳 {}개", diags.len())) }
        }
        ["svg", file, ref rest @ ..] => {
            let doc = script::parse(&read(file)?).0;
            let look = if args.options.contains_key("dark") { DARK } else { LIGHT };
            let shot = Shot { look, scope: Scope::All, title: true, captions: true, numbers: None };
            let scene = Scene::build(&doc);
            let plan = Plan::build(&doc, &scene, shot.scope);
            let poster = Poster::new(&doc, &scene, &plan, &shot);
            let svg = match args.number("at")? {
                Some(t) => poster.still(Some(t)),
                None => poster.animated(),
            };
            write(file, rest, "svg", &svg)
        }
        ["html", file, ref rest @ ..] => {
            let text = read(file)?;
            let title = script::parse(&text).0.title;
            let html = page::embed(APP, if title.is_empty() { "산다" } else { &title }, &text);
            write(file, rest, "html", &html.ok_or("화면 파일이 올바르지 않습니다. `cargo bundle` 을 먼저 실행해 주세요")?)
        }
        _ => Err(HELP.into()),
    }
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{file} 을(를) 읽지 못했습니다: {e}"))
}

fn write(source: &str, rest: &[&str], ext: &str, data: &str) -> Result<(), String> {
    let out = match rest {
        [] => std::path::Path::new(source).with_extension(ext),
        [o] => o.into(),
        _ => return Err(HELP.into()),
    };
    std::fs::write(&out, data).map_err(|e| format!("{} 에 쓰지 못했습니다: {e}", out.display()))?;
    println!("{}", out.display());
    Ok(())
}

fn start(args: &Args) -> Result<(), String> {
    let mut options: Vec<String> = vec![];
    for k in ["port", "db"] {
        if let Some(v) = args.options.get(k) {
            options.extend([format!("--{k}"), v.clone()]);
        }
    }
    if args.options.contains_key("lan") {
        options.push("--lan".into());
    }
    let url = service::start(args.db(), &options)?;
    if !args.options.contains_key("no-open") {
        open_browser(&url);
    }
    Ok(())
}

#[tokio::main]
async fn serve(args: &Args) -> Result<(), String> {
    let path = args.db();
    // 한 저장 파일을 두 서버가 함께 쓰면 서로의 변경을 덮어쓴다.
    if let Some(r) = service::Running::find(path) {
        println!("이미 켜져 있습니다: {}", r.url());
        if !args.options.contains_key("no-open") {
            open_browser(&r.url());
        }
        return Ok(());
    }
    let app = App::new(db::Db::open(path).map_err(|e| format!("{path} 를 열지 못했습니다: {e}"))?);
    let lan = args.options.contains_key("lan");
    let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let want: u16 = args.number("port")?.unwrap_or(8787);
    let mut listener = None;
    for port in want..want.saturating_add(20) {
        if let Ok(l) = tokio::net::TcpListener::bind((host, port)).await {
            listener = Some((l, port));
            break;
        }
    }
    let (listener, port) = listener.ok_or(format!("{want} 부터 스무 개 포트를 모두 쓸 수 없습니다"))?;
    let _sign = service::Sign::put(path, port, &app.key).map_err(|e| format!("{path} 옆에 파일을 만들지 못했습니다: {e}"))?;
    let url = service::url(port);
    println!("산다가 열렸습니다: {url}\n아이디 user1 ~ user10, 비밀번호 1234 (개발용)\n저장 위치: {path}\n끝내려면 Ctrl+C");
    if lan {
        println!("같은 네트워크에서 이 컴퓨터의 주소로 접속할 수 있습니다. 비밀번호가 단순하니 믿을 수 있는 네트워크에서만 쓰세요.");
    }
    if !args.options.contains_key("no-open") {
        open_browser(&url);
    }
    let saver = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let app = saver.clone();
            let _ = tokio::task::spawn_blocking(move || app.flush()).await;
        }
    });
    let server = axum::serve(listener, api::router(app.clone(), APP.to_string()));
    // 열려 있는 웹소켓을 기다리지 않고, 저장만 확실히 한 뒤 끝낸다.
    tokio::select! {
        r = async { server.await } => r.map_err(|e| e.to_string())?,
        _ = tokio::signal::ctrl_c() => {}
        _ = app.stop.notified() => {}
    }
    app.flush();
    println!("저장하고 끝냈습니다");
    Ok(())
}

fn open_browser(url: &str) {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/c", "start", "", url]);
        c
    } else {
        let mut c = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        c.arg(url);
        c
    };
    let quiet = std::process::Stdio::null;
    let _ = cmd.stdout(quiet()).stderr(quiet()).spawn();
}

#[cfg(test)]
mod tests;
