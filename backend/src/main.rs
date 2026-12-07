use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Multipart, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{Duration, Utc};
use futures_util::{SinkExt, StreamExt};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tower_http::{cors::CorsLayer, services::{ServeDir, ServeFile}, limit::RequestBodyLimitLayer};
use uuid::Uuid;

type ApiErr = (StatusCode, Json<Value>);
type ApiResult<T> = Result<T, ApiErr>;

fn err(status: StatusCode, msg: &str) -> ApiErr {
    (status, Json(json!({ "error": msg })))
}
fn now() -> String {
    Utc::now().to_rfc3339()
}
fn new_id() -> String {
    Uuid::new_v4().to_string()
}

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    // doc_id -> Vec<(conn_id, sender, user_id, display_name, username)>
    channels: Arc<Mutex<HashMap<String, Vec<(String, tokio::sync::mpsc::UnboundedSender<String>, String, String, String)>>>>,
    upload_dir: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
struct UserOut {
    id: String,
    username: String,
    email: String,
    display_name: String,
}

fn user_by_id(conn: &Connection, id: &str) -> Option<UserOut> {
    conn.query_row(
        "SELECT id, username, email, display_name FROM users WHERE id = ?1",
        params![id],
        |r| {
            Ok(UserOut {
                id: r.get(0)?,
                username: r.get(1)?,
                email: r.get(2)?,
                display_name: r.get(3)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn role_rank(role: &str) -> i32 {
    match role {
        "viewer" => 1,
        "editor" => 2,
        "owner" => 3,
        _ => 0,
    }
}

/// Returns the caller's role in a workspace ("owner" | "editor" | "viewer") if any.
fn workspace_role(conn: &Connection, workspace_id: &str, user_id: &str) -> Option<String> {
    let owner: Option<String> = conn
        .query_row(
            "SELECT owner_id FROM workspaces WHERE id = ?1",
            params![workspace_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let owner = owner?;
    if owner == user_id {
        return Some("owner".to_string());
    }
    conn.query_row(
        "SELECT role FROM workspace_members WHERE workspace_id = ?1 AND user_id = ?2",
        params![workspace_id, user_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn require_role(
    conn: &Connection,
    workspace_id: &str,
    user_id: &str,
    min_role: &str,
) -> ApiResult<String> {
    match workspace_role(conn, workspace_id, user_id) {
        Some(role) if role_rank(&role) >= role_rank(min_role) => Ok(role),
        Some(_) => Err(err(StatusCode::FORBIDDEN, "권한이 부족합니다")),
        None => Err(err(StatusCode::NOT_FOUND, "워크스페이스를 찾을 수 없습니다")),
    }
}

fn document_workspace(conn: &Connection, doc_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT workspace_id FROM documents WHERE id = ?1",
        params![doc_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

// ---------------- DB init & seed ----------------

fn init_db(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            email TEXT NOT NULL UNIQUE,
            display_name TEXT NOT NULL,
            password_hash TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sessions (
            token TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workspaces (
            id TEXT PRIMARY KEY,
            owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workspace_members (
            workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            role TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (workspace_id, user_id)
        );
        CREATE TABLE IF NOT EXISTS documents (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            data TEXT NOT NULL DEFAULT '{}',
            created_by TEXT,
            sort_order INTEGER NOT NULL DEFAULT 0,
            thumbnail_asset_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS favorites (
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            target_id TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (user_id, kind, target_id)
        );
        CREATE TABLE IF NOT EXISTS assets (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            document_id TEXT,
            filename TEXT NOT NULL,
            mime TEXT NOT NULL,
            size INTEGER NOT NULL,
            path TEXT NOT NULL,
            created_by TEXT,
            created_at TEXT NOT NULL
        );
        "#,
    )?;
    // 기존 DB 마이그레이션: sort_order 컬럼이 없으면 추가한다
    for table in ["workspaces", "documents"] {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);
        if !cols.iter().any(|c| c == "sort_order") {
            conn.execute(
                &format!("ALTER TABLE {} ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0", table),
                [],
            )?;
        }
    }
    // 기존 DB 마이그레이션: 문서 썸네일 에셋 컬럼 추가
    {
        let mut stmt = conn.prepare("PRAGMA table_info(documents)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);
        if !cols.iter().any(|c| c == "thumbnail_asset_id") {
            conn.execute("ALTER TABLE documents ADD COLUMN thumbnail_asset_id TEXT", [])?;
        }
    }
    Ok(())
}

fn empty_diagram() -> Value {
    json!({ "nodes": [], "edges": [], "groups": [], "animations": [], "combos": [] })
}

fn example_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "n-start", "type": "text", "title": "시작", "text": "", "url": "", "x": 60, "y": 300, "w": 140, "h": 64, "z": 1, "groupId": null, "icon": "●" },
            { "id": "n-login", "type": "image", "title": "로그인 화면", "text": "아이디와 비밀번호를 입력합니다.", "url": "https://example.com/login", "x": 260, "y": 180, "w": 220, "h": 118, "z": 2, "groupId": null },
            { "id": "n-auth", "type": "svg", "title": "인증 처리", "text": "", "url": "", "x": 560, "y": 180, "w": 180, "h": 110, "z": 3, "groupId": "g-auth", "svgCode": "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 120 80'><rect x='10' y='10' width='100' height='60' rx='14' fill='#eef2ff' stroke='#6366f1' stroke-width='4'/><circle cx='60' cy='40' r='15' fill='none' stroke='#4f46e5' stroke-width='5'/><circle cx='60' cy='40' r='4' fill='#4f46e5'/></svg>" },
            { "id": "n-signup", "type": "text", "title": "회원가입 화면", "text": "신규 사용자를 등록합니다.", "url": "", "x": 560, "y": 360, "w": 180, "h": 96, "z": 4, "groupId": "g-auth", "icon": "★" },
            { "id": "n-success", "type": "text", "title": "성공 페이지", "text": "로그인 완료 화면입니다.", "url": "", "x": 850, "y": 190, "w": 200, "h": 96, "z": 5, "groupId": null, "icon": "✓" },
            { "id": "n-pay", "type": "icon", "title": "외부 결제", "text": "외부 결제 페이지로 이동합니다.", "url": "https://pay.example.com", "x": 850, "y": 400, "w": 200, "h": 96, "z": 6, "groupId": null, "icon": "↗" }
        ],
        "edges": [
            { "id": "e1", "source": "n-start", "target": "n-login", "arrow": "one", "label": "" },
            { "id": "e2", "source": "n-login", "target": "n-auth", "arrow": "one", "label": "" },
            { "id": "e3", "source": "n-login", "target": "n-signup", "arrow": "two", "label": "양방향" },
            { "id": "e4", "source": "n-auth", "target": "n-success", "arrow": "one", "label": "" },
            { "id": "e5", "source": "n-signup", "target": "n-success", "arrow": "one", "label": "" },
            { "id": "e6", "source": "n-success", "target": "n-pay", "arrow": "one", "label": "" }
        ],
        "groups": [
            { "id": "g-auth", "name": "인증 관련 화면", "nodeIds": ["n-auth", "n-signup"] }
        ],
        "animations": [
            {
                "id": "a-custom",
                "name": "회원가입 경유 성공 (커스텀 경로)",
                "moving": { "kind": "icon", "label": "▶", "text": "" },
                "path": { "kind": "custom", "edgeId": null, "nodeIds": ["n-start", "n-login", "n-signup", "n-success"] },
                "speed": 1
            },
            {
                "id": "a-login",
                "name": "로그인까지 이동",
                "moving": { "kind": "dot", "label": "●", "text": "" },
                "path": { "kind": "custom", "edgeId": null, "nodeIds": ["n-start", "n-login"] },
                "speed": 1
            }
        ],
        "combos": [
            { "id": "c-main", "name": "로그인 성공까지 (순차)", "animationIds": ["a-login", "a-custom"], "mode": "sequential" }
        ]
    })
}

fn direction_example_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "dir-l-a", "type": "text", "title": "순방향 →", "text": "단방향 연결선을 따라 A → B", "url": "", "x": 80, "y": 36, "w": 240, "h": 64, "z": 1, "groupId": null, "icon": "→" },
            { "id": "dir-a", "type": "text", "title": "출발 A", "text": "", "url": "", "x": 80, "y": 120, "w": 200, "h": 96, "z": 2, "groupId": null, "icon": "A" },
            { "id": "dir-b", "type": "text", "title": "도착 B", "text": "", "url": "", "x": 380, "y": 120, "w": 200, "h": 96, "z": 3, "groupId": null, "icon": "B" },
            { "id": "dir-l-b", "type": "text", "title": "역방향 ←", "text": "돌아오는 연결선을 따라 이동 D → C", "url": "", "x": 680, "y": 36, "w": 260, "h": 64, "z": 4, "groupId": null, "icon": "←" },
            { "id": "dir-c", "type": "text", "title": "출발 C", "text": "", "url": "", "x": 680, "y": 120, "w": 200, "h": 96, "z": 5, "groupId": null, "icon": "C" },
            { "id": "dir-d", "type": "text", "title": "도착 D", "text": "", "url": "", "x": 980, "y": 120, "w": 200, "h": 96, "z": 6, "groupId": null, "icon": "D" },
            { "id": "dir-l-c", "type": "text", "title": "양방향 순방향 →", "text": "양방향 연결선을 E → F", "url": "", "x": 80, "y": 336, "w": 260, "h": 64, "z": 7, "groupId": null, "icon": "→" },
            { "id": "dir-e", "type": "text", "title": "출발 E", "text": "", "url": "", "x": 80, "y": 420, "w": 200, "h": 96, "z": 8, "groupId": null, "icon": "E" },
            { "id": "dir-f", "type": "text", "title": "도착 F", "text": "", "url": "", "x": 380, "y": 420, "w": 200, "h": 96, "z": 9, "groupId": null, "icon": "F" },
            { "id": "dir-l-d", "type": "text", "title": "양방향 역방향 ←", "text": "양방향 연결선을 거꾸로 H → G", "url": "", "x": 680, "y": 336, "w": 280, "h": 64, "z": 10, "groupId": null, "icon": "←" },
            { "id": "dir-g", "type": "text", "title": "출발 G", "text": "", "url": "", "x": 680, "y": 420, "w": 200, "h": 96, "z": 11, "groupId": null, "icon": "G" },
            { "id": "dir-h", "type": "text", "title": "도착 H", "text": "", "url": "", "x": 980, "y": 420, "w": 200, "h": 96, "z": 12, "groupId": null, "icon": "H" }
        ],
        "edges": [
            { "id": "dir-e-ab", "source": "dir-a", "target": "dir-b", "arrow": "one", "label": "단방향" },
            { "id": "dir-e-cd", "source": "dir-c", "target": "dir-d", "arrow": "one", "label": "단방향" },
            { "id": "dir-e-dc", "source": "dir-d", "target": "dir-c", "arrow": "one", "label": "돌아오는 길" },
            { "id": "dir-e-ef", "source": "dir-e", "target": "dir-f", "arrow": "two", "label": "양방향" },
            { "id": "dir-e-gh", "source": "dir-g", "target": "dir-h", "arrow": "two", "label": "양방향" }
        ],
        "groups": [],
        "animations": [
            { "id": "dir-a-fwd", "name": "순방향 이동 (→)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["dir-a", "dir-b"] }, "speed": 1 },
            { "id": "dir-a-rev", "name": "역방향 이동 (←)", "moving": { "kind": "icon", "label": "◀", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["dir-d", "dir-c"] }, "speed": 1 },
            { "id": "dir-bi-fwd", "name": "양방향 순방향 (→)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["dir-e", "dir-f"] }, "speed": 1 },
            { "id": "dir-bi-rev", "name": "양방향 역방향 (←)", "moving": { "kind": "icon", "label": "◀", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["dir-h", "dir-g"] }, "speed": 1 }
        ],
        "combos": [
            { "id": "dir-c-all", "name": "방향 예제 전체 (순차)", "animationIds": ["dir-a-fwd", "dir-a-rev", "dir-bi-fwd", "dir-bi-rev"], "mode": "sequential" }
        ]
    })
}

fn roundtrip_example_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "rt-l1", "type": "text", "title": "단방향 왕복", "text": "가는 연결선(위)과 돌아오는 연결선(아래) 두 개를 따라 이동", "url": "", "x": 80, "y": 36, "w": 340, "h": 64, "z": 1, "groupId": null, "icon": "↔" },
            { "id": "rt-x", "type": "text", "title": "노드 X", "text": "", "url": "", "x": 120, "y": 150, "w": 200, "h": 96, "z": 2, "groupId": null, "icon": "X" },
            { "id": "rt-y", "type": "text", "title": "노드 Y", "text": "", "url": "", "x": 480, "y": 150, "w": 200, "h": 96, "z": 3, "groupId": null, "icon": "Y" },
            { "id": "rt-l2", "type": "text", "title": "양방향 왕복", "text": "양방향 연결선 하나로 왔다갔다 이동", "url": "", "x": 80, "y": 380, "w": 340, "h": 64, "z": 4, "groupId": null, "icon": "↔" },
            { "id": "rt-p", "type": "text", "title": "노드 P", "text": "", "url": "", "x": 120, "y": 494, "w": 200, "h": 96, "z": 5, "groupId": null, "icon": "P" },
            { "id": "rt-q", "type": "text", "title": "노드 Q", "text": "", "url": "", "x": 480, "y": 494, "w": 200, "h": 96, "z": 6, "groupId": null, "icon": "Q" }
        ],
        "edges": [
            { "id": "rt-e-fwd", "source": "rt-x", "target": "rt-y", "arrow": "one", "label": "가는 길" },
            { "id": "rt-e-back", "source": "rt-y", "target": "rt-x", "arrow": "one", "label": "돌아오는 길" },
            { "id": "rt-e-bi", "source": "rt-p", "target": "rt-q", "arrow": "two", "label": "양방향" }
        ],
        "groups": [],
        "animations": [
            { "id": "rt-a-trip", "name": "단방향 왕복 (→ 돌아오기 ←)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["rt-x", "rt-y", "rt-x"] }, "speed": 1 },
            { "id": "rt-a-bi", "name": "양방향 왕복 (→ ←)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["rt-p", "rt-q", "rt-p"] }, "speed": 1 }
        ],
        "combos": [
            { "id": "rt-c-all", "name": "왕복 예제 전체 (순차)", "animationIds": ["rt-a-trip", "rt-a-bi"], "mode": "sequential" }
        ]
    })
}

fn anchors_example_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "anc-lbl-a", "type": "text", "title": "연결선 10개 왕복", "text": "가는 길 5개(위) · 돌아오는 길 5개(아래) 연결부를 순서대로 왕복", "url": "", "x": 80, "y": 36, "w": 380, "h": 64, "z": 1, "groupId": null, "icon": "↔" },
            { "id": "anc-l", "type": "text", "title": "왼쪽 노드", "text": "오른쪽 변 연결부 10개", "url": "", "x": 120, "y": 140, "w": 200, "h": 420, "z": 2, "groupId": null, "icon": "L" },
            { "id": "anc-r", "type": "text", "title": "오른쪽 노드", "text": "왼쪽 변 연결부 10개", "url": "", "x": 620, "y": 140, "w": 200, "h": 420, "z": 3, "groupId": null, "icon": "R" },
            { "id": "anc-lbl-b", "type": "text", "title": "좌우 연결부 10개 왕복", "text": "가운데 노드 기준 왼쪽 5개 · 오른쪽 5개 연결부를 왕복", "url": "", "x": 80, "y": 640, "w": 380, "h": 64, "z": 4, "groupId": null, "icon": "↔" },
            { "id": "anc-c", "type": "text", "title": "가운데 노드", "text": "왼쪽 연결부 5개 · 오른쪽 연결부 5개", "url": "", "x": 520, "y": 740, "w": 220, "h": 460, "z": 5, "groupId": null, "icon": "C" },
            { "id": "anc-l1", "type": "text", "title": "왼쪽 1", "text": "", "url": "", "x": 120, "y": 768, "w": 200, "h": 68, "z": 6, "groupId": null, "icon": "1" },
            { "id": "anc-l2", "type": "text", "title": "왼쪽 2", "text": "", "url": "", "x": 120, "y": 852, "w": 200, "h": 68, "z": 7, "groupId": null, "icon": "2" },
            { "id": "anc-l3", "type": "text", "title": "왼쪽 3", "text": "", "url": "", "x": 120, "y": 936, "w": 200, "h": 68, "z": 8, "groupId": null, "icon": "3" },
            { "id": "anc-l4", "type": "text", "title": "왼쪽 4", "text": "", "url": "", "x": 120, "y": 1020, "w": 200, "h": 68, "z": 9, "groupId": null, "icon": "4" },
            { "id": "anc-l5", "type": "text", "title": "왼쪽 5", "text": "", "url": "", "x": 120, "y": 1104, "w": 200, "h": 68, "z": 10, "groupId": null, "icon": "5" },
            { "id": "anc-r1", "type": "text", "title": "오른쪽 1", "text": "", "url": "", "x": 880, "y": 768, "w": 200, "h": 68, "z": 11, "groupId": null, "icon": "1" },
            { "id": "anc-r2", "type": "text", "title": "오른쪽 2", "text": "", "url": "", "x": 880, "y": 852, "w": 200, "h": 68, "z": 12, "groupId": null, "icon": "2" },
            { "id": "anc-r3", "type": "text", "title": "오른쪽 3", "text": "", "url": "", "x": 880, "y": 936, "w": 200, "h": 68, "z": 13, "groupId": null, "icon": "3" },
            { "id": "anc-r4", "type": "text", "title": "오른쪽 4", "text": "", "url": "", "x": 880, "y": 1020, "w": 200, "h": 68, "z": 14, "groupId": null, "icon": "4" },
            { "id": "anc-r5", "type": "text", "title": "오른쪽 5", "text": "", "url": "", "x": 880, "y": 1104, "w": 200, "h": 68, "z": 15, "groupId": null, "icon": "5" }
        ],
        "edges": [
            { "id": "anc-e-f1", "source": "anc-l", "target": "anc-r", "arrow": "one", "label": "가는 길 1" },
            { "id": "anc-e-f2", "source": "anc-l", "target": "anc-r", "arrow": "one", "label": "가는 길 2" },
            { "id": "anc-e-f3", "source": "anc-l", "target": "anc-r", "arrow": "one", "label": "가는 길 3" },
            { "id": "anc-e-f4", "source": "anc-l", "target": "anc-r", "arrow": "one", "label": "가는 길 4" },
            { "id": "anc-e-f5", "source": "anc-l", "target": "anc-r", "arrow": "one", "label": "가는 길 5" },
            { "id": "anc-e-b1", "source": "anc-r", "target": "anc-l", "arrow": "one", "label": "돌아오는 길 1" },
            { "id": "anc-e-b2", "source": "anc-r", "target": "anc-l", "arrow": "one", "label": "돌아오는 길 2" },
            { "id": "anc-e-b3", "source": "anc-r", "target": "anc-l", "arrow": "one", "label": "돌아오는 길 3" },
            { "id": "anc-e-b4", "source": "anc-r", "target": "anc-l", "arrow": "one", "label": "돌아오는 길 4" },
            { "id": "anc-e-b5", "source": "anc-r", "target": "anc-l", "arrow": "one", "label": "돌아오는 길 5" },
            { "id": "anc-e-l1", "source": "anc-l1", "target": "anc-c", "arrow": "two", "label": "" },
            { "id": "anc-e-l2", "source": "anc-l2", "target": "anc-c", "arrow": "two", "label": "" },
            { "id": "anc-e-l3", "source": "anc-l3", "target": "anc-c", "arrow": "two", "label": "" },
            { "id": "anc-e-l4", "source": "anc-l4", "target": "anc-c", "arrow": "two", "label": "" },
            { "id": "anc-e-l5", "source": "anc-l5", "target": "anc-c", "arrow": "two", "label": "" },
            { "id": "anc-e-r1", "source": "anc-c", "target": "anc-r1", "arrow": "two", "label": "" },
            { "id": "anc-e-r2", "source": "anc-c", "target": "anc-r2", "arrow": "two", "label": "" },
            { "id": "anc-e-r3", "source": "anc-c", "target": "anc-r3", "arrow": "two", "label": "" },
            { "id": "anc-e-r4", "source": "anc-c", "target": "anc-r4", "arrow": "two", "label": "" },
            { "id": "anc-e-r5", "source": "anc-c", "target": "anc-r5", "arrow": "two", "label": "" }
        ],
        "groups": [],
        "animations": [
            {
                "id": "anc-a-lines",
                "name": "연결선 10개 왕복 (→←)",
                "moving": { "kind": "icon", "label": "▶", "text": "" },
                "path": {
                    "kind": "custom",
                    "edgeId": null,
                    "nodeIds": ["anc-l", "anc-r", "anc-l", "anc-r", "anc-l", "anc-r", "anc-l", "anc-r", "anc-l", "anc-r", "anc-l"],
                    "edgeIds": ["anc-e-f1", "anc-e-b1", "anc-e-f2", "anc-e-b2", "anc-e-f3", "anc-e-b3", "anc-e-f4", "anc-e-b4", "anc-e-f5", "anc-e-b5"]
                },
                "speed": 1
            },
            {
                "id": "anc-a-sides",
                "name": "좌우 연결부 10개 왕복 (→←)",
                "moving": { "kind": "icon", "label": "▶", "text": "" },
                "path": {
                    "kind": "custom",
                    "edgeId": null,
                    "nodeIds": ["anc-l1", "anc-c", "anc-r1", "anc-c", "anc-l2", "anc-c", "anc-r2", "anc-c", "anc-l3", "anc-c", "anc-r3", "anc-c", "anc-l4", "anc-c", "anc-r4", "anc-c", "anc-l5", "anc-c", "anc-r5", "anc-c"],
                    "edgeIds": ["anc-e-l1", "anc-e-r1", "anc-e-r1", "anc-e-l2", "anc-e-l2", "anc-e-r2", "anc-e-r2", "anc-e-l3", "anc-e-l3", "anc-e-r3", "anc-e-r3", "anc-e-l4", "anc-e-l4", "anc-e-r4", "anc-e-r4", "anc-e-l5", "anc-e-l5", "anc-e-r5", "anc-e-r5"]
                },
                "speed": 1
            }
        ],
        "combos": [
            { "id": "anc-c-all", "name": "연결부 테스트 전체 (순차)", "animationIds": ["anc-a-lines", "anc-a-sides"], "mode": "sequential" }
        ]
    })
}

fn comprehensive_test_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "t-sec-a", "type": "text", "title": "A. 기본 노드", "text": "텍스트/이미지/SVG/아이콘 노드", "url": "", "x": 80, "y": 40, "w": 340, "h": 56, "z": 1, "groupId": null, "icon": "A" },
            { "id": "t-a1", "type": "text", "title": "텍스트 노드", "text": "더블클릭해 인라인 편집해 보세요.", "url": "", "x": 80, "y": 120, "w": 220, "h": 96, "z": 2, "groupId": null, "icon": "T" },
            { "id": "t-a2", "type": "icon", "title": "아이콘 노드", "text": "아이콘 문자 변경", "url": "", "x": 320, "y": 120, "w": 180, "h": 96, "z": 3, "groupId": null, "icon": "★" },
            { "id": "t-a3", "type": "image", "title": "이미지 노드", "text": "", "url": "", "x": 80, "y": 240, "w": 220, "h": 140, "z": 4, "groupId": null },
            { "id": "t-a4", "type": "svg", "title": "SVG 노드", "text": "", "url": "", "x": 320, "y": 240, "w": 220, "h": 140, "z": 5, "groupId": null, "svgCode": "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 120'><rect x='8' y='8' width='184' height='104' rx='16' fill='#eef2ff' stroke='#6366f1' stroke-width='4'/><polygon points='100,18 118,50 152,52 125,73 134,106 100,89 66,106 75,73 48,52 82,50' fill='#f59e0b'/></svg>" },
            { "id": "t-sec-b", "type": "text", "title": "B. 연결과 방향", "text": "단방향·양방향·다중 연결·URL", "url": "", "x": 560, "y": 40, "w": 380, "h": 56, "z": 6, "groupId": null, "icon": "B" },
            { "id": "t-b1", "type": "text", "title": "보내기", "text": "", "url": "", "x": 560, "y": 120, "w": 180, "h": 96, "z": 7, "groupId": null, "icon": "B" },
            { "id": "t-b2", "type": "text", "title": "받기 1", "text": "", "url": "", "x": 800, "y": 120, "w": 180, "h": 96, "z": 8, "groupId": null, "icon": "1" },
            { "id": "t-b3", "type": "text", "title": "받기 2", "text": "", "url": "", "x": 800, "y": 240, "w": 180, "h": 96, "z": 9, "groupId": null, "icon": "2" },
            { "id": "t-b4", "type": "text", "title": "받기 3", "text": "", "url": "", "x": 560, "y": 240, "w": 180, "h": 96, "z": 10, "groupId": null, "icon": "3" },
            { "id": "t-u1", "type": "link", "title": "외부 링크", "text": "프리뷰에서 클릭해 이동", "url": "https://example.com", "x": 560, "y": 360, "w": 200, "h": 96, "z": 11, "groupId": null, "icon": "↗" },
            { "id": "t-sec-c", "type": "text", "title": "C. 그룹과 겹침", "text": "그룹 상자 드래그·앞뒤 순서", "url": "", "x": 1040, "y": 40, "w": 380, "h": 56, "z": 12, "groupId": null, "icon": "C" },
            { "id": "t-c1", "type": "text", "title": "그룹 노드 1", "text": "", "url": "", "x": 1040, "y": 120, "w": 180, "h": 96, "z": 13, "groupId": "t-g1", "icon": "1" },
            { "id": "t-c2", "type": "text", "title": "그룹 노드 2", "text": "", "url": "", "x": 1240, "y": 120, "w": 180, "h": 96, "z": 14, "groupId": "t-g1", "icon": "2" },
            { "id": "t-c3", "type": "text", "title": "그룹 노드 3", "text": "", "url": "", "x": 1140, "y": 240, "w": 180, "h": 96, "z": 15, "groupId": "t-g1", "icon": "3" },
            { "id": "t-o1", "type": "text", "title": "뒤 노드", "text": "z가 낮은 노드", "url": "", "x": 1040, "y": 400, "w": 220, "h": 120, "z": 16, "groupId": null, "icon": "뒤" },
            { "id": "t-o2", "type": "text", "title": "앞 노드", "text": "z가 높은 노드 (겹침 테스트)", "url": "", "x": 1160, "y": 440, "w": 220, "h": 120, "z": 17, "groupId": null, "icon": "앞" },
            { "id": "t-sec-d", "type": "text", "title": "D. 애니메이션", "text": "순방향·역방향·양방향·단방향 왕복(두 연결선)", "url": "", "x": 80, "y": 620, "w": 460, "h": 56, "z": 18, "groupId": null, "icon": "D" },
            { "id": "t-d1", "type": "text", "title": "출발 D", "text": "", "url": "", "x": 80, "y": 720, "w": 200, "h": 96, "z": 19, "groupId": null, "icon": "D" },
            { "id": "t-d2", "type": "text", "title": "도착 D", "text": "", "url": "", "x": 360, "y": 720, "w": 200, "h": 96, "z": 20, "groupId": null, "icon": "D" },
            { "id": "t-e1", "type": "text", "title": "출발 E", "text": "", "url": "", "x": 640, "y": 720, "w": 200, "h": 96, "z": 21, "groupId": null, "icon": "E" },
            { "id": "t-e2", "type": "text", "title": "도착 E", "text": "", "url": "", "x": 920, "y": 720, "w": 200, "h": 96, "z": 22, "groupId": null, "icon": "E" }
        ],
        "edges": [
            { "id": "t-e-a1", "source": "t-a1", "target": "t-a2", "arrow": "one", "label": "" },
            { "id": "t-e-a2", "source": "t-a3", "target": "t-a4", "arrow": "one", "label": "" },
            { "id": "t-e-b1", "source": "t-b1", "target": "t-b2", "arrow": "one", "label": "단방향" },
            { "id": "t-e-b2", "source": "t-b1", "target": "t-b3", "arrow": "one", "label": "" },
            { "id": "t-e-b3", "source": "t-b4", "target": "t-b1", "arrow": "two", "label": "양방향" },
            { "id": "t-e-b4", "source": "t-b2", "target": "t-b3", "arrow": "one", "label": "아래로" },
            { "id": "t-e-b5", "source": "t-b3", "target": "t-b2", "arrow": "one", "label": "위로(돌아오기)" },
            { "id": "t-e-b6", "source": "t-b2", "target": "t-u1", "arrow": "one", "label": "" },
            { "id": "t-e-c1", "source": "t-c1", "target": "t-c2", "arrow": "one", "label": "" },
            { "id": "t-e-c2", "source": "t-c2", "target": "t-c3", "arrow": "one", "label": "" },
            { "id": "t-e-dfwd", "source": "t-d1", "target": "t-d2", "arrow": "one", "label": "가는 길" },
            { "id": "t-e-dback", "source": "t-d2", "target": "t-d1", "arrow": "one", "label": "돌아오는 길" },
            { "id": "t-e-dbi", "source": "t-e1", "target": "t-e2", "arrow": "two", "label": "양방향" }
        ],
        "groups": [
            { "id": "t-g1", "name": "테스트 그룹", "nodeIds": ["t-c1", "t-c2", "t-c3"] }
        ],
        "animations": [
            { "id": "t-a-fwd", "name": "순방향 이동 (→)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["t-d1", "t-d2"], "edgeIds": ["t-e-dfwd"] }, "speed": 1 },
            { "id": "t-a-rev", "name": "역방향 이동 (←)", "moving": { "kind": "icon", "label": "◀", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["t-d2", "t-d1"], "edgeIds": ["t-e-dback"] }, "speed": 1 },
            { "id": "t-a-rt", "name": "단방향 왕복 (→ 돌아오기 ←)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["t-d1", "t-d2", "t-d1"], "edgeIds": ["t-e-dfwd", "t-e-dback"] }, "speed": 1 },
            { "id": "t-a-bi", "name": "양방향 왕복 (→ ←)", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["t-e1", "t-e2", "t-e1"], "edgeIds": ["t-e-dbi", "t-e-dbi"] }, "speed": 1 }
        ],
        "combos": [
            { "id": "t-c-all", "name": "종합 애니메이션 전체 (순차)", "animationIds": ["t-a-fwd", "t-a-rev", "t-a-rt", "t-a-bi"], "mode": "sequential" }
        ]
    })
}

fn animation_groups_example_diagram() -> Value {
    json!({
        "nodes": [
            { "id": "grp-l-a", "type": "text", "title": "A 흐름", "text": "애니메이션 그룹 A (3단계)", "url": "", "x": 80, "y": 40, "w": 300, "h": 56, "z": 1, "groupId": null, "icon": "A" },
            { "id": "grp-a1", "type": "text", "title": "A1 시작", "text": "", "url": "", "x": 80, "y": 120, "w": 180, "h": 96, "z": 2, "groupId": null, "icon": "A" },
            { "id": "grp-a2", "type": "text", "title": "A2 중간", "text": "", "url": "", "x": 320, "y": 120, "w": 180, "h": 96, "z": 3, "groupId": null, "icon": "A" },
            { "id": "grp-a3", "type": "text", "title": "A3 끝", "text": "", "url": "", "x": 560, "y": 120, "w": 180, "h": 96, "z": 4, "groupId": null, "icon": "A" },
            { "id": "grp-l-b", "type": "text", "title": "B 흐름", "text": "애니메이션 그룹 B (3단계)", "url": "", "x": 80, "y": 260, "w": 300, "h": 56, "z": 5, "groupId": null, "icon": "B" },
            { "id": "grp-b1", "type": "text", "title": "B1 시작", "text": "", "url": "", "x": 80, "y": 340, "w": 180, "h": 96, "z": 6, "groupId": null, "icon": "B" },
            { "id": "grp-b2", "type": "text", "title": "B2 중간", "text": "", "url": "", "x": 320, "y": 340, "w": 180, "h": 96, "z": 7, "groupId": null, "icon": "B" },
            { "id": "grp-b3", "type": "text", "title": "B3 끝", "text": "", "url": "", "x": 560, "y": 340, "w": 180, "h": 96, "z": 8, "groupId": null, "icon": "B" },
            { "id": "grp-l-c", "type": "text", "title": "C 흐름", "text": "애니메이션 그룹 C (2단계)", "url": "", "x": 80, "y": 480, "w": 300, "h": 56, "z": 9, "groupId": null, "icon": "C" },
            { "id": "grp-c1", "type": "text", "title": "C1 시작", "text": "", "url": "", "x": 80, "y": 560, "w": 180, "h": 96, "z": 10, "groupId": null, "icon": "C" },
            { "id": "grp-c2", "type": "text", "title": "C2 끝", "text": "", "url": "", "x": 320, "y": 560, "w": 180, "h": 96, "z": 11, "groupId": null, "icon": "C" }
        ],
        "edges": [
            { "id": "grp-e-a1", "source": "grp-a1", "target": "grp-a2", "arrow": "one", "label": "" },
            { "id": "grp-e-a2", "source": "grp-a2", "target": "grp-a3", "arrow": "one", "label": "" },
            { "id": "grp-e-b1", "source": "grp-b1", "target": "grp-b2", "arrow": "one", "label": "" },
            { "id": "grp-e-b2", "source": "grp-b2", "target": "grp-b3", "arrow": "one", "label": "" },
            { "id": "grp-e-c1", "source": "grp-c1", "target": "grp-c2", "arrow": "one", "label": "" }
        ],
        "groups": [],
        "animations": [
            { "id": "grp-a", "name": "A 흐름", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["grp-a1", "grp-a2", "grp-a3"], "edgeIds": ["grp-e-a1", "grp-e-a2"] }, "speed": 1 },
            { "id": "grp-b", "name": "B 흐름", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["grp-b1", "grp-b2", "grp-b3"], "edgeIds": ["grp-e-b1", "grp-e-b2"] }, "speed": 1 },
            { "id": "grp-c", "name": "C 흐름", "moving": { "kind": "icon", "label": "▶", "text": "" }, "path": { "kind": "custom", "edgeId": null, "nodeIds": ["grp-c1", "grp-c2"], "edgeIds": ["grp-e-c1"] }, "speed": 1 }
        ],
        "combos": [
            { "id": "grp-c-all", "name": "전체 흐름 (순차)", "animationIds": ["grp-a", "grp-b", "grp-c"], "mode": "sequential" },
            { "id": "grp-c-ac", "name": "A + C만 (순차)", "animationIds": ["grp-a", "grp-c"], "mode": "sequential" }
        ]
    })
}

fn seed_test_users(conn: &Connection) {
    // user1 ~ user10 / 비밀번호 1234
    for i in 1..=10 {
        let username = format!("user{}", i);
        let exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM users WHERE username = ?1)", params![username], |r| r.get(0))
            .unwrap_or(false);
        if exists {
            continue;
        }
        let hash = bcrypt::hash("1234", bcrypt::DEFAULT_COST).unwrap_or_default();
        let _ = conn.execute(
            "INSERT INTO users (id, username, email, display_name, password_hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![new_id(), username, format!("{}@example.com", username), format!("테스트 사용자 {}", i), hash, now()],
        );
    }

    // user1 에게 예제 워크스페이스/문서와 user2 멤버(editor) 시드
    let user1_id: Option<String> = conn
        .query_row("SELECT id FROM users WHERE username = 'user1'", [], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    let user2_id: Option<String> = conn
        .query_row("SELECT id FROM users WHERE username = 'user2'", [], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    if let Some(uid) = user1_id {
        let ws_exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE owner_id = ?1)", params![uid], |r| r.get(0))
            .unwrap_or(false);
        if !ws_exists {
            let ws_id = new_id();
            let t = now();
            let _ = conn.execute(
                "INSERT INTO workspaces (id, owner_id, name, description, created_at, updated_at) VALUES (?1, ?2, '프로토타입 실험실', '예제 템플릿과 공유 테스트를 겸한 기본 작업공간입니다.', ?3, ?3)",
                params![ws_id, uid, t],
            );
            let _ = conn.execute(
                "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, '로그인 · 주문 흐름 (예제 템플릿)', ?3, ?4, ?5, ?5)",
                params![new_id(), ws_id, example_diagram().to_string(), uid, t],
            );
            if let Some(u2) = user2_id {
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO workspace_members (workspace_id, user_id, role, created_at) VALUES (?1, ?2, 'editor', ?3)",
                    params![ws_id, u2, t],
                );
            }
        }
        // 방향 애니메이션 예제 문서 (없을 때만 시드)
        let first_ws: Option<String> = conn
            .query_row(
                "SELECT id FROM workspaces WHERE owner_id = ?1 ORDER BY created_at LIMIT 1",
                params![uid],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(ws_id) = first_ws {
            let title = "방향 애니메이션 예제 (순방향/역방향/양방향)";
            let existing: Option<(String, String)> = conn
                .query_row(
                    "SELECT id, data FROM documents WHERE workspace_id = ?1 AND title = ?2",
                    params![ws_id, title],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten();
            match existing {
                None => {
                    let t2 = now();
                    let _ = conn.execute(
                        "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                        params![new_id(), ws_id, title, direction_example_diagram().to_string(), uid, t2],
                    );
                }
                Some((doc_id, data_str)) => {
                    // 돌아오는 연결선(dir-e-dc)이 없는 구 예제는 새 예제로 갱신
                    if !data_str.contains("dir-e-dc") {
                        let _ = conn.execute(
                            "UPDATE documents SET data = ?1, updated_at = ?2 WHERE id = ?3",
                            params![direction_example_diagram().to_string(), now(), doc_id],
                        );
                    }
                }
            }
            // 왕복 애니메이션 예제 문서 (없을 때만 시드)
            let rt_title = "왕복 애니메이션 예제 (단방향 두 연결선)";
            let rt_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM documents WHERE workspace_id = ?1 AND title = ?2)",
                    params![ws_id, rt_title],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if !rt_exists {
                let t3 = now();
                let _ = conn.execute(
                    "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![new_id(), ws_id, rt_title, roundtrip_example_diagram().to_string(), uid, t3],
                );
            }
            // 연결부 10개 왕복 테스트 문서 (없을 때만 시드)
            let anc_title = "연결부 10개 왕복 테스트";
            let anc_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM documents WHERE workspace_id = ?1 AND title = ?2)",
                    params![ws_id, anc_title],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if !anc_exists {
                let t4 = now();
                let _ = conn.execute(
                    "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![new_id(), ws_id, anc_title, anchors_example_diagram().to_string(), uid, t4],
                );
            }
            // 종합 테스트 문서 (없을 때만 시드)
            let comp_title = "종합 테스트 문서 (모든 기능)";
            let comp_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM documents WHERE workspace_id = ?1 AND title = ?2)",
                    params![ws_id, comp_title],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if !comp_exists {
                let t5 = now();
                let _ = conn.execute(
                    "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![new_id(), ws_id, comp_title, comprehensive_test_diagram().to_string(), uid, t5],
                );
            }
            // 애니메이션 그룹 처리 예제 문서 (없을 때만 시드)
            let grp_title = "애니메이션 그룹 처리 예제";
            let grp_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM documents WHERE workspace_id = ?1 AND title = ?2)",
                    params![ws_id, grp_title],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if !grp_exists {
                let t6 = now();
                let _ = conn.execute(
                    "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![new_id(), ws_id, grp_title, animation_groups_example_diagram().to_string(), uid, t6],
                );
            }
        }
    }
}

// ---------------- 인증 ----------------

fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("authorization") {
        if let Ok(s) = v.to_str() {
            if let Some(t) = s.strip_prefix("Bearer ") {
                return Some(t.trim().to_string());
            }
        }
    }
    if let Some(v) = headers.get("cookie") {
        if let Ok(s) = v.to_str() {
            for part in s.split(';') {
                let part = part.trim();
                if let Some(t) = part.strip_prefix("sanda_session=") {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

fn authenticate(state: &AppState, headers: &HeaderMap) -> ApiResult<UserOut> {
    let token = token_from_headers(headers)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "로그인이 필요합니다"))?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let user = db
        .query_row(
            "SELECT u.id, u.username, u.email, u.display_name FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token = ?1 AND s.expires_at > ?2",
            params![token, now()],
            |r| {
                Ok(UserOut {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    email: r.get(2)?,
                    display_name: r.get(3)?,
                })
            },
        )
        .optional()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    user.ok_or_else(|| err(StatusCode::UNAUTHORIZED, "세션이 만료되었습니다"))
}

#[derive(Deserialize)]
struct LoginBody {
    login: String,
    password: String,
}

#[derive(Deserialize)]
struct RegisterBody {
    username: String,
    password: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    email: String,
}

fn create_session(conn: &Connection, user_id: &str) -> String {
    let token = new_id() + &new_id().replace('-', "");
    let expires = (Utc::now() + Duration::days(7)).to_rfc3339();
    let _ = conn.execute(
        "INSERT INTO sessions (token, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![token, user_id, now(), expires],
    );
    token
}

fn auth_response(user: UserOut, token: String) -> Response {
    let cookie = format!("sanda_session={}; HttpOnly; Path=/; SameSite=Lax; Max-Age=604800", token);
    let mut res = Json(json!({ "user": user, "token": token })).into_response();
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().insert("set-cookie", v);
    }
    res
}

async fn register(State(state): State<AppState>, Json(body): Json<RegisterBody>) -> ApiResult<Response> {
    let username = body.username.trim().to_string();
    if username.len() < 3 || body.password.len() < 4 {
        return Err(err(StatusCode::BAD_REQUEST, "아이디는 3자 이상, 비밀번호는 4자 이상이어야 합니다"));
    }
    let email = if body.email.trim().is_empty() {
        format!("{}@example.com", username)
    } else {
        body.email.trim().to_string()
    };
    let display = if body.display_name.trim().is_empty() {
        username.clone()
    } else {
        body.display_name.trim().to_string()
    };
    let hash = bcrypt::hash(&body.password, bcrypt::DEFAULT_COST)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "비밀번호 해시 오류"))?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE username = ?1 OR email = ?2)",
            params![username, email],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if exists {
        return Err(err(StatusCode::CONFLICT, "이미 존재하는 아이디 또는 이메일입니다"));
    }
    let id = new_id();
    db.execute(
        "INSERT INTO users (id, username, email, display_name, password_hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, username, email, display, hash, now()],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let user = user_by_id(&db, &id).ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "사용자 조회 실패"))?;
    let token = create_session(&db, &id);
    Ok(auth_response(user, token))
}

async fn login(State(state): State<AppState>, Json(body): Json<LoginBody>) -> ApiResult<Response> {
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT id, password_hash FROM users WHERE username = ?1 OR email = ?1",
            params![body.login.trim()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let (id, hash) = row.ok_or_else(|| err(StatusCode::UNAUTHORIZED, "아이디 또는 비밀번호가 올바르지 않습니다"))?;
    if !bcrypt::verify(&body.password, &hash).unwrap_or(false) {
        return Err(err(StatusCode::UNAUTHORIZED, "아이디 또는 비밀번호가 올바르지 않습니다"));
    }
    let user = user_by_id(&db, &id).ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "사용자 조회 실패"))?;
    let token = create_session(&db, &id);
    Ok(auth_response(user, token))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    if let Some(token) = token_from_headers(&headers) {
        if let Ok(db) = state.db.lock() {
            let _ = db.execute("DELETE FROM sessions WHERE token = ?1", params![token]);
        }
    }
    Ok(Json(json!({ "ok": true })))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    Ok(Json(json!({ "user": user })))
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

async fn search_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let me_user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let pattern = format!("%{}%", q.q.trim());
    let mut stmt = db
        .prepare(
            "SELECT id, username, email, display_name FROM users WHERE id != ?1 AND (username LIKE ?2 OR email LIKE ?2 OR display_name LIKE ?2) ORDER BY username LIMIT 20",
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let rows = stmt
        .query_map(params![me_user.id, pattern], |r| {
            Ok(UserOut {
                id: r.get(0)?,
                username: r.get(1)?,
                email: r.get(2)?,
                display_name: r.get(3)?,
            })
        })
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let mut users = Vec::new();
    for row in rows {
        if let Ok(u) = row {
            users.push(u);
        }
    }
    Ok(Json(json!({ "users": users })))
}

// ---------------- 워크스페이스 ----------------

async fn list_workspaces(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let mut stmt = db
        .prepare(
            r#"SELECT w.id, w.name, w.description, w.owner_id, w.created_at, w.updated_at,
                      CASE WHEN w.owner_id = ?1 THEN 'owner' ELSE m.role END AS my_role,
                      (SELECT COUNT(*) FROM documents d WHERE d.workspace_id = w.id) AS doc_count,
                      (SELECT COUNT(*) FROM workspace_members wm WHERE wm.workspace_id = w.id) + 1 AS member_count,
                      w.sort_order,
                      (SELECT f.sort_order FROM favorites f WHERE f.user_id = ?1 AND f.kind = 'workspace' AND f.target_id = w.id) AS fav_sort
               FROM workspaces w
               LEFT JOIN workspace_members m ON m.workspace_id = w.id AND m.user_id = ?1
               WHERE w.owner_id = ?1 OR m.user_id IS NOT NULL
               ORDER BY w.sort_order ASC, w.updated_at DESC"#,
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let rows = stmt
        .query_map(params![user.id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "description": r.get::<_, String>(2)?,
                "owner_id": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
                "updated_at": r.get::<_, String>(5)?,
                "my_role": r.get::<_, String>(6)?,
                "document_count": r.get::<_, i64>(7)?,
                "member_count": r.get::<_, i64>(8)?,
                "sort_order": r.get::<_, i64>(9)?,
                "fav_sort_order": r.get::<_, Option<i64>>(10)?,
                "is_favorite": r.get::<_, Option<i64>>(10)?.is_some(),
            }))
        })
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let mut list = Vec::new();
    for row in rows {
        if let Ok(v) = row {
            list.push(v);
        }
    }
    Ok(Json(json!({ "workspaces": list })))
}

#[derive(Deserialize)]
struct WorkspaceBody {
    name: String,
    #[serde(default)]
    description: String,
}

async fn create_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    if body.name.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "워크스페이스 이름이 필요합니다"));
    }
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let id = new_id();
    let t = now();
    db.execute(
        "INSERT INTO workspaces (id, owner_id, name, description, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, user.id, body.name.trim(), body.description, t],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({
        "workspace": { "id": id, "name": body.name.trim(), "description": body.description, "owner_id": user.id, "my_role": "owner", "created_at": t, "updated_at": t, "document_count": 0, "member_count": 1 }
    })))
}

async fn update_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<WorkspaceBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &id, &user.id, "owner")?;
    db.execute(
        "UPDATE workspaces SET name = ?1, description = ?2, updated_at = ?3 WHERE id = ?4",
        params![body.name.trim(), body.description, now(), id],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &id, &user.id, "owner")?;
    let _ = db.execute("DELETE FROM workspace_members WHERE workspace_id = ?1", params![id]);
    let _ = db.execute("DELETE FROM documents WHERE workspace_id = ?1", params![id]);
    let _ = db.execute("DELETE FROM assets WHERE workspace_id = ?1", params![id]);
    db.execute("DELETE FROM workspaces WHERE id = ?1", params![id])
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- 멤버 ----------------

async fn list_members(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ws_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "viewer")?;
    let mut members = Vec::new();
    // 소유자
    let owner_id: Option<String> = db
        .query_row("SELECT owner_id FROM workspaces WHERE id = ?1", params![ws_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    if let (Some(oid), Some(owner)) = (owner_id, owner_id_clone(&db, &ws_id)) {
        let _ = oid;
        members.push(json!({ "user": owner, "role": "owner" }));
    }
    let mut stmt = db
        .prepare(
            "SELECT u.id, u.username, u.email, u.display_name, m.role FROM workspace_members m JOIN users u ON u.id = m.user_id WHERE m.workspace_id = ?1 ORDER BY u.username",
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let rows = stmt
        .query_map(params![ws_id], |r| {
            Ok(json!({
                "user": { "id": r.get::<_, String>(0)?, "username": r.get::<_, String>(1)?, "email": r.get::<_, String>(2)?, "display_name": r.get::<_, String>(3)? },
                "role": r.get::<_, String>(4)?,
            }))
        })
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    for row in rows {
        if let Ok(v) = row {
            members.push(v);
        }
    }
    Ok(Json(json!({ "members": members })))
}

fn owner_id_clone(conn: &Connection, ws_id: &str) -> Option<UserOut> {
    let oid: String = conn
        .query_row("SELECT owner_id FROM workspaces WHERE id = ?1", params![ws_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten()?;
    user_by_id(conn, &oid)
}

#[derive(Deserialize)]
struct MemberBody {
    user_id: String,
    role: String,
}

async fn add_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ws_id): Path<String>,
    Json(body): Json<MemberBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    if !["editor", "viewer"].contains(&body.role.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "역할은 editor 또는 viewer여야 합니다"));
    }
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "owner")?;
    // 소유자 본인은 멤버로 등록하지 않음
    let owner: Option<String> = db
        .query_row("SELECT owner_id FROM workspaces WHERE id = ?1", params![ws_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    if owner.as_deref() == Some(body.user_id.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "소유자는 멤버로 등록할 수 없습니다"));
    }
    db.execute(
        "INSERT INTO workspace_members (workspace_id, user_id, role, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(workspace_id, user_id) DO UPDATE SET role = excluded.role",
        params![ws_id, body.user_id, body.role, now()],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "ok": true })))
}

async fn remove_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((ws_id, user_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "owner")?;
    db.execute(
        "DELETE FROM workspace_members WHERE workspace_id = ?1 AND user_id = ?2",
        params![ws_id, user_id],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- 문서 ----------------

fn doc_summary(conn: &Connection, doc_id: &str, user_id: &str) -> Option<Value> {
    conn.query_row(
        "SELECT d.id, d.workspace_id, d.title, d.created_by, d.created_at, d.updated_at, d.sort_order,
                (SELECT f.sort_order FROM favorites f WHERE f.user_id = ?2 AND f.kind = 'document' AND f.target_id = d.id) AS fav_sort,
                d.thumbnail_asset_id
         FROM documents d WHERE d.id = ?1",
        params![doc_id, user_id],
        |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "workspace_id": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "created_by": r.get::<_, Option<String>>(3)?,
                "created_at": r.get::<_, String>(4)?,
                "updated_at": r.get::<_, String>(5)?,
                "sort_order": r.get::<_, i64>(6)?,
                "fav_sort_order": r.get::<_, Option<i64>>(7)?,
                "is_favorite": r.get::<_, Option<i64>>(7)?.is_some(),
                "thumbnail_asset_id": r.get::<_, Option<String>>(8)?,
            }))
        },
    )
    .optional()
    .ok()
    .flatten()
}

async fn list_documents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ws_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "viewer")?;
    let mut stmt = db
        .prepare("SELECT id FROM documents WHERE workspace_id = ?1 ORDER BY sort_order ASC, updated_at DESC")
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let ids = stmt
        .query_map(params![ws_id], |r| r.get::<_, String>(0))
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let mut id_list = Vec::new();
    for id in ids {
        if let Ok(v) = id {
            id_list.push(v);
        }
    }
    drop(stmt);
    let mut docs = Vec::new();
    for id in id_list {
        if let Some(d) = doc_summary(&db, &id, &user.id) {
            docs.push(d);
        }
    }
    Ok(Json(json!({ "documents": docs })))
}

// ---------------- 즐겨찾기 / 순서 ----------------

#[derive(Deserialize)]
struct FavoriteBody {
    kind: String,
    target_id: String,
}

async fn toggle_favorite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FavoriteBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    if body.kind != "workspace" && body.kind != "document" {
        return Err(err(StatusCode::BAD_REQUEST, "지원하지 않는 종류입니다"));
    }
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    if body.kind == "workspace" {
        let ok: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workspaces w LEFT JOIN workspace_members m ON m.workspace_id = w.id AND m.user_id = ?2 WHERE w.id = ?1 AND (w.owner_id = ?2 OR m.user_id IS NOT NULL))",
                params![body.target_id, user.id],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !ok {
            return Err(err(StatusCode::NOT_FOUND, "워크스페이스를 찾을 수 없습니다"));
        }
    } else {
        let ws_id = document_workspace(&db, &body.target_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
        require_role(&db, &ws_id, &user.id, "viewer")?;
    }
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM favorites WHERE user_id = ?1 AND kind = ?2 AND target_id = ?3)",
            params![user.id, body.kind, body.target_id],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if exists {
        db.execute(
            "DELETE FROM favorites WHERE user_id = ?1 AND kind = ?2 AND target_id = ?3",
            params![user.id, body.kind, body.target_id],
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        return Ok(Json(json!({ "is_favorite": false })));
    }
    let next: i64 = db
        .query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM favorites WHERE user_id = ?1 AND kind = ?2",
            params![user.id, body.kind],
            |r| r.get(0),
        )
        .unwrap_or(0);
    db.execute(
        "INSERT INTO favorites (user_id, kind, target_id, sort_order) VALUES (?1, ?2, ?3, ?4)",
        params![user.id, body.kind, body.target_id, next],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "is_favorite": true })))
}

#[derive(Deserialize)]
struct ReorderBody {
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct FavoriteReorderBody {
    kind: String,
    ids: Vec<String>,
}

async fn reorder_favorites(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FavoriteReorderBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    if body.kind != "workspace" && body.kind != "document" {
        return Err(err(StatusCode::BAD_REQUEST, "지원하지 않는 종류입니다"));
    }
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    for (i, target_id) in body.ids.iter().enumerate() {
        db.execute(
            "UPDATE favorites SET sort_order = ?1 WHERE user_id = ?2 AND kind = ?3 AND target_id = ?4",
            params![i as i64, user.id, body.kind, target_id],
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn reorder_workspaces(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ReorderBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    for (i, id) in body.ids.iter().enumerate() {
        db.execute(
            "UPDATE workspaces SET sort_order = ?1 WHERE id = ?2 AND (owner_id = ?3 OR EXISTS(SELECT 1 FROM workspace_members WHERE workspace_id = ?2 AND user_id = ?3))",
            params![i as i64, id, user.id],
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn reorder_documents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ws_id): Path<String>,
    Json(body): Json<ReorderBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "editor")?;
    for (i, id) in body.ids.iter().enumerate() {
        db.execute(
            "UPDATE documents SET sort_order = ?1 WHERE id = ?2 AND workspace_id = ?3",
            params![i as i64, id, ws_id],
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct CreateDocBody {
    #[serde(default)]
    title: String,
    #[serde(default)]
    template: bool,
    #[serde(default)]
    data: Option<Value>,
}

async fn create_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ws_id): Path<String>,
    Json(body): Json<CreateDocBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    require_role(&db, &ws_id, &user.id, "editor")?;
    let title = if body.title.trim().is_empty() {
        if body.template { "새 프로토타입 (템플릿)".to_string() } else { "새 문서".to_string() }
    } else {
        body.title.trim().to_string()
    };
    let data = if body.template {
        example_diagram()
    } else if let Some(d) = body.data {
        d
    } else {
        empty_diagram()
    };
    let id = new_id();
    let t = now();
    db.execute(
        "INSERT INTO documents (id, workspace_id, title, data, created_by, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![id, ws_id, title, data.to_string(), user.id, t],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let doc = doc_summary(&db, &id, &user.id).ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "문서 조회 실패"))?;
    Ok(Json(json!({ "document": doc, "data": data })))
}

async fn get_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(doc_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let ws_id = document_workspace(&db, &doc_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
    let role = require_role(&db, &ws_id, &user.id, "viewer")?;
    let (title, data_str) = db
        .query_row(
            "SELECT title, data FROM documents WHERE id = ?1",
            params![doc_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let data: Value = serde_json::from_str(&data_str).unwrap_or_else(|_| empty_diagram());
    let doc = doc_summary(&db, &doc_id, &user.id).unwrap_or(json!({ "id": doc_id }));
    Ok(Json(json!({ "document": doc, "data": data, "title": title, "my_role": role })))
}

#[derive(Deserialize)]
struct SaveDocBody {
    #[serde(default)]
    title: Option<String>,
    data: Value,
}

fn broadcast_doc(state: &AppState, doc_id: &str, payload: &str, exclude_conn: Option<&str>) {
    let channels = state.channels.lock().unwrap();
    if let Some(list) = channels.get(doc_id) {
        for (conn_id, tx, ..) in list.iter() {
            if Some(conn_id.as_str()) == exclude_conn {
                continue;
            }
            let _ = tx.send(payload.to_string());
        }
    }
}

fn save_document_db(conn: &Connection, doc_id: &str, title: Option<&str>, data: &Value) -> ApiResult<()> {
    let t = now();
    match title {
        Some(title) if !title.trim().is_empty() => {
            conn.execute(
                "UPDATE documents SET title = ?1, data = ?2, updated_at = ?3 WHERE id = ?4",
                params![title, data.to_string(), t, doc_id],
            )
        }
        _ => conn.execute(
            "UPDATE documents SET data = ?1, updated_at = ?2 WHERE id = ?3",
            params![data.to_string(), t, doc_id],
        ),
    }
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(())
}

async fn save_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(doc_id): Path<String>,
    Json(body): Json<SaveDocBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let (ws_id, role) = {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        let ws_id = document_workspace(&db, &doc_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
        let role = require_role(&db, &ws_id, &user.id, "editor")?;
        save_document_db(&db, &doc_id, body.title.as_deref(), &body.data)?;
        (ws_id, role)
    };
    let _ = (ws_id, role);
    let payload = json!({
        "type": "doc", "docId": doc_id, "data": body.data,
        "title": body.title, "savedAt": now(), "fromUserId": user.id
    })
    .to_string();
    broadcast_doc(&state, &doc_id, &payload, None);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ThumbnailBody {
    #[serde(default)]
    asset_id: Option<String>,
}

async fn set_document_thumbnail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(doc_id): Path<String>,
    Json(body): Json<ThumbnailBody>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let (ws_id, asset_id) = {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        let ws_id = document_workspace(&db, &doc_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
        require_role(&db, &ws_id, &user.id, "editor")?;
        if let Some(asset_id) = &body.asset_id {
            if !asset_id.trim().is_empty() {
                let ok: bool = db
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1 AND workspace_id = ?2)",
                        params![asset_id, ws_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(false);
                if !ok {
                    return Err(err(StatusCode::NOT_FOUND, "에셋을 찾을 수 없습니다"));
                }
            }
        }
        let asset_id = body.asset_id.as_deref().filter(|s| !s.trim().is_empty()).map(|s| s.to_string());
        db.execute(
            "UPDATE documents SET thumbnail_asset_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![asset_id, now(), doc_id],
        )
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        (ws_id, asset_id)
    };
    let _ = ws_id;
    let payload = json!({
        "type": "thumbnail", "docId": doc_id, "thumbnail_asset_id": asset_id,
    })
    .to_string();
    broadcast_doc(&state, &doc_id, &payload, None);
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let doc = doc_summary(&db, &doc_id, &user.id).ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "문서 조회 실패"))?;
    Ok(Json(json!({ "document": doc })))
}

async fn delete_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(doc_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    let ws_id = document_workspace(&db, &doc_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
    require_role(&db, &ws_id, &user.id, "editor")?;
    db.execute("DELETE FROM documents WHERE id = ?1", params![doc_id])
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- 에셋 ----------------

async fn upload_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    let user = authenticate(&state, &headers)?;
    let mut workspace_id: Option<String> = None;
    let mut document_id: Option<String> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut filename = "upload".to_string();
    let mut mime = "application/octet-stream".to_string();
    while let Some(field) = multipart.next_field().await.ok().flatten() {
        match field.name() {
            Some("workspace_id") => {
                workspace_id = Some(field.text().await.unwrap_or_default());
            }
            Some("document_id") => {
                document_id = Some(field.text().await.unwrap_or_default());
            }
            Some("file") => {
                if let Some(name) = field.file_name() {
                    filename = name.to_string();
                }
                if let Some(ct) = field.content_type() {
                    mime = ct.to_string();
                }
                file_bytes = Some(field.bytes().await.map_err(|_| err(StatusCode::BAD_REQUEST, "파일 읽기 실패"))?.to_vec());
            }
            _ => {}
        }
    }
    let ws_id = workspace_id.ok_or_else(|| err(StatusCode::BAD_REQUEST, "workspace_id가 필요합니다"))?;
    let bytes = file_bytes.ok_or_else(|| err(StatusCode::BAD_REQUEST, "파일이 필요합니다"))?;
    if bytes.len() > 10 * 1024 * 1024 {
        return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "파일당 최대 10MB까지 업로드할 수 있습니다"));
    }
    {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        require_role(&db, &ws_id, &user.id, "editor")?;
    }
    let ext = PathBuf::from(&filename)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "bin".to_string());
    let id = new_id();
    let stored_name = format!("{}.{}", id, ext);
    let path = state.upload_dir.join(&stored_name);
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "파일 저장 실패"))?;
    let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    db.execute(
        "INSERT INTO assets (id, workspace_id, document_id, filename, mime, size, path, created_by, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![id, ws_id, document_id, filename, mime, bytes.len() as i64, stored_name, user.id, now()],
    )
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
    Ok(Json(json!({ "asset": { "id": id, "url": format!("/api/assets/{}", id), "mime": mime } })))
}

async fn get_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(asset_id): Path<String>,
) -> ApiResult<Response> {
    let user = authenticate(&state, &headers)?;
    let (ws_id, stored_name, mime) = {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        let row: Option<(String, String, String)> = db
            .query_row(
                "SELECT workspace_id, path, mime FROM assets WHERE id = ?1",
                params![asset_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        row.ok_or_else(|| err(StatusCode::NOT_FOUND, "에셋을 찾을 수 없습니다"))?
    };
    {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        require_role(&db, &ws_id, &user.id, "viewer")?;
    }
    let path = state.upload_dir.join(&stored_name);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| err(StatusCode::NOT_FOUND, "파일을 찾을 수 없습니다"))?;
    let mut res = Response::new(axum::body::Body::from(bytes));
    if let Ok(v) = HeaderValue::from_str(&mime) {
        res.headers_mut().insert("content-type", v);
    }
    Ok(res)
}

// ---------------- WebSocket 실시간 공동 편집 ----------------

fn register_conn(state: &AppState, doc_id: &str, conn_id: &str, tx: tokio::sync::mpsc::UnboundedSender<String>, user_id: &str, display_name: &str, username: &str) {
    let mut channels = state.channels.lock().unwrap();
    channels.entry(doc_id.to_string()).or_default().push((conn_id.to_string(), tx, user_id.to_string(), display_name.to_string(), username.to_string()));
}

fn unregister_conn(state: &AppState, doc_id: &str, conn_id: &str) -> usize {
    let mut channels = state.channels.lock().unwrap();
    if let Some(list) = channels.get_mut(doc_id) {
        list.retain(|(id, ..)| id != conn_id);
        return list.len();
    }
    0
}

fn conn_count(state: &AppState, doc_id: &str) -> usize {
    let channels = state.channels.lock().unwrap();
    channels.get(doc_id).map(|l| l.len()).unwrap_or(0)
}

fn broadcast_presence(state: &AppState, doc_id: &str) {
    let (count, users) = {
        let channels = state.channels.lock().unwrap();
        let list = channels.get(doc_id);
        let count = list.map(|l| l.len()).unwrap_or(0);
        let mut users: Vec<Value> = Vec::new();
        if let Some(list) = list {
            for (_, _, uid, dname, uname) in list.iter() {
                if let Some(existing) = users.iter_mut().find(|u| u.get("id").and_then(|v| v.as_str()) == Some(uid.as_str())) {
                    // 같은 사용자의 동시 접속(다중 창/기기)은 개수로 표시한다
                    let cur = existing.get("connections").and_then(|v| v.as_i64()).unwrap_or(1);
                    existing["connections"] = json!(cur + 1);
                } else {
                    users.push(json!({ "id": uid, "display_name": dname, "username": uname, "connections": 1 }));
                }
            }
        }
        (count, users)
    };
    let payload = json!({ "type": "presence", "docId": doc_id, "count": count, "users": users }).to_string();
    broadcast_doc(state, doc_id, &payload, None);
}

async fn handle_socket(socket: WebSocket, state: AppState, doc_id: String, _role: String, user_id: String, display_name: String, username: String) {
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let conn_id = new_id();
    register_conn(&state, &doc_id, &conn_id, tx.clone(), &user_id, &display_name, &username);

    // 초기 동기화 + presence
    {
        let db = state.db.lock().unwrap();
        if let Ok(data_str) = db.query_row("SELECT data FROM documents WHERE id = ?1", params![doc_id], |r| r.get::<_, String>(0)) {
            let data: Value = serde_json::from_str(&data_str).unwrap_or_else(|_| empty_diagram());
            let _ = tx.send(json!({ "type": "sync", "docId": doc_id, "data": data }).to_string());
        }
    }
    broadcast_presence(&state, &doc_id);

    let forward_state = state.clone();
    let forward_doc = doc_id.clone();
    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sender.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
        let _ = forward_state;
        let _ = forward_doc;
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(text) => {
                let text = text.to_string();
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    if v.get("type").and_then(|t| t.as_str()) == Some("save") {
                        if let Some(data) = v.get("data") {
                            let title = v.get("title").and_then(|t| t.as_str()).map(|s| s.to_string());
                            if let Ok(db) = state.db.lock() {
                                let _ = save_document_db(&db, &doc_id, title.as_deref(), data);
                            }
                            let payload = json!({
                                "type": "doc", "docId": doc_id, "data": data,
                                "title": title, "savedAt": now(), "fromUserId": user_id
                            })
                            .to_string();
                            broadcast_doc(&state, &doc_id, &payload, Some(&conn_id));
                        }
                    } else if v.get("type").and_then(|t| t.as_str()) == Some("ping") {
                        let _ = tx.send(json!({ "type": "pong" }).to_string());
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    unregister_conn(&state, &doc_id, &conn_id);
    broadcast_presence(&state, &doc_id);
}

async fn doc_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(doc_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let mut headers = headers;
    if let Some(t) = q.get("token") {
        if let Ok(v) = HeaderValue::from_str(&format!("Bearer {}", t)) {
            headers.insert("authorization", v);
        }
    }
    let user = authenticate(&state, &headers)?;
    let (role, _ws_id) = {
        let db = state.db.lock().map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "DB 오류"))?;
        let ws_id = document_workspace(&db, &doc_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "문서를 찾을 수 없습니다"))?;
        let role = require_role(&db, &ws_id, &user.id, "viewer")?;
        (role, ws_id)
    };
    let doc_clone = doc_id.clone();
    let state_clone = state.clone();
    let user_id = user.id.clone();
    let user_display_name = user.display_name.clone();
    let user_username = user.username.clone();
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state_clone, doc_clone, role, user_id, user_display_name, user_username)))
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "service": "sanda-proto" }))
}

#[tokio::main]
async fn main() {
    let data_dir = PathBuf::from("data");
    let upload_dir = data_dir.join("uploads");
    let _ = tokio::fs::create_dir_all(&upload_dir).await;
    let _ = tokio::fs::create_dir_all(&data_dir).await;

    let conn = Connection::open(data_dir.join("app.db")).expect("SQLite 열기 실패");
    conn.execute_batch("PRAGMA foreign_keys = ON;").ok();
    init_db(&conn).expect("스키마 초기화 실패");
    seed_test_users(&conn);
    println!("테스트 계정 시드 완료: user1 ~ user10 / 비밀번호 1234");

    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        channels: Arc::new(Mutex::new(HashMap::new())),
        upload_dir,
    };

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route("/api/users", get(search_users))
        .route("/api/workspaces", get(list_workspaces).post(create_workspace))
        .route("/api/workspaces/{id}", axum::routing::patch(update_workspace).delete(delete_workspace))
        .route("/api/workspaces/{id}/members", get(list_members).post(add_member))
        .route("/api/workspaces/{id}/members/{user_id}", axum::routing::delete(remove_member))
        .route("/api/workspaces/reorder", post(reorder_workspaces))
        .route("/api/favorites", post(toggle_favorite))
        .route("/api/favorites/reorder", post(reorder_favorites))
        .route("/api/workspaces/{id}/documents", get(list_documents).post(create_document))
        .route("/api/workspaces/{id}/documents/reorder", post(reorder_documents))
        .route("/api/documents/{id}", get(get_document).put(save_document).delete(delete_document))
        .route("/api/documents/{id}/thumbnail", axum::routing::patch(set_document_thumbnail))
        .route("/api/documents/{id}/ws", get(doc_ws))
        .route("/api/assets", post(upload_asset))
        .route("/api/assets/{id}", get(get_asset))
        .layer(RequestBodyLimitLayer::new(12 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let app = {
        let dist = PathBuf::from("frontend/dist");
        if dist.join("index.html").exists() {
            app.fallback_service(ServeDir::new(dist.clone()).fallback(ServeFile::new(dist.join("index.html"))))
        } else {
            app
        }
    };

    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
    let addr = format!("0.0.0.0:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("바인드 실패");
    println!("Sanda Proto 서버 실행 중: http://localhost:{}", port);
    axum::serve(listener, app).await.expect("서버 종료");
}
