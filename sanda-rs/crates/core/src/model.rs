//! 문서 모델: 노드, 연결선, 그룹, 그리고 절차.

use std::collections::BTreeMap;
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Pt {
    Pt { x, y }
}

impl Pt {
    pub fn len(self) -> f32 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: Pt) -> f32 {
        (self - o).len()
    }
    pub fn lerp(self, o: Pt, t: f32) -> Pt {
        self + (o - self) * t
    }
}
impl Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        pt(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        pt(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f32> for Pt {
    type Output = Pt;
    fn mul(self, k: f32) -> Pt {
        pt(self.x * k, self.y * k)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub min: Pt,
    pub max: Pt,
}

impl Rect {
    pub fn from_center(c: Pt, s: Pt) -> Rect {
        Rect { min: c - s * 0.5, max: c + s * 0.5 }
    }
    pub fn from_corners(a: Pt, b: Pt) -> Rect {
        Rect { min: pt(a.x.min(b.x), a.y.min(b.y)), max: pt(a.x.max(b.x), a.y.max(b.y)) }
    }
    pub fn w(&self) -> f32 {
        self.max.x - self.min.x
    }
    pub fn h(&self) -> f32 {
        self.max.y - self.min.y
    }
    pub fn center(&self) -> Pt {
        self.min.lerp(self.max, 0.5)
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect { min: self.min - pt(d, d), max: self.max + pt(d, d) }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect {
            min: pt(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: pt(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.min.x < o.max.x && self.max.x > o.min.x && self.min.y < o.max.y && self.max.y > o.min.y
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// (스크립트 이름, 영어 이름, 색)
pub const PALETTE: [(&str, &str, Rgb); 9] = [
    ("파랑", "blue", Rgb(0x2f, 0x6b, 0xff)),
    ("주황", "orange", Rgb(0xef, 0x66, 0x14)),
    ("초록", "green", Rgb(0x12, 0x93, 0x5b)),
    ("보라", "purple", Rgb(0x8b, 0x46, 0xd3)),
    ("분홍", "pink", Rgb(0xd9, 0x3a, 0x86)),
    ("청록", "teal", Rgb(0x0b, 0x8f, 0xa3)),
    ("빨강", "red", Rgb(0xd9, 0x36, 0x36)),
    ("노랑", "yellow", Rgb(0xd1, 0x92, 0x00)),
    ("회색", "gray", Rgb(0x68, 0x70, 0x7d)),
];

impl Rgb {
    /// 절차에 색을 지정하지 않았을 때 순서대로 돌아가며 쓰는 색.
    pub fn auto(index: usize) -> Rgb {
        PALETTE[index % 7].2
    }
    pub fn parse(s: &str) -> Option<Rgb> {
        if let Some(c) = PALETTE.iter().find(|(ko, en, _)| *ko == s || *en == s) {
            return Some(c.2);
        }
        let h = s.strip_prefix('#')?;
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
    pub fn script(self) -> String {
        PALETTE.iter().find(|c| c.2 == self).map_or_else(|| self.hex(), |c| c.0.to_string())
    }
    pub fn mix(self, o: Rgb, t: f32) -> Rgb {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Box,
    Pill,
    Diamond,
    Circle,
    Db,
    Doc,
    Note,
}

impl Kind {
    /// (종류, 스크립트 이름, 영어 이름)
    pub const ALL: [(Kind, &'static str, &'static str); 7] = [
        (Kind::Box, "사각", "box"),
        (Kind::Pill, "알약", "pill"),
        (Kind::Diamond, "판단", "diamond"),
        (Kind::Circle, "원", "circle"),
        (Kind::Db, "저장소", "db"),
        (Kind::Doc, "문서", "doc"),
        (Kind::Note, "메모", "note"),
    ];
    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.iter().find(|k| k.1 == s || k.2 == s).map(|k| k.0)
    }
    pub fn name(self) -> &'static str {
        Kind::ALL.iter().find(|k| k.0 == self).map_or("사각", |k| k.1)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Node {
    pub id: String,
    /// 첫 줄은 제목, 나머지 줄은 작은 설명으로 그린다.
    pub label: String,
    pub kind: Kind,
    pub color: Option<Rgb>,
    pub icon: Option<String>,
    /// [`Document::assets`] 의 이름.
    pub image: Option<String>,
    pub link: Option<String>,
    /// 중심 좌표. 없으면 자동 배치.
    pub pos: Option<Pt>,
    /// 없으면 글자 양에 맞춘다.
    pub size: Option<Pt>,
    pub comment: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub dashed: bool,
    pub both: bool,
    pub color: Option<Rgb>,
    pub comment: Vec<String>,
}

impl Edge {
    pub fn new_plain(from: &str, to: &str) -> Edge {
        Edge { from: from.into(), to: to.into(), ..Default::default() }
    }
    fn is_plain(&self) -> bool {
        self.label.is_empty() && !self.dashed && !self.both && self.color.is_none() && self.comment.is_empty()
    }
    /// 이 선을 타고 `a` 에서 `b` 로 갈 수 있는가.
    pub fn carries(&self, a: &str, b: &str) -> bool {
        (self.from == a && self.to == b) || (self.both && self.from == b && self.to == a)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Group {
    pub label: String,
    pub members: Vec<String>,
    pub color: Option<Rgb>,
    pub comment: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// 모든 출발 노드에서 모든 도착 노드로 동시에 이동한다.
    Move { from: Vec<String>, to: Vec<String> },
    /// 노드를 강조한다.
    At(Vec<String>),
    /// 설명만 보여 준다.
    Wait,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub act: Act,
    pub caption: String,
    /// 초. 없으면 설명 길이에 맞춘다.
    pub dur: Option<f32>,
    /// 이 단계에서 움직이는 물건. 없으면 절차의 아이콘.
    pub icon: Option<String>,
    /// 단계가 닿은 노드에 남기는 표시 (예: ✅).
    pub mark: Option<String>,
    pub comment: Vec<String>,
}

impl Step {
    pub fn new(act: Act) -> Step {
        Step { act, caption: String::new(), dur: None, icon: None, mark: None, comment: vec![] }
    }
    pub fn mv(from: &str, to: &str) -> Step {
        Step::new(Act::Move { from: vec![from.into()], to: vec![to.into()] })
    }
    /// 설명을 읽을 시간을 포함한 자동 길이.
    pub fn auto_duration(&self) -> f32 {
        let base = match self.act {
            Act::Move { .. } => 1.8,
            Act::At(_) => 1.4,
            Act::Wait => 1.2,
        };
        let read = 0.8 + self.caption.chars().count() as f32 * 0.09;
        (f32::max(base, read).min(8.0) * 10.0).round() / 10.0
    }
    pub fn duration(&self) -> f32 {
        self.dur.unwrap_or_else(|| self.auto_duration()).clamp(0.2, 600.0)
    }
    /// 단계가 끝났을 때 절차가 머무는 노드들.
    pub fn ends_at(&self) -> &[String] {
        match &self.act {
            Act::Move { to, .. } => to,
            Act::At(n) => n,
            Act::Wait => &[],
        }
    }
    pub fn node_ids(&self) -> Vec<&String> {
        match &self.act {
            Act::Move { from, to } => from.iter().chain(to).collect(),
            Act::At(n) => n.iter().collect(),
            Act::Wait => vec![],
        }
    }
    fn node_ids_mut(&mut self) -> Vec<&mut String> {
        match &mut self.act {
            Act::Move { from, to } => from.iter_mut().chain(to).collect(),
            Act::At(n) => n.iter_mut().collect(),
            Act::Wait => vec![],
        }
    }
    /// 동시에 움직이는 (출발, 도착) 쌍.
    pub fn legs(&self) -> Vec<(&str, &str)> {
        match &self.act {
            Act::Move { from, to } => {
                from.iter().flat_map(|a| to.iter().map(move |b| (a.as_str(), b.as_str()))).collect()
            }
            _ => vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// 재생을 시작하고 n초 뒤.
    Time(f32),
    /// 다른 절차(id)가 끝난 뒤.
    After(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Procedure {
    /// 문서 안에서만 쓰는 번호. 스크립트에는 나타나지 않는다.
    pub id: u32,
    pub name: String,
    pub color: Rgb,
    pub icon: Option<String>,
    pub start: Start,
    pub steps: Vec<Step>,
    pub comment: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dir {
    #[default]
    Right,
    Down,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    pub title: String,
    pub dir: Dir,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
    pub procs: Vec<Procedure>,
    /// 이미지 이름 → data URI
    pub assets: BTreeMap<String, String>,
    /// 마지막 항목 뒤에 남은 주석.
    pub tail: Vec<String>,
}

/// 스크립트에서 따옴표 없이 쓸 수 있는 이름으로 바꾼다.
/// 이름표 없이 만든 노드의 id.
const NAMELESS: &str = "항목";

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.lines().next().unwrap_or("").trim().chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c)
        } else if (c.is_whitespace() || c == '-' || c == '/') && !out.is_empty() && !out.ends_with('_') {
            out.push('_')
        }
    }
    let cut: String = out.chars().take(24).collect();
    cut.trim_end_matches('_').to_string()
}

pub fn safe_link(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

pub fn safe_image(s: &str) -> bool {
    s.starts_with("data:image/")
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b":/;,+=.-_%".contains(&b))
}

impl Document {
    /// 내용이 같은가. 절차 번호는 화면마다 다를 수 있으므로 순서로 견준다.
    pub fn same(&self, o: &Document) -> bool {
        let place = |d: &Document, s: Start| match s {
            Start::After(id) => Err(d.procs.iter().position(|p| p.id == id)),
            Start::Time(t) => Ok(t),
        };
        let proc_eq = |(a, b): (&Procedure, &Procedure)| {
            a.name == b.name
                && a.color == b.color
                && a.icon == b.icon
                && a.steps == b.steps
                && a.comment == b.comment
                && place(self, a.start) == place(o, b.start)
        };
        self.title == o.title
            && self.dir == o.dir
            && self.nodes == o.nodes
            && self.edges == o.edges
            && self.groups == o.groups
            && self.procs.len() == o.procs.len()
            && self.procs.iter().zip(&o.procs).all(proc_eq)
            && self.assets == o.assets
            && self.tail == o.tail
    }
    pub fn index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    pub fn proc(&self, id: u32) -> Option<&Procedure> {
        self.procs.iter().find(|p| p.id == id)
    }
    pub fn proc_mut(&mut self, id: u32) -> Option<&mut Procedure> {
        self.procs.iter_mut().find(|p| p.id == id)
    }
    pub fn group_of(&self, id: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.members.iter().any(|m| m == id))
    }
    /// `from → to` 로 갈 수 있는 연결선과, 거꾸로 타야 하는지 여부.
    pub fn find_edge(&self, from: &str, to: &str) -> Option<(usize, bool)> {
        let direct = self.edges.iter().position(|e| e.from == from && e.to == to);
        direct
            .map(|i| (i, false))
            .or_else(|| self.edges.iter().position(|e| e.carries(from, to)).map(|i| (i, true)))
    }

    pub fn free_id(&self, want: &str) -> String {
        let base = if want.is_empty() { NAMELESS } else { want };
        if self.node(base).is_none() && !crate::script::is_keyword(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base}{i}")).find(|s| self.node(s).is_none()).unwrap_or_default()
    }

    pub fn add_node(&mut self, label: &str, kind: Kind, pos: Option<Pt>) -> String {
        let id = self.free_id(&slug(label));
        self.nodes.push(Node { id: id.clone(), label: label.into(), kind, pos, ..Default::default() });
        id
    }

    /// 이름표를 다 고친 뒤, id가 예전 이름표에서 만들어진 것이면 새 이름표에 맞춰 바꾼다.
    /// 스크립트를 읽기 쉽게 유지하는 장치다. 바뀐(또는 그대로인) id를 돌려준다.
    pub fn settle_id(&mut self, id: &str, old_label: &str) -> String {
        let Some(n) = self.node(id) else { return id.into() };
        let old = match slug(old_label) {
            s if s.is_empty() => NAMELESS.to_string(),
            s => s,
        };
        let derived = id
            .strip_prefix(old.as_str())
            .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()));
        let want = slug(&n.label);
        if !derived || want.is_empty() || want == id || n.label == old_label {
            return id.into();
        }
        let new = self.free_id(&want);
        self.rename_id(id, &new);
        new
    }

    pub(crate) fn rename_id(&mut self, old: &str, new: &str) {
        let swap = |s: &mut String| {
            if s == old {
                *s = new.to_string()
            }
        };
        self.nodes.iter_mut().for_each(|n| swap(&mut n.id));
        for e in &mut self.edges {
            swap(&mut e.from);
            swap(&mut e.to);
        }
        self.groups.iter_mut().flat_map(|g| &mut g.members).for_each(swap);
        self.procs.iter_mut().flat_map(|p| &mut p.steps).flat_map(|s| s.node_ids_mut()).for_each(swap);
    }

    pub fn remove_node(&mut self, id: &str) {
        self.nodes.retain(|n| n.id != id);
        self.edges.retain(|e| e.from != id && e.to != id);
        for g in &mut self.groups {
            g.members.retain(|m| m != id);
        }
        self.groups.retain(|g| !g.members.is_empty());
        for p in &mut self.procs {
            p.steps.retain_mut(|s| match &mut s.act {
                Act::Move { from, to } => {
                    from.retain(|n| n != id);
                    to.retain(|n| n != id);
                    !from.is_empty() && !to.is_empty()
                }
                Act::At(n) => {
                    n.retain(|n| n != id);
                    !n.is_empty()
                }
                Act::Wait => true,
            });
        }
    }

    /// 연결선을 지운다. 탈 선이 없어진 이동 단계도 함께 지우고, 지운 단계 수를 돌려준다.
    pub fn remove_edge(&mut self, index: usize) -> usize {
        if index >= self.edges.len() {
            return 0;
        }
        self.edges.remove(index);
        let edges = &self.edges;
        let mut removed = 0;
        for p in &mut self.procs {
            p.steps.retain(|s| {
                let ok = s.legs().iter().all(|(a, b)| a == b || edges.iter().any(|e| e.carries(a, b)));
                removed += !ok as usize;
                ok
            });
        }
        removed
    }

    pub fn unique_proc_name(&self, want: &str, except: Option<u32>) -> String {
        let taken = |n: &str| self.procs.iter().any(|p| p.name == n && Some(p.id) != except);
        let want = if want.trim().is_empty() { "절차" } else { want.trim() };
        if !taken(want) {
            return want.to_string();
        }
        (2..).map(|i| format!("{want} {i}")).find(|n| !taken(n)).unwrap_or_default()
    }

    pub fn add_proc(&mut self, name: &str) -> u32 {
        let id = self.procs.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let used = |c: &Rgb| self.procs.iter().any(|p| p.color == *c);
        let color = (0..7).map(Rgb::auto).find(|c| !used(c)).unwrap_or(Rgb::auto(self.procs.len()));
        self.procs.push(Procedure {
            id,
            name: self.unique_proc_name(name, None),
            color,
            icon: None,
            start: Start::Time(0.0),
            steps: vec![],
            comment: vec![],
        });
        id
    }

    pub fn remove_proc(&mut self, id: u32) {
        self.procs.retain(|p| p.id != id);
        for p in &mut self.procs {
            if p.start == Start::After(id) {
                p.start = Start::Time(0.0);
            }
        }
    }

    /// 절차 `a` 를 `b` 뒤에 시작시키면 서로를 기다리게 되는가.
    pub fn would_cycle(&self, a: u32, b: u32) -> bool {
        let mut cur = b;
        for _ in 0..=self.procs.len() {
            if cur == a {
                return true;
            }
            match self.proc(cur).map(|p| p.start) {
                Some(Start::After(n)) => cur = n,
                _ => return false,
            }
        }
        true
    }

    /// 이동 단계마다 타고 갈 연결선이 있도록 채운다.
    pub fn ensure_edges(&mut self) {
        let want: Vec<(String, String)> = self
            .procs
            .iter()
            .flat_map(|p| &p.steps)
            .flat_map(|s| s.legs())
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        for (from, to) in want {
            if self.find_edge(&from, &to).is_none() {
                self.edges.push(Edge { from, to, ..Default::default() });
            }
        }
    }

    /// 단계에서 저절로 생기는 선이라 스크립트에 따로 적지 않아도 되는가.
    pub fn is_implied_edge(&self, index: usize) -> bool {
        let e = &self.edges[index];
        e.is_plain()
            && e.from != e.to
            && self.procs.iter().flat_map(|p| &p.steps).flat_map(|s| s.legs()).any(|(a, b)| a == e.from && b == e.to)
            && !self.edges.iter().enumerate().any(|(i, o)| i != index && o.carries(&e.from, &e.to))
    }

    /// 선·그룹·단계에서 언급되며 꾸밈이 없어 스크립트에 따로 적지 않아도 되는가.
    pub fn is_implied_node(&self, n: &Node) -> bool {
        n.label == n.id
            // 다른 노드의 이름표와 id가 같으면 읽을 때 헷갈리므로 적어 둔다.
            && !self.nodes.iter().any(|o| o.id != n.id && o.label.lines().next() == Some(&n.id))
            && n.kind == Kind::Box
            && n.color.is_none()
            && n.icon.is_none()
            && n.image.is_none()
            && n.link.is_none()
            && n.comment.is_empty()
            && (self.edges.iter().any(|e| e.from == n.id || e.to == n.id)
                || self.groups.iter().any(|g| g.members.contains(&n.id))
                || self.procs.iter().flat_map(|p| &p.steps).any(|s| s.node_ids().contains(&&n.id)))
    }

    /// 노드와 선의 순서를 스크립트로 저장했다가 다시 읽은 것과 똑같이 맞춘다.
    /// 자동 배치가 순서를 참고하므로, 저장 전후에 그림이 달라지지 않게 하는 장치다.
    pub fn normalize(&mut self) {
        self.ensure_edges();
        let implied: Vec<bool> = (0..self.edges.len()).map(|i| self.is_implied_edge(i)).collect();
        let mut explicit = vec![];
        let mut rest = vec![];
        for (e, implied) in std::mem::take(&mut self.edges).into_iter().zip(implied) {
            if implied { &mut rest } else { &mut explicit }.push(e);
        }
        self.edges = explicit;
        let mut mentions: Vec<String> = vec![];
        for e in &self.edges {
            mentions.extend([e.from.clone(), e.to.clone()]);
        }
        mentions.extend(self.groups.iter().flat_map(|g| g.members.iter().cloned()));
        for s in self.procs.iter().flat_map(|p| &p.steps) {
            mentions.extend(s.node_ids().into_iter().cloned());
            for (a, b) in s.legs() {
                if let Some(i) = rest.iter().position(|e| e.from == a && e.to == b) {
                    self.edges.push(rest.remove(i));
                }
            }
        }
        let implied: Vec<bool> = self.nodes.iter().map(|n| self.is_implied_node(n)).collect();
        let rank = |id: &str| mentions.iter().position(|m| m == id).unwrap_or(usize::MAX);
        let mut keyed: Vec<_> = std::mem::take(&mut self.nodes)
            .into_iter()
            .zip(implied)
            .enumerate()
            .map(|(i, (n, implied))| ((implied, if implied { rank(&n.id) } else { i }), n))
            .collect();
        keyed.sort_by_key(|(k, _)| *k);
        self.nodes = keyed.into_iter().map(|(_, n)| n).collect();
    }

    /// 쓰지 않는 이미지를 버린다.
    pub fn prune_assets(&mut self) {
        let used: Vec<&String> = self.nodes.iter().filter_map(|n| n.image.as_ref()).collect();
        let keep: Vec<String> = self.assets.keys().filter(|k| used.contains(k)).cloned().collect();
        self.assets.retain(|k, _| keep.contains(k));
    }
}
