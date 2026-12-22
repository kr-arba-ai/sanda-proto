//! 서버를 뒤에서 켜고, 끄고, 다시 켠다.
//!
//! 켜진 서버는 저장 파일 옆의 `.run` 파일에 포트와 열쇠를 적어 둔다. 그 파일을 읽을 수 있는 사람만 끌 수 있다.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct Running {
    port: u16,
    key: String,
}

fn beside(db: &str, ext: &str) -> PathBuf {
    PathBuf::from(format!("{db}.{ext}"))
}

pub fn url(port: u16) -> String {
    format!("http://localhost:{port}")
}

impl Running {
    /// 이 저장 파일을 쓰는 서버가 정말 켜져 있으면 돌려준다.
    pub fn find(db: &str) -> Option<Running> {
        let text = std::fs::read_to_string(beside(db, "run")).ok()?;
        let (port, key) = text.trim().split_once('\n')?;
        let r = Running { port: port.trim().parse().ok()?, key: key.trim().into() };
        r.ask("ping").then_some(r)
    }
    pub fn url(&self) -> String {
        url(self.port)
    }
    fn ask(&self, what: &str) -> bool {
        let talk = || -> std::io::Result<String> {
            let wait = Duration::from_secs(3);
            let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), wait)?;
            s.set_read_timeout(Some(wait))?;
            write!(s, "POST /api/control/{}/{what} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", self.key)?;
            let mut head = [0; 12];
            s.read_exact(&mut head)?;
            Ok(String::from_utf8_lossy(&head).into())
        };
        talk().is_ok_and(|h| h.ends_with(" 200"))
    }
}

/// 켜진 서버가 남기는 표시. 서버가 끝나면 지워진다.
pub struct Sign(PathBuf);

impl Sign {
    pub fn put(db: &str, port: u16, key: &str) -> std::io::Result<Sign> {
        let path = beside(db, "run");
        let _ = std::fs::remove_file(&path);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(&path)?.write_all(format!("{port}\n{key}\n").as_bytes())?;
        Ok(Sign(path))
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 서버를 뒤에서 켜고 준비될 때까지 기다린다. 이미 켜져 있으면 그대로 둔다. 주소를 돌려준다.
pub fn start(db: &str, options: &[String]) -> Result<String, String> {
    if let Some(r) = Running::find(db) {
        println!("이미 켜져 있습니다: {}", r.url());
        return Ok(r.url());
    }
    let log_path = beside(db, "log");
    let fail = |e: std::io::Error| format!("서버를 켜지 못했습니다: {e}");
    let log = std::fs::File::create(&log_path).map_err(fail)?;
    let mut cmd = Command::new(std::env::current_exe().map_err(fail)?);
    cmd.arg("serve").args(options).arg("--no-open");
    cmd.stdin(Stdio::null()).stdout(log.try_clone().map_err(fail)?).stderr(log);
    #[cfg(windows)]
    {
        // 창 없이, 이 명령창을 닫아도 계속 돌게 한다.
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(fail)?;
    for _ in 0..150 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(r) = Running::find(db) {
            println!("켰습니다: {}", r.url());
            return Ok(r.url());
        }
        if child.try_wait().is_ok_and(|s| s.is_some()) {
            break;
        }
    }
    let why = std::fs::read_to_string(&log_path).unwrap_or_default();
    Err(format!("서버를 켜지 못했습니다.\n{}", why.trim()))
}

/// 저장을 마치고 끄게 한 뒤, 정말 꺼질 때까지 기다린다.
pub fn stop(db: &str) -> Result<(), String> {
    let Some(r) = Running::find(db) else {
        println!("켜져 있지 않습니다");
        return Ok(());
    };
    r.ask("stop");
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if !beside(db, "run").exists() {
            println!("저장하고 껐습니다");
            return Ok(());
        }
    }
    Err("서버가 꺼지지 않습니다. 작업 관리자에서 sanda 를 끝내 주세요".into())
}
