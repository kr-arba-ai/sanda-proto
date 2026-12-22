//! 장면을 SVG로 그린다. 편집기와 모든 내보내기가 이 그림을 함께 쓴다.

use crate::model::*;
use crate::plan::{Frame, Key, Plan, Prim, Scope};
use crate::scene::*;
use std::collections::BTreeMap;
use std::fmt::Write;

pub const FONT: &str =
    "Pretendard, 'Apple SD Gothic Neo', 'Malgun Gothic', 'Noto Sans KR', 'Noto Sans CJK KR', system-ui, sans-serif";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub bg: Rgb,
    pub panel: Rgb,
    pub ink: Rgb,
    pub muted: Rgb,
    pub line: Rgb,
    pub border: Rgb,
    pub group: Rgb,
    pub dark: bool,
}

pub const LIGHT: Look = Look {
    bg: Rgb(0xfb, 0xfb, 0xfa),
    panel: Rgb(0xff, 0xff, 0xff),
    ink: Rgb(0x1a, 0x1d, 0x23),
    muted: Rgb(0x63, 0x6b, 0x78),
    line: Rgb(0x94, 0x9b, 0xa7),
    border: Rgb(0xc4, 0xc9, 0xd1),
    group: Rgb(0xf0, 0xf1, 0xf3),
    dark: false,
};

pub const DARK: Look = Look {
    bg: Rgb(0x14, 0x16, 0x1a),
    panel: Rgb(0x22, 0x26, 0x2d),
    ink: Rgb(0xf0, 0xf2, 0xf5),
    muted: Rgb(0xa3, 0xab, 0xb8),
    line: Rgb(0x75, 0x7e, 0x8c),
    border: Rgb(0x48, 0x50, 0x5c),
    group: Rgb(0x1b, 0x1e, 0x24),
    dark: true,
};

impl Look {
    /// 어두운 화면에서는 절차 색을 조금 밝힌다.
    pub fn accent(&self, c: Rgb) -> Rgb {
        if self.dark { c.mix(Rgb(255, 255, 255), 0.22) } else { c }
    }
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// 짧은 숫자 표기 (소수 첫째 자리).
fn n(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

fn n3(v: f32) -> String {
    let r = (v as f64 * 1000.0).round() / 1000.0;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

fn text(at: Pt, size: f32, fill: Rgb, extra: &str, s: &str) -> String {
    format!(
        "<text x=\"{}\" y=\"{}\" font-size=\"{}\" fill=\"{}\" {extra}>{}</text>",
        n(at.x),
        n(at.y + size * 0.36),
        n(size),
        fill.hex(),
        esc(s)
    )
}

const MID: &str = "text-anchor=\"middle\"";
const MID_BOLD: &str = "text-anchor=\"middle\" font-weight=\"600\"";

/// 노드 모양의 바깥선.
fn outline(kind: Kind, r: &Rect, attrs: &str) -> String {
    let (x0, y0, x1, y1) = (r.min.x, r.min.y, r.max.x, r.max.y);
    let (w, h, c) = (r.w(), r.h(), r.center());
    let d = match kind {
        Kind::Box | Kind::Pill => {
            let rx = if kind == Kind::Pill { h / 2.0 } else { f32::min(12.0, h / 2.0) };
            return format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" {attrs}/>",
                n(x0), n(y0), n(w), n(h), n(rx)
            );
        }
        Kind::Circle => {
            return format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {attrs}/>",
                n(c.x), n(c.y), n(w / 2.0), n(h / 2.0)
            );
        }
        Kind::Diamond => format!("M{} {}L{} {}L{} {}L{} {}Z", n(c.x), n(y0), n(x1), n(c.y), n(c.x), n(y1), n(x0), n(c.y)),
        Kind::Db => {
            let ry = cap(h);
            format!(
                "M{x0} {a}A{rx} {ry} 0 0 1 {x1} {a}V{b}A{rx} {ry} 0 0 1 {x0} {b}Z",
                x0 = n(x0), x1 = n(x1), a = n(y0 + ry), b = n(y1 - ry), rx = n(w / 2.0), ry = n(ry)
            )
        }
        Kind::Doc => format!(
            "M{} {}H{}Q{x1} {y0} {x1} {}V{}C{} {} {} {} {x0} {}V{}Q{x0} {y0} {} {y0}Z",
            n(x0 + 8.0), n(y0), n(x1 - 8.0), n(y0 + 8.0), n(y1 - 9.0),
            n(x1 - w * 0.28), n(y1 - 20.0), n(x0 + w * 0.3), n(y1 + 7.0), n(y1 - 5.0),
            n(y0 + 8.0), n(x0 + 8.0),
            x0 = n(x0), x1 = n(x1), y0 = n(y0)
        ),
        Kind::Note => format!("M{} {}H{}L{} {}V{}H{}Z", n(x0), n(y0), n(x1 - 14.0), n(x1), n(y0 + 14.0), n(y1), n(x0)),
    };
    format!("<path d=\"{d}\" stroke-linejoin=\"round\" {attrs}/>")
}

fn cap(h: f32) -> f32 {
    (h * 0.14).clamp(5.0, 10.0)
}

fn arrow_head(tip: Pt, from: Pt, fill: &str) -> String {
    let d = tip - from;
    let l = d.len().max(0.001);
    let d = d * (1.0 / l);
    let side = pt(-d.y, d.x);
    let (a, b) = (tip - d * 10.0 + side * 5.0, tip - d * 10.0 - side * 5.0);
    format!("<path d=\"M{} {}L{} {}L{} {}Z\" {fill}/>", n(tip.x), n(tip.y), n(a.x), n(a.y), n(b.x), n(b.y))
}

/// 화살촉 자리만큼 줄인 곡선.
fn curve(ctrl: &[Pt; 4], head: bool, tail: bool) -> String {
    let mut c = *ctrl;
    let pull = |tip: Pt, from: Pt| {
        let d = tip - from;
        tip - d * (7.0 / d.len().max(7.0))
    };
    if head {
        c[3] = pull(c[3], c[2]);
    }
    if tail {
        c[0] = pull(c[0], c[1]);
    }
    format!(
        "M{} {}C{} {} {} {} {} {}",
        n(c[0].x), n(c[0].y), n(c[1].x), n(c[1].y), n(c[2].x), n(c[2].y), n(c[3].x), n(c[3].y)
    )
}

fn chip_width(s: &str, size: f32, pad: f32, min: f32) -> f32 {
    f32::max(text_width(s, size) + pad, min)
}

/// 원점을 중심으로 그린, 색 테두리를 두른 알약.
fn chip(s: &str, size: f32, h: f32, look: &Look, color: Rgb) -> String {
    let w = chip_width(s, size, h * 0.55, h);
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{h}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2.5\"/>{}",
        n(-w / 2.0), n(-h / 2.0), n(w), n(h / 2.0), look.panel.hex(), color.hex(),
        text(pt(0.0, 0.0), size, look.ink, MID_BOLD, s)
    )
}

/// 문서 하나를 그리는 데 필요한 것들.
#[derive(Clone, Copy)]
pub struct Art<'a> {
    pub doc: &'a Document,
    pub scene: &'a Scene,
    pub look: &'a Look,
    /// 절차 하나만 볼 때, 관계없는 노드와 선을 흐리게 한다.
    pub scope: Scope,
}

impl Art<'_> {
    fn color(&self, proc: usize) -> Rgb {
        self.look.accent(self.doc.procs[proc].color)
    }

    fn involved(&self) -> Option<(Vec<bool>, Vec<bool>)> {
        let Scope::Only(id) = self.scope else { return None };
        let p = self.doc.proc(id).filter(|p| !p.steps.is_empty())?;
        let nodes = self.doc.nodes.iter().map(|n| p.steps.iter().any(|s| s.node_ids().contains(&&n.id))).collect();
        let used: Vec<usize> =
            p.steps.iter().flat_map(|s| s.legs()).filter_map(|(a, b)| self.doc.find_edge(a, b)).map(|e| e.0).collect();
        Some((nodes, (0..self.doc.edges.len()).map(|i| used.contains(&i)).collect()))
    }

    /// 노드 아래에 깔리는 것: 그룹과 선.
    pub fn under(&self) -> String {
        let look = self.look;
        let involved = self.involved();
        let mut o = String::new();
        for (g, r) in self.doc.groups.iter().zip(&self.scene.groups) {
            let tone = g.color.map(|c| look.accent(c));
            let fill = tone.map_or(look.group, |c| look.bg.mix(c, 0.07));
            let line = tone.map_or(look.border, |c| look.bg.mix(c, 0.45));
            let _ = write!(
                o,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"18\" fill=\"{}\" stroke=\"{}\"/>{}",
                n(r.min.x), n(r.min.y), n(r.w()), n(r.h()), fill.hex(), line.hex(),
                text(r.min + pt(16.0, 17.0), 13.0, tone.unwrap_or(look.muted), "font-weight=\"600\"", &g.label)
            );
        }
        for (i, (e, r)) in self.doc.edges.iter().zip(&self.scene.edges).enumerate() {
            let c = e.color.map_or(look.line, |c| look.accent(c)).hex();
            let faint = involved.as_ref().is_some_and(|v| !v.1[i]);
            let _ = write!(
                o,
                "<g{}><path d=\"{}\" fill=\"none\" stroke=\"{c}\" stroke-width=\"1.8\"{}/>{}",
                if faint { " opacity=\"0.25\"" } else { "" },
                curve(&r.ctrl, true, e.both),
                if e.dashed { " stroke-dasharray=\"6 5\"" } else { "" },
                arrow_head(r.ctrl[3], r.ctrl[2], &format!("fill=\"{c}\"")),
            );
            if e.both {
                o += &arrow_head(r.ctrl[0], r.ctrl[1], &format!("fill=\"{c}\""));
            }
            o += "</g>";
        }
        o
    }

    /// 선 위에 놓이는 것: 노드와 선 이름표.
    pub fn over(&self) -> String {
        let look = self.look;
        let involved = self.involved();
        let faint = |hit: bool| if hit { "" } else { " opacity=\"0.3\"" };
        let mut o = String::new();
        for (i, (e, r)) in self.doc.edges.iter().zip(&self.scene.edges).enumerate() {
            if e.label.is_empty() {
                continue;
            }
            let b = label_rect(r.label, &e.label);
            let _ = write!(
                o,
                "<g{}><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"11\" fill=\"{}\"/>{}</g>",
                faint(involved.as_ref().is_none_or(|v| v.1[i])),
                n(b.min.x), n(b.min.y), n(b.w()), n(b.h()), look.bg.hex(),
                text(r.label, LABEL_SIZE, e.color.map_or(look.muted, |c| look.accent(c)), MID_BOLD, &e.label)
            );
        }
        for (i, (node, b)) in self.doc.nodes.iter().zip(&self.scene.nodes).enumerate() {
            let _ = write!(o, "<g{}>", faint(involved.as_ref().is_none_or(|v| v.0[i])));
            self.node(&mut o, node, b);
            o += "</g>";
        }
        o
    }

    fn node(&self, o: &mut String, node: &Node, b: &NodeBox) {
        let look = self.look;
        let tone = node.color.or((node.kind == Kind::Note).then_some(PALETTE[7].2)).map(|c| look.accent(c));
        let fill = tone.map_or(look.panel, |c| look.panel.mix(c, if look.dark { 0.2 } else { 0.12 }));
        let line = tone.map_or(look.border, |c| look.panel.mix(c, 0.62));
        let r = b.rect();
        let lifted = Rect { min: r.min + pt(0.0, 2.5), max: r.max + pt(0.0, 2.5) };
        *o += &outline(node.kind, &lifted, &format!("fill=\"#000000\" fill-opacity=\"{}\"", if look.dark { 0.35 } else { 0.07 }));
        *o += &outline(node.kind, &r, &format!("fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"", fill.hex(), line.hex()));
        let detail = match node.kind {
            Kind::Db => {
                let ry = cap(r.h());
                Some(format!("M{} {}A{} {} 0 0 0 {} {}", n(r.min.x), n(r.min.y + ry), n(r.w() / 2.0), n(ry), n(r.max.x), n(r.min.y + ry)))
            }
            Kind::Note => Some(format!("M{} {}V{}H{}", n(r.max.x - 14.0), n(r.min.y), n(r.min.y + 14.0), n(r.max.x))),
            _ => None,
        };
        if let Some(d) = detail {
            let _ = write!(o, "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\"/>", line.hex());
        }

        let rows = b.title.len().max(node.icon.is_some() as usize) as f32;
        let mut text_h = rows * TITLE_LINE + b.desc.len() as f32 * DESC_LINE;
        if rows > 0.0 && !b.desc.is_empty() {
            text_h += 3.0;
        }
        let image = node.image.as_ref().and_then(|k| self.doc.assets.get(k)).filter(|d| safe_image(d));
        let image_h = match (&node.image, node.size) {
            (None, _) => 0.0,
            (_, Some(s)) => (s.y - text_h - if text_h > 0.0 { 26.0 } else { 12.0 }).max(20.0),
            _ => IMAGE_H,
        };
        let gap = if image_h > 0.0 && text_h > 0.0 { 6.0 } else { 0.0 };
        // 저장소는 뚜껑이 있어 가운데가 조금 아래다.
        let shift = if node.kind == Kind::Db { cap(r.h()) * 0.5 } else if node.kind == Kind::Doc { -4.0 } else { 0.0 };
        let mut y = b.c.y + shift - (text_h + image_h + gap) / 2.0;
        if let Some(data) = image {
            let w = b.s.x - 20.0;
            let _ = write!(
                o,
                "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"{data}\" preserveAspectRatio=\"xMidYMid meet\"/>",
                n(b.c.x - w / 2.0), n(y), n(w), n(image_h)
            );
        }
        y += image_h + gap;
        let title_w = b.title.iter().map(|t| text_width(t, TITLE_SIZE)).fold(0.0, f32::max);
        let mut x = b.c.x;
        if let Some(icon) = &node.icon {
            if b.title.is_empty() {
                *o += &text(pt(x, y + TITLE_LINE / 2.0), 26.0, look.ink, MID, icon);
            } else {
                *o += &text(pt(x - title_w / 2.0 - 2.0, y + rows * TITLE_LINE / 2.0), 18.0, look.ink, MID, icon);
                x += 13.0;
            }
        }
        for (i, t) in b.title.iter().enumerate() {
            *o += &text(pt(x, y + (i as f32 + 0.5) * TITLE_LINE), TITLE_SIZE, look.ink, MID_BOLD, t);
        }
        y += rows * TITLE_LINE + if rows > 0.0 { 3.0 } else { 0.0 };
        for (i, t) in b.desc.iter().enumerate() {
            *o += &text(pt(b.c.x, y + (i as f32 + 0.5) * DESC_LINE), DESC_SIZE, look.muted, MID, t);
        }
        if node.link.is_some() {
            *o += &text(pt(r.max.x - 13.0, r.max.y - 13.0), 13.0, look.muted, MID_BOLD, "↗");
        }
    }

    // ── 움직이는 조각 ──
    // 모양은 변하지 않고, 불투명도·위치·진행률만 `Prim` 에서 받는다.

    fn leg(&self, plan: &Plan, proc: usize, step: usize, leg: usize) -> Option<[Pt; 4]> {
        let l = plan.procs.iter().find(|p| p.proc == proc)?.steps.get(step)?.legs.get(leg)?;
        let mut c = self.scene.edges[l.edge].ctrl;
        if l.reverse {
            c.reverse();
        }
        Some(c)
    }

    fn trail(&self, plan: &Plan, key: Key) -> Option<(String, String, String)> {
        let Key::Trail(p, s, k) = key else { return None };
        let c = self.leg(plan, p, s, k)?;
        let color = self.color(p).hex();
        let path = format!(
            "d=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"3.6\" pathLength=\"1\" stroke-dasharray=\"1 1\"",
            curve(&c, true, false)
        );
        Some((path, arrow_head(c[3] + (c[3] - c[2]) * (1.5 / c[3].dist(c[2]).max(1.0)), c[2], &format!("fill=\"{color}\"")), color))
    }

    /// 제자리에 그려지는 조각의 모양.
    fn shape(&self, key: Key) -> Option<String> {
        let color = |p: usize| self.color(p).hex();
        let centered = |node: usize, grow: f32| Rect::from_center(Pt::default(), self.scene.nodes[node].s).grow(grow);
        Some(match key {
            Key::Glow(p, i) => {
                // 여러 절차가 한 노드에 모이면 고리가 겹치지 않게 바깥으로 벌린다.
                let r = self.scene.nodes[i].rect().grow(4.0 + (p % 3) as f32 * 4.0);
                let c = color(p);
                outline(self.doc.nodes[i].kind, &r, &format!("fill=\"{c}\" fill-opacity=\"0.1\" stroke=\"{c}\" stroke-width=\"3\""))
            }
            Key::Pulse(p, _, i) => {
                outline(self.doc.nodes[i].kind, &centered(i, 4.0), &format!("fill=\"none\" stroke=\"{}\" stroke-width=\"2.5\"", color(p)))
            }
            Key::Badge(p, s, _) => {
                let mark = self.doc.procs[p].steps.get(s)?.mark.as_ref()?;
                chip(mark, 14.0, 27.0, self.look, self.color(p))
            }
            Key::Token(p, s, _) => {
                let proc = &self.doc.procs[p];
                match proc.steps.get(s)?.icon.as_ref().or(proc.icon.as_ref()) {
                    Some(icon) => chip(icon, 18.0, 35.0, self.look, self.color(p)),
                    None => {
                        let c = color(p);
                        format!(
                            "<circle r=\"15\" fill=\"{c}\" fill-opacity=\"0.2\"/><circle r=\"8\" fill=\"{c}\" stroke=\"{}\" stroke-width=\"2\"/>",
                            self.look.panel.hex()
                        )
                    }
                }
            }
            _ => return None,
        })
    }

    fn anchor(&self, prim: &Prim) -> Pt {
        match prim.key {
            Key::Pulse(_, _, i) => self.scene.nodes[i].c,
            Key::Badge(_, _, i) => {
                let r = self.scene.nodes[i].rect();
                let kind = self.doc.nodes[i].kind;
                let off = match kind {
                    Kind::Diamond => r.w() * 0.25,
                    Kind::Circle => r.w() * 0.36,
                    _ => r.w() * 0.5 - 8.0,
                };
                port(kind, &r, Side::Top, off)
            }
            Key::Token(..) => prim.pos,
            _ => Pt::default(),
        }
    }

    fn pulse_scale(&self, node: usize, progress: f32) -> (f32, f32) {
        let s = self.scene.nodes[node].s;
        let d = 2.0 * 20.0 * progress;
        (1.0 + d / (s.x + 8.0), 1.0 + d / (s.y + 8.0))
    }

    /// 노드 아래로 지나가는 조각(길). [`Art::under`] 와 [`Art::over`] 사이에 놓는다.
    pub fn trails(&self, plan: &Plan, f: &Frame) -> String {
        let mut o = String::new();
        for p in &f.prims {
            if let Some((path, head, _)) = self.trail(plan, p.key) {
                let _ = write!(o, "<g opacity=\"{}\"><path {path} stroke-dashoffset=\"{}\"/>", n3(p.opacity), n3(1.0 - p.progress));
                if p.progress > 0.96 {
                    o += &head;
                }
                o += "</g>";
            }
        }
        o
    }

    /// 노드 위에 놓이는 조각들.
    pub fn live(&self, f: &Frame) -> String {
        let mut prims: Vec<&Prim> = f.prims.iter().collect();
        prims.sort_by_key(|p| p.key);
        let mut o = String::new();
        for p in prims {
            let Some(shape) = self.shape(p.key) else { continue };
            let c = self.anchor(p);
            let scale = match p.key {
                Key::Pulse(_, _, i) => {
                    let (x, y) = self.pulse_scale(i, p.progress);
                    format!(" scale({} {})", n3(x), n3(y))
                }
                _ => String::new(),
            };
            let _ = write!(o, "<g opacity=\"{}\" transform=\"translate({} {}){scale}\">{shape}</g>", n3(p.opacity), n(c.x), n(c.y));
        }
        o
    }

    /// 절차의 단계 번호를 선과 노드 위에 적는다. 멈춘 그림만으로도 순서를 읽을 수 있다.
    pub fn numbers(&self, proc_id: u32) -> String {
        let Some(index) = self.doc.procs.iter().position(|p| p.id == proc_id) else { return String::new() };
        let color = self.color(index);
        let mut o = String::new();
        let mut on_edge: BTreeMap<(usize, bool), f32> = BTreeMap::new();
        let mut on_node: BTreeMap<usize, f32> = BTreeMap::new();
        let mut dot = |c: Pt, k: usize| {
            let _ = write!(
                o,
                "<circle cx=\"{}\" cy=\"{}\" r=\"10\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>{}",
                n(c.x), n(c.y), color.hex(), self.look.bg.hex(),
                text(c, 11.5, if self.look.dark { self.look.bg } else { self.look.panel }, "text-anchor=\"middle\" font-weight=\"700\"", &(k + 1).to_string())
            );
        };
        for (k, s) in self.doc.procs[index].steps.iter().enumerate() {
            for (a, b) in s.legs() {
                let Some((e, rev)) = self.doc.find_edge(a, b) else { continue };
                let r = &self.scene.edges[e];
                let used = on_edge.entry((e, rev)).or_insert(20.0);
                let frac = (*used / r.len().max(1.0)).min(0.8);
                *used += 23.0;
                dot(r.at(if rev { 1.0 - frac } else { frac }), k);
            }
            if let Act::At(ids) = &s.act {
                for i in ids.iter().filter_map(|id| self.doc.index(id)) {
                    let used = on_node.entry(i).or_insert(0.0);
                    let r = self.scene.nodes[i].rect();
                    dot(port(self.doc.nodes[i].kind, &r, Side::Top, 8.0 - r.w() / 2.0) + pt(*used, 0.0), k);
                    *used += 23.0;
                }
            }
        }
        o
    }
}

// ───────────────────────── 한 장짜리 그림 ─────────────────────────

#[derive(Clone, Copy)]
pub struct Shot {
    pub look: Look,
    pub scope: Scope,
    pub title: bool,
    pub captions: bool,
    /// 이 절차의 단계 번호를 적는다.
    pub numbers: Option<u32>,
}

const MARGIN: f32 = 36.0;
const CAP_SIZE: f32 = 17.0;
const CAP_LINE: f32 = 25.0;

struct CaptionRow {
    y: f32,
    h: f32,
}

/// 그림, 제목, 설명 줄이 놓일 자리.
pub struct Poster<'a> {
    art: Art<'a>,
    plan: &'a Plan,
    shot: Shot,
    pub w: f32,
    pub h: f32,
    /// 큰 그림을 줄여 볼 때도 읽히도록 제목과 설명을 키우는 배율
    k: f32,
    offset: Pt,
    rows: Vec<CaptionRow>,
    /// 절차(계획 안의 순서) → 줄
    row_of: Vec<usize>,
}

impl<'a> Poster<'a> {
    pub fn new(doc: &'a Document, scene: &'a Scene, plan: &'a Plan, shot: &'a Shot) -> Poster<'a> {
        let b = scene.bounds;
        let w = f32::max(b.w() + MARGIN * 2.0, 640.0).ceil();
        let k = (w / 860.0).clamp(1.0, 1.7);
        let top = if shot.title && !doc.title.is_empty() { 30.0 + 34.0 * k } else { MARGIN };
        let mut p = Poster {
            art: Art { doc, scene, look: &shot.look, scope: shot.scope },
            plan,
            shot: *shot,
            w,
            h: 0.0,
            k,
            offset: pt((w - b.w()) / 2.0 - b.min.x, top - b.min.y),
            rows: vec![],
            row_of: vec![],
        };
        let mut y = top + b.h() + MARGIN;
        if shot.captions {
            // 시간이 겹치지 않는 절차는 설명 줄을 함께 쓴다.
            let mut busy: Vec<f32> = vec![];
            let mut order: Vec<usize> = (0..plan.procs.len()).collect();
            order.sort_by(|a, b| plan.procs[*a].t0.total_cmp(&plan.procs[*b].t0));
            p.row_of = vec![0; plan.procs.len()];
            for i in order {
                let pr = &plan.procs[i];
                let row = busy.iter().position(|end| *end <= pr.t0 + 0.001).unwrap_or(busy.len());
                if row == busy.len() {
                    busy.push(0.0);
                }
                busy[row] = pr.t1;
                p.row_of[i] = row;
            }
            for row in 0..busy.len() {
                let lines = (0..plan.procs.len())
                    .filter(|i| p.row_of[*i] == row)
                    .flat_map(|i| (0..plan.procs[i].steps.len()).map(move |s| (i, s)))
                    .map(|(i, s)| p.caption_lines(i, s).len())
                    .max()
                    .unwrap_or(0);
                if lines > 0 {
                    let h = (lines as f32 * CAP_LINE + 10.0) * k;
                    p.rows.push(CaptionRow { y, h });
                    y += h;
                } else {
                    p.rows.push(CaptionRow { y, h: 0.0 });
                }
            }
            if p.rows.iter().any(|r| r.h > 0.0) {
                y += 14.0;
            }
        }
        p.h = y.ceil();
        p
    }

    fn caption_chip(&self, i: usize, step: usize) -> String {
        let p = &self.plan.procs[i];
        format!("{} {}/{}", self.art.doc.procs[p.proc].name, step + 1, p.steps.len())
    }

    fn caption_lines(&self, i: usize, step: usize) -> Vec<String> {
        let c = &self.art.doc.procs[self.plan.procs[i].proc].steps[step].caption;
        if c.is_empty() {
            return vec![];
        }
        let chip = chip_width(&self.caption_chip(i, step), 13.0, 22.0, 0.0);
        wrap(c, CAP_SIZE, (self.w - MARGIN * 2.0) / self.k - chip - 12.0)
    }

    fn caption(&self, key: Key) -> Option<String> {
        let Key::Caption(proc, step) = key else { return None };
        let i = self.plan.procs.iter().position(|p| p.proc == proc)?;
        let row = self.rows.get(*self.row_of.get(i)?)?;
        let lines = self.caption_lines(i, step);
        let name = self.caption_chip(i, step);
        let w = chip_width(&name, 13.0, 22.0, 0.0);
        let look = &self.shot.look;
        let mut o = format!(
            "<g transform=\"translate({} {}) scale({})\"><rect width=\"{}\" height=\"24\" rx=\"12\" fill=\"{}\"/>{}",
            n(MARGIN), n(row.y + 5.0), n3(self.k), n(w), self.art.color(proc).hex(),
            text(pt(w / 2.0, 12.0), 13.0, if look.dark { look.bg } else { look.panel }, MID_BOLD, &name)
        );
        for (k, l) in lines.iter().enumerate() {
            o += &text(pt(w + 12.0, 12.0 + k as f32 * CAP_LINE), CAP_SIZE, look.ink, "font-weight=\"500\"", l);
        }
        o += "</g>";
        Some(o)
    }

    fn wrap_svg(&self, under: &str, over: &str, captions: &str) -> String {
        let look = &self.shot.look;
        let a = &self.art;
        let title = if self.shot.title && !a.doc.title.is_empty() {
            text(pt(MARGIN, 14.0 + 19.0 * self.k), 21.0 * self.k, look.ink, "font-weight=\"700\"", &a.doc.title)
        } else {
            String::new()
        };
        let numbers = self.shot.numbers.map(|id| a.numbers(id)).unwrap_or_default();
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"{FONT}\">\
             <rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>{title}<g transform=\"translate({} {})\">{}{under}{}{numbers}{over}</g>{captions}</svg>",
            look.bg.hex(), n(self.offset.x), n(self.offset.y), a.under(), a.over(),
            w = self.w, h = self.h
        )
    }

    /// `t` 초의 장면. `None` 이면 움직이는 것 없이 그림만.
    pub fn still(&self, t: Option<f32>) -> String {
        let Some(t) = t else { return self.wrap_svg("", "", "") };
        let f = self.plan.frame(self.art.doc, self.art.scene, t);
        let mut caps = String::new();
        for p in &f.prims {
            if let Some(c) = self.caption(p.key) {
                let _ = write!(caps, "<g opacity=\"{}\">{c}</g>", n3(p.opacity));
            }
        }
        self.wrap_svg(&self.art.trails(self.plan, &f), &self.art.live(&f), &caps)
    }

    /// 스스로 움직이며 반복되는 SVG. 스크립트가 없어 문서나 README에 이미지처럼 넣을 수 있다.
    pub fn animated(&self) -> String {
        const FPS: f32 = 20.0;
        const HOLD: f32 = 1.6;
        if self.plan.total <= 0.0 {
            return self.still(None);
        }
        let len = self.plan.total + HOLD;
        let count = (self.plan.total * FPS).ceil() as usize;
        let mut times: Vec<f32> = (0..=count).map(|i| (i as f32 / FPS).min(self.plan.total)).collect();
        times.dedup();
        let mut tracks: BTreeMap<Key, Vec<Option<Prim>>> = BTreeMap::new();
        for (i, t) in times.iter().enumerate() {
            for p in self.plan.frame(self.art.doc, self.art.scene, *t).prims {
                tracks.entry(p.key).or_insert_with(|| vec![None; times.len()])[i] = Some(p);
            }
        }
        let clock = Clock { times: &times, len };
        let (mut under, mut over, mut caps) = (String::new(), String::new(), String::new());
        for (key, track) in &tracks {
            let opacity: Vec<[f32; 2]> = track.iter().map(|p| [p.map_or(0.0, |p| p.opacity), 0.0]).collect();
            let fade = clock.animate("<animate attributeName=\"opacity\"", &opacity, 0.02, |v| n3(v[0]));
            // 보이지 않는 동안에는 가장 가까운 값을 유지한다.
            let mut last = track.iter().flatten().next().copied();
            let held: Vec<Prim> = track.iter().filter_map(|p| { last = p.or(last); last }).collect();
            let progress: Vec<[f32; 2]> = held.iter().map(|p| [1.0 - p.progress, 0.0]).collect();
            if let Some((path, head, _)) = self.art.trail(self.plan, *key) {
                let arrived: Vec<[f32; 2]> = held.iter().map(|p| [if p.progress > 0.96 { 1.0 } else { 0.0 }, 0.0]).collect();
                let _ = write!(
                    under,
                    "<g opacity=\"0\">{fade}<path {path} stroke-dashoffset=\"1\">{}</path><g opacity=\"0\">{}{head}</g></g>",
                    clock.animate("<animate attributeName=\"stroke-dashoffset\"", &progress, 0.006, |v| n3(v[0])),
                    clock.animate("<animate attributeName=\"opacity\"", &arrived, 0.02, |v| n3(v[0])),
                );
            } else if let Some(c) = self.caption(*key) {
                let _ = write!(caps, "<g opacity=\"0\">{fade}{c}</g>");
            } else if let (Some(shape), Some(first)) = (self.art.shape(*key), held.first()) {
                let c = self.art.anchor(first);
                let motion = match *key {
                    Key::Token(..) => {
                        let at: Vec<[f32; 2]> = held.iter().map(|p| [p.pos.x, p.pos.y]).collect();
                        clock.animate("<animateTransform attributeName=\"transform\" type=\"translate\"", &at, 0.5, |v| format!("{} {}", n(v[0]), n(v[1])))
                    }
                    _ => String::new(),
                };
                let shape = match *key {
                    Key::Pulse(_, _, i) => {
                        let s: Vec<[f32; 2]> = held.iter().map(|p| { let (x, y) = self.art.pulse_scale(i, p.progress); [x, y] }).collect();
                        let grow = clock.animate("<animateTransform attributeName=\"transform\" type=\"scale\"", &s, 0.004, |v| format!("{} {}", n3(v[0]), n3(v[1])));
                        format!("<g>{grow}{shape}</g>")
                    }
                    _ => shape,
                };
                let _ = write!(over, "<g opacity=\"0\" transform=\"translate({} {})\">{fade}{motion}{shape}</g>", n(c.x), n(c.y));
            }
        }
        self.wrap_svg(&under, &over, &caps)
    }
}

struct Clock<'a> {
    times: &'a [f32],
    len: f32,
}

impl Clock<'_> {
    /// 값의 흐름을 꺾이는 점만 남겨 SMIL 애니메이션으로 적는다.
    fn animate(&self, open: &str, v: &[[f32; 2]], eps: f32, show: impl Fn(&[f32; 2]) -> String) -> String {
        if v.iter().all(|x| *x == v[0]) && !open.contains("opacity") {
            return format!("{open} values=\"{0};{0}\" dur=\"1s\" repeatCount=\"indefinite\"/>", show(&v[0]));
        }
        let mut keep = vec![0, v.len() - 1];
        let mut stack = vec![(0, v.len() - 1)];
        while let Some((a, b)) = stack.pop() {
            let (ta, tb) = (self.times[a], self.times[b]);
            let worst = (a + 1..b)
                .map(|i| {
                    let k = (self.times[i] - ta) / (tb - ta);
                    let off = |c: usize| (v[a][c] + (v[b][c] - v[a][c]) * k - v[i][c]).abs();
                    (off(0).max(off(1)), i)
                })
                .fold((0.0, 0), |m, x| if x.0 > m.0 { x } else { m });
            if worst.0 > eps {
                keep.push(worst.1);
                stack.extend([(a, worst.1), (worst.1, b)]);
            }
        }
        keep.sort();
        keep.dedup();
        let mut values: Vec<String> = keep.iter().map(|i| show(&v[*i])).collect();
        let mut keys: Vec<String> = keep.iter().map(|i| format!("{:.5}", self.times[*i] / self.len)).collect();
        // 끝 장면을 잠시 보여 준 뒤 처음으로 돌아간다.
        values.push(values.last().cloned().unwrap_or_default());
        keys.push("1".into());
        format!(
            "{open} dur=\"{}s\" repeatCount=\"indefinite\" values=\"{}\" keyTimes=\"{}\"/>",
            n3(self.len), values.join(";"), keys.join(";")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples;
    use crate::script::parse;

    /// 태그가 짝이 맞는지만 보는 작은 검사기.
    fn check_xml(s: &str) {
        let mut open: Vec<&str> = vec![];
        for part in s.split('<').skip(1) {
            let tag = &part[..part.find('>').expect("닫히지 않은 태그")];
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(open.pop(), Some(name));
            } else if !tag.ends_with('/') {
                open.push(tag.split(' ').next().unwrap());
            }
            assert_eq!(tag.matches('"').count() % 2, 0, "{tag}");
        }
        assert!(open.is_empty());
        assert!(!s.contains("NaN") && !s.contains("inf"));
    }

    fn poster<T>(script: &str, shot: Shot, f: impl Fn(&Poster) -> T) -> T {
        let doc = parse(script).0;
        let scene = Scene::build(&doc);
        let plan = Plan::build(&doc, &scene, shot.scope);
        f(&Poster::new(&doc, &scene, &plan, &shot))
    }

    const SHOT: Shot = Shot { look: LIGHT, scope: Scope::All, title: true, captions: true, numbers: Some(1) };

    #[test]
    fn every_example_draws() {
        for e in examples::ALL {
            poster(e.script, Shot { captions: false, title: false, ..SHOT }, |p| check_xml(&p.animated()));
            for look in [LIGHT, DARK] {
                poster(e.script, Shot { look, ..SHOT }, |p| {
                    check_xml(&p.still(None));
                    for t in 0..60 {
                        check_xml(&p.still(Some(t as f32 * 0.5)));
                    }
                    let a = p.animated();
                    check_xml(&a);
                    assert!(a.contains("animateTransform") && a.len() < 200_000, "{}", a.len());
                });
            }
        }
    }

    #[test]
    fn user_text_cannot_become_markup() {
        let bad = "제목 \"<script>x</script>\"\n노드 a \"<img onerror=1>\" 아이콘 \"<b>\" 링크 \"javascript:1\"\n그룹 \"<i>\" a\n연결 a -> b \"<u>\"\n절차 \"<s>\" 아이콘 \"<q>\"\n a -> b \"<p>\" 표시 \"<em>\"";
        poster(bad, SHOT, |p| {
            for s in [p.still(Some(1.0)), p.animated()] {
                check_xml(&s);
                for t in ["<script", "<img", "<b>", "<i>", "<u>", "<s>", "<q>", "<p>", "<em>", "javascript"] {
                    assert!(!s.contains(t), "{t}");
                }
            }
        });
    }

    #[test]
    fn empty_and_odd_documents_draw() {
        for s in ["", "제목 \"x\"", "절차 a", "a -> a\n절차 b\n a -> a \"제자리\"\n 대기 1초", "노드 a \"\" 아이콘 \"😀\""] {
            poster(s, SHOT, |p| {
                check_xml(&p.still(Some(0.3)));
                check_xml(&p.animated());
            });
        }
    }
}
