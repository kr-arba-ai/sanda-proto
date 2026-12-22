//! 자동 배치. 흐름 방향으로 층을 나누고, 노드(또는 그룹 전체)를 칸에 겹치지 않게 놓는다.

use crate::model::*;
use crate::scene::text_width;
use std::collections::HashMap;

struct Graph {
    n: usize,
    /// 되돌아가는 선을 뺀 이동 방향의 선
    down: Vec<(usize, usize)>,
    /// 서로 다른 두 노드를 잇는 모든 선
    links: Vec<(usize, usize)>,
}

fn build_graph(doc: &Document) -> Graph {
    let n = doc.nodes.len();
    let index: HashMap<&str, usize> = doc.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let mut links: Vec<(usize, usize)> = vec![];
    // 절차가 지나가는 순서가 그림의 흐름이 되도록 단계를 먼저 본다.
    let steps = doc.procs.iter().flat_map(|p| &p.steps).flat_map(|s| s.legs());
    let edges = doc.edges.iter().map(|e| (e.from.as_str(), e.to.as_str()));
    for (a, b) in steps.chain(edges) {
        if let (Some(&a), Some(&b)) = (index.get(a), index.get(b)) {
            if a != b && !links.contains(&(a, b)) {
                links.push((a, b));
            }
        }
    }
    let mut out = vec![vec![]; n];
    let mut indeg = vec![0; n];
    for &(a, b) in &links {
        out[a].push(b);
        indeg[b] += 1;
    }
    // 깊이 우선으로 훑으며, 지나온 길로 되돌아가는 선을 찾아 뺀다.
    let mut roots: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    roots.extend(links.iter().map(|l| l.0));
    let mut state = vec![0u8; n];
    let mut down = vec![];
    for root in roots {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        let mut stack = vec![(root, 0)];
        while let Some((v, i)) = stack.last_mut() {
            let v = *v;
            if let Some(&w) = out[v].get(*i) {
                *i += 1;
                if state[w] != 1 {
                    down.push((v, w));
                }
                if state[w] == 0 {
                    state[w] = 1;
                    stack.push((w, 0));
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    Graph { n, down, links }
}

fn layers(g: &Graph) -> Vec<usize> {
    let mut layer = vec![0usize; g.n];
    // 순환이 없으므로 많아야 n번이면 멈춘다.
    for _ in 0..g.n {
        let mut changed = false;
        for &(a, b) in &g.down {
            if layer[b] < layer[a] + 1 {
                layer[b] = layer[a] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // 들어오는 선이 없는 노드는 다음 노드 바로 앞에 둔다.
    for v in 0..g.n {
        if g.down.iter().all(|e| e.1 != v) {
            if let Some(m) = g.down.iter().filter(|e| e.0 == v).map(|e| layer[e.1]).min() {
                layer[v] = m - 1;
            }
        }
    }
    layer
}

/// 한 덩어리로 놓이는 노드들: 그룹 하나, 또는 그룹에 없는 노드 하나.
struct Unit {
    /// (노드, 층, 덩어리 안에서의 줄)
    cells: Vec<(usize, usize, i32)>,
    first: usize,
    last: usize,
    height: i32,
    group: bool,
}

/// 모든 노드의 중심 좌표를 새로 정한다. 저장된 좌표는 보지 않는다.
pub fn arrange(doc: &Document, sizes: &[Pt]) -> Vec<Pt> {
    let g = build_graph(doc);
    if g.n == 0 {
        return vec![];
    }
    let mut layer = layers(&g);
    let depth = layer.iter().max().map_or(1, |m| m + 1);
    let linked: Vec<bool> = (0..g.n).map(|v| g.links.iter().any(|l| l.0 == v || l.1 == v)).collect();
    for (k, v) in (0..g.n).filter(|&v| !linked[v] && doc.group_of(&doc.nodes[v].id).is_none()).enumerate() {
        layer[v] = k % depth.max(4);
    }

    let mut units: Vec<Unit> = vec![];
    let mut unit_of = vec![usize::MAX; g.n];
    let mut member_lists: Vec<(Vec<usize>, bool)> = doc
        .groups
        .iter()
        .map(|gr| (gr.members.iter().filter_map(|m| doc.index(m)).collect(), true))
        .collect();
    let grouped: Vec<usize> = member_lists.iter().flat_map(|m| m.0.clone()).collect();
    member_lists.extend((0..g.n).filter(|v| !grouped.contains(v)).map(|v| (vec![v], false)));
    for (mut members, group) in member_lists {
        members.retain(|&v| unit_of[v] == usize::MAX);
        if members.is_empty() {
            continue;
        }
        // 서로 이어지지 않은 그룹 구성원은 한 줄로 늘어놓는다.
        let loose = members.iter().all(|&v| !linked[v]);
        let near = members.iter().filter(|&&v| linked[v]).map(|&v| layer[v]).min().unwrap_or(0);
        let mut rows: HashMap<usize, i32> = HashMap::new();
        let mut cells = vec![];
        for (k, &v) in members.iter().enumerate() {
            if loose {
                layer[v] = k % 4;
            } else if !linked[v] {
                layer[v] = near;
            }
            let row = rows.entry(layer[v]).or_insert(0);
            cells.push((v, layer[v], *row));
            *row += 1;
            unit_of[v] = units.len();
        }
        units.push(Unit {
            first: cells.iter().map(|c| c.1).min().unwrap_or(0),
            last: cells.iter().map(|c| c.1).max().unwrap_or(0),
            height: rows.values().copied().max().unwrap_or(1),
            cells,
            group,
        });
    }

    // 이어진 덩어리끼리 묶어, 묶음마다 아래쪽 새 줄에서 시작한다.
    let mut comp: Vec<usize> = (0..units.len()).collect();
    for &(a, b) in &g.links {
        let (ca, cb) = (comp[unit_of[a]], comp[unit_of[b]]);
        let (lo, hi) = (ca.min(cb), ca.max(cb));
        comp.iter_mut().filter(|c| **c == hi).for_each(|c| *c = lo);
    }
    let lead = |u: &Unit| u.cells.iter().map(|c| (layer[c.0], c.0)).min().unwrap_or((0, 0));
    let mut comps: Vec<usize> = comp.clone();
    comps.sort();
    comps.dedup();
    let isolated = |c: usize| units.iter().zip(&comp).all(|(u, k)| *k != c || (!u.group && !linked[u.cells[0].0]));
    comps.sort_by_key(|&c| (isolated(c), units.iter().zip(&comp).filter(|(_, k)| **k == c).map(|(u, _)| lead(u).1).min()));

    let mut row_of = vec![0i32; g.n];
    let mut placed = vec![false; g.n];
    let mut floor = 0i32;
    let mut shelf: HashMap<(usize, i32), ()> = HashMap::new();
    let mut isolated_floor: Option<i32> = None;
    for c in comps {
        let alone = isolated(c);
        let base = if alone { *isolated_floor.get_or_insert(floor) } else { floor };
        let mut order: Vec<usize> = (0..units.len()).filter(|&u| comp[u] == c).collect();
        order.sort_by_key(|&u| lead(&units[u]));
        let mut local: Vec<(usize, i32)> = vec![];
        let mut used: HashMap<(usize, i32), ()> = HashMap::new();
        for u in order {
            let unit = &units[u];
            let mut wish: Vec<f32> = vec![];
            for &(a, b) in &g.links {
                for (me, other) in [(a, b), (b, a)] {
                    if unit_of[me] == u && placed[other] && unit_of[other] != u {
                        let inner = unit.cells.iter().find(|c| c.0 == me).map_or(0, |c| c.2);
                        // 바로 이웃한 층의 연결을 더 세게 따른다.
                        let near = if layer[me].abs_diff(layer[other]) == 1 { 3 } else { 1 };
                        wish.extend(std::iter::repeat_n((row_of[other] - inner) as f32, near));
                    }
                }
            }
            let want = if wish.is_empty() { 0.0 } else { wish.iter().sum::<f32>() / wish.len() as f32 };
            let want = want.round() as i32;
            let free = |r: i32| {
                (unit.first..=unit.last)
                    .all(|l| (r..r + unit.height).all(|r| !used.contains_key(&(l, r)) && !(alone && shelf.contains_key(&(l, r)))))
            };
            let row = (0..)
                .flat_map(|d| [want + d, want - d])
                .find(|&r| (!alone || r >= 0) && free(r))
                .unwrap_or(want);
            for l in unit.first..=unit.last {
                for r in row..row + unit.height {
                    used.insert((l, r), ());
                }
            }
            for &(v, _, inner) in &unit.cells {
                row_of[v] = row + inner;
                placed[v] = true;
            }
            local.push((u, row));
        }
        let top = if alone { 0 } else { local.iter().map(|l| l.1).min().unwrap_or(0) };
        let bottom = local.iter().map(|l| l.1 + units[l.0].height).max().unwrap_or(1);
        for (u, _) in &local {
            for &(v, _, _) in &units[*u].cells {
                if alone {
                    shelf.insert((layer[v], row_of[v]), ());
                }
                row_of[v] += base - top;
            }
        }
        floor = floor.max(base + bottom - top);
    }

    to_points(doc, sizes, &layer, &row_of, &units)
}

/// 층과 줄 번호를 실제 간격으로 바꾼다.
fn to_points(doc: &Document, sizes: &[Pt], layer: &[usize], row_of: &[i32], units: &[Unit]) -> Vec<Pt> {
    let down = doc.dir == Dir::Down;
    let main = |p: Pt| if down { p.y } else { p.x };
    let cross = |p: Pt| if down { p.x } else { p.y };
    let layers = layer.iter().max().map_or(0, |m| m + 1);
    let rows = row_of.iter().max().map_or(0, |m| m + 1) as usize;
    let mut layer_size = vec![0f32; layers];
    let mut row_size = vec![0f32; rows];
    for (v, s) in sizes.iter().enumerate() {
        let (l, r) = (layer[v], row_of[v] as usize);
        layer_size[l] = layer_size[l].max(main(*s));
        row_size[r] = row_size[r].max(cross(*s));
    }
    // 간격: 선 이름표와 그룹 테두리가 들어갈 만큼 넓힌다.
    let mut layer_gap = vec![if down { 72.0 } else { 96.0 }; layers];
    let mut row_gap = vec![if down { 48.0 } else { 44.0 }; rows];
    for e in doc.edges.iter().filter(|e| !e.label.is_empty() && !down) {
        if let (Some(a), Some(b)) = (doc.index(&e.from), doc.index(&e.to)) {
            let l = layer[a].min(layer[b]);
            layer_gap[l] = f32::max(layer_gap[l], text_width(&e.label, 12.0) + 64.0);
        }
    }
    let mut add = |main_axis: bool, at: usize, v: f32| {
        let gaps = if main_axis { &mut layer_gap } else { &mut row_gap };
        if let Some(g) = gaps.get_mut(at) {
            *g += v;
        }
    };
    let mut seen = vec![];
    for u in units.iter().filter(|u| u.group) {
        let top = u.cells.iter().map(|c| row_of[c.0]).min().unwrap_or(0) as usize;
        let bottom = top + u.height as usize - 1;
        let (main_head, cross_head) = if down { (40.0, 20.0) } else { (20.0, 40.0) };
        for (main_axis, at, v) in [
            (true, u.first.wrapping_sub(1), main_head),
            (true, u.last, 20.0),
            (false, top.wrapping_sub(1), cross_head),
            (false, bottom, 20.0),
        ] {
            if at != usize::MAX && !seen.contains(&(main_axis, at, v as i32)) {
                seen.push((main_axis, at, v as i32));
                add(main_axis, at, v);
            }
        }
    }
    let centers = |size: &[f32], gap: &[f32]| -> Vec<f32> {
        let mut out = vec![0.0; size.len()];
        for i in 1..size.len() {
            out[i] = out[i - 1] + size[i - 1] / 2.0 + gap[i - 1] + size[i] / 2.0;
        }
        out
    };
    let layer_at = centers(&layer_size, &layer_gap);
    let row_at = centers(&row_size, &row_gap);
    // 첫 노드를 원점에 두면 글을 고쳐도 화면이 덜 흔들린다.
    let snap = |v: f32| (v / 10.0).round() * 10.0;
    let raw = |v: usize| {
        let (m, c) = (snap(layer_at[layer[v]]), snap(row_at[row_of[v] as usize]));
        if down { pt(c, m) } else { pt(m, c) }
    };
    let origin = raw(0);
    (0..sizes.len()).map(|v| raw(v) - origin).collect()
}

/// 저장된 좌표를 지키고, 좌표가 없는 노드만 이웃 가까운 빈자리에 놓는다.
pub fn resolve(doc: &Document, sizes: &[Pt]) -> Vec<Pt> {
    if doc.nodes.iter().all(|n| n.pos.is_none()) {
        return arrange(doc, sizes);
    }
    let g = build_graph(doc);
    let mut at: Vec<Option<Pt>> = doc.nodes.iter().map(|n| n.pos).collect();
    let boxed = |v: usize, c: Pt| Rect::from_center(c, sizes[v]);
    while let Some(first) = at.iter().position(|p| p.is_none()) {
        // 이미 놓인 이웃이 있는 노드부터.
        let next = g.links.iter().find_map(|&(a, b)| match (at[a], at[b]) {
            (Some(p), None) => Some((b, a, p, 1.0)),
            (None, Some(p)) => Some((a, b, p, -1.0)),
            _ => None,
        });
        let clear = |v: usize, c: Pt| {
            let r = boxed(v, c).grow(18.0);
            !at.iter().enumerate().any(|(o, p)| p.is_some_and(|p| r.intersects(&boxed(o, p))))
        };
        let (v, spot) = match next {
            Some((v, near, p, sign)) => {
                let gap = (sizes[v] + sizes[near]) * 0.5 + pt(96.0, 72.0);
                let step = sizes[v] + pt(48.0, 44.0);
                let spot = (1..)
                    .flat_map(|far| [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0].map(|side| (far as f32, side)))
                    .map(|(far, side)| match doc.dir {
                        Dir::Right => p + pt(sign * gap.x * far, side * step.y),
                        Dir::Down => p + pt(side * step.x, sign * gap.y * far),
                    })
                    .take(400)
                    .find(|c| clear(v, *c));
                (v, spot.unwrap_or(p + pt(0.0, gap.y)))
            }
            None => {
                let area = (0..g.n).filter_map(|o| at[o].map(|p| boxed(o, p))).reduce(|a, b| a.union(&b));
                let area = area.unwrap_or_default();
                (first, pt(area.min.x + sizes[first].x / 2.0, area.max.y + 60.0 + sizes[first].y / 2.0))
            }
        };
        at[v] = Some(pt(spot.x.round(), spot.y.round()));
    }
    at.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;
    use crate::script::parse;

    fn no_overlap(text: &str) -> Scene {
        let (doc, _) = parse(text);
        let s = Scene::build(&doc);
        for (i, a) in s.nodes.iter().enumerate() {
            for b in &s.nodes[i + 1..] {
                assert!(!a.rect().intersects(&b.rect()), "{text}\n{:?} {:?}", a, b);
            }
            for (gi, g) in s.groups.iter().enumerate() {
                let member = doc.groups[gi].members.contains(&doc.nodes[i].id);
                assert_eq!(member, g.intersects(&a.rect()), "그룹 {gi} 노드 {}\n{text}", doc.nodes[i].id);
            }
        }
        s
    }

    #[test]
    fn chain_is_a_straight_line() {
        let s = no_overlap("a -> b -> c -> d\nb -> x");
        assert!(s.nodes[..4].windows(2).all(|w| w[0].c.y == w[1].c.y && w[0].c.x < w[1].c.x));
    }

    #[test]
    fn round_trips_do_not_push_nodes_away() {
        let s = no_overlap("절차 a\n 손님 -> 앱 -> 서버 -> 앱 -> 손님");
        assert!(s.nodes[0].c.x < s.nodes[1].c.x && s.nodes[1].c.x < s.nodes[2].c.x);
        assert_eq!(s.nodes[0].c.y, s.nodes[2].c.y);
    }

    #[test]
    fn groups_never_swallow_outsiders() {
        for dir in ["방향 오른쪽", "방향 아래"] {
            no_overlap(&format!("{dir}\n그룹 \"앱\" a, b, c\n그룹 \"서버\" d, e\n절차 p\n u -> a -> d -> b -> e -> x\n a -> c -> y\n d -> x -> u\n z -> d"));
            no_overlap(&format!("{dir}\n그룹 \"가\" a, d\n그룹 \"나\" b, c\na -> b -> c -> d -> e\nk -> l\n노드 m\n노드 o\n노드 q"));
        }
    }

    #[test]
    fn random_graphs_do_not_overlap() {
        let mut seed = 3u32;
        let mut rnd = move |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % n
        };
        for _ in 0..150 {
            let n = 2 + rnd(12);
            let mut t = String::from(if rnd(2) == 0 { "방향 아래\n" } else { "" });
            for i in 0..n {
                t += &format!("노드 n{i} \"{}\" {}\n", "가".repeat(1 + rnd(12) as usize), ["사각", "판단", "원"][rnd(3) as usize]);
            }
            for _ in 0..rnd(16) {
                t += &format!("연결 n{} -> n{}\n", rnd(n), rnd(n));
            }
            for g in 0..rnd(3) {
                t += &format!("그룹 \"g{g}\" n{}, n{}, n{}\n", rnd(n), rnd(n), rnd(n));
            }
            no_overlap(&t);
        }
    }

    #[test]
    fn new_nodes_land_beside_their_neighbour() {
        let (mut doc, _) = parse("a -> b\na -> c\na -> d");
        doc.nodes[0].pos = Some(pt(0.0, 0.0));
        let s = Scene::build(&doc);
        assert!(s.nodes[1..].iter().all(|n| n.c.x > 100.0));
        assert!(!s.nodes[1].rect().intersects(&s.nodes[2].rect()));
    }
}
