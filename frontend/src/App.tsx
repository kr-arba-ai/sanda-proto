import { useCallback, useEffect, useRef, useState } from 'react';
import { api, getToken } from './api';
import Editor from './Editor';
import type { DiagramData, DocSummary, MemberEntry, User, Workspace } from './types';
import { emptyDiagram } from './types';

type Screen = 'auth' | 'workspaces' | 'documents' | 'editor';

export default function App() {
  const [user, setUser] = useState<User | null>(null);
  const [checking, setChecking] = useState(true);
  const [screen, setScreen] = useState<Screen>('auth');
  const [currentWs, setCurrentWs] = useState<Workspace | null>(null);
  const [currentDocId, setCurrentDocId] = useState<string | null>(null);
  const routeSeqRef = useRef(0);

  function parseRoute(): { name: 'workspaces' | 'documents' | 'editor'; wsId?: string; docId?: string } {
    const h = window.location.hash || '#/';
    const m = h.match(/^#\/workspace\/([^/]+)(?:\/doc\/([^/]+))?/);
    if (m) {
      return m[2] ? { name: 'editor', wsId: m[1], docId: m[2] } : { name: 'documents', wsId: m[1] };
    }
    return { name: 'workspaces' };
  }

  function setHash(h: string) {
    if (window.location.hash !== h) window.location.hash = h;
  }

  const resolveRoute = async () => {
    const seq = ++routeSeqRef.current;
    const route = parseRoute();
    if (route.name === 'workspaces') {
      setCurrentWs(null);
      setCurrentDocId(null);
      setScreen('workspaces');
      return;
    }
    try {
      const list = await api.listWorkspaces();
      if (seq !== routeSeqRef.current) return;
      const ws = list.find((w) => w.id === route.wsId);
      if (!ws) {
        setCurrentWs(null);
        setCurrentDocId(null);
        setScreen('workspaces');
        window.history.replaceState(null, '', '#/workspaces');
        return;
      }
      setCurrentWs(ws);
      if (route.name === 'documents') {
        setCurrentDocId(null);
        setScreen('documents');
        return;
      }
      const docs = await api.listDocuments(ws.id);
      if (seq !== routeSeqRef.current) return;
      if (route.docId && docs.some((d) => d.id === route.docId)) {
        setCurrentDocId(route.docId);
        setScreen('editor');
      } else {
        setCurrentDocId(null);
        setScreen('documents');
        window.history.replaceState(null, '', `#/workspace/${ws.id}`);
      }
    } catch {
      if (seq === routeSeqRef.current) setScreen('workspaces');
    }
  };

  const goWorkspaces = () => {
    setCurrentWs(null);
    setCurrentDocId(null);
    setScreen('workspaces');
    setHash('#/workspaces');
  };
  const goDocuments = (ws: Workspace) => {
    setCurrentWs(ws);
    setCurrentDocId(null);
    setScreen('documents');
    setHash(`#/workspace/${ws.id}`);
  };
  const goEditor = (ws: Workspace, docId: string) => {
    setCurrentWs(ws);
    setCurrentDocId(docId);
    setScreen('editor');
    setHash(`#/workspace/${ws.id}/doc/${docId}`);
  };

  useEffect(() => {
    (async () => {
      if (!getToken()) {
        setChecking(false);
        return;
      }
      const me = await api.me();
      if (me) {
        setUser(me);
        await resolveRoute();
      }
      setChecking(false);
    })();
  }, []);

  useEffect(() => {
    if (!user) return;
    const onHash = () => {
      void resolveRoute();
    };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [user]);

  const logout = async () => {
    await api.logout();
    window.history.replaceState(null, '', '#/');
    setUser(null);
    setScreen('auth');
    setCurrentWs(null);
    setCurrentDocId(null);
  };

  if (checking) return <div className="loading-screen">로딩 중…</div>;

  if (!user || screen === 'auth') {
    return (
      <AuthPage
        onAuthed={(u) => {
          setUser(u);
          setScreen('workspaces');
          setHash('#/workspaces');
        }}
      />
    );
  }

  if (screen === 'editor' && currentWs && currentDocId) {
    return (
      <Editor
        key={currentDocId}
        currentUser={user}
        workspace={currentWs}
        docId={currentDocId}
        onBack={() => {
          if (currentWs) goDocuments(currentWs);
        }}
      />
    );
  }

  if (screen === 'documents' && currentWs) {
    return (
      <DocumentsPage
        user={user}
        workspace={currentWs}
        onBack={goWorkspaces}
        onOpenDoc={(docId) => {
          if (currentWs) goEditor(currentWs, docId);
        }}
        onLogout={logout}
        onWorkspaceChanged={setCurrentWs}
      />
    );
  }

  return (
    <WorkspacesPage
      user={user}
      onEnter={goDocuments}
      onLogout={logout}
    />
  );
}

function TopBar({ user, onLogout, left }: { user: User; onLogout: () => void; left?: React.ReactNode }) {
  return (
    <header className="topbar">
      {left}
      <div className="logo">
        <span className="logo-mark">S</span> Sanda Proto
      </div>
      <div className="spacer" />
      <div className="user-chip">
        <span>
          {user.display_name} ({user.username})
        </span>
        <span className="avatar">{user.display_name.slice(0, 1).toUpperCase()}</span>
      </div>
      <button type="button" className="btn ghost sm" onClick={onLogout}>
        로그아웃
      </button>
    </header>
  );
}

/* ---------------- 로그인 / 회원가입 ---------------- */

function AuthPage({ onAuthed }: { onAuthed: (u: User) => void }) {
  const [tab, setTab] = useState<'login' | 'signup'>('login');
  const [loginId, setLoginId] = useState('');
  const [password, setPassword] = useState('');
  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [signupPassword, setSignupPassword] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const doLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setBusy(true);
    try {
      const u = await api.login(loginId.trim(), password);
      onAuthed(u);
    } catch (err) {
      setError(err instanceof Error ? err.message : '로그인 실패');
    } finally {
      setBusy(false);
    }
  };

  const doSignup = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setBusy(true);
    try {
      const u = await api.register(username.trim(), signupPassword, displayName.trim());
      onAuthed(u);
    } catch (err) {
      setError(err instanceof Error ? err.message : '회원가입 실패');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="auth">
      <div className="auth-brand">
        <div className="orb orb1" />
        <div className="orb orb2" />
        <div className="orb orb3" />
        <div className="bg-dots" />
        <div className="logo">
          <span className="logo-mark">S</span> Sanda Proto
        </div>
        <h1>
          노드를 연결하고,
          <br />
          흐름을 <span className="grad-text">애니메이션</span>으로
          <br />
          보여주는 프로토타이핑 툴
        </h1>
        <p>화면과 객체를 노드로 배치하고 연결한 뒤, 아이콘이 경로를 따라 움직이는 시각화 애니메이션까지 한 문서에서 만들고 실행할 수 있습니다.</p>
        <div className="auth-feats">
          <ul>
            <li><span className="feat-ic">⬡</span> N:M 노드 연결과 그룹화</li>
            <li><span className="feat-ic">▶</span> 연결선과 다른 커스텀 애니메이션 경로 · 단계별 진행</li>
            <li><span className="feat-ic">▣</span> 이미지·SVG 붙여넣기와 PNG/JPG/SVG/PDF 내보내기</li>
          </ul>
        </div>
        <div className="auth-visual">
          <svg viewBox="0 0 470 196" width="100%" aria-hidden="true">
            <defs>
              <marker id="bh" markerWidth="10" markerHeight="10" refX="8" refY="5" orient="auto"><path d="M1,1 L9,5 L1,9 Z" fill="#a5b4fc" /></marker>
              <marker id="bhRev" markerWidth="10" markerHeight="10" refX="8" refY="5" orient="auto-start-reverse"><path d="M1,1 L9,5 L1,9 Z" fill="#a5b4fc" /></marker>
              <marker id="bhT" markerWidth="10" markerHeight="10" refX="8" refY="5" orient="auto"><path d="M1,1 L9,5 L1,9 Z" fill="#5eead4" /></marker>
              <linearGradient id="brandNode" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0" stopColor="#ffffff" stopOpacity=".22" />
                <stop offset="1" stopColor="#ffffff" stopOpacity=".08" />
              </linearGradient>
              <linearGradient id="gradMainIndigo" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0" stopColor="#818cf8" />
                <stop offset="0.55" stopColor="#6366f1" />
                <stop offset="1" stopColor="#8b5cf6" />
              </linearGradient>
              <linearGradient id="gradMainTeal" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0" stopColor="#2dd4bf" />
                <stop offset="1" stopColor="#0d9488" />
              </linearGradient>
              <filter id="mainShadow" x="-40%" y="-40%" width="180%" height="180%">
                <feDropShadow dx="0" dy="5" stdDeviation="6" floodColor="#1e1b4b" floodOpacity="0.35" />
              </filter>
              <path id="mainFlowPath" d="M90,107 C104,107 106,76 118,76 L250,76 C296,76 308,104 334,104" fill="none" stroke="none" />
            </defs>

            {/* 그룹 상자 */}
            <rect x="104" y="10" width="160" height="178" rx="18" fill="rgba(255,255,255,.06)" stroke="#818cf8" strokeWidth="1.6" strokeDasharray="7 5" />

            {/* 연결선: 시작 → 로그인 → 성공 (움직이는 신호 경로) */}
            <path d="M90,107 C104,107 106,76 118,76" stroke="url(#gradMainTeal)" strokeWidth="2.5" strokeDasharray="5 4" fill="none" markerEnd="url(#bhT)" />
            <path d="M250,76 C296,76 308,104 334,104" stroke="url(#gradMainTeal)" strokeWidth="2.5" strokeDasharray="5 4" fill="none" markerEnd="url(#bhT)" />
            {/* 로그인 ↔ 회원가입 양방향 */}
            <path d="M184,104 L184,124" stroke="#a5b4fc" strokeWidth="2.5" markerStart="url(#bhRev)" markerEnd="url(#bh)" />
            {/* 회원가입 → 성공 */}
            <path d="M250,152 C292,152 306,120 334,112" stroke="#a5b4fc" strokeWidth="2" strokeDasharray="5 4" fill="none" markerEnd="url(#bh)" />

            <g className="float-a" filter="url(#mainShadow)">
              <rect x="6" y="88" width="84" height="38" rx="19" fill="#141b2d" stroke="rgba(255,255,255,.35)" />
              <circle cx="24" cy="107" r="4" fill="#2dd4bf" />
              <text x="58" y="112" textAnchor="middle" fill="#fff" fontSize="14" fontWeight="800">시작</text>
            </g>

            <g className="float-b" filter="url(#mainShadow)">
              <rect x="135" y="18" width="98" height="22" rx="11" fill="#eef2ff" />
              <text x="184" y="33" textAnchor="middle" fill="#4338ca" fontSize="11.5" fontWeight="800">그룹 · 인증 흐름</text>
              <rect x="118" y="48" width="132" height="56" rx="13" fill="url(#brandNode)" stroke="#c7d2fe" />
              <rect x="130" y="62" width="28" height="28" rx="9" fill="url(#gradMainIndigo)" />
              <text x="144" y="81" textAnchor="middle" fill="#fff" fontSize="13" fontWeight="900">▣</text>
              <text x="166" y="70" fill="#fff" fontSize="13.5" fontWeight="800">로그인 화면</text>
              <text x="166" y="90" fill="#c7d2fe" fontSize="10">아이디 · 비밀번호</text>
            </g>

            <g className="float-c" filter="url(#mainShadow)">
              <rect x="118" y="124" width="132" height="56" rx="13" fill="url(#brandNode)" stroke="#c7d2fe" />
              <rect x="130" y="138" width="28" height="28" rx="9" fill="url(#gradMainTeal)" />
              <text x="144" y="157" textAnchor="middle" fill="#fff" fontSize="14" fontWeight="900">★</text>
              <text x="166" y="146" fill="#fff" fontSize="13.5" fontWeight="800">회원가입</text>
              <text x="166" y="166" fill="#c7d2fe" fontSize="10">신규 사용자</text>
            </g>

            <g className="float-b" filter="url(#mainShadow)">
              <rect x="334" y="76" width="128" height="56" rx="13" fill="url(#gradMainIndigo)" />
              <circle cx="356" cy="104" r="11" fill="rgba(255,255,255,.25)" />
              <path d="M350,104 L355,109 L363,99" fill="none" stroke="#fff" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" />
              <text x="374" y="100" fill="#fff" fontSize="14" fontWeight="800">성공 페이지</text>
              <text x="374" y="120" fill="#e0e7ff" fontSize="10.5">로그인 완료</text>
            </g>

            {/* 신호 아이콘: 시작 → 로그인 → 성공 경로를 따라 이동 */}
            <g>
              <circle r="10" fill="none" stroke="#2dd4bf" strokeWidth="2" opacity="0.7">
                <animate attributeName="r" values="10;20" dur="1.6s" repeatCount="indefinite" />
                <animate attributeName="opacity" values="0.7;0" dur="1.6s" repeatCount="indefinite" />
              </circle>
              <circle r="7" fill="url(#gradMainTeal)" stroke="#fff" strokeWidth="2.5" />
              <animateMotion dur="3.6s" repeatCount="indefinite">
                <mpath href="#mainFlowPath" />
              </animateMotion>
            </g>
          </svg>
        </div>
      </div>

      <div className="auth-side">
        <div className="auth-card">
          <div className="auth-tabs">
            <button type="button" className={tab === 'login' ? 'on' : ''} onClick={() => { setTab('login'); setError(''); }}>로그인</button>
            <button type="button" className={tab === 'signup' ? 'on' : ''} onClick={() => { setTab('signup'); setError(''); }}>회원가입</button>
          </div>

          {error && <div className="error-box">{error}</div>}

          {tab === 'login' ? (
            <form onSubmit={doLogin}>
              <h2>다시 오신 것을 환영합니다</h2>
              <p className="sub">계정으로 로그인하면 내 워크스페이스와 문서에 접근할 수 있습니다.</p>
              <div className="field">
                <label htmlFor="loginId">아이디 또는 이메일</label>
                <input id="loginId" value={loginId} onChange={(e) => setLoginId(e.target.value)} />
              </div>
              <div className="field">
                <label htmlFor="password">비밀번호</label>
                <input id="password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} />
              </div>
              <div className="auth-row">
                <label><input type="checkbox" defaultChecked /> 로그인 상태 유지</label>
                <span className="muted">비밀번호 찾기 (준비 중)</span>
              </div>
              <button type="submit" className="btn primary" disabled={busy}>
                {busy ? '로그인 중…' : '로그인하고 워크스페이스 열기'}
              </button>
            </form>
          ) : (
            <form onSubmit={doSignup}>
              <h2>새 계정 만들기</h2>
              <p className="sub">가입하면 첫 워크스페이스를 바로 만들어 드립니다.</p>
              <div className="field">
                <label htmlFor="suUsername">아이디</label>
                <input id="suUsername" value={username} onChange={(e) => setUsername(e.target.value)} placeholder="myname" />
              </div>
              <div className="field">
                <label htmlFor="suDisplay">표시 이름</label>
                <input id="suDisplay" value={displayName} onChange={(e) => setDisplayName(e.target.value)} placeholder="홍길동" />
              </div>
              <div className="field">
                <label htmlFor="suPassword">비밀번호</label>
                <input id="suPassword" type="password" value={signupPassword} onChange={(e) => setSignupPassword(e.target.value)} placeholder="4자 이상" />
              </div>
              <button type="submit" className="btn primary" disabled={busy}>
                {busy ? '가입 중…' : '가입하고 시작하기'}
              </button>
            </form>
          )}

          <div className="divider">SNS 로그인</div>
          <div className="sns-row">
            <button type="button" className="sns-btn" disabled>Google<span className="soon">OAuth 예정</span></button>
            <button type="button" className="sns-btn" disabled>Kakao<span className="soon">OAuth 예정</span></button>
            <button type="button" className="sns-btn" disabled>Naver<span className="soon">OAuth 예정</span></button>
          </div>
        </div>
      </div>
    </div>
  );
}

/* ---------------- 워크스페이스 ---------------- */

function WorkspacesPage({ user, onEnter, onLogout }: { user: User; onEnter: (ws: Workspace) => void; onLogout: () => void }) {
  const [list, setList] = useState<Workspace[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [createOpen, setCreateOpen] = useState(false);
  const [shareWs, setShareWs] = useState<Workspace | null>(null);

  const load = async () => {
    setLoading(true);
    try {
      setList(await api.listWorkspaces());
      setError('');
    } catch (e) {
      setError(e instanceof Error ? e.message : '워크스페이스 로드 실패');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => { void load(); }, []);

  const favs = list
    .filter((w) => w.is_favorite)
    .sort((a, b) => (a.fav_sort_order ?? 0) - (b.fav_sort_order ?? 0));
  const others = list.filter((w) => !w.is_favorite);

  const toggleFav = async (ws: Workspace) => {
    try {
      await api.toggleFavorite('workspace', ws.id);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : '즐겨찾기 변경 실패');
    }
  };

  const [dragWsId, setDragWsId] = useState<string | null>(null);
  const [dragWsFav, setDragWsFav] = useState<boolean | null>(null);
  const [dragOverWsId, setDragOverWsId] = useState<string | null>(null);

  const applyWsOrder = (ids: string[], isFavSection: boolean) => {
    setList((prev) => {
      const byId = new Map(prev.map((w) => [w.id, w]));
      const section = ids.map((id) => byId.get(id)).filter((w): w is Workspace => Boolean(w));
      const rest = prev.filter((w) => (isFavSection ? !w.is_favorite : w.is_favorite));
      const ordered = isFavSection ? section.map((w, i) => ({ ...w, fav_sort_order: i })) : section;
      return isFavSection ? [...ordered, ...rest] : [...rest, ...ordered];
    });
  };

  const persistWsOrder = async (ids: string[], isFavSection: boolean) => {
    try {
      if (isFavSection) await api.reorderFavorites('workspace', ids);
      else await api.reorderWorkspaces(ids);
    } catch (e) {
      setError(e instanceof Error ? e.message : '순서 변경 실패');
      void load();
    }
  };

  const moveWs = (arr: Workspace[], idx: number, dir: -1 | 1, isFavSection: boolean) => {
    const j = idx + dir;
    if (j < 0 || j >= arr.length) return;
    const ids = arr.map((w) => w.id);
    [ids[idx], ids[j]] = [ids[j], ids[idx]];
    applyWsOrder(ids, isFavSection);
    void persistWsOrder(ids, isFavSection);
  };

  const reorderWsByDrag = (arr: Workspace[], fromId: string, toId: string, isFavSection: boolean) => {
    const ids = arr.map((w) => w.id).filter((id) => id !== fromId);
    const targetIdx = ids.indexOf(toId);
    if (targetIdx < 0) return;
    ids.splice(targetIdx, 0, fromId);
    applyWsOrder(ids, isFavSection);
    void persistWsOrder(ids, isFavSection);
  };

  const renderWsCard = (ws: Workspace, arr: Workspace[], idx: number, isFavSection: boolean) => (
    <article
      className={`ws-card${dragWsId === ws.id ? ' dragging' : ''}${dragOverWsId === ws.id && dragWsId !== ws.id ? ' drag-over' : ''}`}
      key={ws.id}
      onDragOver={(e) => {
        if (dragWsId && dragWsId !== ws.id && dragWsFav === isFavSection) {
          e.preventDefault();
          setDragOverWsId(ws.id);
        }
      }}
      onDragLeave={() => { if (dragOverWsId === ws.id) setDragOverWsId(null); }}
      onDrop={(e) => {
        e.preventDefault();
        if (dragWsId && dragWsId !== ws.id && dragWsFav === isFavSection) {
          reorderWsByDrag(arr, dragWsId, ws.id, isFavSection);
        }
        setDragWsId(null);
        setDragWsFav(null);
        setDragOverWsId(null);
      }}
    >
      <div className={`ws-icon ${idx % 3 === 1 ? 'teal' : idx % 3 === 2 ? 'amber' : ''}`}>{ws.my_role === 'owner' ? '▣' : '⬡'}</div>
      <h3>
        <span
          className="drag-grip"
          draggable
          title="드래그하여 순서 변경"
          aria-label="드래그하여 순서 변경"
          onDragStart={(e) => {
            e.dataTransfer.effectAllowed = 'move';
            try { e.dataTransfer.setData('text/plain', ws.id); } catch { /* noop */ }
            setDragWsId(ws.id);
            setDragWsFav(isFavSection);
          }}
          onDragEnd={() => { setDragWsId(null); setDragWsFav(null); setDragOverWsId(null); }}
        >
          ⠿
        </span>
        {ws.name}
        <span className={`role-badge ${ws.my_role === 'viewer' ? 'viewer' : ''}`}>
          {ws.my_role === 'owner' ? '소유자' : ws.my_role === 'editor' ? '편집자' : '뷰어'}
        </span>
      </h3>
      <p>{ws.description || '설명이 없습니다.'}</p>
      <div className="ws-meta">
        <span>문서 {ws.document_count}개 · 멤버 {ws.member_count}명</span>
        <span>수정: {new Date(ws.updated_at).toLocaleDateString('ko-KR')}</span>
      </div>
      <div className="ws-actions">
        <button
          type="button"
          className={`btn ghost fav-toggle ${ws.is_favorite ? 'on' : ''}`}
          title={ws.is_favorite ? '즐겨찾기 해제' : '즐겨찾기 추가'}
          aria-label="즐겨찾기 토글"
          onClick={() => void toggleFav(ws)}
        >
          {ws.is_favorite ? '★' : '☆'}
        </button>
        <button type="button" className="btn ghost" title="왼쪽으로 이동" aria-label="왼쪽으로 이동" disabled={idx === 0} onClick={() => moveWs(arr, idx, -1, isFavSection)}>←</button>
        <button type="button" className="btn ghost" title="오른쪽으로 이동" aria-label="오른쪽으로 이동" disabled={idx === arr.length - 1} onClick={() => moveWs(arr, idx, 1, isFavSection)}>→</button>
        <button type="button" className="btn primary" onClick={() => onEnter(ws)}>진입</button>
        {ws.my_role === 'owner' && (
          <button type="button" className="btn ghost" onClick={() => setShareWs(ws)}>공유</button>
        )}
        {ws.my_role === 'owner' && (
          <button
            type="button"
            className="btn ghost"
            onClick={async () => {
              if (!window.confirm(`'${ws.name}' 워크스페이스를 삭제할까요? 문서도 함께 삭제됩니다.`)) return;
              await api.deleteWorkspace(ws.id);
              void load();
            }}
          >
            삭제
          </button>
        )}
      </div>
    </article>
  );

  return (
    <div>
      <TopBar user={user} onLogout={onLogout} />
      <main className="container">
        <div className="page-head">
          <h1>내 워크스페이스</h1>
          <p>작업공간은 워크스페이스 단위로 나뉩니다. 공유받은 워크스페이스는 역할과 함께 표시됩니다.</p>
        </div>
        {error && <div className="error-box" style={{ marginTop: 18 }}>{error}</div>}
        {loading ? (
          <p className="muted" style={{ marginTop: 28 }}>워크스페이스를 불러오는 중…</p>
        ) : (
          <>
            {favs.length > 0 && (
              <>
                <h2 className="list-section-title">★ 즐겨찾기</h2>
                <div className="ws-grid">{favs.map((ws, i) => renderWsCard(ws, favs, i, true))}</div>
              </>
            )}
            {favs.length > 0 && <h2 className="list-section-title">모든 워크스페이스</h2>}
            <div className="ws-grid">
              {others.map((ws, i) => renderWsCard(ws, others, i, false))}
              <div className="ws-create" onClick={() => setCreateOpen(true)}>
                <div>
                  <div className="plus">+</div>
                  <h3>새 워크스페이스 만들기</h3>
                  <p>이름을 입력해 새 작업공간을 만들고<br />문서를 분리해 관리할 수 있습니다.</p>
                </div>
              </div>
            </div>
          </>
        )}
      </main>

      {createOpen && (
        <CreateWorkspaceModal
          onClose={() => setCreateOpen(false)}
          onCreated={async (ws) => {
            setCreateOpen(false);
            await load();
            onEnter(ws);
          }}
        />
      )}
      {shareWs && <ShareModal workspace={shareWs} currentUser={user} onClose={() => setShareWs(null)} />}
    </div>
  );
}

function CreateWorkspaceModal({ onClose, onCreated }: { onClose: () => void; onCreated: (ws: Workspace) => void }) {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [error, setError] = useState('');
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      const ws = await api.createWorkspace(name.trim(), description.trim());
      onCreated(ws);
    } catch (err) {
      setError(err instanceof Error ? err.message : '생성 실패');
    }
  };
  return (
    <div className="modal-backdrop" onClick={onClose}>
      <form className="modal" onClick={(e) => e.stopPropagation()} onSubmit={submit}>
        <h2>새 워크스페이스</h2>
        <p className="sub">워크스페이스는 문서와 멤버를 묶는 작업공간입니다. 만든 뒤에는 유저를 검색해 멤버를 등록할 수 있습니다.</p>
        {error && <div className="error-box">{error}</div>}
        <div className="field">
          <label>워크스페이스 이름</label>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="예: 제품 기획" autoFocus />
        </div>
        <div className="field">
          <label>설명 (선택)</label>
          <input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="이 작업공간의 목적" />
        </div>
        <div className="modal-actions">
          <button type="button" className="btn ghost" onClick={onClose}>취소</button>
          <button type="submit" className="btn primary" disabled={!name.trim()}>만들고 진입</button>
        </div>
      </form>
    </div>
  );
}

/* ---------------- 공유 / 멤버 ---------------- */

function ShareModal({ workspace, currentUser, onClose }: { workspace: Workspace; currentUser: User; onClose: () => void }) {
  const [members, setMembers] = useState<MemberEntry[]>([]);
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<User[]>([]);
  const [roles, setRoles] = useState<Record<string, string>>({});
  const [error, setError] = useState('');
  const isOwner = workspace.my_role === 'owner';

  const load = async () => {
    try {
      setMembers(await api.listMembers(workspace.id));
    } catch (e) {
      setError(e instanceof Error ? e.message : '멤버 로드 실패');
    }
  };
  useEffect(() => { void load(); }, [workspace.id]);

  const search = async () => {
    setError('');
    try {
      setResults(await api.searchUsers(query.trim()));
    } catch (e) {
      setError(e instanceof Error ? e.message : '검색 실패');
    }
  };

  const add = async (u: User) => {
    try {
      await api.addMember(workspace.id, u.id, roles[u.id] || 'editor');
      setResults((prev) => prev.filter((x) => x.id !== u.id));
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : '멤버 등록 실패');
    }
  };

  const changeRole = async (userId: string, role: string) => {
    try {
      await api.addMember(workspace.id, userId, role);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : '역할 변경 실패');
    }
  };

  const remove = async (m: MemberEntry) => {
    if (!window.confirm(`${m.user.display_name}님을 워크스페이스에서 제거할까요?`)) return;
    try {
      await api.removeMember(workspace.id, m.user.id);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : '멤버 제거 실패');
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>워크스페이스 공유</h2>
        <p className="sub">
          <b>{workspace.name}</b> — 유저를 아이디/이름으로 검색해 편집자 또는 뷰어로 등록할 수 있습니다.
          편집 멤버는 실시간으로 함께 편집할 수 있습니다.
        </p>
        {error && <div className="error-box">{error}</div>}

        <div className="search-row">
          <input
            className="plain-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') void search(); }}
            placeholder="유저 검색 (예: user3, 테스트 사용자)"
          />
          <button type="button" className="btn primary" onClick={() => void search()}>검색</button>
        </div>
        {results.map((u) => (
          <div className="user-result" key={u.id}>
            <span className="avatar">{u.display_name.slice(0, 1).toUpperCase()}</span>
            <div className="meta">
              <b>{u.display_name}</b>
              <span>{u.username} · {u.email}</span>
            </div>
            <select
              className="mini-select"
              value={roles[u.id] || 'editor'}
              onChange={(e) => setRoles((prev) => ({ ...prev, [u.id]: e.target.value }))}
              disabled={!isOwner}
            >
              <option value="editor">편집자</option>
              <option value="viewer">뷰어</option>
            </select>
            <button type="button" className="btn primary sm" onClick={() => void add(u)} disabled={!isOwner}>등록</button>
          </div>
        ))}

        <h4 style={{ margin: '20px 0 10px' }}>멤버 ({members.length})</h4>
        {members.map((m) => (
          <div className="member-row" key={m.user.id + m.role}>
            <span className="avatar">{m.user.display_name.slice(0, 1).toUpperCase()}</span>
            <div className="meta">
              <b>
                {m.user.display_name}
                {m.user.id === currentUser.id ? ' (나)' : ''}
              </b>
              <span>{m.user.username} · {m.user.email}</span>
            </div>
            {m.role === 'owner' ? (
              <span className="role-badge">소유자</span>
            ) : isOwner ? (
              <>
                <select
                  className="mini-select"
                  value={m.role}
                  onChange={(e) => void changeRole(m.user.id, e.target.value)}
                >
                  <option value="editor">편집자</option>
                  <option value="viewer">뷰어</option>
                </select>
                <button type="button" className="btn danger sm" onClick={() => void remove(m)}>제거</button>
              </>
            ) : (
              <span className="role-badge">{m.role === 'editor' ? '편집자' : '뷰어'}</span>
            )}
          </div>
        ))}

        <div className="modal-actions">
          <button type="button" className="btn ghost" onClick={onClose}>닫기</button>
        </div>
      </div>
    </div>
  );
}

function parseDiagramJsonText(raw: string): { title: string; data: DiagramData } | null {
  const text = raw.trim();
  if (!text) return null;
  const titleLine = text.match(/^제목:\s*(.+)$/m)?.[1]?.trim();
  const start = text.indexOf('{');
  const end = text.lastIndexOf('}');
  if (start < 0 || end <= start) return null;
  let parsed: any;
  try {
    parsed = JSON.parse(text.slice(start, end + 1));
  } catch {
    return null;
  }
  const diagram = parsed?.data && Array.isArray(parsed.data.nodes) ? parsed.data : parsed;
  if (!diagram || !Array.isArray(diagram.nodes)) return null;
  const nodes = diagram.nodes.map((n: any, i: number) => ({
    type: 'text',
    title: '노드',
    text: '',
    url: '',
    x: 0,
    y: 0,
    w: 280,
    h: 120,
    z: i + 1,
    groupId: null,
    icon: '',
    svgCode: '',
    assetId: null,
    ...n,
    id: n?.id ? String(n.id) : `n-${i + 1}`,
  }));
  const animName = Array.isArray(diagram.animations)
    ? diagram.animations.find((a: any) => a && typeof a.name === 'string' && a.name.trim())?.name
    : null;
  const title =
    (typeof parsed.title === 'string' && parsed.title.trim()) ||
    titleLine ||
    animName ||
    '붙여넣은 JSON 문서';
  return {
    title,
    data: {
      nodes,
      edges: Array.isArray(diagram.edges) ? diagram.edges : [],
      groups: Array.isArray(diagram.groups) ? diagram.groups : [],
      animations: Array.isArray(diagram.animations) ? diagram.animations : [],
      combos: Array.isArray(diagram.combos) ? diagram.combos : [],
    } as DiagramData,
  };
}

/* ---------------- 문서 목록 ---------------- */

function DocumentsPage({
  user,
  workspace,
  onBack,
  onOpenDoc,
  onLogout,
  onWorkspaceChanged,
}: {
  user: User;
  workspace: Workspace;
  onBack: () => void;
  onOpenDoc: (docId: string) => void;
  onLogout: () => void;
  onWorkspaceChanged: (ws: Workspace) => void;
}) {
  const [docs, setDocs] = useState<DocSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [shareOpen, setShareOpen] = useState(false);
  const [pasteBusy, setPasteBusy] = useState(false);
  const pasteBusyRef = useRef(false);
  const canEdit = workspace.my_role === 'owner' || workspace.my_role === 'editor';

  const load = async () => {
    setLoading(true);
    try {
      setDocs(await api.listDocuments(workspace.id));
      setError('');
    } catch (e) {
      setError(e instanceof Error ? e.message : '문서 로드 실패');
    } finally {
      setLoading(false);
    }
  };
  useEffect(() => { void load(); }, [workspace.id]);

  const favDocs = docs
    .filter((d) => d.is_favorite)
    .sort((a, b) => (a.fav_sort_order ?? 0) - (b.fav_sort_order ?? 0));
  const otherDocs = docs.filter((d) => !d.is_favorite);

  const toggleFavDoc = async (d: DocSummary) => {
    try {
      await api.toggleFavorite('document', d.id);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : '즐겨찾기 변경 실패');
    }
  };

  const [dragDocId, setDragDocId] = useState<string | null>(null);
  const [dragDocFav, setDragDocFav] = useState<boolean | null>(null);
  const [dragOverDocId, setDragOverDocId] = useState<string | null>(null);

  const applyDocOrder = (ids: string[], isFavSection: boolean) => {
    setDocs((prev) => {
      const byId = new Map(prev.map((d) => [d.id, d]));
      const section = ids.map((id) => byId.get(id)).filter((d): d is DocSummary => Boolean(d));
      const rest = prev.filter((d) => (isFavSection ? !d.is_favorite : d.is_favorite));
      const ordered = isFavSection ? section.map((d, i) => ({ ...d, fav_sort_order: i })) : section;
      return isFavSection ? [...ordered, ...rest] : [...rest, ...ordered];
    });
  };

  const persistDocOrder = async (ids: string[], isFavSection: boolean) => {
    try {
      if (isFavSection) await api.reorderFavorites('document', ids);
      else await api.reorderDocuments(workspace.id, ids);
    } catch (e) {
      setError(e instanceof Error ? e.message : '순서 변경 실패');
      void load();
    }
  };

  const moveDoc = (arr: DocSummary[], idx: number, dir: -1 | 1, isFavSection: boolean) => {
    const j = idx + dir;
    if (j < 0 || j >= arr.length) return;
    const ids = arr.map((x) => x.id);
    [ids[idx], ids[j]] = [ids[j], ids[idx]];
    applyDocOrder(ids, isFavSection);
    void persistDocOrder(ids, isFavSection);
  };

  const reorderDocByDrag = (arr: DocSummary[], fromId: string, toId: string, isFavSection: boolean) => {
    const ids = arr.map((x) => x.id).filter((id) => id !== fromId);
    const targetIdx = ids.indexOf(toId);
    if (targetIdx < 0) return;
    ids.splice(targetIdx, 0, fromId);
    applyDocOrder(ids, isFavSection);
    void persistDocOrder(ids, isFavSection);
  };

  const renderDocCard = (d: DocSummary, arr: DocSummary[], idx: number, isFavSection: boolean) => (
    <article
      className={`doc-card${dragDocId === d.id ? ' dragging' : ''}${dragOverDocId === d.id && dragDocId !== d.id ? ' drag-over' : ''}`}
      key={d.id}
      onDragOver={(e) => {
        if (dragDocId && dragDocId !== d.id && dragDocFav === isFavSection) {
          e.preventDefault();
          setDragOverDocId(d.id);
        }
      }}
      onDragLeave={() => { if (dragOverDocId === d.id) setDragOverDocId(null); }}
      onDrop={(e) => {
        e.preventDefault();
        if (dragDocId && dragDocId !== d.id && dragDocFav === isFavSection) {
          reorderDocByDrag(arr, dragDocId, d.id, isFavSection);
        }
        setDragDocId(null);
        setDragDocFav(null);
        setDragOverDocId(null);
      }}
    >
      <div className={d.thumbnail_asset_id ? 'doc-thumb has-img' : 'doc-thumb'}>
        {d.thumbnail_asset_id ? (
          <img className="doc-thumb-img" src={`/api/assets/${d.thumbnail_asset_id}`} alt={d.title} />
        ) : (
        <svg viewBox="0 0 280 110" width="230" aria-hidden="true">
          <rect x="14" y="38" width="62" height="30" rx="10" fill="#fff" stroke="#6366f1" />
          <text x="45" y="57" textAnchor="middle" fontSize="11" fill="#162033">시작</text>
          <rect x="108" y="16" width="76" height="30" rx="10" fill="#eef2ff" stroke="#6366f1" />
          <text x="146" y="35" textAnchor="middle" fontSize="11" fill="#3730a3">화면</text>
          <rect x="108" y="64" width="76" height="30" rx="10" fill="#fff" stroke="#6366f1" />
          <text x="146" y="83" textAnchor="middle" fontSize="11" fill="#162033">상태</text>
          <rect x="212" y="38" width="56" height="30" rx="10" fill="#6366f1" />
          <text x="240" y="57" textAnchor="middle" fontSize="11" fontWeight="700" fill="#fff">완료</text>
          <path d="M76,50 L108,32 M76,56 L108,76 M184,30 L212,48 M184,80 C200,80 200,62 212,59" stroke="#94a3b8" fill="none" />
        </svg>
        )}
      </div>
      <div className="doc-body">
        <h3>
          {(isFavSection || canEdit) && (
            <span
              className="drag-grip"
              draggable
              title="드래그하여 순서 변경"
              aria-label="드래그하여 순서 변경"
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = 'move';
                try { e.dataTransfer.setData('text/plain', d.id); } catch { /* noop */ }
                setDragDocId(d.id);
                setDragDocFav(isFavSection);
              }}
              onDragEnd={() => { setDragDocId(null); setDragDocFav(null); setDragOverDocId(null); }}
            >
              ⠿
            </span>
          )}
          {d.title}
        </h3>
        <p>수정: {new Date(d.updated_at).toLocaleString('ko-KR')}</p>
        <div className="doc-foot">
          <span>{workspace.name}</span>
          <span style={{ display: 'flex', gap: 7 }}>
            <button
              type="button"
              className={`btn ghost sm fav-toggle ${d.is_favorite ? 'on' : ''}`}
              title={d.is_favorite ? '즐겨찾기 해제' : '즐겨찾기 추가'}
              aria-label="즐겨찾기 토글"
              onClick={() => void toggleFavDoc(d)}
            >
              {d.is_favorite ? '★' : '☆'}
            </button>
            {(isFavSection || canEdit) && (
              <>
                <button type="button" className="btn ghost sm" title="왼쪽으로 이동" aria-label="왼쪽으로 이동" disabled={idx === 0} onClick={() => moveDoc(arr, idx, -1, isFavSection)}>←</button>
                <button type="button" className="btn ghost sm" title="오른쪽으로 이동" aria-label="오른쪽으로 이동" disabled={idx === arr.length - 1} onClick={() => moveDoc(arr, idx, 1, isFavSection)}>→</button>
              </>
            )}
            <button type="button" className="btn primary sm" onClick={() => onOpenDoc(d.id)}>
              {canEdit ? '에디터 열기' : '열기 (읽기 전용)'}
            </button>
            {canEdit && (
              <button
                type="button"
                className="btn danger sm"
                onClick={async () => {
                  if (!window.confirm(`'${d.title}' 문서를 삭제할까요?`)) return;
                  await api.deleteDocument(d.id);
                  void load();
                  mutateWs((ws) => ({ ...ws, document_count: Math.max(0, ws.document_count - 1) }));
                }}
              >
                삭제
              </button>
            )}
          </span>
        </div>
      </div>
    </article>
  );

  const mutateWs = (fn: (ws: Workspace) => Workspace) => onWorkspaceChanged(fn(workspace));

  const createBlank = async () => {
    const res = await api.createDocument(workspace.id, { title: '새 프로토타입', data: emptyDiagram() });
    onOpenDoc(res.document.id);
  };
  const createTemplate = async () => {
    const res = await api.createDocument(workspace.id, { title: '로그인 · 주문 흐름 (예제 템플릿)', template: true });
    onOpenDoc(res.document.id);
  };
  const importJson = async (file: File) => {
    try {
      const parsed = parseDiagramJsonText(await file.text());
      if (!parsed) throw new Error('다이어그램 JSON 형식이 아닙니다');
      const title = parsed.title === '붙여넣은 JSON 문서' ? file.name.replace(/\.json$/i, '') : parsed.title;
      const res = await api.createDocument(workspace.id, { title, data: parsed.data });
      onOpenDoc(res.document.id);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'JSON 가져오기 실패');
    }
  };

  const importPastedText = useCallback(
    async (raw: string) => {
      if (pasteBusyRef.current) return;
      const parsed = parseDiagramJsonText(raw);
      if (!parsed) {
        if (raw.includes('"nodes"')) setError('붙여넣은 JSON 형식이 올바르지 않습니다');
        return;
      }
      pasteBusyRef.current = true;
      setPasteBusy(true);
      setError('');
      try {
        const res = await api.createDocument(workspace.id, { title: parsed.title, data: parsed.data });
        onOpenDoc(res.document.id);
      } catch (e) {
        setError(e instanceof Error ? e.message : 'JSON 가져오기 실패');
      } finally {
        pasteBusyRef.current = false;
        setPasteBusy(false);
      }
    },
    [workspace.id, onOpenDoc],
  );

  useEffect(() => {
    if (!canEdit || shareOpen) return;
    const onPaste = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && typeof target.closest === 'function' && target.closest('input, textarea, select, [contenteditable="true"]')) return;
      const text = e.clipboardData?.getData('text/plain') || '';
      if (!text.includes('"nodes"') && !text.includes('제목:')) return;
      if (!parseDiagramJsonText(text)) {
        setError('붙여넣은 JSON 형식이 올바르지 않습니다');
        return;
      }
      e.preventDefault();
      void importPastedText(text);
    };
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
  }, [canEdit, shareOpen, importPastedText]);

  return (
    <div>
      <TopBar
        user={user}
        onLogout={onLogout}
        left={
          <button type="button" className="btn ghost sm" onClick={onBack}>
            ← 워크스페이스 목록
          </button>
        }
      />
      <main className="container">
        <div className="crumbs">
          <span>워크스페이스</span>
          <span>›</span>
          <b>{workspace.name}</b>
          <span className="role-badge">{workspace.my_role === 'owner' ? '소유자' : workspace.my_role === 'editor' ? '편집자' : '뷰어'}</span>
        </div>
        <div className="page-head" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-end', gap: 16, flexWrap: 'wrap' }}>
          <div>
            <h1>문서 목록</h1>
            <p>{workspace.description || '문서를 선택하면 에디터가 열립니다.'}</p>
          </div>
          <div style={{ display: 'flex', gap: 9, flexWrap: 'wrap' }}>
            {workspace.my_role === 'owner' && (
              <button type="button" className="btn ghost" onClick={() => setShareOpen(true)}>멤버 공유</button>
            )}
            <label className="btn ghost" style={canEdit ? undefined : { display: 'none' }}>
              JSON 가져오기
              <input
                type="file"
                accept="application/json,.json"
                className="hidden"
                onChange={(e) => {
                  const f = e.target.files?.[0];
                  if (f) void importJson(f);
                  e.target.value = '';
                }}
              />
            </label>
            {canEdit && (
              <>
                <button type="button" className="btn ghost" onClick={() => void createTemplate()}>예제 템플릿으로 만들기</button>
                <button type="button" className="btn primary" onClick={() => void createBlank()}>+ 새 문서 만들기</button>
              </>
            )}
          </div>
        </div>

        {canEdit && (
          <div
            className="paste-zone"
            style={{ marginTop: 18, minHeight: 54 }}
            tabIndex={0}
            role="button"
            aria-label="JSON 붙여넣기 가져오기"
            title="클립보드의 JSON을 Ctrl+V로 붙여넣어 새 문서로 가져옵니다"
            onPaste={(e) => {
              const text = e.clipboardData.getData('text/plain');
              if (!text.includes('"nodes"') && !text.includes('제목:')) return;
              e.preventDefault();
              e.stopPropagation();
              void importPastedText(text);
            }}
          >
            <span className="paste-zone-text">
              {pasteBusy
                ? 'JSON을 가져오는 중…'
                : '여기를 클릭해 포커스한 뒤 Ctrl+V를 누르면 JSON 문서가 새 문서로 가져와집니다. (화면 어디서든 Ctrl+V 가능)'}
            </span>
          </div>
        )}

        {error && <div className="error-box" style={{ marginTop: 18 }}>{error}</div>}
        {loading ? (
          <p className="muted" style={{ marginTop: 28 }}>문서를 불러오는 중…</p>
        ) : docs.length === 0 ? (
          <div className="ws-create" style={{ marginTop: 28, cursor: 'default' }}>
            <div>
              <div className="plus">▣</div>
              <h3>아직 문서가 없습니다</h3>
              <p>새 문서를 만들거나 예제 템플릿으로 시작해 보세요.</p>
            </div>
          </div>
        ) : (
          <>
            {favDocs.length > 0 && (
              <>
                <h2 className="list-section-title">★ 즐겨찾기</h2>
                <div className="doc-grid">{favDocs.map((d, i) => renderDocCard(d, favDocs, i, true))}</div>
              </>
            )}
            {favDocs.length > 0 && <h2 className="list-section-title">모든 문서</h2>}
            <div className="doc-grid">{otherDocs.map((d, i) => renderDocCard(d, otherDocs, i, false))}</div>
          </>
        )}
      </main>
      {shareOpen && <ShareModal workspace={workspace} currentUser={user} onClose={() => setShareOpen(false)} />}
    </div>
  );
}
