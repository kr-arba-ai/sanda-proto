import React, { useEffect, useMemo, useRef, useState } from 'react';
import { toJpeg, toPng, toSvg } from 'html-to-image';
import { jsPDF } from 'jspdf';
import { api, getToken } from './api';
import type {
  AnimationDef,
  DiagramData,
  DiagramEdge,
  DiagramGroup,
  DiagramNode,
  MovingKind,
  NodeType,
  User,
  Workspace,
} from './types';
import { uid } from './types';

// 무한 캔버스: 좌표계는 무한하며 카메라는 {x, y, zoom}으로 표현한다
const GRID_SIZE = 20;

type Pt = { x: number; y: number };

function cloneData(data: DiagramData): DiagramData {
  return JSON.parse(JSON.stringify(data)) as DiagramData;
}

function cleanDiagram(raw: any): DiagramData {
  const d = (raw && typeof raw === 'object' ? raw : {}) as any;
  const nodes: DiagramNode[] = (Array.isArray(d.nodes) ? d.nodes : []).map((n: any, i: number) => ({
    id: String(n.id || uid()),
    type: (n.type || 'text') as NodeType,
    title: String(n.title || '노드'),
    text: String(n.text || ''),
    url: String(n.url || ''),
    x: Math.round(Number(n.x || 80 + i * 30)),
    y: Math.round(Number(n.y || 100 + i * 24)),
    w: Math.round(Number(n.w || 220)),
    h: Math.round(Number(n.h || 110)),
    z: Number(n.z || i + 1),
    groupId: n.groupId ? String(n.groupId) : null,
    assetId: n.assetId || null,
    svgCode: n.svgCode ? String(n.svgCode) : undefined,
    icon: n.icon ? String(n.icon) : undefined,
  }));
  return {
    nodes,
    edges: (Array.isArray(d.edges) ? d.edges : []).map((e: any) => ({
      id: String(e.id || uid()),
      source: String(e.source),
      target: String(e.target),
      arrow: e.arrow === 'two' || e.arrow === 'none' ? e.arrow : 'one',
      label: String(e.label || ''),
    })),
    groups: (Array.isArray(d.groups) ? d.groups : []).map((g: any) => ({
      id: String(g.id || uid()),
      name: String(g.name || '그룹'),
      nodeIds: (Array.isArray(g.nodeIds) ? g.nodeIds : []).map(String),
    })),
    animations: (Array.isArray(d.animations) ? d.animations : []).map((a: any) => ({
      id: String(a.id || uid()),
      name: String(a.name || '애니메이션'),
      moving: {
        kind: (a.moving?.kind || 'icon') as MovingKind,
        label: String(a.moving?.label || '▶'),
        text: String(a.moving?.text || ''),
        assetId: a.moving?.assetId || null,
        svgCode: a.moving?.svgCode ? String(a.moving.svgCode) : undefined,
      },
      path: {
        kind: a.path?.kind === 'edge' ? 'edge' : 'custom',
        edgeId: a.path?.edgeId ? String(a.path.edgeId) : null,
        nodeIds: (Array.isArray(a.path?.nodeIds) ? a.path.nodeIds : []).map(String),
        edgeIds: Array.isArray(a.path?.edgeIds)
          ? a.path.edgeIds.map((x: any) => (x ? String(x) : null))
          : undefined,
        restarts: Array.isArray(a.path?.restarts)
          ? a.path.restarts.map((x: any) => Boolean(x))
          : undefined,
        stepLabels: Array.isArray(a.path?.stepLabels)
          ? a.path.stepLabels.map((x: any) => (x ? String(x) : null))
          : undefined,
      },
      speed: Number(a.speed || 1),
    })),
    combos: (Array.isArray(d.combos) ? d.combos : []).map((c: any) => ({
      id: String(c.id || uid()),
      name: String(c.name || '조합'),
      animationIds: (Array.isArray(c.animationIds) ? c.animationIds : []).map(String),
      mode: c.mode === 'concurrent' ? 'concurrent' : 'sequential',
    })),
  };
}

function sanitizeSvg(code: string): string {
  try {
    const doc = new DOMParser().parseFromString(code, 'image/svg+xml');
    const root = doc.querySelector('svg');
    if (!root) return '';
    root.querySelectorAll('script, iframe, foreignObject, animate, set, animateTransform, animateMotion').forEach((el) => el.remove());
    root.querySelectorAll('*').forEach((el) => {
      Array.from(el.attributes).forEach((attr) => {
        const name = attr.name.toLowerCase();
        if (name.startsWith('on')) el.removeAttribute(attr.name);
        if ((name === 'href' || name.endsWith(':href')) && attr.value.trim().toLowerCase().startsWith('javascript:')) {
          el.removeAttribute(attr.name);
        }
      });
    });
    root.setAttribute('width', '100%');
    root.setAttribute('height', '100%');
    return new XMLSerializer().serializeToString(root);
  } catch {
    return '';
  }
}

function nodeCenter(n: DiagramNode): Pt {
  return { x: n.x + n.w / 2, y: n.y + n.h / 2 };
}

/** 같은 노드 쌍을 잇는 연결선이 여러 개면 서로 겹치지 않게 평행 오프셋을 적용한다 */
function edgeParallelOffset(edge: DiagramEdge, map: Map<string, DiagramNode>, data: DiagramData): Pt {
  const s = map.get(edge.source);
  const t = map.get(edge.target);
  if (!s || !t) return { x: 0, y: 0 };
  const group = data.edges.filter(
    (e) => (e.source === edge.source && e.target === edge.target) || (e.source === edge.target && e.target === edge.source),
  );
  const idx = group.findIndex((e) => e.id === edge.id);
  if (idx < 0 || group.length < 2) return { x: 0, y: 0 };
  const sc = nodeCenter(s);
  const tc = nodeCenter(t);
  const left = sc.x <= tc.x ? sc : tc;
  const right = sc.x <= tc.x ? tc : sc;
  const dx = right.x - left.x;
  const dy = right.y - left.y;
  const len = Math.hypot(dx, dy) || 1;
  const amt = (idx - (group.length - 1) / 2) * 36;
  return { x: (-dy / len) * amt, y: (dx / len) * amt };
}

/** 연결부 앵커: 노드 위치 방향에 맞춰 좌/우 또는 위/아래 변을 고르고, 같은 변의 연결선은 변을 따라 분리한다 */
function edgeAnchors(edge: DiagramEdge, map: Map<string, DiagramNode>, data: DiagramData) {
  const s = map.get(edge.source);
  const t = map.get(edge.target);
  if (!s || !t) return null;
  const sc = nodeCenter(s);
  const tc = nodeCenter(t);
  const dxC = tc.x - sc.x;
  const dyC = tc.y - sc.y;
  const vertical = Math.abs(dyC) > Math.abs(dxC);
  const anchorPos = (node: DiagramNode, side: string): number => {
    const incident = data.edges.filter((e) => {
      if (e.source !== node.id && e.target !== node.id) return false;
      const other = map.get(e.source === node.id ? e.target : e.source);
      if (!other) return false;
      const oc = nodeCenter(other);
      const nc = nodeCenter(node);
      const otherSide = vertical ? (oc.y >= nc.y ? 'bottom' : 'top') : oc.x >= nc.x ? 'right' : 'left';
      return otherSide === side;
    });
    const idx = incident.findIndex((e) => e.id === edge.id);
    if (idx < 0) return vertical ? node.x + node.w / 2 : node.y + node.h / 2;
    const frac = (idx + 1) / (incident.length + 1);
    return vertical ? node.x + node.w * frac : node.y + node.h * frac;
  };
  if (vertical) {
    const down = dyC >= 0;
    return {
      sx: anchorPos(s, down ? 'bottom' : 'top'),
      sy: down ? s.y + s.h : s.y,
      tx: anchorPos(t, down ? 'top' : 'bottom'),
      ty: down ? t.y : t.y + t.h,
      vertical: true,
    };
  }
  const toRight = dxC >= 0;
  return {
    sx: toRight ? s.x + s.w : s.x,
    sy: anchorPos(s, toRight ? 'right' : 'left'),
    tx: toRight ? t.x : t.x + t.w,
    ty: anchorPos(t, toRight ? 'left' : 'right'),
    vertical: false,
  };
}

/** 앵커 방향에 맞춘 베지어 핸들(수평 연결은 가로, 수직 연결은 세로로 꺾인다) */
function edgeHandles(a: { sx: number; sy: number; tx: number; ty: number; vertical: boolean }) {
  if (a.vertical) {
    const dy = Math.max(48, Math.abs(a.ty - a.sy) * 0.45) * (a.ty >= a.sy ? 1 : -1);
    return { hx: 0, hy: dy };
  }
  const dx = Math.max(48, Math.abs(a.tx - a.sx) * 0.45) * (a.tx >= a.sx ? 1 : -1);
  return { hx: dx, hy: 0 };
}

function edgePathD(edge: DiagramEdge, map: Map<string, DiagramNode>, data: DiagramData): string | null {
  const a = edgeAnchors(edge, map, data);
  if (!a) return null;
  const { hx, hy } = edgeHandles(a);
  const off = edgeParallelOffset(edge, map, data);
  return `M ${a.sx} ${a.sy} C ${a.sx + hx + off.x} ${a.sy + hy + off.y}, ${a.tx - hx + off.x} ${a.ty - hy + off.y}, ${a.tx} ${a.ty}`;
}

function dist(a: Pt, b: Pt): number {
  return Math.hypot(b.x - a.x, b.y - a.y);
}
function pointAlongPolyline(points: Pt[], t: number): Pt {
  if (points.length === 0) return { x: 0, y: 0 };
  if (points.length === 1 || t <= 0) return points[0];
  if (t >= 1) return points[points.length - 1];
  let total = 0;
  for (let i = 1; i < points.length; i++) total += dist(points[i - 1], points[i]);
  let remain = total * t;
  for (let i = 1; i < points.length; i++) {
    const seg = dist(points[i - 1], points[i]);
    if (remain <= seg) {
      const r = seg === 0 ? 0 : remain / seg;
      return {
        x: points[i - 1].x + (points[i].x - points[i - 1].x) * r,
        y: points[i - 1].y + (points[i].y - points[i - 1].y) * r,
      };
    }
    remain -= seg;
  }
  return points[points.length - 1];
}
function polylineLength(points: Pt[]): number {
  let total = 0;
  for (let i = 1; i < points.length; i++) total += dist(points[i - 1], points[i]);
  return total;
}

function directionBetween(a: Pt, b: Pt): 'forward' | 'backward' {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  if (Math.abs(dx) >= Math.abs(dy)) return dx < 0 ? 'backward' : 'forward';
  return 'forward';
}

/** 경로를 노드 바깥 구간과 노드 내부 구간으로 나눈다 (내부는 흐리게 표시) */
function routeSegmentsByLocation(points: Pt[], nodes: DiagramNode[]): { outside: Pt[][]; inside: Pt[][] } {
  const outside: Pt[][] = [];
  const insideRuns: Pt[][] = [];
  let cur: Pt[] = [];
  let curType: 'outside' | 'inside' | null = null;
  const isInside = (p: Pt) =>
    nodes.some((n) => p.x > n.x - 3 && p.x < n.x + n.w + 3 && p.y > n.y - 3 && p.y < n.y + n.h + 3);
  const flush = () => {
    if (cur.length >= 2) {
      if (curType === 'inside') insideRuns.push(cur);
      else outside.push(cur);
    }
    cur = [];
    curType = null;
  };
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    const steps = Math.max(1, Math.ceil(dist(a, b) / 6));
    for (let s = 0; s <= steps; s++) {
      const t = s / steps;
      const p = { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
      const type = isInside(p) ? 'inside' : 'outside';
      if (curType && type !== curType) flush();
      curType = type;
      if (cur.length === 0 || dist(cur[cur.length - 1], p) > 0.01) {
        cur.push(p);
      }
    }
  }
  flush();
  return { outside, inside: insideRuns };
}

interface RouteInfo {
  points: Pt[];
  centers: Pt[];
  stepIndices: number[];
  // 구간별(단계 i→i+1) 연결선 사용 여부. false면 이동이 끊겨 순간이동한다
  segmentHasEdge: boolean[];
  // 구간별 재시작 여부: true면 시작 노드로 순간이동한 뒤 연결선을 따라 이동한다
  segmentRestarts: boolean[];
  valid: boolean;
  labelMid: Pt | null;
}

function bezierSamples(sx: number, sy: number, tx: number, ty: number, hx: number, hy: number, offX = 0, offY = 0): Pt[] {
  const c1 = { x: sx + hx + offX, y: sy + hy + offY };
  const c2 = { x: tx - hx + offX, y: ty - hy + offY };
  const pts: Pt[] = [];
  for (let i = 0; i <= 24; i++) {
    const t0 = i / 24;
    const u = 1 - t0;
    pts.push({
      x: u * u * u * sx + 3 * u * u * t0 * c1.x + 3 * u * t0 * t0 * c2.x + t0 * t0 * t0 * tx,
      y: u * u * u * sy + 3 * u * u * t0 * c1.y + 3 * u * t0 * t0 * c2.y + t0 * t0 * t0 * ty,
    });
  }
  return pts;
}

/** 기존 연결선을 따라 fromId 노드 중심에서 toId 노드 중심으로 이동하는 경로 샘플 */
function edgeSegmentPoints(
  edge: DiagramEdge,
  map: Map<string, DiagramNode>,
  fromId: string,
  toId: string,
  data: DiagramData,
): Pt[] | null {
  const s = map.get(edge.source);
  const t = map.get(edge.target);
  const fromNode = map.get(fromId);
  const toNode = map.get(toId);
  if (!s || !t || !fromNode || !toNode) return null;
  const anchors = edgeAnchors(edge, map, data);
  if (!anchors) return null;
  const { hx, hy } = edgeHandles(anchors);
  const off = edgeParallelOffset(edge, map, data);
  const samples = bezierSamples(anchors.sx, anchors.sy, anchors.tx, anchors.ty, hx, hy, off.x, off.y);
  const forward = fromId === edge.source && toId === edge.target;
  const ordered = forward ? samples : [...samples].reverse();
  return [nodeCenter(fromNode), ...ordered, nodeCenter(toNode)];
}

/** 연결선 라벨의 중심 위치(곡선 중간에서 위쪽으로 띄운 지점)와 크기 */
function edgeLabelRect(edge: DiagramEdge, map: Map<string, DiagramNode>, data: DiagramData) {
  if (!edge.label) return null;
  const seg = edgeSegmentPoints(edge, map, edge.source, edge.target, data);
  if (!seg || seg.length < 3) return null;
  const midIdx = Math.floor(seg.length / 2);
  const p = seg[midIdx];
  const p0 = seg[Math.max(0, midIdx - 2)];
  const p1 = seg[Math.min(seg.length - 1, midIdx + 2)];
  let dx = p1.x - p0.x;
  let dy = p1.y - p0.y;
  const len = Math.hypot(dx, dy) || 1;
  dx /= len;
  dy /= len;
  let nx = -dy;
  let ny = dx;
  if (ny > 0) {
    nx = -nx;
    ny = -ny;
  }
  const w = edge.label.length * 8.5 + 20;
  return { x: p.x + nx * 18, y: p.y + ny * 18, w, h: 20, text: edge.label };
}

function buildRoute(anim: AnimationDef, data: DiagramData): RouteInfo {
  const map = new Map(data.nodes.map((n) => [n.id, n]));
  if (anim.path.kind === 'edge' && anim.path.edgeId) {
    const edge = data.edges.find((e) => e.id === anim.path.edgeId);
    if (!edge || !map.get(edge.source) || !map.get(edge.target)) {
      return { points: [], centers: [], stepIndices: [], segmentHasEdge: [], segmentRestarts: [], valid: false, labelMid: null };
    }
    const seg = edgeSegmentPoints(edge, map, edge.source, edge.target, data);
    if (!seg) return { points: [], centers: [], stepIndices: [], segmentHasEdge: [], segmentRestarts: [], valid: false, labelMid: null };
    const centers = [nodeCenter(map.get(edge.source)!), nodeCenter(map.get(edge.target)!)];
    return {
      points: seg,
      centers,
      stepIndices: [0, seg.length - 1],
      segmentHasEdge: [true],
      segmentRestarts: [false],
      valid: true,
      labelMid: pointAlongPolyline(seg, 0.5),
    };
  }
  const nodes = anim.path.nodeIds
    .map((id) => map.get(id))
    .filter((n): n is DiagramNode => Boolean(n));
  const centers = nodes.map(nodeCenter);
  const valid = centers.length >= 2 && centers.length === anim.path.nodeIds.length;
  if (!valid) {
    return {
      points: centers,
      centers,
      stepIndices: centers.map((_, i) => i),
      segmentHasEdge: centers.map(() => false),
      segmentRestarts: centers.map(() => false),
      valid: false,
      labelMid: null,
    };
  }
  // 노드-연결선-노드-연결선-노드 체인에서는 기존 연결선을 따라가고,
  // 연결선이 없는 구간은 표시상으로만 직선으로 잇고 이동은 끊어서 순간이동한다.
  const points: Pt[] = [];
  const stepIndices: number[] = [0];
  const segmentHasEdge: boolean[] = [];
  for (let i = 1; i < centers.length; i++) {
    const aId = anim.path.nodeIds[i - 1];
    const bId = anim.path.nodeIds[i];
    const storedId = anim.path.edgeIds?.[i - 1];
    const storedRaw = storedId ? data.edges.find((e) => e.id === storedId) : undefined;
    const storedEdge =
      storedRaw &&
      ((storedRaw.source === aId && storedRaw.target === bId) ||
        (storedRaw.source === bId && storedRaw.target === aId))
        ? storedRaw
        : undefined;
    // 단방향 연결선을 화살표 반대 방향으로 거슬러 올라가지는 않는다:
    // 저장된 연결선이 이동 방향과 반대인 단방향이면 방향이 맞는 연결선을 우선한다 (양방향/무방향은 어느 쪽도 가능)
    const storedUsable =
      storedEdge &&
      ((storedEdge.source === aId && storedEdge.target === bId) || storedEdge.arrow !== 'one');
    const edge = storedUsable
      ? storedEdge
      : data.edges.find((e) => e.source === aId && e.target === bId) ||
        (storedEdge && storedEdge.arrow !== 'one' ? storedEdge : undefined) ||
        data.edges.find((e) => e.source === bId && e.target === aId && e.arrow !== 'one');
    // 재시작 구간은 연결선이 있어도 따라가지 않고 끊어서 이동한다.
    // 저장된 edgeId가 null인 구간도 끊김으로 보아(구 클라이언트가 재시작 표시를 지워도 유지) 따라가지 않는다.
    const isRestart = Boolean(anim.path.restarts?.[i - 1]);
    const storedIsNull =
      Array.isArray(anim.path.edgeIds) && i - 1 < anim.path.edgeIds.length && anim.path.edgeIds[i - 1] === null;
    const seg = !isRestart && !storedIsNull && edge ? edgeSegmentPoints(edge, map, aId, bId, data) : null;
    segmentHasEdge.push(Boolean(seg));
    const useSeg = seg || [centers[i - 1], centers[i]];
    if (points.length === 0) points.push(useSeg[0]);
    points.push(...useSeg.slice(1));
    stepIndices.push(points.length - 1);
  }
  return {
    points,
    centers,
    stepIndices,
    segmentHasEdge,
    segmentRestarts: segmentHasEdge.map((_, i) => Boolean(anim.path.restarts?.[i])),
    valid: true,
    labelMid: pointAlongPolyline(points, 0.5),
  };
}

interface HistorySnap {
  data: DiagramData;
  title: string;
}

interface PreviewStep {
  animId: string;
  animName: string;
  nodeId: string;
  label: string;
  animStepIdx: number;
  point: Pt;
}

export default function Editor({
  currentUser,
  workspace,
  docId,
  onBack,
}: {
  currentUser: User;
  workspace: Workspace;
  docId: string;
  onBack: () => void;
}) {
  const [data, setData] = useState<DiagramData | null>(null);
  const [title, setTitle] = useState('');
  const [role, setRole] = useState<string>('viewer');
  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState('');
  const [tab, setTab] = useState<'props' | 'anim'>('props');
  const [selectedNodeIds, setSelectedNodeIds] = useState<string[]>([]);
  const [selectedEdgeIds, setSelectedEdgeIds] = useState<string[]>([]);
  const [camera, setCamera] = useState({ x: 32, y: 32, zoom: 0.72 });
  const [panMode, setPanMode] = useState(false);
  const [spaceDown, setSpaceDown] = useState(false);
  const [connectMode, setConnectMode] = useState(false);
  const [pendingSource, setPendingSource] = useState<string | null>(null);
  const [saveState, setSaveState] = useState<'saved' | 'saving' | 'error'>('saved');
  const [presence, setPresence] = useState(1);
  const [presenceUsers, setPresenceUsers] = useState<{ id: string; display_name: string; username: string; connections?: number }[]>([]);
  const [remoteNotice, setRemoteNotice] = useState('');
  const [exportOpen, setExportOpen] = useState(false);
  const [exporting, setExporting] = useState(false);

  const [preview, setPreview] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [previewAnimIds, setPreviewAnimIds] = useState<string[]>([]);
  const [disabledAnimIds, setDisabledAnimIds] = useState<string[]>([]);
  const [collapsedAnimIds, setCollapsedAnimIds] = useState<string[]>([]);
  const [previewSteps, setPreviewSteps] = useState<PreviewStep[]>([]);
  const [stepIdx, setStepIdx] = useState(0);
  const [iconPos, setIconPos] = useState<Pt | null>(null);
  const [editIconAnimId, setEditIconAnimId] = useState<string | null>(null);
  const [editTargetNodeId, setEditTargetNodeId] = useState<string | null>(null);
  const [editStartNodeId, setEditStartNodeId] = useState<string | null>(null);
  const [editActiveSeg, setEditActiveSeg] = useState<{ animId: string; segIdx: number } | null>(null);
  const [travelDir, setTravelDir] = useState<'forward' | 'backward' | null>(null);
  const [isMoving, setIsMoving] = useState(false);
  const [autoPlay, setAutoPlay] = useState(false);
  const [loopMode, setLoopMode] = useState<'none' | 'stepRepeat' | 'repeat'>('none');
  const [editingNodeId, setEditingNodeId] = useState<string | null>(null);
  const [editingGroupId, setEditingGroupId] = useState<string | null>(null);
  const [groupNameDraft, setGroupNameDraft] = useState('');
  const [thumbnailAssetId, setThumbnailAssetId] = useState<string | null>(null);
  const [dragSel, setDragSel] = useState<{ x: number; y: number; w: number; h: number } | null>(null);

  // 실행취소/다시실행 히스토리
  const titleRef = useRef(title);
  const titleBeforeRef = useRef(title);
  const historyRef = useRef<{ past: HistorySnap[]; future: HistorySnap[] }>({ past: [], future: [] });
  const lastPushRef = useRef<{ time: number; key: string }>({ time: 0, key: '' });
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  useEffect(() => {
    titleRef.current = title;
  }, [title]);
  const roleRef = useRef(role);
  useEffect(() => {
    roleRef.current = role;
  }, [role]);
  const lastSavedJsonRef = useRef<string>('');
  const pendingRemoteRef = useRef<{ data: DiagramData; title: string | null } | null>(null);

  const syncHistoryButtons = () => {
    setCanUndo(historyRef.current.past.length > 0);
    setCanRedo(historyRef.current.future.length > 0);
  };

  const pushHistory = (key?: string, snapOverride?: HistorySnap) => {
    const cur = snapOverride?.data || latestRef.current;
    if (!cur) return;
    const nowMs = Date.now();
    if (key && lastPushRef.current.key === key && nowMs - lastPushRef.current.time < 1200) return;
    lastPushRef.current = { time: nowMs, key: key || '' };
    historyRef.current.past.push({
      data: cloneData(cur),
      title: snapOverride?.title ?? titleRef.current,
    });
    if (historyRef.current.past.length > 100) historyRef.current.past.shift();
    historyRef.current.future = [];
    syncHistoryButtons();
  };

  const worldRef = useRef<HTMLDivElement | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const latestRef = useRef<DiagramData | null>(null);
  const loadedRef = useRef(false);
  const applyingRemoteRef = useRef(false);
  const stepIdxRef = useRef(0);
  const stepsRef = useRef<PreviewStep[]>([]);
  const iconPosRef = useRef<Pt | null>(null);
  const animTokenRef = useRef(0);
  const dragAnimRef = useRef<string | null>(null);
  const lastDurationRef = useRef(900);
  const stepPhaseRef = useRef<'forward' | 'repeatBack' | 'repeatFwd'>('forward');
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const inspectorFileRef = useRef<HTMLInputElement | null>(null);
  const thumbFileRef = useRef<HTMLInputElement | null>(null);
  const animFileRefs = useRef(new Map<string, HTMLInputElement | null>());
  const counterRef = useRef(0);
  const canvasRef = useRef<HTMLElement | null>(null);
  const cameraRef = useRef(camera);
  const spaceRef = useRef(false);
  const fittedRef = useRef(false);
  const nodeClipboardRef = useRef<{ nodes: DiagramNode[]; edges: DiagramEdge[]; groups: DiagramGroup[] } | null>(null);
  const pasteCountRef = useRef(0);
  const lastInternalPasteRef = useRef(0);
  useEffect(() => {
    cameraRef.current = camera;
  }, [camera]);

  // Space를 누른 동안 팬(이동) 모드
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (e.code !== 'Space') return;
      const t = e.target as HTMLElement;
      const tag = t.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON' || t.isContentEditable) return;
      e.preventDefault();
      spaceRef.current = true;
      setSpaceDown(true);
    };
    const up = (e: KeyboardEvent) => {
      if (e.code !== 'Space') return;
      spaceRef.current = false;
      setSpaceDown(false);
    };
    window.addEventListener('keydown', down);
    window.addEventListener('keyup', up);
    return () => {
      window.removeEventListener('keydown', down);
      window.removeEventListener('keyup', up);
    };
  }, []);

  const contentBounds = (d?: DiagramData | null) => {
    const src = d || latestRef.current;
    if (!src || src.nodes.length === 0) return null;
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    src.nodes.forEach((n) => {
      minX = Math.min(minX, n.x);
      minY = Math.min(minY, n.y);
      maxX = Math.max(maxX, n.x + n.w);
      maxY = Math.max(maxY, n.y + n.h + (n.url && n.type !== 'link' ? 48 : 0));
    });
    src.groups.forEach((g) => {
      g.nodeIds.forEach((id) => {
        const n = src.nodes.find((x) => x.id === id);
        if (!n) return;
        minX = Math.min(minX, n.x - 22);
        minY = Math.min(minY, n.y - 22);
        maxX = Math.max(maxX, n.x + n.w + 22);
        maxY = Math.max(maxY, n.y + n.h + (n.url && n.type !== 'link' ? 48 : 0) + 22);
      });
    });
    if (!Number.isFinite(minX)) return null;
    return { x: minX - 16, y: minY - 16, w: maxX - minX + 32, h: maxY - minY + 32 };
  };

  const zoomAt = (clientX: number, clientY: number, nextRaw: number) => {
    const container = canvasRef.current;
    const cam = cameraRef.current;
    const next = Math.max(0.12, Math.min(2.5, nextRaw));
    if (!container) {
      setCamera((c) => ({ ...c, zoom: next }));
      return;
    }
    const rect = container.getBoundingClientRect();
    const wx = (clientX - rect.left - cam.x) / cam.zoom;
    const wy = (clientY - rect.top - cam.y) / cam.zoom;
    setCamera({ zoom: next, x: clientX - rect.left - wx * next, y: clientY - rect.top - wy * next });
  };

  const zoomAtCenter = (factor: number) => {
    const container = canvasRef.current;
    const cam = cameraRef.current;
    if (!container) {
      setCamera((c) => ({ ...c, zoom: Math.max(0.12, Math.min(2.5, c.zoom * factor)) }));
      return;
    }
    const rect = container.getBoundingClientRect();
    zoomAt(rect.left + rect.width / 2, rect.top + rect.height / 2, cam.zoom * factor);
  };

  const fitView = (d?: DiagramData | null) => {
    const container = canvasRef.current;
    const cw = container?.clientWidth || 1200;
    const ch = container?.clientHeight || 700;
    const b = contentBounds(d || data);
    if (!b) {
      setCamera({ x: 32, y: 32, zoom: 0.72 });
      return;
    }
    const pad = 56;
    const zoomRaw = Math.min((cw - pad * 2) / Math.max(1, b.w), (ch - pad * 2) / Math.max(1, b.h));
    const zoom = Math.max(0.12, Math.min(1.25, zoomRaw));
    setCamera({ zoom, x: (cw - b.w * zoom) / 2 - b.x * zoom, y: (ch - b.h * zoom) / 2 - b.y * zoom });
  };

  // 휠: 줌인/아웃(커서 기준), Shift+휠: 좌우 이동. passive가 아닌 리스너로 기본 동작을 막는다
  useEffect(() => {
    const el = canvasRef.current;
    if (!el) return;
    const handler = (e: WheelEvent) => {
      // 단계 목록(애니메이션 그룹) 위의 휠은 목록 스크롤로 동작하게 한다
      const t = e.target as HTMLElement | null;
      if (t && typeof t.closest === 'function' && t.closest('.step-list-card') && !e.ctrlKey && !e.metaKey) return;
      const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
      if (e.shiftKey) {
        setCamera((c) => ({ ...c, x: c.x - (e.deltaX || delta), y: c.y - e.deltaY }));
        return;
      }
      e.preventDefault();
      zoomAt(e.clientX, e.clientY, cameraRef.current.zoom * Math.exp(-delta * 0.0015));
    };
    el.addEventListener('wheel', handler, { passive: false });
    return () => el.removeEventListener('wheel', handler);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded]);

  // 처음 열 때 전체 내용을 화면에 맞춘다
  useEffect(() => {
    if (loaded && data && !fittedRef.current) {
      fittedRef.current = true;
      const raf = requestAnimationFrame(() => fitView(data));
      return () => cancelAnimationFrame(raf);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, data]);

  const readonly = role === 'viewer';

  useEffect(() => {
    latestRef.current = data;
  }, [data]);

  // 초기 로드 + WebSocket 연결 (개인/공유 문서 모두 동일 파이프라인)
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const res = await api.getDocument(docId);
        if (cancelled) return;
        const clean = cleanDiagram(res.data);
        setTitle(res.title);
        setRole(res.my_role);
        setThumbnailAssetId(res.document.thumbnail_asset_id ?? null);
        setData(clean);
        latestRef.current = clean;
        lastSavedJsonRef.current = JSON.stringify({ title: res.title, data: clean });
        loadedRef.current = true;
        setLoaded(true);

        const token = getToken();
        const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
        const wsUrl = `${proto}//${window.location.host}/api/documents/${docId}/ws${token ? `?token=${encodeURIComponent(token)}` : ''}`;
        const ws = new WebSocket(wsUrl);
        wsRef.current = ws;
        ws.onmessage = (ev) => {
          try {
            const msg = JSON.parse(String(ev.data));
            if (msg.type === 'presence') {
              setPresence(Number(msg.count || 1));
              setPresenceUsers(Array.isArray(msg.users) ? msg.users : []);
            } else if (msg.type === 'thumbnail') {
              if (!msg.docId || msg.docId === docId) setThumbnailAssetId(msg.thumbnail_asset_id ?? null);
            } else if (msg.type === 'doc' && msg.data && latestRef.current) {
              // 다른 문서의 메시지는 무시한다. 내 마지막 저장본과 동일한 메아리는 적용하지 않아
              // 저장 이후의 내 변경이 되돌아가지 않게 하고, 같은 계정의 다른 창 변경은 동기화한다.
              const isOtherDoc = msg.docId && msg.docId !== docId;
              if (!isOtherDoc) {
                const incoming = cleanDiagram(msg.data);
                const incomingJson = JSON.stringify(incoming);
                let savedDataJson: string | null = null;
                try {
                  savedDataJson = JSON.stringify(JSON.parse(lastSavedJsonRef.current).data);
                } catch {
                  savedDataJson = null;
                }
                const isEcho = savedDataJson !== null && incomingJson === savedDataJson;
                const isDirty =
                  JSON.stringify({ title: titleRef.current, data: latestRef.current }) !== lastSavedJsonRef.current;
                if (!isEcho && incomingJson !== JSON.stringify(latestRef.current)) {
                  if (isDirty) {
                    // 저장되지 않은 내 변경이 있으면 지금 덮어쓰지 않고, 내 저장이 끝난 뒤 반영하도록 보류한다
                    pendingRemoteRef.current = { data: incoming, title: msg.title ? String(msg.title) : null };
                    setRemoteNotice('다른 사용자의 변경이 있어 내 변경을 저장한 뒤 반영합니다.');
                    window.setTimeout(() => setRemoteNotice(''), 3500);
                  } else {
                    applyingRemoteRef.current = true;
                    setData(incoming);
                    const nextTitle = msg.title ? String(msg.title) : titleRef.current;
                    if (msg.title) setTitle(nextTitle);
                    lastSavedJsonRef.current = JSON.stringify({ title: nextTitle, data: incoming });
                    setRemoteNotice('다른 사용자의 변경이 실시간으로 반영되었습니다.');
                    window.setTimeout(() => setRemoteNotice(''), 3500);
                  }
                }
              }
            } else if (msg.type === 'sync' && msg.data && !loadedRef.current) {
              // 초기 로드 경합 시 무시 (REST 로드 결과 우선)
            }
          } catch {
            /* 무시 */
          }
        };
      } catch (e) {
        if (!cancelled) setLoadError(e instanceof Error ? e.message : '문서를 불러오지 못했습니다');
      }
    })();
    return () => {
      cancelled = true;
      wsRef.current?.close();
      wsRef.current = null;
      animTokenRef.current += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [docId]);

  // 실시간 자동 저장 (개인 작업도 공유 문서와 동일한 저장 경로 사용)
  useEffect(() => {
    if (!loaded || !data) return;
    if (applyingRemoteRef.current) {
      applyingRemoteRef.current = false;
      return;
    }
    if (readonly) return;
    setSaveState('saving');
    const timer = window.setTimeout(async () => {
      try {
        await api.saveDocument(docId, title, data);
        lastSavedJsonRef.current = JSON.stringify({ title, data });
        setSaveState('saved');
        // 내 변경이 없을 때 도착하지 못해 보류해 둔 상대 변경을 이제 반영한다
        const pending = pendingRemoteRef.current;
        if (pending) {
          pendingRemoteRef.current = null;
          applyingRemoteRef.current = true;
          setData(pending.data);
          const nextTitle = pending.title ?? title;
          if (pending.title) setTitle(pending.title);
          lastSavedJsonRef.current = JSON.stringify({ title: nextTitle, data: pending.data });
          setRemoteNotice('다른 사용자의 변경이 실시간으로 반영되었습니다.');
          window.setTimeout(() => setRemoteNotice(''), 3500);
        }
      } catch {
        setSaveState('error');
      }
    }, 700);
    return () => window.clearTimeout(timer);
  }, [data, title, loaded, docId, readonly]);

  // 새로고침/언마운트 직전 미저장 변경을 keepalive로 저장한다
  useEffect(() => {
    const flushSave = () => {
      const cur = latestRef.current;
      if (!cur || roleRef.current === 'viewer') return;
      const payload = JSON.stringify({ title: titleRef.current, data: cur });
      if (payload === lastSavedJsonRef.current) return;
      fetch(`/api/documents/${docId}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${getToken() || ''}` },
        body: payload,
        keepalive: true,
      }).catch(() => {});
    };
    window.addEventListener('beforeunload', flushSave);
    return () => {
      window.removeEventListener('beforeunload', flushSave);
      flushSave();
    };
  }, [docId]);

  const updateData = (fn: (draft: DiagramData) => void, opts?: { key?: string; history?: boolean }) => {
    if (readonly) return;
    if (opts?.history !== false) pushHistory(opts?.key);
    setData((prev) => {
      if (!prev) return prev;
      const next = cloneData(prev);
      fn(next);
      return next;
    });
  };

  const restoreSnap = (snap: HistorySnap) => {
    setData(cloneData(snap.data));
    setTitle(snap.title);
    latestRef.current = cloneData(snap.data);
    setSelectedNodeIds((prev) => prev.filter((id) => snap.data.nodes.some((n) => n.id === id)));
    setSelectedEdgeIds((prev) => prev.filter((id) => snap.data.edges.some((e) => e.id === id)));
    lastPushRef.current = { time: 0, key: '' };
    syncHistoryButtons();
  };

  const undo = () => {
    if (readonly || preview) return;
    const past = historyRef.current.past;
    const cur = latestRef.current;
    if (!cur || past.length === 0) return;
    historyRef.current.future.push({ data: cloneData(cur), title: titleRef.current });
    const prev = past.pop()!;
    restoreSnap(prev);
  };

  const redo = () => {
    if (readonly || preview) return;
    const future = historyRef.current.future;
    const cur = latestRef.current;
    if (!cur || future.length === 0) return;
    historyRef.current.past.push({ data: cloneData(cur), title: titleRef.current });
    const next = future.pop()!;
    restoreSnap(next);
  };

  const nodeMap = useMemo(() => new Map((data?.nodes || []).map((n) => [n.id, n])), [data]);
  const selectedNodes = useMemo(
    () => selectedNodeIds.map((id) => nodeMap.get(id)).filter((n): n is DiagramNode => Boolean(n)),
    [selectedNodeIds, nodeMap],
  );
  const selectedNode = selectedNodes.length === 1 ? selectedNodes[0] : null;
  const selectedEdge =
    selectedEdgeIds.length === 1 && selectedNodeIds.length === 0
      ? data?.edges.find((e) => e.id === selectedEdgeIds[0]) || null
      : null;
  const connectingEdgeIdsFor = (ids: string[]): string[] =>
    (data?.edges || []).filter((e) => ids.includes(e.source) && ids.includes(e.target)).map((e) => e.id);

  /* ---------- 노드 생성 / 붙여넣기 ---------- */

  const nextPos = () => {
    counterRef.current += 1;
    const c = counterRef.current % 5;
    const container = canvasRef.current;
    const cam = cameraRef.current;
    const cw = container?.clientWidth || 1200;
    const ch = container?.clientHeight || 700;
    const cx = (cw / 2 - cam.x) / cam.zoom;
    const cy = (ch / 2 - cam.y) / cam.zoom;
    return { x: Math.round(cx - 110 + c * 26), y: Math.round(cy - 56 + c * 24) };
  };

  const addNode = (type: NodeType, partial: Partial<DiagramNode> = {}) => {
    if (readonly || !data) return;
    const pos = nextPos();
    const maxZ = data.nodes.reduce((m, n) => Math.max(m, n.z), 0);
    const defaults: Record<NodeType, Partial<DiagramNode>> = {
      text: { title: '새 텍스트', text: '내용을 입력하세요.', w: 220, h: 96, icon: 'T' },
      image: { title: '이미지', text: '', w: 240, h: 160 },
      svg: {
        title: 'SVG 도형',
        text: '',
        w: 220,
        h: 140,
        svgCode:
          "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 120'><rect x='10' y='10' width='180' height='100' rx='18' fill='#eef2ff' stroke='#6366f1' stroke-width='4'/><circle cx='100' cy='60' r='24' fill='#6366f1'/></svg>",
      },
      icon: { title: '아이콘', text: '', w: 180, h: 124, icon: '★' },
      link: { title: '외부 링크', text: '클릭하면 외부 페이지로 이동합니다.', w: 220, h: 96, icon: '↗', url: 'https://example.com' },
    };
    const node: DiagramNode = {
      id: uid(),
      type,
      title: defaults[type].title || '노드',
      text: defaults[type].text || '',
      url: defaults[type].url || '',
      x: pos.x,
      y: pos.y,
      w: defaults[type].w || 220,
      h: defaults[type].h || 110,
      z: maxZ + 1,
      groupId: null,
      icon: defaults[type].icon,
      svgCode: defaults[type].svgCode,
      assetId: null,
      ...partial,
    };
    node.x = Math.round(node.x);
    node.y = Math.round(node.y);
    node.w = Math.round(node.w);
    node.h = Math.round(node.h);
    updateData((d) => {
      d.nodes.push(node);
    });
    setSelectedNodeIds([node.id]);
    setSelectedEdgeIds([]);
    return node;
  };

  const handleFileAsNode = async (file: File) => {
    if (file.size > 10 * 1024 * 1024) {
      window.alert('파일당 최대 10MB까지 업로드할 수 있습니다.');
      return;
    }
    try {
      if (file.type.startsWith('image/svg') || file.name.toLowerCase().endsWith('.svg')) {
        const code = sanitizeSvg(await file.text());
        addNode('svg', { title: file.name.replace(/\.svg$/i, ''), svgCode: code });
      } else if (file.type.startsWith('image/')) {
        const asset = await api.uploadAsset(file, workspace.id, docId);
        addNode('image', { title: file.name.replace(/\.[^.]+$/, ''), assetId: asset.id });
      } else {
        window.alert('이미지 또는 SVG 파일만 붙여넣을 수 있습니다.');
      }
    } catch (e) {
      window.alert(e instanceof Error ? e.message : '파일 처리 실패');
    }
  };

  const uploadImageFile = async (file: File): Promise<string | null> => {
    if (file.size > 10 * 1024 * 1024) {
      window.alert('파일당 최대 10MB입니다.');
      return null;
    }
    try {
      const asset = await api.uploadAsset(file, workspace.id, docId);
      return asset.id;
    } catch (e) {
      window.alert(e instanceof Error ? e.message : '이미지 업로드 실패');
      return null;
    }
  };

  // 문서 썸네일: 이미지/SVG 파일 또는 붙여넣은 SVG 텍스트를 에셋으로 올려 문서에 지정한다
  const setThumbnail = async (assetId: string | null) => {
    if (readonly) return;
    try {
      const doc = await api.setDocumentThumbnail(docId, assetId);
      setThumbnailAssetId(doc.thumbnail_asset_id ?? assetId);
    } catch (e) {
      window.alert(e instanceof Error ? e.message : '썸네일 저장 실패');
    }
  };

  const applyThumbnailFile = async (file: File) => {
    if (readonly) return;
    const isSvg = file.type.startsWith('image/svg') || file.name.toLowerCase().endsWith('.svg');
    if (!isSvg && !file.type.startsWith('image/')) {
      window.alert('이미지 또는 SVG 파일만 썸네일로 사용할 수 있습니다.');
      return;
    }
    const id = await uploadImageFile(file);
    if (id) await setThumbnail(id);
  };

  const applyThumbnailSvgText = async (text: string) => {
    if (readonly) return;
    const file = new File([sanitizeSvg(text)], 'thumbnail.svg', { type: 'image/svg+xml' });
    const id = await uploadImageFile(file);
    if (id) await setThumbnail(id);
  };

  // 붙여넣은 파일: 이미지/SVG 노드가 선택돼 있으면 그 노드에 적용하고, 아니면 새 노드로 만든다
  const applyPastedFiles = async (files: File[]) => {
    const sel =
      selectedNodeIds.length === 1
        ? (latestRef.current?.nodes || []).find((n) => n.id === selectedNodeIds[0])
        : null;
    let consumed = false;
    for (const f of files) {
      const isSvg = f.type.startsWith('image/svg') || f.name.toLowerCase().endsWith('.svg');
      if (!consumed && sel && ((isSvg && sel.type === 'svg') || (!isSvg && f.type.startsWith('image/') && sel.type === 'image'))) {
        if (isSvg) {
          if (f.size > 10 * 1024 * 1024) {
            window.alert('파일당 최대 10MB입니다.');
            continue;
          }
          updateNode(sel.id, { svgCode: sanitizeSvg(await f.text()), type: 'svg' });
        } else {
          const id = await uploadImageFile(f);
          if (id) updateNode(sel.id, { assetId: id, type: 'image' });
        }
        consumed = true;
      } else {
        await handleFileAsNode(f);
      }
    }
  };

  /* ---------- 선택 / 드래그 / 연결 ---------- */

  const startResize = (e: React.PointerEvent, node: DiagramNode) => {
    if (readonly || preview) return;
    e.stopPropagation();
    e.preventDefault();
    window.getSelection()?.removeAllRanges();
    document.documentElement.classList.add('is-dragging');
    const startX = e.clientX;
    const startY = e.clientY;
    const startW = node.w;
    const startH = node.h;
    let pushed = false;
    const onMove = (ev: PointerEvent) => {
      if (!pushed && Math.hypot(ev.clientX - startX, ev.clientY - startY) > 3) {
        pushHistory();
        pushed = true;
      }
      const dw = (ev.clientX - startX) / cameraRef.current.zoom;
      const dh = (ev.clientY - startY) / cameraRef.current.zoom;
      const rawW = startW + dw;
      const rawH = startH + dh;
      const nw = Math.max(90, ev.ctrlKey ? Math.round(rawW) : Math.round(rawW / GRID_SIZE) * GRID_SIZE);
      const nh = Math.max(52, ev.ctrlKey ? Math.round(rawH) : Math.round(rawH / GRID_SIZE) * GRID_SIZE);
      setData((prev) => {
        if (!prev) return prev;
        const next = cloneData(prev);
        const n = next.nodes.find((x) => x.id === node.id);
        if (n) {
          n.w = nw;
          n.h = nh;
        }
        return next;
      });
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
          document.documentElement.classList.remove('is-dragging');
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  // 그룹 상자(테두리/라벨)를 끌어서 그룹 전체를 이동한다
  const startGroupDrag = (e: React.PointerEvent, group: DiagramGroup) => {
    if (preview) return;
    e.stopPropagation();
    if (e.shiftKey) {
      setSelectedNodeIds((prev) => Array.from(new Set([...prev, ...group.nodeIds])));
      setSelectedEdgeIds((prev) => Array.from(new Set([...prev, ...connectingEdgeIdsFor(group.nodeIds)])));
    } else {
      setSelectedNodeIds(group.nodeIds);
      setSelectedEdgeIds(connectingEdgeIdsFor(group.nodeIds));
    }
    if (readonly) return;
    window.getSelection()?.removeAllRanges();
    document.documentElement.classList.add('is-dragging');
    const starts = new Map<string, Pt>();
    group.nodeIds.forEach((id) => {
      const n = nodeMap.get(id);
      if (n) starts.set(id, { x: n.x, y: n.y });
    });
    const startX = e.clientX;
    const startY = e.clientY;
    let pushed = false;
    const onMove = (ev: PointerEvent) => {
      const dx = (ev.clientX - startX) / cameraRef.current.zoom;
      const dy = (ev.clientY - startY) / cameraRef.current.zoom;
      if (!pushed && Math.hypot(dx, dy) > 3) {
        pushHistory();
        pushed = true;
      }
      setData((prev) => {
        if (!prev) return prev;
        const next = cloneData(prev);
        next.nodes.forEach((n) => {
          const origin = starts.get(n.id);
          if (origin) {
            const rawX = origin.x + dx;
            const rawY = origin.y + dy;
            n.x = ev.ctrlKey ? Math.round(rawX) : Math.round(rawX / GRID_SIZE) * GRID_SIZE;
            n.y = ev.ctrlKey ? Math.round(rawY) : Math.round(rawY / GRID_SIZE) * GRID_SIZE;
          }
        });
        return next;
      });
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
          document.documentElement.classList.remove('is-dragging');
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  const handleNodePointerDown = (e: React.PointerEvent, node: DiagramNode) => {
    if (preview) {
      if (node.url) window.open(node.url, '_blank', 'noopener');
      return;
    }
    e.stopPropagation();
    if (connectMode && !readonly) {
      if (!pendingSource) {
        setPendingSource(node.id);
        setSelectedNodeIds([node.id]);
      } else if (pendingSource === node.id) {
        setPendingSource(null);
      } else {
        const source = pendingSource;
        setPendingSource(null);
        setConnectMode(false);
        // 같은 노드 쌍에도 연결선을 여러 개 만들 수 있다 (연결부를 하나로 강제하지 않음)
        const edge: DiagramEdge = { id: uid(), source, target: node.id, arrow: 'one', label: '' };
        updateData((d) => {
          d.edges.push(edge);
        });
        setSelectedEdgeIds([edge.id]);
        setSelectedNodeIds([]);
      }
      return;
    }

    if (e.shiftKey) {
      const nextIds = selectedNodeIds.includes(node.id)
        ? selectedNodeIds.filter((id) => id !== node.id)
        : [...selectedNodeIds, node.id];
      setSelectedNodeIds(nextIds);
      // 노드만 선택하고 연결선은 함께 선택하지 않는다 (연결선은 직접 클릭해 선택)
    } else {
      if (!selectedNodeIds.includes(node.id)) setSelectedNodeIds([node.id]);
      setSelectedEdgeIds([]);
    }
    if (readonly) return;
    window.getSelection()?.removeAllRanges();
    document.documentElement.classList.add('is-dragging');

    const starts = new Map<string, Pt>();
    selectedNodeIds.includes(node.id)
      ? selectedNodeIds.forEach((id) => {
          const n = nodeMap.get(id);
          if (n) starts.set(id, { x: n.x, y: n.y });
        })
      : starts.set(node.id, { x: node.x, y: node.y });
    const startX = e.clientX;
    const startY = e.clientY;
    let pushed = false;
    const onMove = (ev: PointerEvent) => {
      const dx = (ev.clientX - startX) / cameraRef.current.zoom;
      const dy = (ev.clientY - startY) / cameraRef.current.zoom;
      if (!pushed && Math.hypot(dx, dy) > 3) {
        pushHistory();
        pushed = true;
      }
      setData((prev) => {
        if (!prev) return prev;
        const next = cloneData(prev);
        next.nodes.forEach((n) => {
          const origin = starts.get(n.id);
          if (origin) {
            const rawX = origin.x + dx;
            const rawY = origin.y + dy;
            n.x = ev.ctrlKey ? Math.round(rawX) : Math.round(rawX / GRID_SIZE) * GRID_SIZE;
            n.y = ev.ctrlKey ? Math.round(rawY) : Math.round(rawY / GRID_SIZE) * GRID_SIZE;
          }
        });
        return next;
      });
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
          document.documentElement.classList.remove('is-dragging');
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  const worldCoordsFromClient = (clientX: number, clientY: number): Pt => {
    const rect = canvasRef.current?.getBoundingClientRect();
    const cam = cameraRef.current;
    if (!rect) return { x: 0, y: 0 };
    return {
      x: (clientX - rect.left - cam.x) / cam.zoom,
      y: (clientY - rect.top - cam.y) / cam.zoom,
    };
  };

  // 드래그 선택: 워크스페이스 캔버스 전체(스크롤 영역 포함) 기준. Shift를 누르면 기존 선택에 추가한다.
  const handleCanvasPointerDown = (e: React.PointerEvent<HTMLElement>) => {
    const panTarget = e.target as HTMLElement;
    if (panTarget.closest('.step-controls') || panTarget.closest('.step-list-card')) return;
    // 팬(이동): 이동 도구, Space를 누른 상태, 또는 중간 버튼 드래그
    if (panMode || spaceRef.current || e.button === 1) {
      e.preventDefault();
      window.getSelection()?.removeAllRanges();
      document.documentElement.classList.add('is-dragging');
      const startClient = { x: e.clientX, y: e.clientY };
      const startCam = { ...cameraRef.current };
      const onMove = (ev: PointerEvent) => {
        setCamera({ ...startCam, x: startCam.x + (ev.clientX - startClient.x), y: startCam.y + (ev.clientY - startClient.y) });
      };
      const onUp = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
          document.documentElement.classList.remove('is-dragging');
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      return;
    }
    if (preview) return;
    const target = e.target as HTMLElement;
    if (
      target.closest('.node-card') ||
      target.closest('[data-edge-hit]') ||
      target.closest('.moving-icon') ||
      target.closest('.step-controls') ||
      target.closest('.step-list-card')
    ) {
      return;
    }
    const start = worldCoordsFromClient(e.clientX, e.clientY);
    let current = start;
    const shift = e.shiftKey;
    const prevSelection = [...selectedNodeIds];
    window.getSelection()?.removeAllRanges();
    document.documentElement.classList.add('is-dragging');
    const onMove = (ev: PointerEvent) => {
      current = worldCoordsFromClient(ev.clientX, ev.clientY);
      setDragSel({
        x: Math.min(start.x, current.x),
        y: Math.min(start.y, current.y),
        w: Math.abs(current.x - start.x),
        h: Math.abs(current.y - start.y),
      });
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
          document.documentElement.classList.remove('is-dragging');
      setDragSel(null);
      const rect = {
        x: Math.min(start.x, current.x),
        y: Math.min(start.y, current.y),
        w: Math.abs(current.x - start.x),
        h: Math.abs(current.y - start.y),
      };
      if (rect.w < 4 && rect.h < 4) {
        if (!shift) {
          setSelectedNodeIds([]);
          setSelectedEdgeIds([]);
          setPendingSource(null);
        }
        return;
      }
      const hits = (latestRef.current?.nodes || [])
        .filter((n) => n.x < rect.x + rect.w && n.x + n.w > rect.x && n.y < rect.y + rect.h && n.y + n.h > rect.y)
        .map((n) => n.id);
      const finalIds = shift ? Array.from(new Set([...prevSelection, ...hits])) : hits;
      setSelectedNodeIds(finalIds);
      // 노드만 선택하고 연결선은 함께 선택하지 않는다 (Shift면 기존 연결선 선택 유지, 아니면 해제)
      if (!shift) setSelectedEdgeIds([]);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  const cleanupGroups = (draft: DiagramData) => {
    const ids = new Set(draft.nodes.map((n) => n.id));
    draft.groups.forEach((g) => {
      g.nodeIds = g.nodeIds.filter((id) => ids.has(id));
    });
    draft.groups = draft.groups.filter((g) => g.nodeIds.length >= 2);
    const validGroups = new Set(draft.groups.map((g) => g.id));
    draft.nodes.forEach((n) => {
      if (n.groupId && !validGroups.has(n.groupId)) n.groupId = null;
    });
  };

  const deleteSelection = () => {
    if (readonly || !data) return;
    if (selectedNodeIds.length === 0 && selectedEdgeIds.length === 0) return;
    if (selectedNodeIds.length === 0) {
      const edgeSet = new Set(selectedEdgeIds);
      updateData((d) => {
        d.edges = d.edges.filter((e) => !edgeSet.has(e.id));
      });
      setSelectedEdgeIds([]);
      return;
    }
    const removeSet = new Set(selectedNodeIds);
    const removeEdgeSet = new Set(selectedEdgeIds);
    updateData((d) => {
      d.nodes = d.nodes.filter((n) => !removeSet.has(n.id));
      d.edges = d.edges.filter(
        (e) => !removeSet.has(e.source) && !removeSet.has(e.target) && !removeEdgeSet.has(e.id),
      );
      cleanupGroups(d);
    });
    setSelectedNodeIds([]);
    setSelectedEdgeIds([]);
  };

  // 노드 복사/붙여넣기: 선택된 노드와 그 사이 연결선, 통째로 복사된 그룹을 내부 클립보드에 보관한다
  const snapshotSelection = () => {
    if (!data || selectedNodes.length === 0) return null;
    const ids = new Set(selectedNodeIds);
    const nodes = JSON.parse(JSON.stringify(selectedNodes)) as DiagramNode[];
    const edges = (data.edges || []).filter((e) => ids.has(e.source) && ids.has(e.target)).map((e) => ({ ...e }));
    const groups = (data.groups || [])
      .filter((g) => g.nodeIds.length > 0 && g.nodeIds.every((id) => ids.has(id)))
      .map((g) => ({ ...g, nodeIds: [...g.nodeIds] }));
    return { nodes, edges, groups };
  };

  const copySelection = () => {
    const snap = snapshotSelection();
    if (!snap) return false;
    nodeClipboardRef.current = snap;
    pasteCountRef.current = 0;
    return true;
  };

  const pasteSnapshot = (snap: { nodes: DiagramNode[]; edges: DiagramEdge[]; groups: DiagramGroup[] }, offsetStep: number) => {
    const off = 26 * offsetStep;
    const idMap = new Map<string, string>();
    const groupIdMap = new Map<string, string>();
    snap.groups.forEach((g) => groupIdMap.set(g.id, uid()));
    const newNodes = snap.nodes.map((n) => {
      const id = uid();
      idMap.set(n.id, id);
      return { ...n, id, x: n.x + off, y: n.y + off, groupId: n.groupId ? groupIdMap.get(n.groupId) || null : null };
    });
    const newGroups = snap.groups.map((g) => ({
      ...g,
      id: groupIdMap.get(g.id) || uid(),
      nodeIds: g.nodeIds.map((nid) => idMap.get(nid) || nid),
    }));
    const newEdges = snap.edges.map((e) => ({
      ...e,
      id: uid(),
      source: idMap.get(e.source) || e.source,
      target: idMap.get(e.target) || e.target,
    }));
    updateData((d) => {
      d.nodes.push(...newNodes);
      d.edges.push(...newEdges);
      d.groups.push(...newGroups);
    });
    setSelectedNodeIds(newNodes.map((n) => n.id));
    setSelectedEdgeIds([]);
    return newNodes;
  };

  const pasteClipboard = () => {
    const snap = nodeClipboardRef.current;
    if (!snap || readonly || preview) return false;
    pasteCountRef.current += 1;
    pasteSnapshot(snap, pasteCountRef.current);
    lastInternalPasteRef.current = Date.now();
    return true;
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      const tag = target.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') {
        e.preventDefault();
        redo();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'c') {
        if (selectedNodeIds.length > 0 && copySelection()) e.preventDefault();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'x') {
        if (!readonly && selectedNodeIds.length > 0 && copySelection()) {
          e.preventDefault();
          deleteSelection();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'v') {
        if (!readonly && nodeClipboardRef.current && pasteClipboard()) e.preventDefault();
        return;
      }
      // C: 노드 연결 도구 토글
      if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === 'c') {
        if (readonly || preview) return;
        e.preventDefault();
        setConnectMode((v) => !v);
        setPanMode(false);
        setPendingSource(null);
        return;
      }
      if (e.key === 'Delete' || e.key === 'Backspace') {
        if (selectedNodeIds.length > 0 || selectedEdgeIds.length > 0) {
          e.preventDefault();
          deleteSelection();
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedNodeIds, selectedEdgeIds, data, readonly]);

  const duplicateSelection = () => {
    if (readonly || selectedNodes.length === 0) return;
    const snap = snapshotSelection();
    if (!snap) return;
    pasteSnapshot(snap, 1);
  };

  const applyZOrder = (mode: 'front' | 'back' | 'forward' | 'backward') => {
    if (readonly || selectedNodeIds.length === 0) return;
    updateData((d) => {
      const ids = new Set(selectedNodeIds);
      if (mode === 'front' || mode === 'back') {
        const zs = d.nodes.map((n) => n.z);
        const maxZ = Math.max(...zs, 0);
        const minZ = Math.min(...zs, 0);
        let counter = 0;
        d.nodes.forEach((n) => {
          if (ids.has(n.id)) {
            counter += 1;
            n.z = mode === 'front' ? maxZ + counter : minZ - counter;
          }
        });
        return;
      }
      const sorted = [...d.nodes].sort((a, b) => a.z - b.z);
      const selSorted = sorted.filter((n) => ids.has(n.id));
      const order = mode === 'forward' ? [...selSorted].reverse() : selSorted;
      order.forEach((sel) => {
        const idx = sorted.findIndex((n) => n.id === sel.id);
        const swapIdx = mode === 'forward' ? idx + 1 : idx - 1;
        if (swapIdx < 0 || swapIdx >= sorted.length) return;
        const other = sorted[swapIdx];
        if (ids.has(other.id)) return;
        const tmp = sel.z;
        const targetSel = d.nodes.find((n) => n.id === sel.id)!;
        const targetOther = d.nodes.find((n) => n.id === other.id)!;
        targetSel.z = other.z;
        targetOther.z = tmp;
        const tmpNode = sorted[idx];
        sorted[idx] = sorted[swapIdx];
        sorted[swapIdx] = tmpNode;
      });
    });
  };

  const groupSelected = () => {
    if (readonly || selectedNodes.length < 2) return;
    const groupIds = [...new Set(selectedNodes.map((n) => n.groupId).filter(Boolean))] as string[];
    if (groupIds.length > 1) {
      window.alert('여러 그룹의 노드가 포함되어 있습니다. 한 그룹과 그룹에 속하지 않은 노드만 함께 선택해주세요.');
      return;
    }
    if (groupIds.length === 1) {
      // 한 그룹이 포함된 선택이면 그룹에 속하지 않은 노드만 그 그룹에 포함한다
      const gid = groupIds[0];
      const ungrouped = selectedNodes.filter((n) => !n.groupId);
      if (ungrouped.length === 0) {
        window.alert('이미 이 그룹의 노드만 선택되어 있습니다.');
        return;
      }
      updateData((d) => {
        const gr = d.groups.find((g) => g.id === gid);
        if (!gr) return;
        ungrouped.forEach((n) => {
          const node = d.nodes.find((x) => x.id === n.id);
          if (node) node.groupId = gid;
          if (!gr.nodeIds.includes(n.id)) gr.nodeIds.push(n.id);
        });
      });
      return;
    }
    const gid = uid();
    updateData((d) => {
      d.nodes.forEach((n) => {
        if (selectedNodeIds.includes(n.id)) n.groupId = gid;
      });
      d.groups.push({ id: gid, name: `그룹 ${d.groups.length + 1}`, nodeIds: [...selectedNodeIds] });
    });
  };

  const renameGroup = (gid: string, name: string) => {
    if (readonly) return;
    updateData(
      (d) => {
        const gr = d.groups.find((x) => x.id === gid);
        if (gr) gr.name = name;
      },
      { key: `group:${gid}` },
    );
  };

  const commitGroupNameEdit = (gid: string) => {
    const next = groupNameDraft.trim();
    setEditingGroupId(null);
    if (next) renameGroup(gid, next);
  };

  const ungroup = (gid: string) => {
    if (readonly) return;
    updateData((d) => {
      d.nodes.forEach((n) => {
        if (n.groupId === gid) n.groupId = null;
      });
      d.groups = d.groups.filter((g) => g.id !== gid);
    });
  };

  /* ---------- 애니메이션 ---------- */

  const animValid = (anim: AnimationDef): boolean => {
    if (!data) return false;
    return buildRoute(anim, data).valid;
  };

  const createAnimationFromSelection = () => {
    if (readonly || selectedNodes.length < 2) {
      window.alert('애니메이션 경로를 만들 노드를 2개 이상 순서대로 선택하세요.');
      return;
    }
    const edgeIds = selectedNodeIds.slice(1).map((toId, idx) => {
      const fromId = selectedNodeIds[idx];
      const found =
        (data?.edges || []).find((e) => e.source === fromId && e.target === toId) ||
        (data?.edges || []).find((e) => e.source === toId && e.target === fromId);
      return found ? found.id : null;
    });
    const anim: AnimationDef = {
      id: uid(),
      name: `애니메이션 ${(data?.animations.length || 0) + 1}`,
      moving: { kind: 'icon', label: '▶', text: '' },
      path: { kind: 'custom', edgeId: null, nodeIds: [...selectedNodeIds], edgeIds },
      speed: 1,
    };
    updateData((d) => {
      d.animations.push(anim);
    });
    setTab('anim');
  };

  const createAnimationFromEdge = () => {
    if (readonly || !selectedEdge) return;
    const anim: AnimationDef = {
      id: uid(),
      name: `연결선 따라 이동`,
      moving: { kind: 'dot', label: '●', text: '' },
      path: { kind: 'edge', edgeId: selectedEdge.id, nodeIds: [selectedEdge.source, selectedEdge.target] },
      speed: 1,
    };
    updateData((d) => {
      d.animations.push(anim);
    });
    setTab('anim');
  };

  const createAnimationFromEdges = () => {
    if (readonly || !data || selectedEdgeIds.length === 0) return;
    const edges = data.edges.filter((e) => selectedEdgeIds.includes(e.id));
    if (edges.length === 0) return;
    const adjacency = new Map<string, DiagramEdge[]>();
    edges.forEach((e) => {
      adjacency.set(e.source, [...(adjacency.get(e.source) || []), e]);
      adjacency.set(e.target, [...(adjacency.get(e.target) || []), e]);
    });
    const nodesInEdges = Array.from(adjacency.keys());
    const start = [...nodesInEdges].sort((a, b) => (adjacency.get(a)?.length || 0) - (adjacency.get(b)?.length || 0))[0];
    const seq: string[] = [start];
    const used = new Set<string>();
    const orderedEdgeIds: string[] = [];
    let current = start;
    while (used.size < edges.length) {
      const nextEdge = (adjacency.get(current) || []).find((e) => !used.has(e.id));
      if (!nextEdge) break;
      used.add(nextEdge.id);
      orderedEdgeIds.push(nextEdge.id);
      const nextNode = nextEdge.source === current ? nextEdge.target : nextEdge.source;
      if (seq.includes(nextNode)) break;
      seq.push(nextNode);
      current = nextNode;
    }
    if (used.size !== edges.length || seq.length !== edges.length + 1) {
      window.alert('선택한 연결선이 하나의 체인(노드-연결선-노드…) 형태로 연결되어 있지 않습니다.');
      return;
    }
    const anim: AnimationDef = {
      id: uid(),
      name: `연결선 체인 애니메이션 ${(data.animations.length || 0) + 1}`,
      moving: { kind: 'icon', label: '▶', text: '' },
      path: { kind: 'custom', edgeId: null, nodeIds: seq, edgeIds: orderedEdgeIds },
      speed: 1,
    };
    updateData((d) => {
      d.animations.push(anim);
    });
    setTab('anim');
  };

  const updateAnim = (id: string, fn: (a: AnimationDef) => void) => {
    updateData(
      (d) => {
        const a = d.animations.find((x) => x.id === id);
        if (a) fn(a);
      },
      { key: `anim:${id}` },
    );
  };

  // 개별 애니메이션의 단계(노드 순서)를 교체하고 구간별 연결선을 다시 계산한다
  const setAnimPathNodes = (animId: string, nodeIds: string[], restarts?: boolean[], stepLabels?: (string | null)[]) => {
    updateData(
      (d) => {
        const a = d.animations.find((x) => x.id === animId);
        if (!a) return;
        a.path.nodeIds = nodeIds;
        const effectiveRestarts = restarts ?? a.path.restarts ?? [];
        a.path.edgeIds = nodeIds.slice(1).map((toId, idx) => {
          // 재시작 구간은 연결선이 있어도 끊어서 이동하므로 edgeId를 null로 남긴다
          if (effectiveRestarts[idx]) return null;
          const fromId = nodeIds[idx];
          const found =
            d.edges.find((e) => e.source === fromId && e.target === toId) ||
            d.edges.find((e) => e.source === toId && e.target === fromId);
          return found ? found.id : null;
        });
        const segCount = Math.max(0, nodeIds.length - 1);
        const srcRestarts = restarts ?? a.path.restarts ?? [];
        a.path.restarts = Array.from({ length: segCount }, (_, i) => Boolean(srcRestarts[i]));
        const srcLabels = stepLabels ?? a.path.stepLabels ?? [];
        a.path.stepLabels = Array.from({ length: segCount }, (_, i) => srcLabels[i] || null);
        if (a.path.kind === 'edge') a.path.kind = 'custom';
      },
      { key: `anim:${animId}` },
    );
  };

  // 선택된 노드(선택 순서대로) 또는 선택된 연결선을 애니메이션 단계 끝에 추가한다.
  // 연결선을 선택하면 그 구간을 통째로 이어 붙이고, 시작 부분은 순간이동으로 끊어서 들어간다.
  const addSelectedAsSteps = (anim: AnimationDef) => {
    if (readonly || !data) return;
    const current = anim.path.nodeIds;
    const last = current[current.length - 1];
    let toAdd: string[] = [];
    let restartSegment = -1;
    if (selectedNodes.length > 0) {
      toAdd = selectedNodes.map((n) => n.id);
      // 마지막 단계와 겹치는 부분은 중복 추가하지 않는다 (예: 1→2 뒤에 2,3 선택 시 1→2→3)
      const maxOverlap = Math.min(current.length, toAdd.length);
      for (let k = maxOverlap; k > 0; k--) {
        if (current.slice(-k).every((id, i) => id === toAdd[i])) {
          toAdd = toAdd.slice(k);
          break;
        }
      }
      // 이미 지난 단계로 되돌아가는 노드가 앞에 있으면 빼고 이어 붙인다 (마지막 하나는 재방문으로 유지)
      while (toAdd.length > 1 && current.includes(toAdd[0])) toAdd = toAdd.slice(1);
    } else if (selectedEdgeIds.length === 1) {
      const e = data.edges.find((x) => x.id === selectedEdgeIds[0]);
      if (e) {
        if (last === e.source) {
          toAdd = [e.target];
        } else if (last === e.target) {
          // 양방향(무방향 포함) 연결선이면 반대쪽 끝을 이어 붙여 왔다갔다 할 수 있게 한다
          if (e.arrow !== 'one') toAdd = [e.source];
        } else {
          // 현재 끝과 이어지지 않은 연결선이면 시작 노드로 순간이동한 뒤 구간을 따라 이동한다
          toAdd = [e.source, e.target];
          restartSegment = current.length - 1;
        }
      }
    }
    if (toAdd.length === 0) return;
    const baseRestarts = Array.from({ length: Math.max(0, current.length - 1) }, (_, i) => Boolean(anim.path.restarts?.[i]));
    if (restartSegment >= 0) baseRestarts[restartSegment] = true;
    setAnimPathNodes(anim.id, [...current, ...toAdd], baseRestarts);
  };

  const buildSteps = (animIds: string[]): PreviewStep[] => {
    if (!data) return [];
    const steps: PreviewStep[] = [];
    animIds.forEach((aid) => {
      const anim = data.animations.find((a) => a.id === aid);
      if (!anim) return;
      const route = buildRoute(anim, data);
      if (!route.valid) return;
      const ids = anim.path.kind === 'edge' ? anim.path.nodeIds : anim.path.nodeIds;
      ids.forEach((nid, idx) => {
        const node = nodeMap.get(nid);
        if (!node) return;
        steps.push({
          animId: aid,
          animName: anim.name,
          nodeId: nid,
          label: `${anim.name} · ${idx + 1}/${ids.length} ${node.title}`,
          animStepIdx: idx,
          point: nodeCenter(node),
        });
      });
    });
    return steps;
  };

  const cancelAnim = () => {
    animTokenRef.current += 1;
  };

  const animateToStep = (targetIdx: number) => {
    const steps = stepsRef.current;
    if (steps.length === 0) return;
    const idx = Math.max(0, Math.min(steps.length - 1, targetIdx));
    const fromIdx = stepIdxRef.current;
    const fromStep = steps[fromIdx];
    const toStep = steps[idx];
    stepIdxRef.current = idx;
    setStepIdx(idx);
    const dxMove = toStep.point.x - (fromStep?.point.x ?? toStep.point.x);
    const dyMove = toStep.point.y - (fromStep?.point.y ?? toStep.point.y);
    setTravelDir(
      Math.abs(dxMove) >= Math.abs(dyMove)
        ? dxMove < 0
          ? 'backward'
          : 'forward'
        : idx >= fromIdx
          ? 'forward'
          : 'backward',
    );
    setIsMoving(false);
    if (!iconPosRef.current) {
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      return;
    }
    if (idx === fromIdx) return;
    // 이전 단계로 돌아갈 때는 애니메이션 없이 원래 위치로 즉시 복귀한다
    if (idx < fromIdx) {
      animTokenRef.current += 1;
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      return;
    }
    // 서로 다른 애니메이션 그룹으로 넘어갈 때는 신호 아이콘이 그룹 사이를 이동하지 않는다
    if (fromStep && toStep.animId !== fromStep.animId) {
      setTravelDir(null);
      animTokenRef.current += 1;
      lastDurationRef.current = 200;
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      return;
    }
    if (!data) return;
    const token = ++animTokenRef.current;
    let travel: Pt[] = [];
    if (idx === 0 && toStep.animId === steps[0].animId) {
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      return;
    }
    if (fromStep && fromStep.animId === toStep.animId) {
      const anim = data.animations.find((a) => a.id === toStep.animId);
      if (anim) {
        // 기존 연결선이 있으면 그 곡선을 따라 이동한다
        const route = buildRoute(anim, data);
        const lo = Math.min(fromStep.animStepIdx, toStep.animStepIdx);
        const hi = Math.max(fromStep.animStepIdx, toStep.animStepIdx);
        // 연결선이 없는 구간이 섞여 있으면 직선으로 이동하지 않고 끊어서 순간이동한다
        if (route.segmentHasEdge.slice(lo, hi).some((h) => !h)) {
          animTokenRef.current += 1;
          lastDurationRef.current = 200;
          setTravelDir(null);
          iconPosRef.current = toStep.point;
          setIconPos(toStep.point);
          return;
        }
        // 재시작 구간이 섞여 있으면 여러 구간을 한 번에 건너뛰지 않고, 인접 구간이면 시작으로 순간이동한 뒤 따라 이동한다
        const restartRel = route.segmentRestarts.slice(lo, hi).findIndex(Boolean);
        if (restartRel >= 0 && hi - lo === 1) {
          iconPosRef.current = route.centers[lo];
          setIconPos(route.centers[lo]);
        } else if (restartRel >= 0) {
          animTokenRef.current += 1;
          lastDurationRef.current = 200;
          setTravelDir(null);
          iconPosRef.current = toStep.point;
          setIconPos(toStep.point);
          return;
        }
        travel = route.points.slice(route.stepIndices[lo], route.stepIndices[hi] + 1);
        if (idx < fromIdx) travel = [...travel].reverse();
      }
    }
    if (travel.length === 0) {
      const anim = data.animations.find((a) => a.id === toStep.animId);
      const route = anim ? buildRoute(anim, data) : null;
      travel = route
        ? [iconPosRef.current, ...route.points.slice(0, route.stepIndices[toStep.animStepIdx] + 1)]
        : [iconPosRef.current, toStep.point];
    }
    if (travel.length < 2) {
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      return;
    }
    const animSpeed = data.animations.find((a) => a.id === toStep.animId)?.speed || 1;
    const effective = speed * animSpeed;
    const totalDist = polylineLength(travel);
    const duration = Math.max(420, Math.min(1800, (totalDist * 2.8) / Math.max(0.1, effective)));
    lastDurationRef.current = duration;
    let startedAt: number | null = null;
    const frame = (ts: number) => {
      if (token !== animTokenRef.current) return;
      if (!startedAt) startedAt = ts;
      const t = Math.min(1, (ts - startedAt) / duration);
      const eased = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
      const p = pointAlongPolyline(travel, eased);
      iconPosRef.current = p;
      setIconPos(p);
      if (t < 1) requestAnimationFrame(frame);
      else {
        iconPosRef.current = toStep.point;
        setIconPos(toStep.point);
        setIsMoving(false);
      }
    };
    setIsMoving(true);
    requestAnimationFrame(frame);
    // 백그라운드 탭에서 rAF가 멈추는 경우에도 목적지에 확실히 도착하도록 보장
    window.setTimeout(() => {
      if (token !== animTokenRef.current) return;
      iconPosRef.current = toStep.point;
      setIconPos(toStep.point);
      setIsMoving(false);
    }, duration + 80);
  };

  const manualStep = (idx: number) => {
    setAutoPlay(false);
    stepPhaseRef.current = 'forward';
    animateToStep(idx);
  };

  const startPreview = (animIds: string[]) => {
    if (!data) return;
    const validIds = animIds.filter((id) => {
      const a = data.animations.find((x) => x.id === id);
      return a ? buildRoute(a, data).valid : false;
    });
    if (validIds.length === 0) {
      window.alert('재생할 수 있는 애니메이션이 없습니다. 참조하는 노드/연결선이 삭제되지 않았는지 확인하세요.');
      return;
    }
    cancelAnim();
    setEditIconAnimId(null);
    setEditTargetNodeId(null);
    setEditStartNodeId(null);
    setEditActiveSeg(null);
    const steps = buildSteps(validIds);
    stepsRef.current = steps;
    setPreviewSteps(steps);
    setPreviewAnimIds(validIds);
    setDisabledAnimIds([]);
    setCollapsedAnimIds([]);
    setTravelDir(null);
    setIsMoving(false);
    stepPhaseRef.current = 'forward';
    setAutoPlay(false);
    stepIdxRef.current = 0;
    setStepIdx(0);
    if (steps[0]) {
      iconPosRef.current = steps[0].point;
      setIconPos(steps[0].point);
    }
    setPreview(true);
  };

  // 편집 화면의 단계 칩 클릭 시 프리뷰 모드로 들어가지 않고, 편집 캔버스에서 그 단계 구간만 보여준다
  const previewToStep = (animId: string, idx: number) => {
    if (!data || preview) return;
    const a = data.animations.find((x) => x.id === animId);
    if (!a) return;
    const route = buildRoute(a, data);
    if (!route.valid || route.centers.length === 0) return;
    const target = Math.max(0, Math.min(route.centers.length - 1, idx));
    const token = ++animTokenRef.current;
    setEditIconAnimId(animId);
    setEditTargetNodeId(a.path.nodeIds[target] || null);
    setEditStartNodeId(target > 0 ? a.path.nodeIds[target - 1] || null : null);
    setEditActiveSeg(target > 0 ? { animId, segIdx: target - 1 } : null);
    const startCenter = target > 0 ? route.centers[target - 1] : route.centers[0];
    iconPosRef.current = startCenter;
    setIconPos(startCenter);
    setIsMoving(false);
    const finish = () => {
      window.setTimeout(() => {
        if (token !== animTokenRef.current) return;
        setEditIconAnimId(null);
        setEditTargetNodeId(null);
        setEditStartNodeId(null);
        setEditActiveSeg(null);
        setIconPos(null);
        iconPosRef.current = null;
      }, 650);
    };
    if (target === 0) {
      setTravelDir(null);
      finish();
      return;
    }
    // 이 구간의 연결선이 없으면 직선으로 이동하지 않고 끊어서 순간이동한다
    if (!route.segmentHasEdge[target - 1]) {
      setTravelDir(null);
      iconPosRef.current = route.centers[target];
      setIconPos(route.centers[target]);
      finish();
      return;
    }
    const travel = route.points.slice(route.stepIndices[target - 1], route.stepIndices[target] + 1);
    if (travel.length < 2) {
      finish();
      return;
    }
    const from = route.centers[target - 1];
    const to = route.centers[target];
    setTravelDir(
      Math.abs(to.x - from.x) >= Math.abs(to.y - from.y) ? (to.x < from.x ? 'backward' : 'forward') : 'forward',
    );
    const effective = speed * (a.speed || 1);
    const duration = Math.max(420, Math.min(1800, (polylineLength(travel) * 2.8) / Math.max(0.1, effective)));
    let startedAt: number | null = null;
    const frame = (ts: number) => {
      if (token !== animTokenRef.current) return;
      if (!startedAt) startedAt = ts;
      const t = Math.min(1, (ts - startedAt) / duration);
      const eased = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
      const p = pointAlongPolyline(travel, eased);
      iconPosRef.current = p;
      setIconPos(p);
      if (t < 1) requestAnimationFrame(frame);
      else {
        iconPosRef.current = to;
        setIconPos(to);
        setIsMoving(false);
        finish();
      }
    };
    setIsMoving(true);
    requestAnimationFrame(frame);
    window.setTimeout(() => {
      if (token !== animTokenRef.current) return;
      iconPosRef.current = to;
      setIconPos(to);
      setIsMoving(false);
      finish();
    }, duration + 80);
  };

  const exitPreview = () => {
    cancelAnim();
    setAutoPlay(false);
    setPreview(false);
  };

  // 프리뷰 재생 순서에서 애니메이션 그룹을 이동한다
  const moveAnimTo = (animId: string, toIndex: number) => {
    const from = previewAnimIds.indexOf(animId);
    if (from < 0) return;
    const to = Math.max(0, Math.min(previewAnimIds.length - 1, toIndex));
    if (from === to) return;
    const next = [...previewAnimIds];
    next.splice(from, 1);
    next.splice(to, 0, animId);
    const curAnimId = previewSteps[stepIdx]?.animId;
    const curAnimStep = previewSteps[stepIdx]?.animStepIdx;
    setPreviewAnimIds(next);
    const newSteps = buildSteps(next.filter((id) => !disabledAnimIds.includes(id)));
    stepsRef.current = newSteps;
    setPreviewSteps(newSteps);
    const found = newSteps.findIndex((s) => s.animId === curAnimId && s.animStepIdx === curAnimStep);
    const targetIdx = found >= 0 ? found : 0;
    stepIdxRef.current = targetIdx;
    setStepIdx(targetIdx);
    if (newSteps[targetIdx]) {
      iconPosRef.current = newSteps[targetIdx].point;
      setIconPos(newSteps[targetIdx].point);
    }
  };

  // 프리뷰에서 애니메이션 그룹 활성화/비활성화
  const toggleAnimGroup = (animId: string) => {
    const disabling = !disabledAnimIds.includes(animId);
    const nextDisabled = disabling
      ? [...disabledAnimIds, animId]
      : disabledAnimIds.filter((id) => id !== animId);
    setDisabledAnimIds(nextDisabled);
    cancelAnim();
    const enabledIds = previewAnimIds.filter((id) => !nextDisabled.includes(id));
    const newSteps = buildSteps(enabledIds);
    stepsRef.current = newSteps;
    setPreviewSteps(newSteps);
    stepPhaseRef.current = 'forward';
    if (newSteps.length === 0) {
      stepIdxRef.current = 0;
      setStepIdx(0);
      iconPosRef.current = null;
      setIconPos(null);
      return;
    }
    const curAnimId = previewSteps[stepIdx]?.animId;
    const curAnimStep = previewSteps[stepIdx]?.animStepIdx;
    let found = newSteps.findIndex((s) => s.animId === curAnimId && s.animStepIdx === curAnimStep);
    if (found < 0) {
      found = 0;
      const curGroupIdx = previewAnimIds.indexOf(animId);
      for (let gi = curGroupIdx + 1; gi < previewAnimIds.length; gi++) {
        const cand = newSteps.findIndex((s) => s.animId === previewAnimIds[gi]);
        if (cand >= 0) {
          found = cand;
          break;
        }
      }
    }
    stepIdxRef.current = found;
    setStepIdx(found);
    iconPosRef.current = newSteps[found].point;
    setIconPos(newSteps[found].point);
  };

  // 자동 재생: 처음부터 반복(순서대로 처음부터) 또는 단계 반복(그 단계를 반복 재생)
  useEffect(() => {
    if (!preview || !autoPlay || previewSteps.length < 2) return;
    const timer = window.setTimeout(() => {
      const last = previewSteps.length - 1;
      if (loopMode === 'none') {
        if (stepIdx >= last) setAutoPlay(false);
        else animateToStep(stepIdx + 1);
      } else if (loopMode === 'repeat') {
        animateToStep(stepIdx >= last ? 0 : stepIdx + 1);
      } else {
        // 단계 반복: 방금 재생한 구간을 그 자리에서 다시 재생 (왔다갔다 아님)
        const phase = stepPhaseRef.current;
        if (phase === 'repeatBack' && stepIdx > 0) {
          stepPhaseRef.current = 'repeatFwd';
          const backTarget = previewSteps[stepIdx - 1];
          animTokenRef.current += 1;
          stepIdxRef.current = stepIdx - 1;
          setStepIdx(stepIdx - 1);
          iconPosRef.current = backTarget.point;
          setIconPos(backTarget.point);
          setIsMoving(false);
        } else if (phase === 'repeatFwd') {
          // 구간을 계속 반복한다 (자동으로는 다음 단계로 넘어가지 않음)
          stepPhaseRef.current = 'repeatBack';
          animateToStep(stepIdx + 1);
        } else {
          stepPhaseRef.current = 'repeatBack';
          animateToStep(stepIdx >= last ? 0 : stepIdx + 1);
          if (stepIdx >= last) stepPhaseRef.current = 'forward';
        }
      }
    }, lastDurationRef.current + 500);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preview, autoPlay, stepIdx, previewSteps, loopMode, speed]);

  /* ---------- 내보내기 ---------- */

  const downloadBlob = (filename: string, blob: Blob) => {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 4000);
  };

  const selectionBounds = () => {
    if (selectedNodes.length === 0) return null;
    const minX = Math.min(...selectedNodes.map((n) => n.x)) - 24;
    const minY = Math.min(...selectedNodes.map((n) => n.y)) - 24;
    const maxX = Math.max(...selectedNodes.map((n) => n.x + n.w)) + 24;
    const maxY = Math.max(...selectedNodes.map((n) => n.y + n.h + (n.url && n.type !== 'link' ? 48 : 0))) + 24;
    return { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
  };

  const visibleBounds = () => {
    const container = canvasRef.current;
    const cam = cameraRef.current;
    const w = container?.clientWidth || 1200;
    const h = container?.clientHeight || 700;
    return { x: (0 - cam.x) / cam.zoom, y: (0 - cam.y) / cam.zoom, w: w / cam.zoom, h: h / cam.zoom };
  };

  // 무한 캔버스의 스테이지를 내보내기 범위만큼 잘라 오프스크린에 복제해 캡처 대상으로 만든다
  const prepareExportElement = (bounds: { x: number; y: number; w: number; h: number }) => {
    const stage = worldRef.current;
    if (!stage) return null;
    const wrapper = document.createElement('div');
    wrapper.style.cssText = `position:fixed;left:0;top:0;transform:translateX(-100000px);width:${bounds.w}px;height:${bounds.h}px;overflow:hidden;background:#ffffff;`;
    const clone = stage.cloneNode(true) as HTMLElement;
    clone.style.cssText = `position:absolute;left:${-bounds.x}px;top:${-bounds.y}px;width:${bounds.w}px;height:${bounds.h}px;transform:none;overflow:visible;`;
    // 캡처에는 선택되지 않은 상태의 모양으로 남는다: 선택 표시 클래스·핸들과 선택 강조 요소를 제거한다
    clone.querySelectorAll('.node-card.selected, .node-card.connect-pending').forEach((el) => {
      el.classList.remove('selected', 'connect-pending');
    });
    clone.querySelectorAll('.node-resize-handle').forEach((el) => el.remove());
    clone.querySelectorAll('[data-export-exclude]').forEach((el) => el.remove());
    clone.querySelectorAll('path').forEach((p) => {
      if (p.getAttribute('stroke') === '#4f46e5') {
        p.setAttribute('stroke', 'url(#edgeGrad)');
        p.setAttribute('stroke-width', '3.2');
      }
    });
    wrapper.appendChild(clone);
    document.body.appendChild(wrapper);
    return wrapper;
  };

  const doExport = async (scope: 'full' | 'selection', format: 'png' | 'jpg' | 'svg' | 'pdf' | 'json') => {
    setExportOpen(false);
    if (!data) return;
    if (format === 'json') {
      downloadBlob(`${title || 'diagram'}.json`, new Blob([JSON.stringify({ title, data }, null, 2)], { type: 'application/json' }));
      return;
    }
    if (!worldRef.current) return;
    const bounds = scope === 'selection' ? selectionBounds() : contentBounds(data) || visibleBounds();
    if (scope === 'selection' && !bounds) {
      window.alert('내보낼 노드를 먼저 선택하세요.');
      return;
    }
    if (!bounds) return;
    setExporting(true);
    let wrapper: HTMLDivElement | null = null;
    try {
      const selectedIds = new Set(selectedNodeIds);
      const filter = (node: Node): boolean => {
        const element = node as HTMLElement;
        const ds = element.dataset;
        if (!ds) return true;
        if (ds.nodeId) return scope === 'full' || selectedIds.has(ds.nodeId);
        if (ds.edgeLayer !== undefined) return scope === 'full' || selectedNodes.length >= 2;
        if (ds.routeLayer !== undefined || ds.exportExclude !== undefined) return false;
        if (ds.groupBox !== undefined) return scope === 'full';
        return true;
      };
      const baseName = title || 'diagram';
      wrapper = prepareExportElement(bounds);
      if (!wrapper) throw new Error('내보내기 준비 실패');
      await new Promise((r) => window.setTimeout(r, 80));
      // 캡처용 복제본의 화면 밖 배치(transform)를 제거해 내용이 원점에 그려지게 한다
      const captureStyle = { left: '0px', top: '0px', position: 'absolute', transform: 'none' } as const;
      if (format === 'svg') {
        const svgDataUrl = await toSvg(wrapper, { filter, backgroundColor: '#ffffff', style: captureStyle });
        const svgText = svgDataUrl.startsWith('data:')
          ? decodeURIComponent(svgDataUrl.slice(svgDataUrl.indexOf(',') + 1))
          : svgDataUrl;
        downloadBlob(`${baseName}.svg`, new Blob([svgText], { type: 'image/svg+xml' }));
      } else if (format === 'png' || format === 'jpg') {
        const maker = format === 'png' ? toPng : toJpeg;
        const dataUrl = await maker(wrapper, { filter, pixelRatio: 2, backgroundColor: '#ffffff', quality: 0.92, style: captureStyle });
        const a = document.createElement('a');
        a.href = dataUrl;
        a.download = `${baseName}.${format}`;
        a.click();
      } else if (format === 'pdf') {
        const dataUrl = await toJpeg(wrapper, { filter, pixelRatio: 2, backgroundColor: '#ffffff', quality: 0.92, style: captureStyle });
        const w = bounds.w;
        const h = bounds.h;
        const pdf = new jsPDF({ orientation: w >= h ? 'landscape' : 'portrait', unit: 'px', format: [w, h], hotfixes: ['px_scaling'] });
        pdf.addImage(dataUrl, 'JPEG', 0, 0, w, h);
        downloadBlob(`${baseName}.pdf`, pdf.output('blob'));
      }
    } catch (e) {
      window.alert(e instanceof Error ? `내보내기 실패: ${e.message}` : '내보내기 실패');
    } finally {
      wrapper?.remove();
      setExporting(false);
    }
  };

  /* ---------- 렌더링 보조 ---------- */

  const groupBBoxes = useMemo(() => {
    if (!data) return new Map<string, { x: number; y: number; w: number; h: number }>();
    const map = new Map<string, { x: number; y: number; w: number; h: number }>();
    data.groups.forEach((g) => {
      const nodes = g.nodeIds.map((id) => nodeMap.get(id)).filter(Boolean) as DiagramNode[];
      if (nodes.length === 0) return;
      const minX = Math.min(...nodes.map((n) => n.x)) - 22;
      const minY = Math.min(...nodes.map((n) => n.y)) - 22;
      const maxX = Math.max(...nodes.map((n) => n.x + n.w)) + 22;
      const maxY = Math.max(...nodes.map((n) => n.y + n.h)) + 22;
      map.set(g.id, { x: minX, y: minY, w: maxX - minX, h: maxY - minY });
    });
    return map;
  }, [data, nodeMap]);

  const routeInfos = useMemo(() => {
    if (!data) return new Map<string, RouteInfo>();
    const map = new Map<string, RouteInfo>();
    data.animations.forEach((a) => map.set(a.id, buildRoute(a, data)));
    return map;
  }, [data]);

  // 애니메이션 이름 라벨 위치: 노드/연결선 라벨/다른 라벨과 겹치지 않는 후보를 고른다
  const routeLabelPlacements = useMemo(() => {
    const result = new Map<string, Pt>();
    if (!data) return result;
    type Rect = { x: number; y: number; w: number; h: number };
    const obstacles: Rect[] = [];
    data.nodes.forEach((n) => obstacles.push({ x: n.x - 6, y: n.y - 6, w: n.w + 12, h: n.h + 12 }));
    data.edges.forEach((e) => {
      const lr = edgeLabelRect(e, nodeMap, data);
      if (lr) obstacles.push({ x: lr.x - lr.w / 2, y: lr.y - lr.h / 2, w: lr.w, h: lr.h });
    });
    const overlapArea = (a: Rect, b: Rect) => {
      const ox = Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x));
      const oy = Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));
      return ox * oy;
    };
    const currentId = preview ? previewSteps[stepIdx]?.animId : undefined;
    const animsToShow = preview
      ? data.animations.filter((a) => a.id === currentId)
      : data.animations;
    animsToShow.forEach((anim) => {
      const route = routeInfos.get(anim.id);
      if (!route?.valid || route.points.length < 2) return;
      const w = Math.ceil(anim.name.length * 13 + 28);
      const h = 28;
      let best: Pt | null = null;
      let bestScore = Infinity;
      const fractions = [0.5, 0.35, 0.65, 0.2, 0.8, 0.12, 0.88];
      const offsets = [26, -26, 42, -42, 16, -16, 0];
      fractions.forEach((f) => {
        const p = pointAlongPolyline(route.points, f);
        const idxf = Math.round(f * (route.points.length - 1));
        const p0 = route.points[Math.max(0, idxf - 2)];
        const p1 = route.points[Math.min(route.points.length - 1, idxf + 2)];
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        const len = Math.hypot(dx, dy) || 1;
        dx /= len;
        dy /= len;
        let nx = -dy;
        let ny = dx;
        if (ny > 0) {
          nx = -nx;
          ny = -ny;
        }
        offsets.forEach((off) => {
          const cx = p.x + nx * off;
          const cy = p.y + ny * off;
          const rect: Rect = { x: cx - w / 2, y: cy - h / 2, w, h };
          let score = 0;
          obstacles.forEach((o) => {
            score += overlapArea(rect, o);
          });
          if (score < bestScore - 0.001) {
            bestScore = score;
            best = { x: cx, y: cy };
          }
        });
      });
      const chosen = best as Pt | null;
      if (chosen) {
        result.set(anim.id, chosen);
        obstacles.push({ x: chosen.x - w / 2, y: chosen.y - h / 2, w, h });
      }
    });
    return result;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data, nodeMap, routeInfos, preview, stepIdx]);

  // animateToStep 가 최신 iconPos 를 쓰도록 preview 진입 시 위치 동기화
  useEffect(() => {
    if (preview && iconPos) iconPosRef.current = iconPos;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preview]);

  const renderNodeContent = (node: DiagramNode) => {
    // 어떤 노드 타입이든 URL이 있으면 링크 칩을 표시한다
    const urlChip = node.url ? (
      <a
        className="node-url"
        href={node.url}
        target="_blank"
        rel="noopener noreferrer"
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => e.stopPropagation()}
      >
        🔗 {node.url}
      </a>
    ) : null;
    if (node.type === 'image') {
      return (
        <>
          <div className="node-title">
            <span className="node-type-chip">▣</span> {node.title}
          </div>
          {node.assetId ? (
            <img className="node-img" src={`/api/assets/${node.assetId}`} alt={node.title} draggable={false} style={node.url ? { height: 'calc(100% - 60px)' } : undefined} />
          ) : (
            <div className="node-placeholder" style={node.url ? { height: 'calc(100% - 66px)', minHeight: 0 } : undefined}>이미지를 업로드하거나 붙여넣으세요</div>
          )}
          {urlChip}
        </>
      );
    }
    if (node.type === 'svg') {
      const clean = node.svgCode ? sanitizeSvg(node.svgCode) : '';
      return (
        <>
          <div className="node-title">
            <span className="node-type-chip teal">&lt;/&gt;</span> {node.title}
          </div>
          {clean ? (
            <div className="node-svg-wrap" style={node.url ? { height: 'calc(100% - 60px)' } : undefined} dangerouslySetInnerHTML={{ __html: clean }} />
          ) : (
            <div className="node-placeholder" style={node.url ? { height: 'calc(100% - 66px)', minHeight: 0 } : undefined}>SVG를 붙여넣거나 코드를 입력하세요</div>
          )}
          {urlChip}
        </>
      );
    }
    if (node.type === 'icon') {
      return (
        <>
          <div className="node-title">
            <span className="node-type-chip">{node.icon || '★'}</span> {node.title}
          </div>
          <div className="node-icon-big" style={node.url ? { fontSize: 18, marginTop: 0 } : undefined}>{node.icon || '★'}</div>
          {node.text && <div className="node-text" style={node.url ? { textAlign: 'center', fontSize: 11, lineHeight: 1.3, marginTop: 2 } : { textAlign: 'center' }}>{node.text}</div>}
          {urlChip}
        </>
      );
    }
    if (node.type === 'link') {
      return (
        <div
          style={{
            display: 'flex',
            flexDirection: 'column',
            height: '100%',
            justifyContent: 'flex-start',
          }}
        >
          <div className="node-title">
            <span className="node-type-chip teal">{node.icon || '↗'}</span> {node.title}
          </div>
          {node.text ? (
            <div className="node-text">{node.text}</div>
          ) : (
            <div className="node-text" style={{ opacity: 0.6 }}>
              링크 설명을 입력하세요
            </div>
          )}
          {node.url ? (
            <a
              className="node-link-url"
              href={node.url}
              target="_blank"
              rel="noopener noreferrer"
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => e.stopPropagation()}
            >
              {node.url}
            </a>
          ) : (
            <div className="node-text" style={{ opacity: 0.6 }}>
              URL을 입력하세요
            </div>
          )}
        </div>
      );
    }
    return (
      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          height: '100%',
          justifyContent: 'flex-start',
        }}
      >
        <div className="node-title">
          <span className="node-type-chip">{node.icon || 'T'}</span> {node.title}
        </div>
        {node.text ? (
          <div className="node-text">{node.text}</div>
        ) : (
          <div className="node-text" style={{ opacity: 0.6 }}>
            텍스트를 입력하세요 (더블클릭)
          </div>
        )}
        {urlChip}
      </div>
    );
  };

  const currentAnim = previewSteps[stepIdx]?.animId;
  // 애니메이션 동작 중인 노드(목표 노드와 출발 노드)를 강조한다
  const animActiveNodeId = preview ? previewSteps[stepIdx]?.nodeId : editTargetNodeId;
  const animFromNodeId = preview
    ? stepIdx > 0 && previewSteps[stepIdx - 1]?.animId === previewSteps[stepIdx]?.animId
      ? previewSteps[stepIdx - 1].nodeId
      : null
    : editStartNodeId;
  // 이동 중이 아닐 때는 아이콘 방향을 다음 이동 방향에 맞춘다
  const displayDir = ((): 'forward' | 'backward' | null => {
    if (isMoving && travelDir) {
      // 끊김 구간으로 들어온 경우 뒤쪽 방향으로 바뀌지 않고 다음 이동 방향을 향한다
      const entered = previewSteps[stepIdx];
      const enteredRoute =
        entered && previewSteps[stepIdx - 1]?.animId === entered.animId ? routeInfos.get(entered.animId) : undefined;
      const enteredSeg = entered ? entered.animStepIdx - 1 : -1;
      const enteredViaCut =
        enteredRoute && enteredSeg >= 0
          ? !enteredRoute.segmentHasEdge[enteredSeg] || enteredRoute.segmentRestarts[enteredSeg]
          : false;
      if (!enteredViaCut) return travelDir;
    }
    const cur = previewSteps[stepIdx];
    if (!cur) return travelDir;
    if (loopMode === 'stepRepeat' && stepIdx > 0 && stepPhaseRef.current !== 'forward') {
      const prev = previewSteps[stepIdx - 1];
      return prev ? directionBetween(prev.point, cur.point) : travelDir;
    }
    const next = previewSteps[stepIdx + 1];
    if (next) {
      // 다음 구간이 끊김(순간이동)이면 그 방향이 아니라 끊긴 뒤의 이동 방향을 향한다
      const route = next.animId === cur.animId ? routeInfos.get(cur.animId) : undefined;
      const segIdx = cur.animStepIdx;
      const isCut = route ? !route.segmentHasEdge[segIdx] || route.segmentRestarts[segIdx] : false;
      if (isCut) {
        const after = previewSteps[stepIdx + 2];
        if (after && after.animId === cur.animId) return directionBetween(next.point, after.point);
        return 'forward';
      }
      return directionBetween(cur.point, next.point);
    }
    if (loopMode === 'stepRepeat') {
      const prev = previewSteps[stepIdx - 1];
      return prev ? directionBetween(prev.point, cur.point) : travelDir;
    }
    const first = previewSteps[0];
    const second = previewSteps[1];
    return first && second ? directionBetween(first.point, second.point) : travelDir;
  })();
  // 재생 중인 구간에 입력된 텍스트를 연결선 가운데에 표시한다
  const activeSegLabel = ((): { text: string; point: Pt } | null => {
    let animId: string | undefined;
    let segIdx = -1;
    if (preview) {
      const cur = previewSteps[stepIdx];
      if (!cur || stepIdx === 0 || previewSteps[stepIdx - 1]?.animId !== cur.animId) return null;
      animId = cur.animId;
      segIdx = cur.animStepIdx - 1;
    } else if (editActiveSeg) {
      animId = editActiveSeg.animId;
      segIdx = editActiveSeg.segIdx;
    } else {
      return null;
    }
    if (!animId || segIdx < 0) return null;
    const anim = data?.animations.find((a) => a.id === animId);
    const text = anim?.path.stepLabels?.[segIdx];
    if (!text) return null;
    const route = routeInfos.get(animId);
    if (!route || segIdx >= route.stepIndices.length - 1) return null;
    const pts = route.points.slice(route.stepIndices[segIdx], route.stepIndices[segIdx + 1] + 1);
    if (pts.length < 2) return null;
    return { text, point: pointAlongPolyline(pts, 0.5) };
  })();
  const canEdit = !readonly;

  const updateNode = (id: string, partial: Partial<DiagramNode>) => {
    updateData(
      (d) => {
        const n = d.nodes.find((x) => x.id === id);
        if (n) {
          Object.assign(n, partial);
          n.x = Math.round(n.x);
          n.y = Math.round(n.y);
          n.w = Math.round(n.w);
          n.h = Math.round(n.h);
        }
      },
      { key: `node:${id}` },
    );
  };

  // 전역 붙여넣기: 입력 필드가 아닌 곳에서는 이미지/SVG/텍스트를 붙여넣을 수 있다.
  // 이미지/SVG 노드가 선택돼 있으면 새 노드를 만들지 않고 그 노드에 적용한다.
  useEffect(() => {
    const onPaste = async (e: ClipboardEvent) => {
      if (preview || readonly) return;
      const target = e.target as HTMLElement | null;
      if (target && typeof target.closest === 'function' && target.closest('input, textarea, select, [contenteditable="true"]')) return;
      // 내부 클립보드(노드 복사)로 붙여넣은 직후에는 OS 클립보드 붙여넣기를 중복 처리하지 않는다
      if (Date.now() - lastInternalPasteRef.current < 1000) return;
      const files = Array.from(e.clipboardData?.files || []);
      if (files.length > 0) {
        e.preventDefault();
        await applyPastedFiles(files);
        return;
      }
      const text = e.clipboardData?.getData('text/plain') || '';
      if (!text.trim()) return;
      e.preventDefault();
      const sel =
        selectedNodeIds.length === 1
          ? (latestRef.current?.nodes || []).find((n) => n.id === selectedNodeIds[0])
          : null;
      if (/^\s*<svg[\s>]/i.test(text)) {
        const code = sanitizeSvg(text);
        if (sel?.type === 'svg') updateNode(sel.id, { svgCode: code, type: 'svg' });
        else addNode('svg', { title: '붙여넣은 SVG', svgCode: code });
      } else {
        addNode('text', { title: '붙여넣은 텍스트', text: text.slice(0, 500) });
      }
    };
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preview, readonly, selectedNodeIds, data]);

  if (loadError) {
    return (
      <div className="loading-screen">
        <div>
          <p>{loadError}</p>
          <button type="button" className="btn ghost" onClick={onBack}>문서 목록으로</button>
        </div>
      </div>
    );
  }
  if (!data) {
    return <div className="loading-screen">문서를 불러오는 중…</div>;
  }

  return (
    <div className="editor-root">
      <header className="editor-top">
        {preview ? (
          <button type="button" className="btn ghost sm" onClick={exitPreview}>✎ 편집으로 돌아가기</button>
        ) : (
          <button type="button" className="btn ghost sm" onClick={onBack}>← 문서 목록</button>
        )}
        {preview ? (
          <span style={{ fontWeight: 800 }}>{title}</span>
        ) : (
          <input
            className="doc-title-input"
            value={title}
            disabled={readonly}
            onFocus={() => {
              titleBeforeRef.current = title;
            }}
            onBlur={() => {
              if (title !== titleBeforeRef.current && latestRef.current) {
                pushHistory(undefined, { data: latestRef.current, title: titleBeforeRef.current });
              }
            }}
            onChange={(e) => setTitle(e.target.value)}
            aria-label="문서 제목"
          />
        )}
        {!preview && (
          <span className={`saved ${saveState === 'saving' ? 'saving' : ''}`}>
            {readonly ? '읽기 전용' : saveState === 'saving' ? '저장 중…' : saveState === 'error' ? '저장 실패' : '실시간 저장됨'}
          </span>
        )}
        <span className="ws-select">{workspace.name} ▾</span>
        {presenceUsers.length > 0 ? (
          <span className="presence-users" aria-label={`${presence}명 접속 중`}>
            {presenceUsers.map((u) => (
              <span key={u.id} className="presence-pill" title={u.username}>
                <span className="presence-avatar">{(u.display_name || u.username || '?').slice(0, 1).toUpperCase()}</span>
                {u.display_name || u.username}
                {u.id === currentUser.id ? ' (나)' : ''}
                {(u.connections || 1) > 1 && <span className="presence-conn">{u.connections}개 접속</span>}
              </span>
            ))}
          </span>
        ) : (
          <span className="presence">● {presence}명 접속 중</span>
        )}
        {remoteNotice && <span className="presence" style={{ color: 'var(--teal)' }}>{remoteNotice}</span>}
        <div className="spacer" style={{ flex: 1 }} />
        {!preview && (
          <>
            <button type="button" className="btn ghost sm" onClick={undo} disabled={readonly || !canUndo} title="실행 취소 (Ctrl+Z)" aria-label="실행 취소">↶</button>
            <button type="button" className="btn ghost sm" onClick={redo} disabled={readonly || !canRedo} title="다시 실행 (Ctrl+Shift+Z)" aria-label="다시 실행">↷</button>
            <button type="button" className="btn ghost sm" onClick={() => void startPreview(data.animations.map((a) => a.id))} disabled={data.animations.length === 0}>
              ▶ 프리뷰
            </button>
            <div className="export-wrap">
              <button type="button" className="btn ghost sm" disabled={exporting} onClick={() => setExportOpen((v) => !v)}>
                {exporting ? '내보내는 중…' : '내보내기 ▾'}
              </button>
              {exportOpen && (
                <div className="export-menu">
                  <div className="muted" style={{ fontSize: 11, fontWeight: 800, padding: '4px 10px' }}>전체 다이어그램</div>
                  {(['png', 'jpg', 'svg', 'pdf', 'json'] as const).map((f) => (
                    <button key={`full-${f}`} type="button" onClick={() => void doExport('full', f)}>
                      {f.toUpperCase()}으로 내보내기 <small>.{f}</small>
                    </button>
                  ))}
                  <div className="muted" style={{ fontSize: 11, fontWeight: 800, padding: '8px 10px 4px' }}>선택 영역 ({selectedNodes.length}개)</div>
                  {(['png', 'jpg', 'svg', 'pdf'] as const).map((f) => (
                    <button key={`sel-${f}`} type="button" onClick={() => void doExport('selection', f)} disabled={selectedNodes.length === 0}>
                      선택 영역 {f.toUpperCase()} <small>.{f}</small>
                    </button>
                  ))}
                </div>
              )}
            </div>
          </>
        )}
        <div className="user-chip">
          <span className="avatar">{currentUser.display_name.slice(0, 1).toUpperCase()}</span>
        </div>
      </header>

      <div className={`editor-main ${preview ? 'preview' : ''}`}>
        {!preview && (
          <aside className="rail" aria-label="편집 도구">
            <button type="button" className={panMode ? 'on' : ''} title="이동 (팬) - 빈 곳 드래그 또는 Space+드래그" onClick={() => setPanMode((v) => !v)}>✥</button>
            <button type="button" className={!connectMode && !panMode ? 'on' : ''} title="선택" onClick={() => { setConnectMode(false); setPanMode(false); setPendingSource(null); }}>➤</button>
            <button type="button" title="텍스트 노드" disabled={!canEdit} onClick={() => addNode('text')}>⊞</button>
            <button type="button" title="텍스트 입력 노드" disabled={!canEdit} onClick={() => addNode('text', { title: '새 텍스트', icon: 'T' })}>T</button>
            <button type="button" title="이미지 노드 (파일 선택)" disabled={!canEdit} onClick={() => fileInputRef.current?.click()}>▣</button>
            <button type="button" title="SVG 노드" disabled={!canEdit} onClick={() => addNode('svg')}>{'</>'}</button>
            <button type="button" title="아이콘 노드" disabled={!canEdit} onClick={() => addNode('icon')}>★</button>
            <button type="button" title="링크 노드" disabled={!canEdit} onClick={() => addNode('link')}>↗</button>
            <div className="sep" />
            <button type="button" className={connectMode ? 'on' : ''} title="노드 연결 (C)" disabled={!canEdit} onClick={() => { setConnectMode((v) => !v); setPendingSource(null); }}>⬡</button>
            <button type="button" title="선택 노드 그룹화" disabled={!canEdit || selectedNodes.length < 2} onClick={groupSelected}>▦</button>
            <div className="sep" />
            <button type="button" title="애니메이션 탭" onClick={() => setTab('anim')}>▶</button>
            <input
              ref={fileInputRef}
              type="file"
              accept="image/*,.svg"
              className="hidden"
              onChange={(e) => {
                const f = e.target.files?.[0];
                if (f) void handleFileAsNode(f);
                e.target.value = '';
              }}
            />
          </aside>
        )}

        <main
          ref={canvasRef}
          className="canvas-area"
          tabIndex={0}
          style={{
            backgroundImage: 'linear-gradient(180deg,#ffffff,#f7f8ff)',
            cursor: panMode || spaceDown ? 'grab' : 'default',
          }}
          onPointerDown={handleCanvasPointerDown}
        >
          {preview && (
            <>
              <div className="preview-banner">
                <span className="dot" />
                프리뷰 모드 — 단계 목록이나 다음 단계 버튼을 클릭해 진행하세요
              </div>
              {previewSteps[stepIdx]?.animName && (
                <div className="step-list-current-out" title={previewSteps[stepIdx].animName}>
                  {previewSteps[stepIdx].animName}
                </div>
              )}
              <aside className="step-list-card">
                <div className="step-list-head">
                  <h4>단계별 진행</h4>
                </div>
                <p>각 단계를 클릭하면 아이콘이 해당 위치까지 이동합니다.</p>
                {previewAnimIds.map((aid, gi) => {
                  const anim = data.animations.find((a) => a.id === aid);
                  if (!anim) return null;
                  const animSteps = previewSteps
                    .map((s, globalIdx) => ({ s, globalIdx }))
                    .filter((x) => x.s.animId === aid);
                  const isDisabled = disabledAnimIds.includes(aid);
                  const isCollapsed = collapsedAnimIds.includes(aid);
                  const displaySteps = isDisabled
                    ? buildSteps([aid]).map((s, localIdx) => ({ s, globalIdx: -1, localIdx }))
                    : animSteps.map((x) => ({ ...x, localIdx: x.s.animStepIdx }));
                  return (
                    <div
                      key={aid}
                      className={`step-group${isDisabled ? ' disabled' : ''}`}
                      onDragOver={(e) => e.preventDefault()}
                      onDrop={(e) => {
                        e.preventDefault();
                        const dragged = dragAnimRef.current;
                        if (dragged) moveAnimTo(dragged, gi);
                        dragAnimRef.current = null;
                      }}
                    >
                      <div
                        className="step-group-head"
                        draggable
                        title="드래그해 순서 변경"
                        onDragStart={(e) => {
                          dragAnimRef.current = aid;
                          e.dataTransfer.effectAllowed = 'move';
                        }}
                        onDragEnd={() => {
                          dragAnimRef.current = null;
                        }}
                      >
                        <button
                          type="button"
                          className="step-group-collapse"
                          title={isCollapsed ? '펼치기' : '접기'}
                          aria-label={isCollapsed ? '애니메이션 목록 펼치기' : '애니메이션 목록 접기'}
                          aria-expanded={!isCollapsed}
                          onClick={(e) => {
                            e.stopPropagation();
                            setCollapsedAnimIds((prev) => (prev.includes(aid) ? prev.filter((x) => x !== aid) : [...prev, aid]));
                          }}
                        >
                          {isCollapsed ? '▸' : '▾'}
                        </button>
                        <span className="step-group-drag">⠿</span>
                        <span className="step-group-name">{anim.name}</span>
                        <span className="step-group-count">{displaySteps.length}단계</span>
                        <button type="button" className={`step-group-toggle${isDisabled ? ' off' : ''}`} title={isDisabled ? '활성화' : '비활성화'} aria-label={isDisabled ? '애니메이션 활성화' : '애니메이션 비활성화'} onClick={() => toggleAnimGroup(aid)}>{isDisabled ? '비활성' : '활성'}</button>
                        <button type="button" className="step-group-btn" title="위로 이동" aria-label="위로 이동" disabled={gi === 0} onClick={() => moveAnimTo(aid, gi - 1)}>↑</button>
                        <button type="button" className="step-group-btn" title="아래로 이동" aria-label="아래로 이동" disabled={gi === previewAnimIds.length - 1} onClick={() => moveAnimTo(aid, gi + 1)}>↓</button>
                      </div>
                      {!isCollapsed && displaySteps.map(({ s, globalIdx, localIdx }) => (
                        <button
                          key={`${s.animId}-${localIdx}`}
                          type="button"
                          disabled={isDisabled}
                          className={`step-item ${!isDisabled && globalIdx === stepIdx ? 'on' : ''} ${!isDisabled && globalIdx < stepIdx ? 'done' : ''}`}
                          onClick={() => manualStep(globalIdx)}
                        >
                          <span className="num">{isDisabled ? localIdx + 1 : globalIdx < stepIdx ? '✓' : globalIdx + 1}</span>
                          <span>
                            <b>{s.label.split('·').slice(1).join('·').trim() || s.label}</b>
                            <span>{anim.name}</span>
                          </span>
                        </button>
                      ))}
                    </div>
                  );
                })}
              </aside>
              <div className="step-controls">
                <button type="button" className="ctl-btn" onClick={() => manualStep(0)}>처음부터</button>
                <button type="button" className="ctl-btn" disabled={stepIdx === 0} onClick={() => manualStep(stepIdx - 1)}>◀ 이전</button>
                <div className="now">
                  <b>
                    {displayDir === 'backward' ? '← ' : displayDir === 'forward' ? '→ ' : ''}
                    {previewSteps[stepIdx]?.label.split('·').slice(1).join('·').trim() || '준비'}
                  </b>
                  <span>
                    {previewSteps.length
                      ? `${stepIdx + 1} / ${previewSteps.length} 단계${previewSteps[stepIdx]?.animName ? ` · ${previewSteps[stepIdx].animName}` : ''}`
                      : ''}
                  </span>
                </div>
                <button type="button" className="ctl-btn next" disabled={stepIdx >= previewSteps.length - 1} onClick={() => manualStep(stepIdx + 1)}>
                  다음 단계 ▶
                </button>
                <button type="button" className="ctl-btn" onClick={() => setAutoPlay((v) => !v)}>
                  {autoPlay ? '❚❚ 일시정지' : '▶ 자동 재생'}
                </button>
                <div className="speed-group dark" aria-label="반복 방식">
                  <button type="button" className={`speed-btn ${loopMode === 'none' ? 'on' : ''}`} onClick={() => setLoopMode('none')}>
                    반복안함
                  </button>
                  <button type="button" className={`speed-btn ${loopMode === 'repeat' ? 'on' : ''}`} onClick={() => setLoopMode('repeat')}>
                    처음부터 반복
                  </button>
                  <button type="button" className={`speed-btn ${loopMode === 'stepRepeat' ? 'on' : ''}`} onClick={() => { setLoopMode('stepRepeat'); stepPhaseRef.current = 'forward'; }}>
                    단계 반복
                  </button>
                </div>
                <div className="speed-group dark" aria-label="애니메이션 속도">
                  {[0.5, 1, 1.5, 2].map((v) => (
                    <button key={v} type="button" className={`speed-btn ${speed === v ? 'on' : ''}`} onClick={() => setSpeed(v)}>
                      {v}×
                    </button>
                  ))}
                </div>
              </div>
            </>
          )}

          <div
            ref={worldRef}
            className="stage"
            style={{ transform: `translate(${camera.x}px, ${camera.y}px) scale(${camera.zoom})` }}
          >
              {/* 그룹 */}
              {data.groups.map((g) => {
                const box = groupBBoxes.get(g.id);
                if (!box) return null;
                return (
                  <div
                    key={g.id}
                    data-group-box="true"
                    className="group-box-render"
                    title="그룹 끌어서 이동"
                    style={{ left: box.x, top: box.y, width: box.w, height: box.h, cursor: preview || readonly ? 'default' : 'grab' }}
                    onPointerDown={(e) => startGroupDrag(e, g)}
                  >
                    {editingGroupId === g.id ? (
                      <input
                        data-export-exclude="true"
                        className="group-label-input"
                        aria-label="그룹 이름"
                        value={groupNameDraft}
                        disabled={readonly}
                        autoFocus
                        onFocus={(e) => e.target.select()}
                        onChange={(e) => setGroupNameDraft(e.target.value)}
                        onBlur={() => commitGroupNameEdit(g.id)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') commitGroupNameEdit(g.id);
                          if (e.key === 'Escape') setEditingGroupId(null);
                          e.stopPropagation();
                        }}
                        onPointerDown={(e) => e.stopPropagation()}
                        onDoubleClick={(e) => e.stopPropagation()}
                      />
                    ) : (
                      <span
                        className="group-label"
                        title={readonly || preview ? undefined : '더블클릭하여 이름 변경'}
                        onDoubleClick={(e) => {
                          if (!preview && !readonly) {
                            e.stopPropagation();
                            setGroupNameDraft(g.name);
                            setEditingGroupId(g.id);
                          }
                        }}
                      >
                        {g.name}
                      </span>
                    )}
                  </div>
                );
              })}

              {/* 연결선 */}
              <svg className="edge-svg" data-edge-layer="true" width={1} height={1} style={{ left: 0, top: 0, overflow: 'visible' }}>
                <defs>
                  <marker id="arrowHead" markerWidth="12" markerHeight="12" refX="9" refY="6" markerUnits="userSpaceOnUse" orient="auto">
                    <path d="M1,1 L11,6 L1,11 Z" fill="#6366f1" />
                  </marker>
                  <marker id="arrowHeadStart" markerWidth="12" markerHeight="12" refX="3" refY="6" markerUnits="userSpaceOnUse" orient="auto">
                    <path d="M11,1 L1,6 L11,11 Z" fill="#6366f1" />
                  </marker>
                  <linearGradient id="edgeGrad" gradientUnits="userSpaceOnUse" x1="-500" y1="0" x2="1500" y2="0">
                    <stop offset="0" stopColor="#6366f1" />
                    <stop offset="0.55" stopColor="#64748b" />
                    <stop offset="1" stopColor="#0f766e" />
                  </linearGradient>
                </defs>
                {data.edges.map((edge) => {
                  const d = edgePathD(edge, nodeMap, data);
                  if (!d) return null;
                  const lr = edgeLabelRect(edge, nodeMap, data);
                  const anchors = edgeAnchors(edge, nodeMap, data);
                  const segPts = edgeSegmentPoints(edge, nodeMap, edge.source, edge.target, data);
                  const chevronAt = (f: number, backward: boolean) => {
                    if (!segPts) return null;
                    const p = pointAlongPolyline(segPts, f);
                    const p0 = pointAlongPolyline(segPts, Math.max(0, f - 0.03));
                    const p1 = pointAlongPolyline(segPts, Math.min(1, f + 0.03));
                    const ang = (Math.atan2(p1.y - p0.y, p1.x - p0.x) * 180) / Math.PI + (backward ? 180 : 0);
                    return (
                      <path
                        key={`${edge.id}-${f}-${backward ? 'b' : 'f'}`}
                        d="M -6 -6 L 7 0 L -6 6 Z"
                        transform={`translate(${p.x} ${p.y}) rotate(${ang})`}
                        fill={backward ? '#0d9488' : '#4f46e5'}
                        stroke="#ffffff"
                        strokeWidth={1.2}
                        pointerEvents="none"
                      />
                    );
                  };
                  return (
                    <g key={edge.id}>
                      <path
                        data-edge-hit="true"
                        d={d}
                        fill="none"
                        stroke="transparent"
                        strokeWidth={16}
                        style={{ cursor: preview ? 'default' : 'pointer' }}
                        onClick={(ev) => {
                          if (preview || readonly) return;
                          ev.stopPropagation();
                          if (ev.shiftKey) {
                            setSelectedEdgeIds((prev) =>
                              prev.includes(edge.id) ? prev.filter((id) => id !== edge.id) : [...prev, edge.id],
                            );
                          } else {
                            setSelectedEdgeIds([edge.id]);
                            setSelectedNodeIds([]);
                          }
                        }}
                      />
                      <path d={d} fill="none" stroke="#ffffff" strokeWidth={7} opacity={0.55} strokeLinecap="round" pointerEvents="none" />
                      {selectedEdgeIds.includes(edge.id) && (
                        <path data-export-exclude="true" d={d} fill="none" stroke="#818cf8" strokeWidth={11} opacity={0.28} strokeLinecap="round" pointerEvents="none" />
                      )}
                      <path
                        d={d}
                        fill="none"
                        stroke={selectedEdgeIds.includes(edge.id) ? '#4f46e5' : 'url(#edgeGrad)'}
                        strokeWidth={selectedEdgeIds.includes(edge.id) ? 4.5 : 3.2}
                        markerEnd={edge.arrow !== 'none' ? 'url(#arrowHead)' : undefined}
                        markerStart={edge.arrow === 'two' ? 'url(#arrowHeadStart)' : undefined}
                      />
                      {selectedEdgeIds.includes(edge.id) && anchors && (
                        <>
                          <circle
                            data-export-exclude="true"
                            cx={anchors.sx}
                            cy={anchors.sy}
                            r={6}
                            fill="#fff"
                            stroke="#4f46e5"
                            strokeWidth={2.5}
                            pointerEvents="none"
                          />
                          <circle
                            data-export-exclude="true"
                            cx={anchors.tx}
                            cy={anchors.ty}
                            r={6}
                            fill="#fff"
                            stroke="#4f46e5"
                            strokeWidth={2.5}
                            pointerEvents="none"
                          />
                        </>
                      )}
                      {edge.arrow === 'one' && (
                        <>
                          {chevronAt(0.38, false)}
                          {chevronAt(0.62, false)}
                        </>
                      )}
                      {edge.arrow === 'two' && (
                        <>
                          {chevronAt(0.38, false)}
                          {chevronAt(0.62, true)}
                        </>
                      )}
                      {lr && (
                        <g pointerEvents="none">
                          <rect x={lr.x - lr.w / 2} y={lr.y - lr.h / 2} width={lr.w} height={lr.h} rx={lr.h / 2} fill="#ffffff" opacity={0.92} stroke="#c7d2fe" />
                          <text x={lr.x} y={lr.y} textAnchor="middle" dominantBaseline="central" fontSize="12" fontWeight="700" fill="#4f46e5">
                            {lr.text}
                          </text>
                        </g>
                      )}
                    </g>
                  );
                })}
              </svg>

              {/* 애니메이션 경로 */}
              <svg className="route-svg" data-route-layer="true" width={1} height={1} style={{ left: 0, top: 0, overflow: 'visible' }}>
                <defs>
                  <marker id="arrowTealHead" markerWidth="12" markerHeight="12" refX="9" refY="6" markerUnits="userSpaceOnUse" orient="auto">
                    <path d="M1,1 L11,6 L1,11 Z" fill="#14b8a6" />
                  </marker>
                  <linearGradient id="routeGrad" gradientUnits="userSpaceOnUse" x1="-500" y1="0" x2="1500" y2="0">
                    <stop offset="0" stopColor="#5eead4" />
                    <stop offset="1" stopColor="#14b8a6" />
                  </linearGradient>
                </defs>
                {(preview ? previewAnimIds : data.animations.map((a) => a.id)).map((aid) => {
                  const route = routeInfos.get(aid);
                  const anim = data.animations.find((a) => a.id === aid);
                  if (!route || !route.valid || !anim) return null;
                  const isCurrent = preview && currentAnim === aid;
                  // 지금 지나가는 구간만 강조하고, 나머지는 아주 옅게 표시한다
                  const activeSegIdx = preview
                    ? isCurrent && stepIdx > 0 && previewSteps[stepIdx - 1]?.animId === aid
                      ? previewSteps[stepIdx].animStepIdx - 1
                      : -1
                    : editActiveSeg?.animId === aid
                      ? editActiveSeg.segIdx
                      : -1;
                  const segCount = Math.max(0, route.centers.length - 1);
                  return (
                    <g key={aid}>
                      {Array.from({ length: segCount }, (_, segIdx) => {
                        const segPts = route.points.slice(route.stepIndices[segIdx], route.stepIndices[segIdx + 1] + 1);
                        if (segPts.length < 2) return null;
                        const isActiveSeg = segIdx === activeSegIdx;
                        // 가이드 점선은 표시하지 않는다: 지금 지나가는 구간만 그리고 나머지는 그리지 않는다
                        if (!isActiveSeg) return null;
                        // 끊김(재시작/연결 없음) 구간은 다음 지점까지 점선으로 연결하지 않는다
                        if (!route.segmentHasEdge[segIdx] || route.segmentRestarts[segIdx]) return null;
                        const segs = routeSegmentsByLocation(segPts, data.nodes);
                        const outOpacity = isActiveSeg ? 0.95 : preview ? (isCurrent ? 0.15 : 0.05) : 0.08;
                        const inOpacity = isActiveSeg ? 0.3 : preview ? (isCurrent ? 0.07 : 0.03) : 0.05;
                        return (
                          <g key={`${aid}-seg-${segIdx}`}>
                            {segs.outside.map((run, ri) => (
                              <path
                                key={`${aid}-out-${segIdx}-${ri}`}
                                d={run.map((p, i) => `${i === 0 ? 'M' : 'L'} ${p.x} ${p.y}`).join(' ')}
                                fill="none"
                                stroke="url(#routeGrad)"
                                strokeWidth={isActiveSeg ? 3.4 : 1.7}
                                strokeLinejoin="round"
                                strokeLinecap="round"
                                opacity={outOpacity}
                                className="anim-route"
                                markerEnd={isActiveSeg && ri === segs.outside.length - 1 ? 'url(#arrowTealHead)' : undefined}
                              />
                            ))}
                            {segs.inside.map((run, ri) => (
                              <path
                                key={`${aid}-in-${segIdx}-${ri}`}
                                d={run.map((p, i) => `${i === 0 ? 'M' : 'L'} ${p.x} ${p.y}`).join(' ')}
                                fill="none"
                                stroke="url(#routeGrad)"
                                strokeWidth={isActiveSeg ? 2.6 : 1.3}
                                strokeLinejoin="round"
                                strokeLinecap="round"
                                opacity={inOpacity}
                                className="anim-route"
                              />
                            ))}
                          </g>
                        );
                      })}
                    </g>
                  );
                })}
              </svg>
              {activeSegLabel && (
                <div className="route-seg-label" data-export-exclude="true" style={{ left: activeSegLabel.point.x, top: activeSegLabel.point.y }}>
                  {activeSegLabel.text}
                </div>
              )}
              {!preview &&
                data.animations.map((anim) => {
                  const pos = routeLabelPlacements.get(anim.id);
                  if (!pos) return null;
                  return (
                    <div key={`lbl-${anim.id}`} data-export-exclude="true" className="route-label-wrap" style={{ left: pos.x, top: pos.y }}>
                      {anim.name}
                    </div>
                  );
                })}

              {/* 노드 */}
              {data.nodes.map((node) => (
                <div
                  key={node.id}
                  data-node-id={node.id}
                  className={`node-card ${selectedNodeIds.includes(node.id) ? 'selected' : ''} ${pendingSource === node.id ? 'connect-pending' : ''} ${animActiveNodeId === node.id || animFromNodeId === node.id ? 'anim-active' : ''} ${readonly ? 'readonly' : ''}`}
                  style={{ left: node.x, top: node.y, width: node.w, height: node.h + (node.url && node.type !== 'link' ? 48 : 0), zIndex: 10 + node.z, paddingBottom: node.url && node.type !== 'link' ? 54 : undefined }}
                  onPointerDown={(e) => handleNodePointerDown(e, node)}
                  onDoubleClick={(e) => {
                    if (node.type === 'text' && !preview && !readonly) {
                      e.stopPropagation();
                      setEditingNodeId(node.id);
                    }
                  }}
                  onDragOver={(e) => {
                    if (!preview && !readonly && e.dataTransfer.types.includes('Files')) e.preventDefault();
                  }}
                  onDrop={async (e) => {
                    if (preview || readonly) return;
                    const f = e.dataTransfer.files?.[0];
                    if (!f) return;
                    e.preventDefault();
                    e.stopPropagation();
                    const isSvg = f.type.startsWith('image/svg') || f.name.toLowerCase().endsWith('.svg');
                    if (isSvg && node.type === 'svg') {
                      if (f.size > 10 * 1024 * 1024) {
                        window.alert('파일당 최대 10MB입니다.');
                        return;
                      }
                      updateNode(node.id, { svgCode: sanitizeSvg(await f.text()), type: 'svg' });
                    } else if (!isSvg && f.type.startsWith('image/') && node.type === 'image') {
                      const id = await uploadImageFile(f);
                      if (id) updateNode(node.id, { assetId: id, type: 'image' });
                    }
                  }}
                >
                  {editingNodeId === node.id && node.type === 'text' ? (
                    <textarea
                      className="node-inline-edit"
                      autoFocus
                      value={node.text}
                      placeholder="텍스트를 입력하세요"
                      onPointerDown={(e) => e.stopPropagation()}
                      onDoubleClick={(e) => e.stopPropagation()}
                      onChange={(e) => updateNode(node.id, { text: e.target.value })}
                      onBlur={() => setEditingNodeId(null)}
                      onKeyDown={(e) => {
                        if (e.key === 'Escape') setEditingNodeId(null);
                      }}
                    />
                  ) : (
                    renderNodeContent(node)
                  )}
                  {!preview && !readonly && (
                    <div className="node-resize-handle" title="크기 변경" onPointerDown={(e) => startResize(e, node)} />
                  )}
                </div>
              ))}

              {dragSel && (
                <div
                  style={{
                    position: 'absolute',
                    left: dragSel.x,
                    top: dragSel.y,
                    width: dragSel.w,
                    height: dragSel.h,
                    border: '1.5px solid #4f46e5',
                    background: 'rgba(99,102,241,0.12)',
                    borderRadius: 4,
                    zIndex: 999,
                    pointerEvents: 'none',
                  }}
                />
              )}

              {/* 이동 아이콘 */}
              {(preview || editIconAnimId) && iconPos && (
                <div
                  className="moving-icon"
                  data-export-exclude="true"
                  style={{ left: iconPos.x, top: iconPos.y, pointerEvents: preview ? 'auto' : 'none' }}
                  onClick={() => { if (preview) manualStep(stepIdx + 1); }}
                  title={preview ? '다음 단계' : undefined}
                >
                  {(() => {
                    const mv = data.animations.find((a) => a.id === (preview ? previewSteps[stepIdx]?.animId : editIconAnimId))?.moving;
                    if (mv?.kind === 'image' && mv.assetId) {
                      return <img src={`/api/assets/${mv.assetId}`} alt="" style={{ width: '100%', height: '100%', objectFit: 'cover', borderRadius: '50%' }} />;
                    }
                    if (mv?.kind === 'svg' && mv.svgCode) {
                      return <div className="moving-svg" dangerouslySetInnerHTML={{ __html: sanitizeSvg(mv.svgCode) }} />;
                    }
                    if (mv?.kind === 'text' && mv.text) {
                      return <span className="moving-icon-text">{mv.text}</span>;
                    }
                    return displayDir === 'backward' ? '◀' : '▶';
                  })()}
                </div>
              )}
          </div>

          {!preview && (
            <>
              <div className="zoom">
                <button type="button" onClick={() => zoomAtCenter(1 / 1.2)}>−</button>
                <span>{Math.round(camera.zoom * 100)}%</span>
                <button type="button" onClick={() => zoomAtCenter(1.2)}>+</button>
                <button type="button" title="전체 보기" aria-label="전체 보기" onClick={() => fitView()}>⛶</button>
              </div>
              <div className="canvas-hint">
                {connectMode
                  ? pendingSource
                    ? '연결할 대상 노드를 클릭하세요'
                    : '연결 시작 노드를 클릭하세요'
                  : '드래그 선택 · Shift 다중선택 · Space+드래그 이동 · 격자 이동(Ctrl+드래그 자유) · 휠 줌인/아웃 · Shift+휠 좌우 이동 · Ctrl+Z 실행취소 · Ctrl+C 복사 · Ctrl+V 붙여넣기 · Ctrl+X 잘라내기 · C 연결 도구'}
              </div>
            </>
          )}
        </main>

        {!preview && (
          <aside className="inspector">
            <div className="insp-tabs">
              <button type="button" className={tab === 'props' ? 'on' : ''} onClick={() => setTab('props')}>속성</button>
              <button type="button" className={tab === 'anim' ? 'on' : ''} onClick={() => setTab('anim')}>애니메이션</button>
            </div>

            {tab === 'props' ? (
              <div className="insp-body">
                <h4 style={{ marginTop: 0 }}>문서 썸네일</h4>
                {thumbnailAssetId ? (
                  <img className="doc-thumb-preview" src={`/api/assets/${thumbnailAssetId}`} alt="문서 썸네일" />
                ) : (
                  <div className="doc-thumb-empty">썸네일 없음</div>
                )}
                <div
                  className="paste-zone"
                  style={{ marginTop: 8 }}
                  tabIndex={0}
                  aria-label="문서 썸네일 붙여넣기 영역"
                  onPaste={async (e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    if (readonly) return;
                    const f = e.clipboardData.files?.[0];
                    if (f) {
                      await applyThumbnailFile(f);
                      return;
                    }
                    const text = e.clipboardData.getData('text/plain') || '';
                    if (/^\s*<svg[\s>]/i.test(text)) await applyThumbnailSvgText(text);
                  }}
                  onDragOver={(e) => {
                    if (!readonly) e.preventDefault();
                  }}
                  onDrop={async (e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    if (readonly) return;
                    const f = e.dataTransfer.files?.[0];
                    if (f) await applyThumbnailFile(f);
                  }}
                >
                  <span className="paste-zone-text">여기를 클릭해 포커스한 뒤 Ctrl+V 붙여넣기</span>
                  <button
                    type="button"
                    className="btn ghost sm"
                    disabled={readonly}
                    onClick={(e) => {
                      e.stopPropagation();
                      thumbFileRef.current?.click();
                    }}
                  >
                    파일에서 가져오기
                  </button>
                </div>
                <input
                  ref={thumbFileRef}
                  type="file"
                  className="hidden"
                  accept="image/*,.svg"
                  disabled={readonly}
                  onChange={(e) => {
                    const f = e.target.files?.[0];
                    e.target.value = '';
                    if (f) void applyThumbnailFile(f);
                  }}
                />
                {thumbnailAssetId && (
                  <button type="button" className="btn danger sm" style={{ width: '100%', marginTop: 8 }} disabled={readonly} onClick={() => void setThumbnail(null)}>
                    썸네일 제거
                  </button>
                )}
                <p className="desc" style={{ marginTop: 8 }}>문서 목록 카드에 표시됩니다. 이미지나 SVG를 붙여넣거나 파일에서 가져올 수 있습니다.</p>
                {selectedNodes.length > 0 && selectedEdgeIds.length > 0 && (
                  <div className="group-info" style={{ marginBottom: 16 }}>
                    <b>노드 {selectedNodes.length} · 연결선 {selectedEdgeIds.length} 선택됨</b>
                    <span>연결선은 노드와 함께 선택됐습니다. 애니메이션을 만들면 기존 연결선을 따라 이동합니다.</span>
                    <div className="seg cols3" style={{ marginTop: 11 }}>
                      {(['none', 'one', 'two'] as const).map((a) => (
                        <button
                          key={a}
                          type="button"
                          disabled={readonly}
                          onClick={() =>
                            updateData((d) => {
                              d.edges.forEach((e) => {
                                if (selectedEdgeIds.includes(e.id)) e.arrow = a;
                              });
                            })
                          }
                        >
                          {a === 'none' ? '화살표 없음' : a === 'one' ? '단방향 →' : '양방향 ↔'}
                        </button>
                      ))}
                    </div>
                    <div style={{ display: 'flex', gap: 8, marginTop: 10 }}>
                      <button type="button" className="btn teal sm" style={{ flex: 1 }} disabled={readonly} onClick={createAnimationFromEdges}>
                        선택 연결선으로 애니메이션
                      </button>
                      <button
                        type="button"
                        className="btn ghost sm"
                        onClick={() => {
                          setSelectedNodeIds([]);
                          setSelectedEdgeIds([]);
                        }}
                      >
                        선택 해제
                      </button>
                    </div>
                  </div>
                )}
                {selectedEdge ? (
                  <>
                    <h4>선택된 연결선</h4>
                    <div className="field">
                      <label>라벨</label>
                      <input
                        value={selectedEdge.label}
                        disabled={readonly}
                        onChange={(e) =>
                          updateData(
                            (d) => {
                              const ed = d.edges.find((x) => x.id === selectedEdge.id);
                              if (ed) ed.label = e.target.value;
                            },
                            { key: `edge:${selectedEdge.id}` },
                          )
                        }
                        placeholder="연결선 설명 (선택)"
                      />
                    </div>
                    <h4>화살표 방향</h4>
                    <div className="seg cols3">
                      {(['none', 'one', 'two'] as const).map((a) => (
                        <button
                          key={a}
                          type="button"
                          className={selectedEdge.arrow === a ? 'on' : ''}
                          disabled={readonly}
                          onClick={() =>
                            updateData((d) => {
                              const ed = d.edges.find((x) => x.id === selectedEdge.id);
                              if (ed) ed.arrow = a;
                            })
                          }
                        >
                          {a === 'none' ? '없음' : a === 'one' ? '단방향 →' : '양방향 ↔'}
                        </button>
                      ))}
                    </div>
                    <p className="desc" style={{ marginTop: 12 }}>
                      {nodeMap.get(selectedEdge.source)?.title || '?'} → {nodeMap.get(selectedEdge.target)?.title || '?'}
                    </p>
                    <button type="button" className="btn teal sm" style={{ width: '100%' }} disabled={readonly} onClick={createAnimationFromEdge}>
                      이 연결선 따라 애니메이션 만들기
                    </button>
                    <button type="button" className="btn danger sm" style={{ width: '100%', marginTop: 9 }} disabled={readonly} onClick={deleteSelection}>
                      연결선 삭제
                    </button>
                  </>
                ) : selectedNode ? (
                  <>
                    <h4>선택된 노드</h4>
                    <div className="field">
                      <label>노드 이름</label>
                      <input value={selectedNode.title} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { title: e.target.value })} />
                    </div>
                    <h4>노드 콘텐츠 유형</h4>
                    <div className="seg" style={{ gridTemplateColumns: 'repeat(5,1fr)' }}>
                      {(['text', 'image', 'svg', 'icon', 'link'] as NodeType[]).map((t) => (
                        <button
                          key={t}
                          type="button"
                          className={selectedNode.type === t ? 'on' : ''}
                          disabled={readonly}
                          onClick={() => updateNode(selectedNode.id, { type: t })}
                        >
                          {t === 'text' ? '텍스트' : t === 'image' ? '이미지' : t === 'svg' ? 'SVG' : t === 'link' ? '링크' : '아이콘'}
                        </button>
                      ))}
                    </div>
                    <div className="field" style={{ marginTop: 14 }}>
                      <label>텍스트</label>
                      <textarea rows={3} value={selectedNode.text} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { text: e.target.value })} />
                    </div>
                    {(selectedNode.type === 'text' || selectedNode.type === 'icon') && (
                      <div className="field">
                        <label>{selectedNode.type === 'icon' ? '아이콘 문자' : '아이콘/마커 문자'}</label>
                        <input value={selectedNode.icon || ''} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { icon: e.target.value })} placeholder="★ ▶ ● 등" />
                      </div>
                    )}
                    {selectedNode.type === 'image' && (
                      <div className="field">
                        <label>이미지 파일 (10MB 이하)</label>
                        <div
                          className="paste-zone"
                          tabIndex={0}
                          aria-label="이미지 붙여넣기 영역"
                          onPaste={async (e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            const f = e.clipboardData.files?.[0];
                            if (!f) return;
                            const id = await uploadImageFile(f);
                            if (id) updateNode(selectedNode.id, { assetId: id, type: 'image' });
                          }}
                          onDragOver={(e) => {
                            if (!readonly) e.preventDefault();
                          }}
                          onDrop={async (e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            if (readonly) return;
                            const f = e.dataTransfer.files?.[0];
                            if (!f) return;
                            const id = await uploadImageFile(f);
                            if (id) updateNode(selectedNode.id, { assetId: id, type: 'image' });
                          }}
                        >
                          <span className="paste-zone-text">여기를 클릭해 포커스한 뒤 Ctrl+V 붙여넣기</span>
                          <button
                            type="button"
                            className="btn ghost sm"
                            disabled={readonly}
                            onClick={(e) => {
                              e.stopPropagation();
                              inspectorFileRef.current?.click();
                            }}
                          >
                            파일 선택
                          </button>
                        </div>
                        <input
                          ref={inspectorFileRef}
                          type="file"
                          className="hidden"
                          accept="image/*"
                          disabled={readonly}
                          onChange={(e) => {
                            const f = e.target.files?.[0];
                            if (!f) return;
                            if (f.size > 10 * 1024 * 1024) { window.alert('파일당 최대 10MB입니다.'); return; }
                            void api.uploadAsset(f, workspace.id, docId).then((asset) => updateNode(selectedNode.id, { assetId: asset.id, type: 'image' }));
                            e.target.value = '';
                          }}
                        />
                        <p className="desc" style={{ marginTop: 6 }}>또는 이미지 노드를 선택한 뒤 Ctrl+V로 붙여넣으세요.</p>
                      </div>
                    )}
                    {selectedNode.type === 'svg' && (
                      <div className="field">
                        <label>SVG 코드</label>
                        <textarea
                          className="code-area"
                          rows={6}
                          value={selectedNode.svgCode || ''}
                          disabled={readonly}
                          onChange={(e) => updateNode(selectedNode.id, { svgCode: e.target.value })}
                          placeholder="<svg ...>...</svg>"
                        />
                        <input
                          type="file"
                          accept="image/svg+xml,.svg"
                          disabled={readonly}
                          style={{ marginTop: 9 }}
                          onPaste={async (e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            const f = e.clipboardData.files?.[0];
                            if (!f) return;
                            if (f.size > 10 * 1024 * 1024) {
                              window.alert('파일당 최대 10MB입니다.');
                              return;
                            }
                            updateNode(selectedNode.id, { svgCode: sanitizeSvg(await f.text()), type: 'svg' });
                          }}
                          onChange={(e) => {
                            const f = e.target.files?.[0];
                            if (!f) return;
                            if (f.size > 10 * 1024 * 1024) { window.alert('파일당 최대 10MB입니다.'); return; }
                            void f.text().then((code) => updateNode(selectedNode.id, { svgCode: sanitizeSvg(code), type: 'svg' }));
                            e.target.value = '';
                          }}
                        />
                      </div>
                    )}
                    <h4>크기</h4>
                    <div className="size-grid">
                      <div className="field" style={{ marginBottom: 0 }}>
                        <label>너비</label>
                        <input type="number" value={selectedNode.w} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { w: Math.max(60, Number(e.target.value) || 60) })} />
                      </div>
                      <div className="field" style={{ marginBottom: 0 }}>
                        <label>높이</label>
                        <input type="number" value={selectedNode.h} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { h: Math.max(44, Number(e.target.value) || 44) })} />
                      </div>
                    </div>
                    <h4>외부 URL</h4>
                    <div className="field">
                      <input value={selectedNode.url} disabled={readonly} onChange={(e) => updateNode(selectedNode.id, { url: e.target.value })} placeholder="https://example.com" />
                    </div>
                    <h4>노드 앞/뒤 이동</h4>
                    <div className="layer-grid">
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('back')}>맨 뒤로 보내기</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('backward')}>한 단계 뒤로</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('forward')}>한 단계 앞으로</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('front')}>맨 앞으로</button>
                    </div>
                    {selectedNode.groupId && (
                      <>
                        <h4>그룹</h4>
                        <div className="group-info">
                          <b>{data.groups.find((g) => g.id === selectedNode.groupId)?.name || '그룹'}</b>
                          <span>이 노드는 그룹에 속해 있습니다. 그룹은 그룹 단위로 이동합니다.</span>
                        </div>
                        <button type="button" className="btn ghost sm" style={{ width: '100%', marginTop: 9 }} disabled={readonly} onClick={() => ungroup(selectedNode.groupId!)}>
                          그룹 해제
                        </button>
                      </>
                    )}
                    <div style={{ display: 'flex', gap: 8, marginTop: 16 }}>
                      <button type="button" className="btn ghost sm" style={{ flex: 1 }} disabled={readonly} onClick={duplicateSelection}>복제</button>
                      <button type="button" className="btn danger sm" style={{ flex: 1 }} disabled={readonly} onClick={deleteSelection}>삭제</button>
                    </div>
                  </>
                ) : selectedNodes.length > 1 ? (
                  <>
                    <h4>{selectedNodes.length}개 노드 선택됨</h4>
                    <p className="desc">선택한 순서가 애니메이션 경로의 순서가 됩니다.</p>
                    <div className="layer-grid">
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('back')}>맨 뒤로</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('forward')}>한 단계 앞으로</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => applyZOrder('front')}>맨 앞으로</button>
                      <button type="button" className="btn ghost sm" disabled={readonly} onClick={duplicateSelection}>복제</button>
                    </div>
                    <button type="button" className="btn primary sm" style={{ width: '100%', marginTop: 12 }} disabled={readonly} onClick={groupSelected}>
                      {(() => {
                        const gids = [...new Set(selectedNodes.map((n) => n.groupId).filter(Boolean))];
                        return gids.length === 1 && selectedNodes.some((n) => !n.groupId) ? '그룹에 포함하기' : '그룹으로 묶기';
                      })()}
                    </button>
                    <button type="button" className="btn teal sm" style={{ width: '100%', marginTop: 9 }} disabled={readonly} onClick={createAnimationFromSelection}>
                      선택 순서로 애니메이션 만들기
                    </button>
                  </>
                ) : (
                  <>
                    <h4>아무것도 선택되지 않음</h4>
                    <p className="desc">
                      노드를 클릭해 선택하고, 드래그해 이동하세요. 연결 모드에서는 노드 두 개를 순서대로 클릭하면 연결됩니다.
                      캔버스에서 Ctrl+V로 텍스트·이미지·SVG를 붙여넣을 수도 있습니다.
                    </p>
                    <button type="button" className="btn primary sm" style={{ width: '100%' }} disabled={readonly} onClick={() => addNode('text')}>
                      + 텍스트 노드 추가
                    </button>
                  </>
                )}

                {data.groups.length > 0 && (
                  <>
                    <h4>그룹 목록</h4>
                    {data.groups.map((g) => (
                      <div className="insp-list-item" key={g.id}>
                        <input
                          className="anim-name-input"
                          aria-label="그룹 이름"
                          value={g.name}
                          disabled={readonly}
                          onChange={(e) => renameGroup(g.id, e.target.value)}
                        />
                        <span>
                          {g.nodeIds.map((id) => nodeMap.get(id)?.title || '?').join(', ')}
                        </span>
                        <div className="row-actions">
                          <button
                            type="button"
                            className="btn ghost sm"
                            onClick={() => {
                              setSelectedNodeIds(g.nodeIds);
                              setSelectedEdgeIds(connectingEdgeIdsFor(g.nodeIds));
                            }}
                          >
                            선택
                          </button>
                          <button type="button" className="btn ghost sm" disabled={readonly} onClick={() => ungroup(g.id)}>그룹 해제</button>
                        </div>
                      </div>
                    ))}
                  </>
                )}
              </div>
            ) : (
              <div className="insp-body">
                <h4>애니메이션</h4>
                <p className="desc">
                  애니메이션은 문서에 저장됩니다. 수동 재생(개별/단계별)만 제공하며, 속도는 프리뷰에서 조절합니다.
                </p>
                <button type="button" className="btn teal sm" style={{ width: '100%' }} disabled={readonly} onClick={createAnimationFromSelection}>
                  선택 노드 순서로 애니메이션 만들기
                </button>
                <p className="desc" style={{ marginTop: 8 }}>노드를 2개 이상 선택한 뒤 누르세요. 연결선을 선택하면 연결선 따라 만들 수도 있습니다.</p>

                <h4>개별 애니메이션 ({data.animations.length})</h4>
                {data.animations.length === 0 && <p className="desc">아직 애니메이션이 없습니다.</p>}
                {data.animations.map((anim) => {
                  const valid = animValid(anim);
                  return (
                    <div className="anim-item" key={anim.id}>
                      <div className="head">
                        <button type="button" className="play" disabled={!valid} onClick={() => startPreview([anim.id])} title="개별 재생">▶</button>
                        <div style={{ flex: 1, minWidth: 0 }}>
                          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                            <input
                              className="anim-name-input"
                              aria-label="애니메이션 이름"
                              value={anim.name}
                              disabled={readonly}
                              onChange={(e) => updateAnim(anim.id, (a) => { a.name = e.target.value; })}
                            />
                            {!valid && <span className="badge-invalid">참조 오류</span>}
                          </div>
                        </div>
                      </div>
                      <div className="anim-card-actions">
                        <button
                          type="button"
                          className="btn ghost sm anim-add-btn"
                          title="선택한 노드/연결선을 단계 끝에 추가"
                          disabled={readonly || (selectedNodes.length === 0 && selectedEdgeIds.length !== 1)}
                          onClick={() => addSelectedAsSteps(anim)}
                        >
                          + 단계 추가
                        </button>
                        <button type="button" className="btn danger sm" disabled={readonly} onClick={() => {
                          updateData((d) => {
                            d.animations = d.animations.filter((a) => a.id !== anim.id);
                          });
                        }}>삭제</button>
                      </div>
                      <div className="anim-fields">
                        <div className="row2">
                          <select
                            className="plain-input"
                            value={anim.moving.kind}
                            disabled={readonly}
                            onChange={(e) => updateAnim(anim.id, (a) => { a.moving.kind = e.target.value as MovingKind; })}
                          >
                            <option value="icon">아이콘</option>
                            <option value="dot">점</option>
                            <option value="text">텍스트</option>
                            <option value="image">이미지</option>
                            <option value="svg">SVG</option>
                          </select>
                          <select
                            className="plain-input"
                            value={anim.speed}
                            disabled={readonly}
                            onChange={(e) => updateAnim(anim.id, (a) => { a.speed = Number(e.target.value); })}
                            title="이 애니메이션 자체 속도"
                          >
                            {[0.5, 1, 1.5, 2].map((v) => (
                              <option key={v} value={v}>{v}×</option>
                            ))}
                          </select>
                        </div>
                        {(anim.moving.kind === 'icon' || anim.moving.kind === 'dot') && (
                          <input
                            className="plain-input"
                            value={anim.moving.label}
                            disabled={readonly}
                            onChange={(e) => updateAnim(anim.id, (a) => { a.moving.label = e.target.value; })}
                            placeholder="이동 아이콘 문자 (▶ ★ ●)"
                          />
                        )}
                        {anim.moving.kind === 'text' && (
                          <input
                            className="plain-input"
                            value={anim.moving.text}
                            disabled={readonly}
                            onChange={(e) => updateAnim(anim.id, (a) => { a.moving.text = e.target.value; })}
                            placeholder="이동 텍스트"
                          />
                        )}
                        {anim.moving.kind === 'image' && (
                          <div className="anim-image-field">
                            <div
                              className="paste-zone"
                              tabIndex={0}
                              aria-label="이동 이미지 붙여넣기 영역"
                              onPaste={async (e) => {
                                e.preventDefault();
                                e.stopPropagation();
                                const f = e.clipboardData.files?.[0];
                                if (!f) return;
                                const id = await uploadImageFile(f);
                                if (id) updateAnim(anim.id, (a) => { a.moving.assetId = id; });
                              }}
                              onDragOver={(e) => {
                                if (!readonly) e.preventDefault();
                              }}
                              onDrop={async (e) => {
                                e.preventDefault();
                                e.stopPropagation();
                                if (readonly) return;
                                const f = e.dataTransfer.files?.[0];
                                if (!f) return;
                                const id = await uploadImageFile(f);
                                if (id) updateAnim(anim.id, (a) => { a.moving.assetId = id; });
                              }}
                            >
                              {anim.moving.assetId && (
                                <img className="anim-moving-thumb" src={`/api/assets/${anim.moving.assetId}`} alt="이동 이미지" />
                              )}
                              <span className="paste-zone-text">여기를 클릭해 포커스한 뒤 Ctrl+V 붙여넣기</span>
                              <button
                                type="button"
                                className="btn ghost sm"
                                disabled={readonly}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  animFileRefs.current.get(anim.id)?.click();
                                }}
                              >
                                파일 선택
                              </button>
                            </div>
                            <input
                              ref={(el) => {
                                if (el) animFileRefs.current.set(anim.id, el);
                                else animFileRefs.current.delete(anim.id);
                              }}
                              type="file"
                              className="hidden"
                              accept="image/*"
                              disabled={readonly}
                              onChange={(e) => {
                                const f = e.target.files?.[0];
                                if (!f) return;
                                void uploadImageFile(f).then((id) => {
                                  if (id) updateAnim(anim.id, (a) => { a.moving.assetId = id; });
                                });
                                e.target.value = '';
                              }}
                            />
                          </div>
                        )}
                        {anim.moving.kind === 'svg' && (
                          <textarea
                            className="plain-input code-area"
                            rows={3}
                            value={anim.moving.svgCode || ''}
                            disabled={readonly}
                            onChange={(e) => updateAnim(anim.id, (a) => { a.moving.svgCode = e.target.value; })}
                            placeholder="<svg ...>...</svg>"
                          />
                        )}
                        <div className="anim-steps-editor">
                          <div className="anim-steps-title">단계 (노드 순서)</div>
                          <div className="anim-steps-list">
                            {anim.path.nodeIds.map((nid, idx) => (
                              <div key={`${anim.id}-${idx}`} className="anim-step-card">
                                <div className="anim-step-card-head">
                                  <button
                                    type="button"
                                    className="anim-step-jump"
                                    disabled={!valid}
                                    title="이 단계까지 애니메이션 보기"
                                    onClick={() => previewToStep(anim.id, idx)}
                                  >
                                    {idx + 1}. {nodeMap.get(nid)?.title || nid}
                                  </button>
                                  {anim.path.nodeIds.length > 2 && (
                                    <button
                                      type="button"
                                      className="anim-step-remove"
                                      aria-label="단계 제거"
                                      title="단계 제거"
                                      disabled={readonly}
                                      onClick={() => setAnimPathNodes(anim.id, anim.path.nodeIds.filter((_, i) => i !== idx), (anim.path.restarts || []).filter((_, i) => i !== idx), (anim.path.stepLabels || []).filter((_, i) => i !== idx))}
                                    >
                                      ×
                                    </button>
                                  )}
                                </div>
                                {idx > 0 ? (
                                  <input
                                    className="anim-step-label-input"
                                    aria-label={`${idx}번째 구간 표시 텍스트`}
                                    placeholder="연결선 표시 텍스트"
                                    disabled={readonly}
                                    value={anim.path.stepLabels?.[idx - 1] || ''}
                                    onChange={(e) =>
                                      updateAnim(anim.id, (a) => {
                                        const arr = [...(a.path.stepLabels || [])];
                                        while (arr.length < idx) arr.push(null);
                                        arr[idx - 1] = e.target.value || null;
                                        a.path.stepLabels = arr;
                                      })
                                    }
                                  />
                                ) : (
                                  <div className="anim-step-label-empty">첫 단계</div>
                                )}
                              </div>
                            ))}
                          </div>
                          <p className="desc" style={{ margin: 0 }}>
                            캔버스에서 노드를 선택한 뒤 누르면 선택한 순서대로 단계 끝에 추가됩니다. 마지막 단계와 겹치는 노드는 중복되지 않고 이어지며, 이미 지난 단계로 되돌아가지 않습니다. 연결선 하나를 선택하면 도착 노드만 이어집니다. 단계 카드를 클릭하면 그 구간을 재생해 볼 수 있고, 카드에 입력한 텍스트는 재생 중 연결선 가운데에 표시됩니다.
                          </p>
                        </div>
                      </div>
                    </div>
                  );
                })}

              </div>
            )}
          </aside>
        )}
      </div>

      {!preview && (
        <footer className="statusbar">
          <span>캔버스 <b>무한</b></span>
          <span>노드 <b>{data.nodes.length}</b></span>
          <span>연결선 <b>{data.edges.length}</b></span>
          <span>그룹 <b>{data.groups.length}</b></span>
          <span>애니메이션 <b>{data.animations.length}</b></span>
          <span>워크스페이스 <b>{workspace.name}</b> ({workspace.my_role})</span>
          <span>{readonly ? '읽기 전용으로 열람 중' : '개인 작업도 실시간으로 자동 저장됩니다'}</span>
        </footer>
      )}
    </div>
  );
}
