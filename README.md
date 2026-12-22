# Sanda Proto

draw.io처럼 노드를 연결해 그리고, 아이콘 애니메이션으로 흐름을 보여주는 프로토타이핑 웹입니다.

> Rust로 처음부터 새로 만든 버전은 [sanda-rs](sanda-rs) 폴더에 있습니다. 여러 절차를 함께 보여 주고, 동시에 고칠 수 있습니다.

- 요구사항: `REQUIREMENTS.md`
- 기획: `PLANNING.md`
- 테스트 체크리스트: `TESTING.md`
- 작업 이력: `WORKLOG.md`
- 초기 HTML 목업: `mockup/index.html`

## 스크린샷

시드 계정 `user1`의 예제 작업공간 "프로토타입 실험실"로 찍은 화면입니다.

**편집기**

<img src="docs/screenshots/editor.png" alt="로그인·주문 흐름 예제 템플릿을 연 편집기: 노드, 그룹, 연결선 라벨, 속성 패널" width="900">

**모든 기능을 담은 테스트 문서**

<img src="docs/screenshots/editor-all-features.png" alt="기본 노드, 연결 방향, 그룹과 겹침, 애니메이션 예제를 한 캔버스에 둔 종합 테스트 문서" width="900">

**문서 목록**

<img src="docs/screenshots/documents.png" alt="프로토타입 실험실 작업공간의 문서 목록" width="900">


## 실행 방법

필요 도구: Rust(cargo), Node.js(npm)

### 빌드 산출물로 실행 (권장)

```powershell
npm --prefix frontend install
npm --prefix frontend run build
$env:PORT = "18080"   # 8080이 비어 있으면 생략 가능 (기본값 8080)
cargo run --manifest-path backend/Cargo.toml
```

브라우저에서 `http://localhost:18080` 을 엽니다. (포트를 바꿨으면 해당 포트)

### 개발 모드

터미널 1 (백엔드, Vite 프록시가 18080을 바라봅니다):

```powershell
$env:PORT = "18080"
cargo run --manifest-path backend/Cargo.toml
```

터미널 2 (프론트엔드):

```powershell
npm --prefix frontend run dev
```

브라우저에서 `http://localhost:5173` 을 엽니다.

## 테스트 계정

서버 시작 시 자동으로 생성됩니다.

| 아이디 | 비밀번호 |
|---|---|
| `user1` ~ `user10` | `1234` |

- `user1`: 예제 워크스페이스 "프로토타입 실험실"과 예제 템플릿 문서를 보유
- `user2`: 위 워크스페이스의 편집 멤버로 공유 시드됨 (공유/실시간 공동 편집 테스트용)

## 프로젝트 구조

```text
backend/    Rust + Axum API 서버 (SQLite, WebSocket 실시간 저장/브로드캐스트)
frontend/   React + TypeScript 클라이언트 (로그인, 워크스페이스, 에디터, 프리뷰)
mockup/     초기 HTML 목업
data/       실행 시 생성되는 SQLite DB와 업로드 파일 (Git 제외)
```
