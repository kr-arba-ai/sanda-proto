//! SQLite 저장소. 모든 권한 판단은 [`Db::role_in_space`] 와 [`Db::role_in_doc`] 을 거친다.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rusqlite::{params, Connection, OptionalExtension};
use sanda_wire::*;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

const SESSION_SECS: i64 = 30 * 24 * 3600;
/// 개발용 임시 계정. 실제로 쓰기 전에 바꿔야 한다.
const SEED_USERS: u32 = 10;
const SEED_PASSWORD: &str = "1234";

pub type Result<T> = rusqlite::Result<T>;

pub struct Db {
    c: Connection,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("운영체제에서 난수를 얻지 못했습니다");
    b
}

/// 추측할 수 없는 새 열쇠.
pub fn random_hex() -> String {
    hex(&random_bytes::<32>())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn new_id() -> String {
    hex(&random_bytes::<8>())
}

fn digest(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn hash_password(p: &str) -> String {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).expect("소금 길이는 고정이다");
    Argon2::default().hash_password(p.as_bytes(), &salt).expect("기본 설정은 항상 유효하다").to_string()
}

fn role_from(s: &str) -> Role {
    match s {
        "owner" => Role::Owner,
        "editor" => Role::Editor,
        _ => Role::Viewer,
    }
}

fn role_str(r: Role) -> &'static str {
    match r {
        Role::Owner => "owner",
        Role::Editor => "editor",
        Role::Viewer => "viewer",
    }
}

impl Db {
    pub fn open(path: &str) -> Result<Db> {
        let c = Connection::open(path)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS users (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, password TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
                 token TEXT PRIMARY KEY,
                 user TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 expires INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS spaces (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, created INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS members (
                 space TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
                 user TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 role TEXT NOT NULL,
                 PRIMARY KEY (space, user)
             );
             CREATE TABLE IF NOT EXISTS docs (
                 id TEXT PRIMARY KEY,
                 space TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
                 title TEXT NOT NULL,
                 text TEXT NOT NULL,
                 rev INTEGER NOT NULL DEFAULT 1,
                 updated INTEGER NOT NULL,
                 updated_by TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS docs_by_space ON docs(space);",
        )?;
        let mut db = Db { c };
        db.seed()?;
        db.c.execute("DELETE FROM sessions WHERE expires < ?1", [now()])?;
        Ok(db)
    }

    fn seed(&mut self) -> Result<()> {
        if self.c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))? > 0 {
            return Ok(());
        }
        let hashes: Vec<String> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..SEED_USERS).map(|_| s.spawn(|| hash_password(SEED_PASSWORD))).collect();
            jobs.into_iter().map(|j| j.join().expect("해시 계산")).collect()
        });
        let tx = self.c.transaction()?;
        for (i, h) in hashes.iter().enumerate() {
            let id = format!("user{}", i + 1);
            tx.execute("INSERT INTO users VALUES (?1, ?2, ?3)", params![id, format!("사용자 {}", i + 1), h])?;
        }
        tx.commit()?;
        for i in 1..=SEED_USERS {
            let user = format!("user{i}");
            let space = self.create_space(&user, "내 작업공간")?;
            for e in sanda_core::examples::ALL {
                self.create_doc(&space, &user, e.script)?;
            }
        }
        // 공유와 동시 수정을 바로 해 볼 수 있는 공간.
        let shared = self.create_space("user1", "함께 쓰는 공간")?;
        self.set_member(&shared, "user2", Role::Editor)?;
        self.set_member(&shared, "user3", Role::Viewer)?;
        self.create_doc(&shared, "user1", sanda_core::examples::ALL[0].script)?;
        Ok(())
    }

    // ── 사용자 ──

    /// 저장된 비밀번호 해시. 검증은 느리므로 잠금을 푼 뒤에 [`verify`] 로 한다.
    pub fn password_hash(&self, user: &str) -> Result<Option<String>> {
        self.c.query_row("SELECT password FROM users WHERE id = ?1", [user], |r| r.get(0)).optional()
    }

    pub fn start_session(&self, user: &str) -> Result<String> {
        let token = hex(&random_bytes::<32>());
        self.c.execute("INSERT INTO sessions VALUES (?1, ?2, ?3)", params![digest(&token), user, now() + SESSION_SECS])?;
        Ok(token)
    }

    pub fn end_session(&self, token: &str) -> Result<()> {
        self.c.execute("DELETE FROM sessions WHERE token = ?1", [digest(token)]).map(|_| ())
    }

    pub fn user_of(&self, token: &str) -> Result<Option<User>> {
        self.c
            .query_row(
                "SELECT u.id, u.name FROM sessions s JOIN users u ON u.id = s.user WHERE s.token = ?1 AND s.expires > ?2",
                params![digest(token), now()],
                |r| Ok(User { id: r.get(0)?, name: r.get(1)? }),
            )
            .optional()
    }

    // ── 권한 ──

    pub fn role_in_space(&self, space: &str, user: &str) -> Result<Option<Role>> {
        self.c
            .query_row("SELECT role FROM members WHERE space = ?1 AND user = ?2", [space, user], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .map(|r| r.map(|r| role_from(&r)))
    }

    pub fn role_in_doc(&self, doc: &str, user: &str) -> Result<Option<Role>> {
        match self.space_of(doc)? {
            Some(s) => self.role_in_space(&s, user),
            None => Ok(None),
        }
    }

    fn space_of(&self, doc: &str) -> Result<Option<String>> {
        self.c.query_row("SELECT space FROM docs WHERE id = ?1", [doc], |r| r.get(0)).optional()
    }

    // ── 작업공간 ──

    pub fn home(&self, me: &User) -> Result<Home> {
        let mut q = self.c.prepare(
            "SELECT s.id, s.name, m.role FROM spaces s JOIN members m ON m.space = s.id
             WHERE m.user = ?1 ORDER BY m.role != 'owner', s.created, s.rowid",
        )?;
        let mut spaces = q
            .query_map([&me.id], |r| {
                Ok(Space {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    role: role_from(&r.get::<_, String>(2)?),
                    members: vec![],
                    docs: vec![],
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        for s in &mut spaces {
            let mut q = self.c.prepare(
                "SELECT u.id, u.name, m.role FROM members m JOIN users u ON u.id = m.user
                 WHERE m.space = ?1 ORDER BY m.role != 'owner', u.rowid",
            )?;
            s.members = q
                .query_map([&s.id], |r| {
                    let user = User { id: r.get(0)?, name: r.get(1)? };
                    Ok(Member { user, role: role_from(&r.get::<_, String>(2)?) })
                })?
                .collect::<Result<_>>()?;
            let mut q = self.c.prepare(
                "SELECT d.id, d.title, d.updated, u.name FROM docs d JOIN users u ON u.id = d.updated_by
                 WHERE d.space = ?1 ORDER BY d.updated DESC, d.rowid",
            )?;
            s.docs = q
                .query_map([&s.id], |r| {
                    Ok(DocInfo { id: r.get(0)?, title: r.get(1)?, updated: r.get(2)?, updated_by: r.get(3)? })
                })?
                .collect::<Result<_>>()?;
        }
        let mut q = self.c.prepare("SELECT id, name FROM users ORDER BY rowid")?;
        let people = q.query_map([], |r| Ok(User { id: r.get(0)?, name: r.get(1)? }))?.collect::<Result<_>>()?;
        Ok(Home { me: me.clone(), spaces, people })
    }

    pub fn create_space(&self, owner: &str, name: &str) -> Result<String> {
        let id = new_id();
        let tx = self.c.unchecked_transaction()?;
        tx.execute("INSERT INTO spaces VALUES (?1, ?2, ?3)", params![id, name, now()])?;
        tx.execute("INSERT INTO members VALUES (?1, ?2, 'owner')", [&id, owner])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn rename_space(&self, id: &str, name: &str) -> Result<()> {
        self.c.execute("UPDATE spaces SET name = ?2 WHERE id = ?1", [id, name]).map(|_| ())
    }

    pub fn delete_space(&self, id: &str) -> Result<()> {
        self.c.execute("DELETE FROM spaces WHERE id = ?1", [id]).map(|_| ())
    }

    pub fn docs_in(&self, space: &str) -> Result<Vec<String>> {
        self.c.prepare("SELECT id FROM docs WHERE space = ?1")?.query_map([space], |r| r.get(0))?.collect()
    }

    /// 없는 사람이면 `false`.
    pub fn set_member(&self, space: &str, user: &str, role: Role) -> Result<bool> {
        let n = self.c.execute(
            "INSERT INTO members SELECT ?1, id, ?3 FROM users WHERE id = ?2
             ON CONFLICT (space, user) DO UPDATE SET role = excluded.role",
            [space, user, role_str(role)],
        )?;
        Ok(n > 0)
    }

    pub fn remove_member(&self, space: &str, user: &str) -> Result<()> {
        self.c.execute("DELETE FROM members WHERE space = ?1 AND user = ?2", [space, user]).map(|_| ())
    }

    // ── 문서 ──

    pub fn create_doc(&self, space: &str, user: &str, text: &str) -> Result<String> {
        let id = new_id();
        let doc = sanda_core::script::parse(text).0;
        self.c.execute(
            "INSERT INTO docs (id, space, title, text, updated, updated_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, space, doc.title, sanda_core::script::write(&doc), now(), user],
        )?;
        Ok(id)
    }

    pub fn load_doc(&self, id: &str) -> Result<Option<(String, u64)>> {
        self.c.query_row("SELECT text, rev FROM docs WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
    }

    pub fn save_doc(&self, id: &str, title: &str, text: &str, rev: u64, user: &str) -> Result<()> {
        self.c
            .execute(
                "UPDATE docs SET title = ?2, text = ?3, rev = ?4, updated = ?5, updated_by = ?6 WHERE id = ?1",
                params![id, title, text, rev, now(), user],
            )
            .map(|_| ())
    }

    pub fn delete_doc(&self, id: &str) -> Result<()> {
        self.c.execute("DELETE FROM docs WHERE id = ?1", [id]).map(|_| ())
    }
}

/// 비밀번호 확인. 없는 사용자여도 같은 시간이 걸리게 가짜 해시로 계산한다.
pub fn verify(hash: Option<&str>, password: &str) -> bool {
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FuZGFzYW5kYXNhbmRh$2Zr1lWGcHXhp6aLoGQyM0RGZ3hoV6cBNhH0aQ0Kq3Yk";
    let parsed = PasswordHash::new(hash.unwrap_or(DUMMY)).ok();
    let ok = parsed.is_some_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok());
    ok && hash.is_some()
}
