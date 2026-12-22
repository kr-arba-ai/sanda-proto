//! 문서를 그릴 좌표로 바꾼다: 노드 크기, 선 경로, 그룹 상자, 이름표 위치.

use crate::layout;
use crate::model::*;

pub const TITLE_SIZE: f32 = 15.0;
pub const TITLE_LINE: f32 = 20.0;
pub const DESC_SIZE: f32 = 12.5;
pub const DESC_LINE: f32 = 17.0;
pub const LABEL_SIZE: f32 = 12.0;
/// 노드 안 그림이 차지하는 높이 (크기를 직접 정하지 않았을 때)
pub const IMAGE_H: f32 = 84.0;
const IMAGE_W: f32 = 112.0;
const WRAP: f32 = 190.0;

/// 글꼴을 재지 않고 어림한 글 너비. 실제보다 조금 넉넉하다.
pub fn text_width(s: &str, size: f32) -> f32 {
    let em = |c: char| match c {
        '\u{200d}' | '\u{fe0f}' => 0.0,
        ' ' => 0.3,
        'i' | 'l' | 'I' | 'j' | '.' | ',' | '\'' | '|' | '!' | ':' | ';' | '(' | ')' | '[' | ']' => 0.34,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.92,
        'A'..='Z' => 0.7,
        c if (c as u32) < 0x1100 => 0.59,
        c if (c as u32) >= 0x1f000 => 1.35,
        _ => 0.98,
    };
    s.chars().map(em).sum::<f32>() * size
}

/// 너비에 맞춰 줄을 나눈다. 낱말 사이에서 먼저 나누고, 긴 낱말은 글자에서 나눈다.
pub fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = vec![];
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if text_width(&joined, size) <= width {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                if !line.is_empty() && text_width(&line, size) + text_width(&c.to_string(), size) > width {
                    out.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        }
        out.push(line);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeBox {
    pub c: Pt,
    pub s: Pt,
    pub title: Vec<String>,
    pub desc: Vec<String>,
}

impl NodeBox {
    pub fn rect(&self) -> Rect {
        Rect::from_center(self.c, self.s)
    }
    fn measure(n: &Node) -> NodeBox {
        let icon_w = if n.icon.is_some() { 26.0 } else { 0.0 };
        let (first, rest) = n.label.split_once('\n').unwrap_or((&n.label, ""));
        // 모양마다 글이 들어갈 수 있는 비율이 다르다.
        let (kx, ky, pad) = match n.kind {
            Kind::Diamond => (1.55, 1.75, pt(10.0, 6.0)),
            Kind::Circle => (1.28, 1.3, pt(14.0, 12.0)),
            Kind::Pill => (1.0, 1.0, pt(24.0, 13.0)),
            Kind::Db => (1.0, 1.0, pt(18.0, 21.0)),
            Kind::Doc => (1.0, 1.0, pt(18.0, 17.0)),
            _ => (1.0, 1.0, pt(18.0, 14.0)),
        };
        let inner = n.size.map_or(WRAP, |s| (s.x / kx - pad.x * 2.0).max(24.0));
        let title = if first.is_empty() { vec![] } else { wrap(first, TITLE_SIZE, inner - icon_w) };
        let desc = if rest.is_empty() { vec![] } else { wrap(rest, DESC_SIZE, inner) };
        let widest = |lines: &[String], size| lines.iter().map(|l| text_width(l, size)).fold(0.0, f32::max);
        let mut w = f32::max(widest(&title, TITLE_SIZE) + icon_w, widest(&desc, DESC_SIZE));
        let title_rows = title.len().max(n.icon.is_some() as usize) as f32;
        let mut h = title_rows * TITLE_LINE + desc.len() as f32 * DESC_LINE;
        if !title.is_empty() && !desc.is_empty() {
            h += 3.0;
        }
        if n.image.is_some() {
            w = w.max(IMAGE_W);
            h += IMAGE_H + if h > 0.0 { 6.0 } else { 0.0 };
        }
        let min = if n.kind == Kind::Circle { pt(84.0, 64.0) } else { pt(92.0, 48.0) };
        let even = |v: f32| (v / 2.0).ceil() * 2.0;
        let auto = pt(
            even(f32::max((w + pad.x * 2.0) * kx, min.x)),
            even(f32::max((h + pad.y * 2.0) * ky, min.y)),
        );
        NodeBox { c: Pt::default(), s: n.size.unwrap_or(auto), title, desc }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Right,
    Left,
    Bottom,
    Top,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Right, Side::Left, Side::Bottom, Side::Top];
    pub fn normal(self) -> Pt {
        match self {
            Side::Right => pt(1.0, 0.0),
            Side::Left => pt(-1.0, 0.0),
            Side::Bottom => pt(0.0, 1.0),
            Side::Top => pt(0.0, -1.0),
        }
    }
    fn horizontal(self) -> bool {
        matches!(self, Side::Right | Side::Left)
    }
}

/// 노드 가장자리에서 선이 붙는 점. `off` 는 변을 따라 가운데에서 벗어난 거리.
pub fn port(kind: Kind, r: &Rect, side: Side, off: f32) -> Pt {
    let (c, a, b) = (r.center(), r.w() / 2.0, r.h() / 2.0);
    let (reach, half) = if side.horizontal() { (a, b) } else { (b, a) };
    let k = (off / half).clamp(-0.95, 0.95);
    let depth = match kind {
        Kind::Circle => reach * (1.0 - k * k).sqrt(),
        Kind::Diamond => reach * (1.0 - k.abs()),
        Kind::Pill if side.horizontal() => a - b + b * (1.0 - k * k).sqrt(),
        _ => reach,
    };
    let along = if side.horizontal() { pt(0.0, off) } else { pt(off, 0.0) };
    c + side.normal() * depth + along
}

/// 3차 베지에 곡선 하나로 된 선 경로.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub ctrl: [Pt; 4],
    /// 곡선을 잘게 나눈 점과 시작부터의 거리
    pts: Vec<(Pt, f32)>,
    /// 이름표 가운데
    pub label: Pt,
}

fn cubic(c: &[Pt; 4], t: f32) -> Pt {
    let u = 1.0 - t;
    c[0] * (u * u * u) + c[1] * (3.0 * u * u * t) + c[2] * (3.0 * u * t * t) + c[3] * (t * t * t)
}

impl Route {
    fn new(ctrl: [Pt; 4]) -> Route {
        let mut pts: Vec<(Pt, f32)> = Vec::with_capacity(33);
        for i in 0..=32 {
            let p = cubic(&ctrl, i as f32 / 32.0);
            let d = pts.last().map_or(0.0, |(q, d)| d + p.dist(*q));
            pts.push((p, d));
        }
        let mut r = Route { ctrl, pts, label: Pt::default() };
        r.label = r.at(0.5);
        r
    }
    pub fn len(&self) -> f32 {
        self.pts.last().map_or(0.0, |p| p.1)
    }
    /// 길이 기준 비율(0~1) 지점.
    pub fn at(&self, frac: f32) -> Pt {
        let d = frac.clamp(0.0, 1.0) * self.len();
        let i = self.pts.partition_point(|p| p.1 < d).clamp(1, self.pts.len() - 1);
        let ((a, da), (b, db)) = (self.pts[i - 1], self.pts[i]);
        a.lerp(b, if db > da { (d - da) / (db - da) } else { 0.0 })
    }
    pub fn distance(&self, p: Pt) -> f32 {
        let seg = |a: Pt, b: Pt| {
            let d = b - a;
            let l2 = d.x * d.x + d.y * d.y;
            let t = if l2 > 0.0 { (((p - a).x * d.x + (p - a).y * d.y) / l2).clamp(0.0, 1.0) } else { 0.0 };
            p.dist(a + d * t)
        };
        self.pts.windows(2).map(|w| seg(w[0].0, w[1].0)).fold(f32::MAX, f32::min)
    }
    fn bounds(&self) -> Rect {
        self.pts.iter().map(|p| Rect { min: p.0, max: p.0 }).reduce(|a, b| a.union(&b)).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scene {
    pub nodes: Vec<NodeBox>,
    pub edges: Vec<Route>,
    pub groups: Vec<Rect>,
    pub bounds: Rect,
}

fn control(a: Pt, sa: Side, b: Pt, sb: Side, bulge: f32) -> [Pt; 4] {
    let d = b - a;
    let handle = if sa == sb {
        (44.0 + a.dist(b) * 0.16) * bulge
    } else if sa.horizontal() == sb.horizontal() {
        let ahead = if sa.horizontal() { d.x * sa.normal().x } else { d.y * sa.normal().y };
        if ahead > 0.0 { (ahead * 0.5).max(18.0) } else { (40.0 + a.dist(b) * 0.3).min(160.0) * bulge }
    } else {
        (a.dist(b) * 0.42).clamp(18.0, 130.0) * bulge
    };
    [a, a + sa.normal() * handle, b + sb.normal() * handle, b]
}

fn self_loop(r: &Rect) -> [Pt; 4] {
    let a = pt(r.max.x - r.w() * 0.28, r.min.y);
    let b = pt(r.max.x, r.min.y + r.h() * 0.34);
    [a, a + pt(6.0, -46.0), b + pt(50.0, -14.0), b]
}

/// 다른 노드를 피해 가는, 가장 짧고 곧은 선의 양 끝 방향을 고른다.
fn choose_sides(nodes: &[NodeBox], kinds: &[Kind], dir: Dir, a: usize, b: usize) -> (Side, Side, f32) {
    let (ra, rb) = (nodes[a].rect(), nodes[b].rect());
    let mut best = (f32::MAX, (Side::Right, Side::Left, 1.0));
    for sa in Side::ALL {
        for sb in Side::ALL {
            for bulge in [1.0, 2.1, 3.4] {
                let ctrl = control(port(kinds[a], &ra, sa, 0.0), sa, port(kinds[b], &rb, sb, 0.0), sb, bulge);
                let mut cost = if sa == sb {
                    95.0
                } else if sa.horizontal() == sb.horizontal() {
                    // 문서의 흐름 방향으로 드나드는 선을 좋아한다.
                    if sa.horizontal() == (dir == Dir::Right) { 0.0 } else { 40.0 }
                } else {
                    42.0
                } + (bulge - 1.0) * 24.0;
                let mut prev = ctrl[0];
                let mut hit = [usize::MAX; 4];
                let mut hits = 0;
                for i in 1..=18 {
                    let p = cubic(&ctrl, i as f32 / 18.0);
                    cost += p.dist(prev);
                    prev = p;
                    // 나온 노드를 되감아 도는 선은 읽기 어렵다.
                    if (4..15).contains(&i) && (ra.grow(8.0).contains(p) || rb.grow(8.0).contains(p)) {
                        cost += 60.0;
                    }
                    if i < 18 && (ra.grow(-2.0).contains(p) || rb.grow(-2.0).contains(p)) {
                        cost += 160.0;
                    }
                    for (k, n) in nodes.iter().enumerate() {
                        if k != a && k != b && n.rect().grow(9.0).contains(p) {
                            cost += 40.0;
                            if !hit.contains(&k) {
                                hit[hits % 4] = k;
                                hits += 1;
                                cost += 420.0;
                            }
                        }
                    }
                }
                if cost < best.0 - 0.01 {
                    best = (cost, (sa, sb, bulge));
                }
            }
        }
    }
    best.1
}

fn route_edges(doc: &Document, nodes: &[NodeBox]) -> Vec<Route> {
    let kinds: Vec<Kind> = doc.nodes.iter().map(|n| n.kind).collect();
    let ends: Vec<Option<(usize, usize)>> =
        doc.edges.iter().map(|e| Some((doc.index(&e.from)?, doc.index(&e.to)?))).collect();
    let picks: Vec<(Side, Side, f32)> = ends
        .iter()
        .map(|e| match e {
            Some((a, b)) if a != b => choose_sides(nodes, &kinds, doc.dir, *a, *b),
            _ => (Side::Top, Side::Right, 1.0),
        })
        .collect();
    // 한 변에 여러 선이 붙으면, 상대 노드가 놓인 순서대로 나란히 벌린다.
    let mut spread = vec![[0f32; 2]; ends.len()];
    for v in 0..nodes.len() {
        for side in Side::ALL {
            let mut here: Vec<(f32, usize, usize)> = vec![];
            for (i, e) in ends.iter().enumerate() {
                let Some((a, b)) = *e else { continue };
                if a == b {
                    continue;
                }
                for (end, me, other, s) in [(0, a, b, picks[i].0), (1, b, a, picks[i].1)] {
                    if me == v && s == side {
                        let c = nodes[other].c;
                        here.push((if side.horizontal() { c.y } else { c.x }, i, end));
                    }
                }
            }
            here.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
            let span = if side.horizontal() { nodes[v].s.y } else { nodes[v].s.x };
            let usable = span * if matches!(kinds[v], Kind::Diamond | Kind::Circle) { 0.5 } else { 0.72 };
            let gap = (usable / here.len().max(1) as f32).min(26.0);
            for (k, (_, i, end)) in here.iter().enumerate() {
                spread[*i][*end] = (k as f32 - (here.len() - 1) as f32 / 2.0) * gap;
            }
        }
    }
    ends.iter()
        .enumerate()
        .map(|(i, e)| {
            let Some((a, b)) = *e else { return Route::new([Pt::default(); 4]) };
            let (ra, rb) = (nodes[a].rect(), nodes[b].rect());
            if a == b {
                return Route::new(self_loop(&ra));
            }
            let (sa, sb, bulge) = picks[i];
            // 화살촉이 노드 테두리와 붙지 않게 조금 띄운다.
            let from = port(kinds[a], &ra, sa, spread[i][0]) + sa.normal() * if doc.edges[i].both { 4.0 } else { 1.0 };
            let to = port(kinds[b], &rb, sb, spread[i][1]) + sb.normal() * 4.0;
            Route::new(control(from, sa, to, sb, bulge))
        })
        .collect()
}

pub fn label_rect(c: Pt, text: &str) -> Rect {
    Rect::from_center(c, pt(text_width(text, LABEL_SIZE) + 14.0, 22.0))
}

/// 이름표를 선 가운데 근처에서 노드나 다른 이름표와 가장 덜 겹치는 곳에 둔다.
fn place_labels(doc: &Document, nodes: &[NodeBox], edges: &mut [Route]) {
    let mut taken: Vec<Rect> = vec![];
    for (e, r) in doc.edges.iter().zip(edges.iter_mut()) {
        if e.label.is_empty() {
            continue;
        }
        let overlap = |c: Pt| {
            let me = label_rect(c, &e.label);
            nodes
                .iter()
                .map(|n| n.rect())
                .chain(taken.iter().copied())
                .filter(|o| o.intersects(&me))
                .map(|o| (o.max.x.min(me.max.x) - o.min.x.max(me.min.x)) * (o.max.y.min(me.max.y) - o.min.y.max(me.min.y)))
                .sum::<f32>()
        };
        let best = [0.5, 0.42, 0.58, 0.34, 0.66, 0.26, 0.74]
            .into_iter()
            .map(|t| (overlap(r.at(t)), r.at(t)))
            .reduce(|a, b| if b.0 < a.0 { b } else { a });
        r.label = best.map_or(r.label, |b| b.1);
        taken.push(label_rect(r.label, &e.label));
    }
}

pub const GROUP_PAD: f32 = 18.0;
pub const GROUP_HEAD: f32 = 30.0;

impl Scene {
    pub fn build(doc: &Document) -> Scene {
        let mut nodes: Vec<NodeBox> = doc.nodes.iter().map(NodeBox::measure).collect();
        let sizes: Vec<Pt> = nodes.iter().map(|n| n.s).collect();
        for (n, c) in nodes.iter_mut().zip(layout::resolve(doc, &sizes)) {
            n.c = c;
        }
        let mut edges = route_edges(doc, &nodes);
        place_labels(doc, &nodes, &mut edges);
        let groups: Vec<Rect> = doc
            .groups
            .iter()
            .map(|g| {
                let r = g.members.iter().filter_map(|m| doc.index(m)).map(|i| nodes[i].rect()).reduce(|a, b| a.union(&b));
                let mut r = r.unwrap_or_default().grow(GROUP_PAD);
                r.min.y -= GROUP_HEAD - GROUP_PAD;
                r.max.x = r.max.x.max(r.min.x + text_width(&g.label, 13.0) + 32.0);
                r
            })
            .collect();
        let bounds = nodes
            .iter()
            .map(|n| n.rect())
            .chain(groups.iter().copied())
            .chain(edges.iter().map(|e| e.bounds()))
            .chain(doc.edges.iter().zip(&edges).filter(|(e, _)| !e.label.is_empty()).map(|(e, r)| label_rect(r.label, &e.label)))
            .reduce(|a, b| a.union(&b))
            .unwrap_or(Rect { min: pt(0.0, 0.0), max: pt(480.0, 280.0) });
        Scene { nodes, edges, groups, bounds }
    }

    /// 가장 위에 그려진 노드부터 찾는다.
    pub fn node_at(&self, p: Pt) -> Option<usize> {
        self.nodes.iter().rposition(|n| n.rect().contains(p))
    }
    pub fn edge_at(&self, doc: &Document, p: Pt, tolerance: f32) -> Option<usize> {
        let on_label = |i: &usize| !doc.edges[*i].label.is_empty() && label_rect(self.edges[*i].label, &doc.edges[*i].label).contains(p);
        (0..self.edges.len()).find(on_label).or_else(|| {
            let near = self.edges.iter().map(|e| e.distance(p)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1));
            near.filter(|n| n.1 <= tolerance).map(|n| n.0)
        })
    }
    /// 그룹은 이름 줄과 테두리로만 잡힌다. 안쪽 빈 곳은 캔버스처럼 다룬다.
    pub fn group_at(&self, p: Pt, tolerance: f32) -> Option<usize> {
        self.groups.iter().position(|g| {
            let head = Rect { min: g.min, max: pt(g.max.x, g.min.y + GROUP_HEAD) };
            head.contains(p) || (g.grow(tolerance).contains(p) && !g.grow(-tolerance).contains(p))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::parse;

    fn scene(t: &str) -> (Document, Scene) {
        let d = parse(t).0;
        let s = Scene::build(&d);
        (d, s)
    }

    #[test]
    fn go_and_return_lines_run_side_by_side() {
        let (_, s) = scene("a -> b\nb -> a");
        let (go, back) = (&s.edges[0], &s.edges[1]);
        for t in [0.1, 0.5, 0.9] {
            assert!(go.at(t).dist(back.at(1.0 - t)) > 15.0);
        }
    }

    #[test]
    fn long_lines_avoid_nodes_between() {
        let (_, s) = scene("a -> b -> c -> d\na -> d\nd -> a");
        for e in &s.edges[3..] {
            for t in 1..40 {
                let p = e.at(t as f32 / 40.0);
                assert!(!s.nodes[1].rect().contains(p) && !s.nodes[2].rect().contains(p));
            }
        }
    }

    #[test]
    fn wrap_keeps_every_letter() {
        let t = "아주 긴 이름표는 여러줄로나누어도글자가사라지지않는다 ok";
        let w = wrap(t, 15.0, 80.0);
        assert!(w.len() > 3 && w.iter().all(|l| text_width(l, 15.0) <= 80.0));
        assert_eq!(w.concat().replace(' ', ""), t.replace(' ', ""));
    }

    #[test]
    fn route_position_is_proportional_to_length() {
        let r = Route::new([pt(0.0, 0.0), pt(100.0, 0.0), pt(0.0, 100.0), pt(100.0, 100.0)]);
        assert_eq!(r.at(0.0), pt(0.0, 0.0));
        assert_eq!(r.at(1.0), pt(100.0, 100.0));
        assert!((r.at(0.25).dist(r.at(0.5)) - r.at(0.5).dist(r.at(0.75))).abs() < 1.0);
    }
}
