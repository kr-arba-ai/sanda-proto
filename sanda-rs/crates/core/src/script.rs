//! 산다 스크립트: 사람이 읽고 쓰는 문서 형식이자 저장 파일 형식(`.sanda`).
//!
//! ```text
//! 절차 "주문"
//!   손님 -> 계산대 "주문을 말한다"
//!   계산대 -> 주방, 음료대 "동시에 전달한다" 2초
//!   강조 주방 "조리한다" 표시 "✅"
//! ```
//!
//! 읽기는 너그럽게(영어 낱말, 빠진 따옴표, 정의하지 않은 노드 허용), 쓰기는 한 가지 모양으로 한다.
//! 읽지 못한 줄은 버리지 않고 주석으로 남긴다.

use crate::model::*;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    /// 1부터 시작하는 줄 번호
    pub line: usize,
    pub msg: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kw {
    Title,
    Dir,
    Node,
    Edge,
    Group,
    Proc,
    At,
    Wait,
    Pos,
    Asset,
}

fn keyword(w: &str) -> Option<Kw> {
    Some(match w {
        "제목" | "title" => Kw::Title,
        "방향" | "dir" | "direction" => Kw::Dir,
        "노드" | "node" => Kw::Node,
        "연결" | "edge" => Kw::Edge,
        "그룹" | "group" => Kw::Group,
        "절차" | "proc" | "procedure" => Kw::Proc,
        "강조" | "at" | "highlight" => Kw::At,
        "대기" | "wait" => Kw::Wait,
        "위치" | "pos" => Kw::Pos,
        "자료" | "asset" => Kw::Asset,
        _ => return None,
    })
}

pub fn is_keyword(w: &str) -> bool {
    keyword(w).is_some()
}

const ICON: [&str; 2] = ["아이콘", "icon"];
const MARK: [&str; 2] = ["표시", "mark"];
const IMAGE: [&str; 2] = ["이미지", "image"];
const LINK: [&str; 2] = ["링크", "link"];
const DASHED: [&str; 2] = ["점선", "dashed"];
const BOTH: [&str; 2] = ["양방향", "both"];
const START: [&str; 2] = ["시작", "start"];
const AFTER: [&str; 2] = ["이후", "after"];

// ───────────────────────── 낱말 나누기 ─────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Arrow,
    Both,
    Comma,
    Colon,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    span: Range<usize>,
}

struct Lexed {
    toks: Vec<Token>,
    /// 주석이 시작되는 바이트 위치와 내용
    comment: Option<(usize, String)>,
    open_quote: bool,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '“' | '”')
}

fn arrow_at(s: &[(usize, char)]) -> Option<(Tok, usize)> {
    let c = |i: usize| s.get(i).map(|x| x.1);
    let dashes = |from: usize| (from..).take_while(|i| c(*i) == Some('-')).count();
    match c(0)? {
        '→' | '⇒' | '➜' | '>' => Some((Tok::Arrow, 1)),
        '↔' => Some((Tok::Both, 1)),
        '=' if c(1) == Some('>') => Some((Tok::Arrow, 2)),
        '-' => {
            let n = dashes(0);
            (c(n) == Some('>')).then_some((Tok::Arrow, n + 1))
        }
        '<' => {
            let n = dashes(1);
            (n > 0 && c(n + 1) == Some('>')).then_some((Tok::Both, n + 2))
        }
        _ => None,
    }
}

fn starts_with_color(s: &str) -> bool {
    let word: String = s.chars().take_while(|c| !c.is_whitespace() && *c != ',').collect();
    word.starts_with('#') && Rgb::parse(&word).is_some()
}

fn lex(line: &str) -> Lexed {
    let cs: Vec<(usize, char)> = line.char_indices().collect();
    let byte = |i: usize| cs.get(i).map_or(line.len(), |c| c.0);
    let ends_word = |i: usize| cs.get(i).is_none_or(|c| c.1.is_whitespace());
    let mut out = Lexed { toks: vec![], comment: None, open_quote: false };
    let mut i = 0;
    while i < cs.len() {
        let (at, c) = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let rest = &line[at..];
        if rest.starts_with("//") || (c == '#' && !starts_with_color(rest)) {
            let text = rest.trim_start_matches(['/', '#']).trim();
            out.comment = Some((at, text.to_string()));
            break;
        }
        let from = i;
        let tok = if let Some((tok, n)) = arrow_at(&cs[i..]) {
            i += n;
            tok
        } else if matches!(c, ',' | '，' | '、') {
            i += 1;
            Tok::Comma
        } else if c == ':' && ends_word(i + 1) {
            i += 1;
            Tok::Colon
        } else if is_quote(c) {
            i += 1;
            let mut s = String::new();
            loop {
                match cs.get(i).map(|c| c.1) {
                    None => {
                        out.open_quote = true;
                        break;
                    }
                    Some(q) if is_quote(q) => {
                        i += 1;
                        break;
                    }
                    Some('\\') if i + 1 < cs.len() => {
                        s.push(match cs[i + 1].1 {
                            'n' => '\n',
                            o => o,
                        });
                        i += 2;
                    }
                    Some(o) => {
                        s.push(o);
                        i += 1;
                    }
                }
            }
            Tok::Str(s)
        } else {
            i += 1;
            while i < cs.len() {
                let c = cs[i].1;
                if c.is_whitespace()
                    || matches!(c, ',' | '，' | '、')
                    || is_quote(c)
                    || (c == ':' && ends_word(i + 1))
                    || arrow_at(&cs[i..]).is_some()
                {
                    break;
                }
                i += 1;
            }
            Tok::Word(line[at..byte(i)].to_string())
        };
        out.toks.push(Token { tok, span: byte(from)..byte(i) });
    }
    out
}

fn duration(w: &str, bare_ok: bool) -> Option<f32> {
    let (num, scale) = if let Some(n) = w.strip_suffix("ms") {
        (n, 0.001)
    } else if let Some(n) = w.strip_suffix("초").or_else(|| w.strip_suffix("sec")).or_else(|| w.strip_suffix('s')) {
        (n, 1.0)
    } else if bare_ok {
        (w, 1.0)
    } else {
        return None;
    };
    if !num.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    num.parse::<f32>().ok().map(|v| v * scale).filter(|v| v.is_finite() && *v <= 600.0)
}

// ───────────────────────── 읽기 ─────────────────────────

struct Cursor<'a> {
    toks: &'a [Token],
    i: usize,
    src: &'a str,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.i).map(|t| t.tok.clone());
        self.i += 1;
        t
    }
    fn eat(&mut self, t: Tok) -> bool {
        let hit = self.peek() == Some(&t);
        self.i += hit as usize;
        hit
    }
    /// 따옴표가 있든 없든 값 하나.
    fn value(&mut self, what: &str) -> Result<String, String> {
        match self.next() {
            Some(Tok::Str(s) | Tok::Word(s)) if !s.trim().is_empty() => Ok(s),
            _ => Err(format!("{what} 뒤에 값이 필요해요")),
        }
    }
    /// `A -> B: 설명` 처럼 쌍점 뒤에 온 따옴표 없는 글.
    fn raw_rest(&mut self) -> String {
        let Some(t) = self.toks.get(self.i) else { return String::new() };
        self.i = self.toks.len();
        self.src[t.span.start..].trim().to_string()
    }
}

#[derive(Default)]
struct Mods {
    text: Option<String>,
    loose: Vec<String>,
    dur: Option<f32>,
    icon: Option<String>,
    mark: Option<String>,
    dashed: bool,
    both: bool,
    color: Option<Rgb>,
}

impl Mods {
    fn text(self) -> String {
        match (self.text, self.loose.is_empty()) {
            (Some(t), true) => t,
            (Some(t), false) => format!("{t} {}", self.loose.join(" ")),
            (None, _) => self.loose.join(" "),
        }
    }
}

struct Parser {
    doc: Document,
    diags: Vec<Diag>,
    pending: Vec<String>,
    current: Option<usize>,
    after: Vec<(usize, String, usize)>,
    places: Vec<(String, Vec<f32>)>,
    line: usize,
}

/// 앞머리의 목록 기호(`- `, `1. `)를 떼어 낸다. AI가 만든 글을 붙여 넣을 때 자주 섞인다.
fn strip_bullet(s: &str) -> &str {
    for b in ["- ", "* ", "• "] {
        if let Some(r) = s.strip_prefix(b) {
            return r.trim_start();
        }
    }
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        if let Some(r) = s[digits..].strip_prefix(['.', ')']) {
            if r.starts_with(' ') {
                return r.trim_start();
            }
        }
    }
    s
}

impl Parser {
    fn new(doc: Document) -> Parser {
        Parser {
            doc,
            diags: vec![],
            pending: vec![],
            current: None,
            after: vec![],
            places: vec![],
            line: 0,
        }
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.diags.push(Diag { line: self.line, msg: msg.into() });
    }

    fn run(&mut self, text: &str) {
        let lines: Vec<&str> = text.lines().map(|l| strip_bullet(l.trim())).collect();
        // 노드 정의를 먼저 읽어 두면 절차가 앞에 나와도 같은 노드로 이어진다.
        for (n, line) in lines.iter().enumerate() {
            self.line = n + 1;
            let lx = lex(line);
            if statement(&lx.toks) == Some(Kw::Node) {
                let mut cur = Cursor { toks: &lx.toks, i: 1, src: line };
                if let Err(msg) = self.node(&mut cur) {
                    self.warn(msg);
                }
            }
        }
        for (n, line) in lines.iter().enumerate() {
            self.line = n + 1;
            if line.is_empty() || line.starts_with("```") {
                continue;
            }
            let lx = lex(line);
            if lx.open_quote {
                self.warn("따옴표를 닫아 주세요");
            }
            if let Some((_, c)) = &lx.comment {
                if !c.is_empty() {
                    self.pending.push(c.clone());
                }
            }
            if lx.toks.is_empty() {
                continue;
            }
            let src = &line[..lx.comment.as_ref().map_or(line.len(), |c| c.0)];
            let mut cur = Cursor { toks: &lx.toks, i: 0, src };
            if let Err(msg) = self.statement(&mut cur) {
                self.warn(msg);
                self.pending.push(format!("✗ {}", src.trim()));
            }
        }
    }

    fn statement(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let kw = statement(cur.toks);
        if kw.is_some() {
            cur.i = 1;
        }
        match kw {
            Some(Kw::Title) => {
                self.doc.title = match cur.next() {
                    Some(Tok::Str(s)) => s,
                    Some(_) => {
                        cur.i = 1;
                        cur.raw_rest()
                    }
                    None => String::new(),
                };
            }
            Some(Kw::Dir) => {
                self.doc.dir = match cur.value("방향")?.as_str() {
                    "아래" | "down" | "tb" | "세로" => Dir::Down,
                    "오른쪽" | "right" | "lr" | "가로" => Dir::Right,
                    o => return Err(format!("방향은 오른쪽 또는 아래로 적어 주세요 ({o})")),
                };
            }
            Some(Kw::Node) => {
                // 내용은 첫 번째 훑기에서 읽었다. 여기서는 바로 위 주석만 붙인다.
                let comments = std::mem::take(&mut self.pending);
                if let Some(Tok::Word(id) | Tok::Str(id)) = cur.next() {
                    match self.lookup(&id).and_then(|id| self.doc.node_mut(&id)) {
                        Some(n) => n.comment.extend(comments),
                        None => self.pending = comments,
                    }
                }
            }
            Some(Kw::Edge) => self.edges(cur)?,
            Some(Kw::Group) => self.group(cur)?,
            Some(Kw::Proc) => self.procedure(cur)?,
            Some(Kw::At) => {
                let at = self.refs(cur)?;
                self.step(Act::At(at), cur)?;
            }
            Some(Kw::Wait) => self.step(Act::Wait, cur)?,
            Some(Kw::Pos) => {
                let id = cur.value("위치")?;
                let mut nums = vec![];
                while let Some(t) = cur.next() {
                    match t {
                        Tok::Comma => {}
                        Tok::Word(w) => nums.push(
                            w.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or("위치는 숫자로 적어 주세요")?,
                        ),
                        _ => return Err("위치는 `위치 이름 가로,세로` 로 적어 주세요".into()),
                    }
                }
                if nums.len() != 2 && nums.len() != 4 {
                    return Err("위치는 `위치 이름 가로,세로` 로 적어 주세요".into());
                }
                self.places.push((id, nums));
            }
            Some(Kw::Asset) => {
                let name = cur.value("자료")?;
                let data = cur.value("자료")?;
                if !safe_image(&data) {
                    return Err("이미지 자료를 읽을 수 없어요".into());
                }
                self.doc.assets.insert(name, data);
            }
            None => self.flow(cur)?,
        }
        Ok(())
    }

    fn lookup(&self, s: &str) -> Option<String> {
        if self.doc.node(s).is_some() {
            return Some(s.to_string());
        }
        self.doc.nodes.iter().find(|n| n.label.lines().next() == Some(s)).map(|n| n.id.clone())
    }

    /// 노드를 가리키는 이름을 id로 바꾼다. 처음 보는 이름이면 노드를 만든다.
    fn resolve(&mut self, tok: Tok) -> Result<String, String> {
        let (s, quoted) = match tok {
            Tok::Word(w) => (w, false),
            Tok::Str(s) if !s.trim().is_empty() => (s, true),
            _ => return Err("노드 이름이 필요해요".into()),
        };
        if let Some(id) = self.lookup(&s) {
            return Ok(id);
        }
        let id = if quoted { self.doc.free_id(&slug(&s)) } else { s.clone() };
        self.doc.nodes.push(Node { id: id.clone(), label: s, ..Default::default() });
        Ok(id)
    }

    fn refs(&mut self, cur: &mut Cursor) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = vec![];
        loop {
            let tok = cur.next().ok_or("노드 이름이 필요해요")?;
            let id = self.resolve(tok)?;
            if !out.contains(&id) {
                out.push(id);
            }
            if !cur.eat(Tok::Comma) {
                return Ok(out);
            }
        }
    }

    fn node(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let (id, mut label) = match cur.next() {
            Some(Tok::Word(w)) => (w.clone(), w),
            Some(Tok::Str(s)) if !s.is_empty() => (self.doc.free_id(&slug(&s)), s),
            _ => return Err("`노드 이름` 처럼 이름을 적어 주세요".into()),
        };
        if self.doc.node(&id).is_some() {
            return Err(format!("‘{id}’ 노드가 두 번 나와요"));
        }
        let mut n = Node { id, ..Default::default() };
        while let Some(t) = cur.next() {
            match t {
                Tok::Str(s) => label = s,
                Tok::Word(w) if ICON.contains(&w.as_str()) => n.icon = Some(cur.value(&w)?),
                Tok::Word(w) if IMAGE.contains(&w.as_str()) => n.image = Some(cur.value(&w)?),
                Tok::Word(w) if LINK.contains(&w.as_str()) => {
                    let url = cur.value(&w)?;
                    if !safe_link(&url) {
                        self.warn("링크는 http:// 또는 https:// 로 시작해야 해요");
                    } else {
                        n.link = Some(url);
                    }
                }
                Tok::Word(w) => {
                    if let Some(k) = Kind::parse(&w) {
                        n.kind = k
                    } else if let Some(c) = Rgb::parse(&w) {
                        n.color = Some(c)
                    } else {
                        self.warn(format!("‘{w}’ 은(는) 모르는 표현이에요. 이름표는 따옴표로 감싸 주세요"));
                    }
                }
                Tok::Colon | Tok::Comma => {}
                _ => self.warn("노드 줄에는 화살표를 쓸 수 없어요. 선은 `연결 A -> B` 로 적어 주세요"),
            }
        }
        n.label = label;
        self.doc.nodes.push(n);
        Ok(())
    }

    fn mods(&mut self, cur: &mut Cursor) -> Result<Mods, String> {
        let mut m = Mods::default();
        while let Some(t) = cur.next() {
            match t {
                Tok::Str(s) => m.text = Some(m.text.map_or(s.clone(), |t| format!("{t} {s}"))),
                Tok::Colon if !matches!(cur.peek(), Some(Tok::Str(_))) => m.loose.push(cur.raw_rest()),
                Tok::Colon | Tok::Comma => {}
                Tok::Arrow | Tok::Both => return Err("화살표 앞뒤에 노드 이름이 필요해요".into()),
                Tok::Word(w) => {
                    let w = w.as_str();
                    if ICON.contains(&w) {
                        m.icon = Some(cur.value(w)?)
                    } else if MARK.contains(&w) {
                        m.mark = Some(cur.value(w)?)
                    } else if DASHED.contains(&w) {
                        m.dashed = true
                    } else if BOTH.contains(&w) {
                        m.both = true
                    } else if let Some(d) = duration(w, false) {
                        m.dur = Some(d)
                    } else if let (Some(c), None) = (Rgb::parse(w), m.color) {
                        m.color = Some(c)
                    } else {
                        m.loose.push(w.to_string())
                    }
                }
            }
        }
        Ok(m)
    }

    /// `A -> B, C -> D` 의 노드 묶음들과, 각 화살표가 양방향인지.
    fn hops(&mut self, first: Vec<String>, cur: &mut Cursor) -> Result<Vec<(Vec<String>, Vec<String>, bool)>, String> {
        let mut out = vec![];
        let mut from = first;
        loop {
            let both = match cur.peek() {
                Some(Tok::Arrow) => false,
                Some(Tok::Both) => true,
                _ => return Ok(out),
            };
            cur.i += 1;
            let to = self.refs(cur)?;
            out.push((from, to.clone(), both));
            from = to;
        }
    }

    fn edges(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let first = self.refs(cur)?;
        let hops = self.hops(first, cur)?;
        if hops.is_empty() {
            return Err("연결선은 `연결 A -> B` 로 적어 주세요".into());
        }
        let m = self.mods(cur)?;
        let mut comment = std::mem::take(&mut self.pending);
        let (dashed, both_word, color) = (m.dashed, m.both, m.color);
        let label = m.text();
        for (from, to, both) in hops {
            for a in &from {
                for b in &to {
                    self.doc.edges.push(Edge {
                        from: a.clone(),
                        to: b.clone(),
                        label: label.clone(),
                        dashed,
                        both: both || both_word,
                        color,
                        comment: std::mem::take(&mut comment),
                    });
                }
            }
        }
        Ok(())
    }

    fn group(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let label = cur.value("그룹")?;
        let mut g = Group { label, ..Default::default() };
        let mut after_comma = false;
        while let Some(t) = cur.next() {
            if let Tok::Word(w) = &t {
                if let (Some(c), false, None) = (Rgb::parse(w), after_comma, cur.peek()) {
                    g.color = Some(c);
                    break;
                }
            }
            after_comma = t == Tok::Comma;
            if matches!(t, Tok::Comma | Tok::Colon) {
                continue;
            }
            let id = self.resolve(t)?;
            if let Some(other) = self.doc.group_of(&id) {
                let other = self.doc.groups[other].label.clone();
                self.warn(format!("‘{id}’ 은(는) 이미 ‘{other}’ 그룹에 있어요"));
            } else if !g.members.contains(&id) {
                g.members.push(id);
            }
        }
        if g.members.is_empty() {
            return Err("그룹에 넣을 노드를 적어 주세요. 예: `그룹 \"매장\" 계산대, 주방`".into());
        }
        g.comment = std::mem::take(&mut self.pending);
        self.doc.groups.push(g);
        Ok(())
    }

    fn procedure(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let mut name: Option<String> = None;
        let mut loose: Vec<String> = vec![];
        let mut color = None;
        let mut icon = None;
        let mut start = Start::Time(0.0);
        let mut after = None;
        while let Some(t) = cur.next() {
            match t {
                Tok::Str(s) if name.is_none() => name = Some(s),
                Tok::Word(w) if ICON.contains(&w.as_str()) => icon = Some(cur.value(&w)?),
                Tok::Word(w) if AFTER.contains(&w.as_str()) => after = Some(cur.value(&w)?),
                Tok::Word(w) if START.contains(&w.as_str()) => {
                    let v = cur.value(&w)?;
                    start = Start::Time(duration(&v, true).ok_or("시작 시간은 `시작 2초` 처럼 적어 주세요")?);
                }
                Tok::Word(w) => match Rgb::parse(&w) {
                    Some(c) if name.is_some() || !loose.is_empty() => color = Some(c),
                    _ => loose.push(w),
                },
                Tok::Str(s) => loose.push(s),
                Tok::Colon | Tok::Comma => {}
                _ => return Err("절차 줄에는 이름만 적고, 단계는 다음 줄부터 적어 주세요".into()),
            }
        }
        let want = name.unwrap_or_else(|| loose.join(" "));
        let index = self.doc.procs.len();
        if let Some(a) = after {
            self.after.push((index, a, self.line));
        }
        let id = self.doc.procs.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let want = if want.trim().is_empty() { format!("절차 {}", index + 1) } else { want };
        self.doc.procs.push(Procedure {
            id,
            name: self.doc.unique_proc_name(&want, None),
            color: color.unwrap_or(Rgb::auto(index)),
            icon,
            start,
            steps: vec![],
            comment: std::mem::take(&mut self.pending),
        });
        self.current = Some(index);
        Ok(())
    }

    fn step(&mut self, act: Act, cur: &mut Cursor) -> Result<(), String> {
        let wait = act == Act::Wait;
        let mut m = self.mods(cur)?;
        if wait && m.dur.is_none() && m.loose.len() == 1 {
            // `대기 2` 처럼 단위 없이 쓴 시간
            if let Some(d) = duration(&m.loose[0], true) {
                m.dur = Some(d);
                m.loose.clear();
            }
        }
        self.push_steps(vec![act], m)
    }

    fn push_steps(&mut self, acts: Vec<Act>, m: Mods) -> Result<(), String> {
        let Some(p) = self.current else {
            return Err("단계는 절차 안에 적어 주세요. 먼저 `절차 \"이름\"` 줄이 필요해요".into());
        };
        let (dur, icon, mark) = (m.dur, m.icon.clone(), m.mark.clone());
        let caption = m.text();
        let last = acts.len() - 1;
        for (i, act) in acts.into_iter().enumerate() {
            self.doc.procs[p].steps.push(Step {
                act,
                caption: caption.clone(),
                dur,
                icon: icon.clone(),
                mark: if i == last { mark.clone() } else { None },
                comment: std::mem::take(&mut self.pending),
            });
        }
        Ok(())
    }

    /// 키워드 없이 시작하는 줄: 절차 안에서는 단계, 밖에서는 연결선.
    fn flow(&mut self, cur: &mut Cursor) -> Result<(), String> {
        let Some(p) = self.current else {
            if cur.toks.iter().any(|t| matches!(t.tok, Tok::Arrow | Tok::Both)) {
                return self.edges(cur);
            }
            return Err("이 줄은 이해하지 못했어요. `A -> B` 또는 `절차 \"이름\"` 처럼 적어 주세요".into());
        };
        let first = if matches!(cur.peek(), Some(Tok::Arrow)) {
            // `-> 주방` 은 지금 있는 곳에서 이어 간다.
            let here = self.doc.procs[p].steps.iter().rev().map(|s| s.ends_at()).find(|e| !e.is_empty());
            here.ok_or("이어 갈 앞 단계가 없어요. `A -> B` 처럼 출발 노드를 적어 주세요")?.to_vec()
        } else {
            self.refs(cur)?
        };
        let hops = self.hops(first.clone(), cur)?;
        let acts = if hops.is_empty() {
            vec![Act::At(first)]
        } else {
            hops.into_iter()
                .flat_map(|(from, to, both)| {
                    let go = Act::Move { from: from.clone(), to: to.clone() };
                    let back = both.then_some(Act::Move { from: to, to: from });
                    std::iter::once(go).chain(back)
                })
                .collect()
        };
        let m = self.mods(cur)?;
        self.push_steps(acts, m)
    }

    fn finish(mut self) -> (Document, Vec<Diag>) {
        for (index, name, line) in std::mem::take(&mut self.after) {
            self.line = line;
            let me = self.doc.procs[index].id;
            match self.doc.procs.iter().find(|p| p.name == name).map(|p| p.id) {
                None => self.warn(format!("‘{name}’ 절차를 찾을 수 없어요")),
                Some(id) if self.doc.would_cycle(me, id) => {
                    self.warn(format!("‘{name}’ 와(과) 서로를 기다리게 돼요"))
                }
                Some(id) => self.doc.procs[index].start = Start::After(id),
            }
        }
        for (name, v) in std::mem::take(&mut self.places) {
            if let Some(n) = self.lookup(&name).and_then(|id| self.doc.node_mut(&id)) {
                n.pos = Some(pt(v[0], v[1]));
                n.size = v.get(3).map(|h| pt(v[2].max(40.0), h.max(30.0)));
            }
        }
        self.doc.tail.append(&mut self.pending);
        self.doc.normalize();
        self.diags.sort_by_key(|d| d.line);
        (self.doc, self.diags)
    }
}

/// 줄이 어떤 문장인지. 화살표나 쉼표가 바로 뒤따르면 키워드가 아니라 노드 이름이다.
fn statement(toks: &[Token]) -> Option<Kw> {
    let Tok::Word(w) = &toks.first()?.tok else { return None };
    match toks.get(1).map(|t| &t.tok) {
        Some(Tok::Arrow | Tok::Both | Tok::Comma) => None,
        _ => keyword(w),
    }
}

pub fn parse(text: &str) -> (Document, Vec<Diag>) {
    let mut p = Parser::new(Document::default());
    p.run(text);
    p.finish()
}

/// 이미 있는 절차 끝에 스크립트 줄을 이어 붙인다. 덧붙은 단계 수를 돌려준다.
pub fn append_steps(doc: &mut Document, proc_id: u32, text: &str) -> Result<usize, String> {
    let index = doc.procs.iter().position(|p| p.id == proc_id).ok_or("절차가 없어요")?;
    let before = doc.procs[index].steps.len();
    let mut p = Parser::new(doc.clone());
    p.current = Some(index);
    p.run(text);
    let (new, diags) = p.finish();
    if let Some(d) = diags.into_iter().next() {
        return Err(d.msg);
    }
    *doc = new;
    Ok(doc.procs[index].steps.len() - before)
}

/// 글을 고치기 전 문서의 위치·크기·이미지를 새 문서로 옮긴다.
pub fn carry_over(new: &mut Document, old: &Document) {
    for (k, v) in &old.assets {
        new.assets.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let gone: Vec<&Node> = old.nodes.iter().filter(|o| new.node(&o.id).is_none()).collect();
    let added: Vec<String> =
        new.nodes.iter().filter(|n| old.node(&n.id).is_none()).map(|n| n.id.clone()).collect();
    // 하나가 사라지고 하나가 생겼으면 이름을 바꾸는 중으로 본다.
    let renamed = match (&gone[..], &added[..]) {
        ([o], [n]) => Some((n.clone(), *o)),
        _ => None,
    };
    for n in &mut new.nodes {
        let from = old.node(&n.id).or_else(|| renamed.as_ref().filter(|r| r.0 == n.id).map(|r| r.1));
        if let (Some(o), None) = (from, n.pos) {
            n.pos = o.pos;
            n.size = n.size.or(o.size);
        }
    }
}

// ───────────────────────── 쓰기 ─────────────────────────

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '"' | '\\' | '“' | '”' => {
                out.push('\\');
                out.push(c)
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn num(v: f32) -> String {
    let r = (v as f64 * 100.0).round() / 100.0;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

struct Writer {
    out: String,
}

impl Writer {
    fn comments(&mut self, c: &[String], indent: &str) {
        for line in c {
            self.out.push_str(&format!("{indent}// {line}\n"));
        }
    }
    fn gap(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }
    fn line(&mut self, indent: &str, parts: Vec<String>) {
        self.out.push_str(indent);
        self.out.push_str(&parts.join(" "));
        self.out.push('\n');
    }
}

fn step_target(step: &Step) -> String {
    match &step.act {
        Act::Move { from, to } => format!("{} -> {}", from.join(", "), to.join(", ")),
        Act::At(n) => format!("강조 {}", n.join(", ")),
        Act::Wait => "대기".into(),
    }
}

/// 편집 창에 보여 주는 스크립트. 좌표와 이미지 자료는 빠져 있다.
pub fn write_body(doc: &Document) -> String {
    let mut w = Writer { out: String::new() };
    if !doc.title.is_empty() {
        w.line("", vec!["제목".into(), quote(&doc.title)]);
    }
    if doc.dir == Dir::Down {
        w.line("", vec!["방향".into(), "아래".into()]);
    }
    w.gap();
    for n in &doc.nodes {
        if doc.is_implied_node(n) {
            continue;
        }
        w.comments(&n.comment, "");
        let mut p = vec!["노드".to_string(), n.id.clone()];
        if n.label != n.id {
            p.push(quote(&n.label));
        }
        if n.kind != Kind::Box {
            p.push(n.kind.name().into());
        }
        p.extend(n.color.map(Rgb::script));
        p.extend(n.icon.iter().map(|i| format!("아이콘 {}", quote(i))));
        p.extend(n.image.iter().map(|i| format!("이미지 {}", quote(i))));
        p.extend(n.link.iter().map(|i| format!("링크 {}", quote(i))));
        w.line("", p);
    }
    w.gap();
    for (i, e) in doc.edges.iter().enumerate() {
        if doc.is_implied_edge(i) {
            continue;
        }
        w.comments(&e.comment, "");
        let mut p = vec![format!("연결 {} {} {}", e.from, if e.both { "<->" } else { "->" }, e.to)];
        if !e.label.is_empty() {
            p.push(quote(&e.label));
        }
        if e.dashed {
            p.push("점선".into());
        }
        p.extend(e.color.map(Rgb::script));
        w.line("", p);
    }
    w.gap();
    for g in &doc.groups {
        w.comments(&g.comment, "");
        // 색 이름과 같은 노드는 따옴표로 감싸 색으로 읽히지 않게 한다.
        let members: Vec<String> =
            g.members.iter().map(|m| if Rgb::parse(m).is_some() { quote(m) } else { m.clone() }).collect();
        let mut p = vec!["그룹".into(), quote(&g.label), members.join(", ")];
        p.extend(g.color.map(Rgb::script));
        w.line("", p);
    }
    for (i, proc) in doc.procs.iter().enumerate() {
        w.gap();
        w.comments(&proc.comment, "");
        let mut p = vec!["절차".into(), quote(&proc.name)];
        if proc.color != Rgb::auto(i) {
            p.push(proc.color.script());
        }
        p.extend(proc.icon.iter().map(|i| format!("아이콘 {}", quote(i))));
        match proc.start {
            Start::Time(t) if t > 0.0 => p.push(format!("시작 {}초", num(t))),
            Start::After(id) => p.extend(doc.proc(id).map(|a| format!("이후 {}", quote(&a.name)))),
            _ => {}
        }
        w.line("", p);
        for s in &proc.steps {
            w.comments(&s.comment, "  ");
            let mut p = vec![step_target(s)];
            if !s.caption.is_empty() {
                p.push(quote(&s.caption));
            }
            p.extend(s.dur.map(|d| format!("{}초", num(d))));
            p.extend(s.icon.iter().map(|i| format!("아이콘 {}", quote(i))));
            p.extend(s.mark.iter().map(|i| format!("표시 {}", quote(i))));
            w.line("  ", p);
        }
    }
    if !doc.tail.is_empty() {
        w.gap();
        w.comments(&doc.tail, "");
    }
    w.out
}

/// 저장 파일 전체: 스크립트 + 좌표 + 이미지.
pub fn write(doc: &Document) -> String {
    let mut w = Writer { out: write_body(doc) };
    w.gap();
    for n in &doc.nodes {
        if let Some(c) = n.pos {
            let mut p = vec!["위치".into(), n.id.clone(), format!("{},{}", num(c.x), num(c.y))];
            p.extend(n.size.map(|s| format!("{},{}", num(s.x), num(s.y))));
            w.line("", p);
        }
    }
    w.gap();
    for (k, v) in &doc.assets {
        w.line("", vec!["자료".into(), quote(k), quote(v)]);
    }
    w.out.truncate(w.out.trim_end().len());
    w.out.push('\n');
    w.out
}

// ───────────────────────── 편집 도우미 ─────────────────────────

/// 한 줄을 색칠할 조각으로 나눈다: (바이트 범위, 종류).
/// 종류는 `k` 키워드, `s` 글, `a` 화살표, `m` 꾸밈말, `c` 주석.
pub fn highlight(line: &str) -> Vec<(Range<usize>, char)> {
    let lx = lex(line);
    let lead = statement(&lx.toks).is_some();
    let mods: Vec<&str> =
        [ICON, MARK, IMAGE, LINK, DASHED, BOTH, START, AFTER].into_iter().flatten().collect();
    let mut out: Vec<(Range<usize>, char)> = lx
        .toks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let class = match &t.tok {
                Tok::Word(_) if i == 0 && lead => 'k',
                Tok::Word(w)
                    if i > 0
                        && (mods.contains(&w.as_str())
                            || duration(w, false).is_some()
                            || Rgb::parse(w).is_some()
                            || Kind::parse(w).is_some()) =>
                {
                    'm'
                }
                Tok::Str(_) => 's',
                Tok::Arrow | Tok::Both => 'a',
                _ => return None,
            };
            Some((t.span.clone(), class))
        })
        .collect();
    if let Some((at, _)) = lx.comment {
        out.push((at..line.len(), 'c'));
    }
    out
}

/// 다른 AI에게 절차를 산다 스크립트로 써 달라고 부탁할 때 쓰는 안내문.
pub const AI_PROMPT: &str = include_str!("ai_prompt.txt");

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> Document {
        let (d, diags) = parse(text);
        assert!(diags.is_empty(), "{diags:?}");
        d
    }

    #[test]
    fn smallest_script_builds_everything() {
        let d = clean("절차 주문\n  손님 -> 계산대 \"주문\"\n  계산대 -> 주방, 음료대 \"전달\" 2초\n  강조 주방 표시 ✅");
        assert_eq!(d.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["손님", "계산대", "주방", "음료대"]);
        assert_eq!(d.edges.len(), 3);
        let s = &d.procs[0].steps;
        assert_eq!(s.len(), 3);
        assert_eq!(s[1].dur, Some(2.0));
        assert_eq!(s[1].legs(), [("계산대", "주방"), ("계산대", "음료대")]);
        assert_eq!(s[2].mark.as_deref(), Some("✅"));
    }

    #[test]
    fn english_and_sloppy_input() {
        let d = clean(
            "```\ntitle Login flow\nnode user \"사용자\" circle blue icon \"👤\"\nproc \"Login\" orange\n1. user -> server: sends password\n- server=>db query it\n-> user <-> server\n```",
        );
        assert_eq!(d.title, "Login flow");
        let p = &d.procs[0];
        assert_eq!(p.color, Rgb::parse("orange").unwrap());
        assert_eq!(p.steps[0].caption, "sends password");
        assert_eq!(p.steps[1].caption, "query it");
        assert_eq!(p.steps[2].legs(), [("db", "user")]);
        assert_eq!(p.steps.len(), 5);
        assert_eq!(d.node("user").unwrap().label, "사용자");
    }

    #[test]
    fn labels_resolve_even_when_defined_later() {
        let d = clean("절차 a\n  \"결제 창\" -> 서버\n노드 pay \"결제 창\\n카드 번호 입력\"");
        assert_eq!(d.nodes.len(), 2);
        assert_eq!(d.procs[0].steps[0].legs(), [("pay", "서버")]);
    }

    #[test]
    fn bad_lines_survive_as_comments() {
        let (d, diags) = parse("강조 서버\n절차 a\n  a -> b");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, 1);
        assert!(write(&d).contains("// ✗ 강조 서버"));
    }

    #[test]
    fn after_and_cycles() {
        let d = clean("절차 a\n a->b\n절차 b 이후 a\n b->c");
        assert_eq!(d.procs[1].start, Start::After(d.procs[0].id));
        let (d, diags) = parse("절차 a 이후 b\n a->b\n절차 b 이후 a\n b->c");
        assert_eq!(diags.len(), 1);
        assert!(d.procs.iter().filter(|p| matches!(p.start, Start::After(_))).count() == 1);
    }

    #[test]
    fn append_continues_from_last_place() {
        let mut d = clean("절차 a\n  x -> y");
        let id = d.procs[0].id;
        assert_eq!(append_steps(&mut d, id, "-> z -> w \"끝\""), Ok(2));
        assert_eq!(d.procs[0].steps[1].legs(), [("y", "z")]);
        assert!(append_steps(&mut d, id, "x ->").is_err());
        assert_eq!(d.procs[0].steps.len(), 3);
    }

    #[test]
    fn carry_over_keeps_place_while_renaming() {
        let mut old = clean("절차 a\n x -> y");
        old.nodes[0].pos = Some(pt(10.0, 20.0));
        let mut new = clean("절차 a\n xx -> y");
        carry_over(&mut new, &old);
        assert_eq!(new.node("xx").unwrap().pos, Some(pt(10.0, 20.0)));
    }

    /// 작은 난수로 아무 문서나 만들어, 저장했다 읽어도 똑같은지 본다.
    #[test]
    fn write_then_parse_is_identity() {
        let mut seed = 7u32;
        let mut rnd = move |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % n
        };
        for _ in 0..400 {
            let mut d = Document { title: ["", "제목 \"안\" \\ 따옴표", "A"][rnd(3) as usize].into(), ..Default::default() };
            if rnd(3) == 0 {
                d.dir = Dir::Down;
            }
            let labels = ["손님", "대기", "파랑", "결제 창\n둘째 줄", "a-b", "", "#주석", "노드", "x"];
            for _ in 0..1 + rnd(6) {
                let kind = Kind::ALL[if rnd(2) == 0 { 0 } else { rnd(7) as usize }].0;
                let pos = (rnd(3) == 0).then(|| pt(rnd(900) as f32 - 300.0, rnd(500) as f32));
                let id = d.add_node(labels[rnd(9) as usize], kind, pos);
                let n = d.node_mut(&id).unwrap();
                if rnd(4) == 0 {
                    n.color = Some(Rgb(1, 2, 3));
                    n.icon = Some("📦".into());
                    n.comment = vec!["메모".into()];
                }
                if pos.is_some() && rnd(2) == 0 {
                    n.size = Some(pt(120.0, 80.0));
                }
            }
            let ids: Vec<String> = d.nodes.iter().map(|n| n.id.clone()).collect();
            let pick = |r: u32| ids[r as usize % ids.len()].clone();
            for _ in 0..rnd(5) {
                d.edges.push(Edge {
                    from: pick(rnd(99)),
                    to: pick(rnd(99)),
                    label: ["", "예", "양방향"][rnd(3) as usize].into(),
                    dashed: rnd(4) == 0,
                    both: rnd(4) == 0,
                    color: (rnd(4) == 0).then(|| Rgb::auto(3)),
                    comment: vec![],
                });
            }
            if rnd(3) == 0 {
                d.groups.push(Group { label: "그룹 하나".into(), members: ids[..1 + rnd(ids.len() as u32) as usize].to_vec(), color: (rnd(2) == 0).then(|| Rgb::auto(0)), comment: vec![] });
            }
            for _ in 0..rnd(4) {
                let id = d.add_proc(["주문", "환불 \"특별\"", "파랑"][rnd(3) as usize]);
                if id > 1 && rnd(2) == 0 {
                    d.proc_mut(id).unwrap().start = Start::After(id - 1);
                } else if rnd(3) == 0 {
                    d.proc_mut(id).unwrap().start = Start::Time(1.5);
                }
                for _ in 0..rnd(5) {
                    let act = match rnd(4) {
                        0 => Act::At(vec![pick(rnd(99))]),
                        1 => Act::Wait,
                        _ => {
                            let mut to = vec![pick(rnd(99)), pick(rnd(99))];
                            to.dedup();
                            Act::Move { from: vec![pick(rnd(99))], to }
                        }
                    };
                    let mut s = Step::new(act);
                    s.caption = ["", "설명: 2초 뒤 -> 이동", "“둥근” 따옴표"][rnd(3) as usize].into();
                    s.dur = (rnd(3) == 0).then_some(2.5);
                    s.mark = (rnd(4) == 0).then(|| "✅".into());
                    s.comment = if rnd(5) == 0 { vec!["이유".into()] } else { vec![] };
                    d.proc_mut(id).unwrap().steps.push(s);
                }
            }
            d.normalize();
            let text = write(&d);
            let (back, diags) = parse(&text);
            assert!(diags.is_empty(), "{diags:?}\n{text}");
            assert_eq!(back, d, "\n{text}");
            assert_eq!(write(&back), text);
        }
    }

    #[test]
    fn highlight_marks_tokens() {
        let line = "강조 서버 \"확인\" 2초 // 메모";
        let kinds: String = highlight(line).iter().map(|h| h.1).collect();
        assert_eq!(kinds, "ksmc");
    }
}
