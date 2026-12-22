//! 세 갈래 병합. 같은 문서를 두 사람이 따로 고쳤을 때 양쪽의 변경을 모두 살린다.
//!
//! 노드·선·그룹·절차는 항목별로, 항목 안에서는 속성별로 합친다. 단계 목록은 순서가 있으므로
//! 줄 단위 병합(diff3)처럼 다룬다. 같은 속성을 둘 다 바꿨을 때만 `ours` 가 이긴다.

use crate::model::*;

fn pick<T: Clone + PartialEq>(base: &T, ours: &T, theirs: &T) -> T {
    if ours != base { ours.clone() } else { theirs.clone() }
}

/// 이름이 같은 것끼리, 남은 것은 같은 자리에 있는 것끼리 짝짓는다 (이름을 바꾼 경우).
fn align(a: &[&str], b: &[&str]) -> Vec<Option<usize>> {
    let mut used = vec![false; b.len()];
    let mut out: Vec<Option<usize>> = a
        .iter()
        .map(|x| {
            let hit = (0..b.len()).find(|j| !used[*j] && b[*j] == *x)?;
            used[hit] = true;
            Some(hit)
        })
        .collect();
    for (i, o) in out.iter_mut().enumerate() {
        if o.is_none() && used.get(i) == Some(&false) {
            used[i] = true;
            *o = Some(i);
        }
    }
    out
}

/// 키가 있는 목록 합치기. 지운 쪽이 이기고, 순서는 바꾼 쪽을 따른다.
fn merge_keyed<T: Clone + PartialEq, K: PartialEq>(
    base: &[T],
    ours: &[T],
    theirs: &[T],
    key: impl Fn(&[T], usize) -> K,
    join: impl Fn(Option<&T>, &T, &T) -> T,
) -> Vec<T> {
    let keys = |v: &[T]| (0..v.len()).map(|i| key(v, i)).collect::<Vec<K>>();
    let (kb, ko, kt) = (keys(base), keys(ours), keys(theirs));
    let find = |ks: &[K], k: &K| ks.iter().position(|x| x == k);
    let merged = |k: &K| -> Option<T> {
        match (find(&kb, k), find(&ko, k), find(&kt, k)) {
            (b, Some(o), Some(t)) => Some(join(b.map(|b| &base[b]), &ours[o], &theirs[t])),
            (None, Some(o), None) => Some(ours[o].clone()),
            (None, None, Some(t)) => Some(theirs[t].clone()),
            _ => None,
        }
    };
    let common = |ks: &[K], other: &[K]| -> Vec<usize> { ks.iter().filter_map(|k| find(other, k)).collect() };
    let ours_moved = common(&ko, &kb).windows(2).any(|w| w[0] > w[1]);
    let (lead, follow) = if ours_moved { (&ko, &kt) } else { (&kt, &ko) };
    let mut order: Vec<&K> = lead.iter().collect();
    for (i, k) in follow.iter().enumerate() {
        if order.contains(&k) {
            continue;
        }
        // 앞에 있던 이웃 바로 뒤에 끼워 넣는다.
        let at = follow[..i].iter().rev().find_map(|p| order.iter().position(|o| *o == p)).map_or(0, |p| p + 1);
        order.insert(at, k);
    }
    order.into_iter().filter_map(merged).collect()
}

/// 공통 부분 수열로 짝지은 (a 인덱스, b 인덱스).
fn lcs<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let mut len = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            len[i][j] = if a[i] == b[j] { len[i + 1][j + 1] + 1 } else { len[i + 1][j].max(len[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if len[i + 1][j] >= len[i][j + 1] {
            i += 1
        } else {
            j += 1
        }
    }
    out
}

fn merge_step(b: &Step, o: &Step, t: &Step) -> Step {
    Step {
        act: pick(&b.act, &o.act, &t.act),
        caption: pick(&b.caption, &o.caption, &t.caption),
        dur: pick(&b.dur, &o.dur, &t.dur),
        icon: pick(&b.icon, &o.icon, &t.icon),
        mark: pick(&b.mark, &o.mark, &t.mark),
        comment: pick(&b.comment, &o.comment, &t.comment),
    }
}

fn merge_steps(base: &[Step], ours: &[Step], theirs: &[Step]) -> Vec<Step> {
    if ours == base || ours == theirs {
        return theirs.to_vec();
    }
    if theirs == base {
        return ours.to_vec();
    }
    let (mo, mt) = (lcs(base, ours), lcs(base, theirs));
    let mut anchors: Vec<(usize, usize, usize)> = mo
        .iter()
        .filter_map(|(b, o)| mt.iter().find(|m| m.0 == *b).map(|m| (*b, *o, m.1)))
        .collect();
    anchors.push((base.len(), ours.len(), theirs.len()));
    let (mut b0, mut o0, mut t0) = (0, 0, 0);
    let mut out: Vec<Step> = vec![];
    for (b1, o1, t1) in anchors {
        let (b, o, t) = (&base[b0..b1], &ours[o0..o1], &theirs[t0..t1]);
        if o == b || o == t {
            out.extend_from_slice(t)
        } else if t == b {
            out.extend_from_slice(o)
        } else if b.len() == o.len() && b.len() == t.len() {
            out.extend((0..b.len()).map(|i| merge_step(&b[i], &o[i], &t[i])))
        } else if b.is_empty() {
            out.extend_from_slice(t);
            out.extend_from_slice(o);
        } else {
            // 한쪽은 고치고 한쪽은 넣거나 뺐다: 내 것에 상대가 새로 넣은 것을 더한다.
            out.extend_from_slice(o);
            out.extend(t.iter().filter(|s| !b.contains(s) && !o.contains(s)).cloned());
        }
        if b1 < base.len() {
            out.push(base[b1].clone());
        }
        (b0, o0, t0) = (b1 + 1, o1 + 1, t1 + 1);
    }
    out
}

/// `from` 에서 `to` 로 오면서 이름만 바뀐 노드를 찾는다.
fn renames(from: &Document, to: &Document) -> Vec<(String, String)> {
    let gone: Vec<&Node> = from.nodes.iter().filter(|n| to.node(&n.id).is_none()).collect();
    let new: Vec<&Node> = to.nodes.iter().filter(|n| from.node(&n.id).is_none()).collect();
    let mut out: Vec<(String, String)> = vec![];
    for g in &gone {
        let same_place: Vec<&&Node> = new.iter().filter(|n| n.pos.is_some() && n.pos == g.pos).collect();
        let hit = match (&same_place[..], gone.len(), new.len()) {
            ([n], _, _) => n.id.clone(),
            (_, 1, 1) if from.nodes.len() == to.nodes.len() => new[0].id.clone(),
            _ => continue,
        };
        if out.iter().all(|r| r.1 != hit) {
            out.push((g.id.clone(), hit));
        }
    }
    out
}

/// `doc` 의 절차 번호를, 짝이 맞는 `like` 의 번호로 바꾼다. 짝이 없으면 새 번호를 준다.
fn relabel(doc: &mut Document, like: &[(u32, String)], fresh: &mut u32) {
    let mine: Vec<&str> = doc.procs.iter().map(|p| p.name.as_str()).collect();
    let other: Vec<&str> = like.iter().map(|p| p.1.as_str()).collect();
    let pairs = align(&mine, &other);
    let map: Vec<(u32, u32)> = doc
        .procs
        .iter()
        .zip(pairs)
        .map(|(p, m)| {
            let id = m.map(|m| like[m].0).unwrap_or_else(|| {
                *fresh += 1;
                *fresh
            });
            (p.id, id)
        })
        .collect();
    let look = |id: u32| map.iter().find(|m| m.0 == id).map_or(id, |m| m.1);
    for p in &mut doc.procs {
        p.id = look(p.id);
        if let Start::After(a) = p.start {
            p.start = Start::After(look(a));
        }
    }
}

/// 사라진 노드를 가리키는 것들을 정리한다.
fn sweep(d: &mut Document) {
    let ids: Vec<String> = d.nodes.iter().map(|n| n.id.clone()).collect();
    let alive = |id: &String| ids.contains(id);
    d.edges.retain(|e| alive(&e.from) && alive(&e.to));
    let mut grouped: Vec<String> = vec![];
    for g in &mut d.groups {
        g.members.retain(|m| {
            let ok = alive(m) && !grouped.contains(m);
            grouped.push(m.clone());
            ok
        });
    }
    d.groups.retain(|g| !g.members.is_empty());
    for p in &mut d.procs {
        p.steps.retain_mut(|s| match &mut s.act {
            Act::Move { from, to } => {
                from.retain(alive);
                to.retain(alive);
                !from.is_empty() && !to.is_empty()
            }
            Act::At(n) => {
                n.retain(alive);
                !n.is_empty()
            }
            Act::Wait => true,
        });
    }
    for i in 0..d.procs.len() {
        let (id, name) = (d.procs[i].id, d.procs[i].name.clone());
        if d.procs[..i].iter().any(|p| p.name == name) {
            d.procs[i].name = d.unique_proc_name(&name, Some(id));
        }
        if let Start::After(a) = d.procs[i].start {
            if d.proc(a).is_none() || d.would_cycle(id, a) {
                d.procs[i].start = Start::Time(0.0);
            }
        }
    }
}

pub fn merge(base: &Document, ours: &Document, theirs: &Document) -> Document {
    if theirs.same(base) || theirs.same(ours) {
        return ours.clone();
    }
    let names = |d: &Document| d.procs.iter().map(|p| (p.id, p.name.clone())).collect::<Vec<_>>();
    if ours.same(base) {
        let mut d = theirs.clone();
        let mut fresh = ours.procs.iter().map(|p| p.id).max().unwrap_or(0);
        relabel(&mut d, &names(ours), &mut fresh);
        return d;
    }
    let (mut base, mut ours, mut theirs) = (base.clone(), ours.clone(), theirs.clone());

    // 한쪽이 노드 이름을 바꿨으면 다른 쪽에도 먼저 적용해, 같은 노드로 알아보게 한다.
    for (old, new) in renames(&base, &ours) {
        if theirs.node(&old).is_some() && theirs.node(&new).is_none() {
            theirs.rename_id(&old, &new);
            base.rename_id(&old, &new);
        }
    }
    for (old, new) in renames(&base, &theirs) {
        if ours.node(&old).is_some() && ours.node(&new).is_none() {
            ours.rename_id(&old, &new);
            base.rename_id(&old, &new);
        }
    }

    // 절차 번호를 `ours` 기준으로 맞춘다. 화면에서 고른 절차가 그대로 유지된다.
    let mut fresh = [&base, &ours, &theirs].iter().flat_map(|d| &d.procs).map(|p| p.id).max().unwrap_or(0);
    relabel(&mut base, &names(&ours), &mut fresh);
    let mut known = names(&base);
    known.extend(names(&ours).into_iter().filter(|o| base.proc(o.0).is_none()));
    // 이름이 같은 것을 먼저 찾도록, 자리로만 짝짓는 일은 base 절차에만 허용한다.
    let extra = known.split_off(base.procs.len());
    let split: Vec<(u32, String)> = known;
    let mut late: Vec<(u32, u32)> = vec![];
    for p in &theirs.procs {
        if !split.iter().any(|k| k.1 == p.name) {
            if let Some(o) = extra.iter().find(|o| o.1 == p.name) {
                late.push((p.id, o.0));
            }
        }
    }
    let before: Vec<u32> = theirs.procs.iter().map(|p| p.id).collect();
    relabel(&mut theirs, &split, &mut fresh);
    for (old, id) in late {
        // 양쪽이 같은 이름의 절차를 새로 만들었다.
        if let Some(i) = before.iter().position(|b| *b == old) {
            let now = theirs.procs[i].id;
            if base.proc(now).is_none() {
                for p in &mut theirs.procs {
                    if p.start == Start::After(now) {
                        p.start = Start::After(id);
                    }
                }
                theirs.procs[i].id = id;
            }
        }
    }

    let label_keys = |side: &[Group]| -> Vec<usize> {
        let mine: Vec<&str> = side.iter().map(|g| g.label.as_str()).collect();
        let b: Vec<&str> = base.groups.iter().map(|g| g.label.as_str()).collect();
        let hash = |s: &str| s.bytes().fold(5381usize, |h, b| h.wrapping_mul(33) ^ b as usize) | 1 << 31;
        align(&mine, &b).into_iter().zip(&mine).map(|(m, l)| m.unwrap_or_else(|| hash(l))).collect()
    };
    let keyed = |side: &[Group]| label_keys(side).into_iter().zip(side.iter().cloned()).collect::<Vec<_>>();
    let none = Node::default();
    let mut d = Document {
        title: pick(&base.title, &ours.title, &theirs.title),
        dir: pick(&base.dir, &ours.dir, &theirs.dir),
        nodes: merge_keyed(&base.nodes, &ours.nodes, &theirs.nodes, |v, i| v[i].id.clone(), |b, o, t| {
            let b = b.unwrap_or(&none);
            Node {
                id: o.id.clone(),
                label: pick(&b.label, &o.label, &t.label),
                kind: pick(&b.kind, &o.kind, &t.kind),
                color: pick(&b.color, &o.color, &t.color),
                icon: pick(&b.icon, &o.icon, &t.icon),
                image: pick(&b.image, &o.image, &t.image),
                link: pick(&b.link, &o.link, &t.link),
                pos: pick(&b.pos, &o.pos, &t.pos),
                size: pick(&b.size, &o.size, &t.size),
                comment: pick(&b.comment, &o.comment, &t.comment),
            }
        }),
        edges: merge_keyed(
            &base.edges,
            &ours.edges,
            &theirs.edges,
            |v, i| {
                let nth = v[..i].iter().filter(|e| e.from == v[i].from && e.to == v[i].to).count();
                (v[i].from.clone(), v[i].to.clone(), nth)
            },
            |b, o, t| {
                let none = Edge::new_plain(&o.from, &o.to);
                let b = b.unwrap_or(&none);
                Edge {
                    from: o.from.clone(),
                    to: o.to.clone(),
                    label: pick(&b.label, &o.label, &t.label),
                    dashed: pick(&b.dashed, &o.dashed, &t.dashed),
                    both: pick(&b.both, &o.both, &t.both),
                    color: pick(&b.color, &o.color, &t.color),
                    comment: pick(&b.comment, &o.comment, &t.comment),
                }
            },
        ),
        groups: merge_keyed(&keyed(&base.groups), &keyed(&ours.groups), &keyed(&theirs.groups), |v, i| v[i].0, |b, o, t| {
            let none = Group::default();
            let b = b.map_or(&none, |b| &b.1);
            let (o1, t1) = (&o.1, &t.1);
            let id = |v: &[String], i: usize| v[i].clone();
            (o.0, Group {
                label: pick(&b.label, &o1.label, &t1.label),
                members: merge_keyed(&b.members, &o1.members, &t1.members, id, |_, o, _| o.clone()),
                color: pick(&b.color, &o1.color, &t1.color),
                comment: pick(&b.comment, &o1.comment, &t1.comment),
            })
        })
        .into_iter()
        .map(|g| g.1)
        .collect(),
        procs: merge_keyed(&base.procs, &ours.procs, &theirs.procs, |v, i| v[i].id, |b, o, t| {
            let Some(b) = b else {
                return Procedure { steps: merge_steps(&[], &o.steps, &t.steps), ..o.clone() };
            };
            Procedure {
                id: o.id,
                name: pick(&b.name, &o.name, &t.name),
                color: pick(&b.color, &o.color, &t.color),
                icon: pick(&b.icon, &o.icon, &t.icon),
                start: pick(&b.start, &o.start, &t.start),
                steps: merge_steps(&b.steps, &o.steps, &t.steps),
                comment: pick(&b.comment, &o.comment, &t.comment),
            }
        }),
        assets: theirs.assets.iter().chain(&ours.assets).map(|(k, v)| (k.clone(), v.clone())).collect(),
        tail: pick(&base.tail, &ours.tail, &theirs.tail),
    };
    sweep(&mut d);
    d.normalize();
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{parse, write_body};

    fn m(base: &str, ours: &str, theirs: &str) -> String {
        let p = |t: &str| parse(t).0;
        write_body(&merge(&p(base), &p(ours), &p(theirs)))
    }

    const BASE: &str = "제목 \"원본\"\n노드 b \"둘\"\n절차 \"주문\"\n  a -> b \"하나\"\n  b -> c \"둘\"\n  c -> d \"셋\"";

    #[test]
    fn different_places_both_survive() {
        let ours = BASE.replace("\"하나\"", "\"하나!\"").replace("원본", "새 제목");
        let theirs = BASE.replace("\"셋\"", "\"셋?\" 표시 ✅").replace("노드 b \"둘\"", "노드 b \"둘\" 파랑");
        let out = m(BASE, &ours, &theirs);
        for want in ["새 제목", "하나!", "셋?", "✅", "\"둘\" 파랑"] {
            assert!(out.contains(want), "{want}\n{out}");
        }
    }

    #[test]
    fn same_step_different_fields() {
        let out = m(BASE, &BASE.replace("\"둘\"\n  c", "\"둘\" 3초\n  c"), &BASE.replace("\"둘\"\n  c", "\"두 번째\"\n  c"));
        assert!(out.contains("b -> c \"두 번째\" 3초"), "{out}");
    }

    #[test]
    fn both_add_steps_and_procedures() {
        let out = m(BASE, &format!("{BASE}\n  d -> a \"내 단계\"\n절차 \"내 절차\"\n  a -> c"), &format!("{BASE}\n  d -> b \"네 단계\"\n절차 \"네 절차\"\n  c -> a"));
        for want in ["내 단계", "네 단계", "내 절차", "네 절차", "a -> c", "c -> a"] {
            assert!(out.contains(want), "{want}\n{out}");
        }
    }

    #[test]
    fn renaming_while_the_other_edits_inside() {
        let ours = BASE.replace("절차 \"주문\"", "절차 \"주문하기\"").replace("노드 b \"둘\"", "노드 bb \"둘\"").replace("-> b", "-> bb").replace("b -> c", "bb -> c");
        let theirs = format!("{BASE}\n  b -> d \"추가\"");
        let out = m(BASE, &ours, &theirs);
        assert!(out.contains("절차 \"주문하기\"") && !out.contains("\"주문\"\n"), "{out}");
        assert!(out.contains("bb -> d \"추가\""), "{out}");
        assert_eq!(out.matches("절차").count(), 1);
    }

    #[test]
    fn deleting_a_node_cleans_up_new_references() {
        let ours = "노드 b \"둘\"\n절차 \"주문\"\n  b -> c";
        let out = m(BASE, ours, &format!("{BASE}\n  강조 a \"새 단계\"\n  강조 c \"살아남음\""));
        assert!(!out.contains("새 단계") && out.contains("살아남음"), "{out}");
    }
}
