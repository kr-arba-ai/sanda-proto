export interface User {
  id: string;
  username: string;
  email: string;
  display_name: string;
}

export interface Workspace {
  id: string;
  name: string;
  description: string;
  owner_id: string;
  my_role: 'owner' | 'editor' | 'viewer' | string;
  created_at: string;
  updated_at: string;
  document_count: number;
  member_count: number;
  sort_order?: number;
  fav_sort_order?: number | null;
  is_favorite?: boolean;
}

export interface MemberEntry {
  user: User;
  role: string;
}

export interface DocSummary {
  id: string;
  workspace_id: string;
  title: string;
  created_at: string;
  updated_at: string;
  sort_order?: number;
  fav_sort_order?: number | null;
  is_favorite?: boolean;
  thumbnail_asset_id?: string | null;
}

export type NodeType = 'text' | 'image' | 'svg' | 'icon' | 'link';
export type ArrowType = 'none' | 'one' | 'two';
export type MovingKind = 'icon' | 'dot' | 'image' | 'svg' | 'text';

export interface DiagramNode {
  id: string;
  type: NodeType;
  title: string;
  text: string;
  url: string;
  x: number;
  y: number;
  w: number;
  h: number;
  z: number;
  groupId: string | null;
  assetId?: string | null;
  svgCode?: string;
  icon?: string;
}

export interface DiagramEdge {
  id: string;
  source: string;
  target: string;
  arrow: ArrowType;
  label: string;
}

export interface DiagramGroup {
  id: string;
  name: string;
  nodeIds: string[];
}

export interface MovingObject {
  kind: MovingKind;
  label: string;
  text: string;
  assetId?: string | null;
  svgCode?: string;
}

export interface AnimationDef {
  id: string;
  name: string;
  moving: MovingObject;
  path: {
    kind: 'edge' | 'custom';
    edgeId: string | null;
    nodeIds: string[];
    edgeIds?: (string | null)[];
    // 구간별 재시작 여부: true인 구간은 시작 노드로 순간이동한 뒤 연결선을 따라 이동한다
    restarts?: boolean[];
    // 구간별 표시 텍스트 (재생 중 연결선 가운데에 표시)
    stepLabels?: (string | null)[];
  };
  speed: number;
}

export interface AnimationCombo {
  id: string;
  name: string;
  animationIds: string[];
  mode: 'sequential' | 'concurrent';
}

export interface DiagramData {
  nodes: DiagramNode[];
  edges: DiagramEdge[];
  groups: DiagramGroup[];
  animations: AnimationDef[];
  combos: AnimationCombo[];
}

export function emptyDiagram(): DiagramData {
  return { nodes: [], edges: [], groups: [], animations: [], combos: [] };
}

export function uid(): string {
  return Math.random().toString(36).slice(2, 10) + Date.now().toString(36);
}
