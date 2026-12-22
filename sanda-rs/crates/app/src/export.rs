//! 내보내기: 재생되는 HTML, 움직이는 SVG, GIF, PNG, 산다 파일.

use crate::js;
use crate::state::*;
use crate::ui::*;
use leptos::prelude::*;
use sanda_core::page::Page;
use sanda_core::svg::{Poster, Shot, DARK, LIGHT};
use sanda_core::*;
use std::collections::HashMap;
use wasm_bindgen::JsValue;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Html,
    Gif,
    Svg,
    Png,
    File,
}

const KINDS: [(Kind, &str, &str); 5] = [
    (Kind::Html, "재생되는 웹페이지", "파일 하나로 어디서나 열려요. 단계별로 넘기며 발표할 수 있어요"),
    (Kind::Gif, "GIF", "메신저, 문서, 슬라이드에 넣기 좋아요"),
    (Kind::Svg, "움직이는 SVG", "크게 키워도 선명해요. 웹과 README에 넣기 좋아요"),
    (Kind::Png, "PNG 그림", "단계 번호가 적힌 정지 그림. 인쇄물에 좋아요"),
    (Kind::File, "산다 파일", "다시 열어 고칠 수 있는 원본이에요"),
];

pub fn file_name(title: &str, ext: &str) -> String {
    let safe: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}.{ext}", if safe.is_empty() { "산다" } else { &safe })
}

/// 지금 돌고 있는 앱 자신에 문서를 담아 새 HTML을 만든다.
fn standalone(doc: &Document) -> String {
    let title = if doc.title.is_empty() { "산다" } else { &doc.title };
    Page {
        title,
        style: &js::element_text("sanda-style"),
        doc: Some(&script::write(doc)),
        wasm: &js::element_text("sanda-wasm"),
        glue: &js::element_text("sanda-glue"),
        boot: &js::element_text("sanda-boot"),
    }
    .html()
}

fn svg_url(svg: &str) -> Result<String, JsValue> {
    web_sys::Url::create_object_url_with_blob(&js::blob(svg.as_bytes(), "image/svg+xml")?)
}

async fn paint(ctx: &web_sys::CanvasRenderingContext2d, svg: &str, w: f64, h: f64) -> Result<(), JsValue> {
    let url = svg_url(svg)?;
    let img = js::load_image(&url).await;
    let _ = web_sys::Url::revoke_object_url(&url);
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img?, 0.0, 0.0, w, h)
}

async fn png(p: &Poster<'_>) -> Result<web_sys::Blob, JsValue> {
    // 아주 큰 그림은 브라우저의 캔버스 한계를 넘지 않게 줄인다.
    let k = (9000.0 / p.w.max(p.h)).min(2.0);
    let (w, h) = ((p.w * k).round(), (p.h * k).round());
    let (c, ctx) = js::canvas(w as u32, h as u32)?;
    paint(&ctx, &p.still(None), w as f64, h as f64).await?;
    let data = c.to_data_url_with_type("image/png")?;
    let b64 = data.split_once(',').map_or("", |d| d.1);
    let bin = js::window().atob(b64)?;
    js::blob(&bin.chars().map(|c| c as u8).collect::<Vec<_>>(), "image/png")
}

/// 색을 가장 가까운 팔레트 번호로 바꾼다. 같은 색은 한 번만 찾는다.
struct Colors {
    table: Vec<u8>,
    seen: HashMap<u32, u8>,
}

impl Colors {
    fn new(sample: &[u8]) -> Colors {
        let table = gif::Encoder::<Vec<u8>>::palette_of(sample);
        Colors { table, seen: HashMap::new() }
    }
    fn find(&mut self, r: u8, g: u8, b: u8) -> u8 {
        let key = (r as u32) << 16 | (g as u32) << 8 | b as u32;
        let table = &self.table;
        *self.seen.entry(key).or_insert_with(|| {
            let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
            let near = table.chunks(3).enumerate().min_by_key(|(_, c)| d(c[0], r) + d(c[1], g) + d(c[2], b));
            near.map_or(0, |n| n.0 as u8)
        })
    }
}

trait PaletteOf {
    fn palette_of(rgba: &[u8]) -> Vec<u8>;
}

impl PaletteOf for gif::Encoder<Vec<u8>> {
    /// 여러 장면에서 뽑은 점들로 색 255개를 고른다. 마지막 하나는 "바뀌지 않음"을 뜻하는 투명색이다.
    fn palette_of(rgba: &[u8]) -> Vec<u8> {
        let side = (rgba.len() / 4).min(65_000) as u16;
        let mut data = rgba[..side as usize * 4].to_vec();
        let f = gif::Frame::from_rgba_speed(side, 1, &mut data, 4);
        let mut p = f.palette.unwrap_or_default();
        p.truncate(255 * 3);
        p.resize(255 * 3, 0);
        p
    }
}

async fn gif(p: &Poster<'_>, total: f32, progress: RwSignal<f32>, stop: RwSignal<bool>) -> Result<web_sys::Blob, JsValue> {
    const FPS: f32 = 12.5;
    let k = (1000.0 / p.w).min(1.4);
    let (w, h) = ((p.w * k).round() as u32, (p.h * k).round() as u32);
    let (_, ctx) = js::canvas(w, h)?;
    let count = (total * FPS).ceil() as usize;
    let time = |i: usize| (i as f32 / FPS).min(total);
    let err = |e: gif::EncodingError| JsValue::from_str(&e.to_string());

    // 색이 많은 순간을 골고루 섞어 팔레트를 만든다.
    let mut sample: Vec<u8> = vec![];
    for i in 0..8 {
        paint(&ctx, &p.still(Some(total * (i as f32 + 0.6) / 8.0)), w as f64, h as f64).await?;
        let d = ctx.get_image_data(0.0, 0.0, w as f64, h as f64)?.data();
        let bg = &d[..4].to_vec();
        // 배경은 한 번이면 충분하므로 다른 색에서 많이 뽑는다.
        let dots: Vec<&[u8]> = d.chunks(4).filter(|c| c != bg).collect();
        sample.extend_from_slice(bg);
        let skip = (dots.len() / 8000).max(1);
        dots.iter().step_by(skip).take(8000).for_each(|c| sample.extend_from_slice(c));
    }
    let mut colors = Colors::new(&sample);
    let mut out = vec![];
    {
        let mut enc = gif::Encoder::new(&mut out, w as u16, h as u16, &colors.table).map_err(err)?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(err)?;
        let mut prev: Vec<u8> = vec![];
        let mut hold: Option<gif::Frame<'static>> = None;
        for i in 0..=count {
            if stop.get_untracked() {
                return Err("멈춤".into());
            }
            paint(&ctx, &p.still(Some(time(i))), w as f64, h as f64).await?;
            let now = ctx.get_image_data(0.0, 0.0, w as f64, h as f64)?.data().0;
            // 바뀐 네모만 담아 크기를 줄인다.
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
            for (n, (a, b)) in now.chunks(4).zip(prev.chunks(4).chain(std::iter::repeat(&[][..]))).enumerate() {
                if a != b {
                    let (x, y) = (n as u32 % w, n as u32 / w);
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
            if x1 == 0 {
                if let Some(f) = &mut hold {
                    f.delay += (100.0 / FPS) as u16;
                }
            } else {
                let mut dots = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let n = (y * w + x) as usize * 4;
                        let same = prev.get(n..n + 4).is_some_and(|p| p == &now[n..n + 4]);
                        dots.push(if same { 255 } else { colors.find(now[n], now[n + 1], now[n + 2]) });
                    }
                }
                let frame = gif::Frame {
                    delay: (100.0 / FPS) as u16,
                    left: x0 as u16,
                    top: y0 as u16,
                    width: (x1 - x0) as u16,
                    height: (y1 - y0) as u16,
                    transparent: Some(255),
                    dispose: gif::DisposalMethod::Keep,
                    buffer: dots.into(),
                    ..Default::default()
                };
                if let Some(f) = hold.replace(frame) {
                    enc.write_frame(&f).map_err(err)?;
                }
                prev = now;
            }
            progress.set(i as f32 / count.max(1) as f32);
            if i % 3 == 0 {
                js::pause(0).await;
            }
        }
        if let Some(mut f) = hold {
            f.delay += 160;
            enc.write_frame(&f).map_err(err)?;
        }
    }
    js::blob(&out, "image/gif")
}

#[component]
pub fn ExportDialog(ed: Ed, open: RwSignal<bool>) -> impl IntoView {
    let kind = RwSignal::new(Kind::Html);
    let scope = RwSignal::new(Scope::All);
    let dark = RwSignal::new(false);
    let title = RwSignal::new(true);
    let captions = RwSignal::new(true);
    let working = RwSignal::new(false);
    let progress = RwSignal::new(0.0f32);
    let stop = RwSignal::new(false);
    let picture = move || matches!(kind.get(), Kind::Gif | Kind::Svg | Kind::Png);
    let still = move || kind.get() == Kind::Png;

    let shot = move |d: &Document, s: Scope| {
        let numbers = still().then(|| match s {
            Scope::Only(id) => Some(id),
            Scope::All if d.procs.len() == 1 => d.procs.first().map(|p| p.id),
            _ => None,
        });
        Shot { look: if dark.get() { DARK } else { LIGHT }, scope: s, title: title.get(), captions: captions.get() && !still(), numbers: numbers.flatten() }
    };
    let preview = move || {
        if !open.get() || !picture() {
            return None;
        }
        let s = scope.get();
        ed.doc.with(|d| {
            let scene = ed.scene.get();
            let plan = Plan::build(d, &scene, s);
            let shot = shot(d, s);
            let p = Poster::new(d, &scene, &plan, &shot);
            Some(if still() { p.still(None) } else { p.animated() })
        })
    };
    let save = move |_| {
        if working.get_untracked() {
            return stop.set(true);
        }
        working.set(true);
        progress.set(0.0);
        stop.set(false);
        let doc = ed.doc.get_untracked();
        let (k, s) = (kind.get_untracked(), scope.get_untracked());
        let shot = untrack(|| shot(&doc, s));
        leptos::task::spawn_local(async move {
            js::pause(20).await;
            let scene = Scene::build(&doc);
            let plan = Plan::build(&doc, &scene, s);
            let p = Poster::new(&doc, &scene, &plan, &shot);
            let (data, ext) = match k {
                Kind::Html => (js::blob(standalone(&doc).as_bytes(), "text/html"), "html"),
                Kind::File => (js::blob(script::write(&doc).as_bytes(), "text/plain"), "sanda"),
                Kind::Svg => (js::blob(p.animated().as_bytes(), "image/svg+xml"), "svg"),
                Kind::Png => (png(&p).await, "png"),
                Kind::Gif if plan.total <= 0.0 => {
                    working.set(false);
                    return ed.ui.say("움직일 단계가 없어요. 절차에 단계를 넣거나 PNG로 내보내 주세요");
                }
                Kind::Gif => (gif(&p, plan.total, progress, stop).await, "gif"),
            };
            let done = match data {
                Ok(b) => js::download(b, &file_name(&doc.title, ext)).await,
                Err(e) => Err(e),
            };
            working.set(false);
            if stop.get_untracked() {
                return;
            }
            match done {
                Ok(()) => {
                    ed.ui.say("내보냈어요");
                    open.set(false);
                }
                Err(e) => {
                    leptos::logging::error!("{e:?}");
                    ed.ui.say("내보내지 못했어요. 다른 형식으로 해 보거나 브라우저를 바꿔 주세요");
                }
            }
        });
    };
    let check = |s: RwSignal<bool>, label: &'static str| view! {
        <label class="check"><input type="checkbox" prop:checked=move || s.get() on:change=move |e| s.set(event_target_checked(&e)) />{label}</label>
    };
    view! {
        <Dialog open title="내보내기" class="export">
            <div class="columns">
                <div class="kinds" role="radiogroup" aria-label="형식">
                    {KINDS.map(|(k, name, about)| view! {
                        <button role="radio" aria-checked=move || (kind.get() == k).to_string() class:on=move || kind.get() == k on:click=move |_| kind.set(k)><b>{name}</b><small>{about}</small></button>
                    }).collect_view()}
                </div>
                <div class="look">
                    <div class="preview">
                        {move || match preview() {
                            Some(s) => view! { <div class="paper" inner_html=s></div> }.into_any(),
                            None if kind.get() == Kind::Html => view! { <p>"받는 사람은 설치도 로그인도 필요 없어요."<br/>"파일을 열고 Space로 재생, ← →로 한 단계씩 넘겨요."</p> }.into_any(),
                            None => view! { <p>"메모장으로도 열리는 글 파일이에요."<br/>"산다 화면에 끌어다 놓으면 다시 열려요."</p> }.into_any(),
                        }}
                    </div>
                    <Show when=picture>
                        <div class="row wrap">
                            <select aria-label="내보낼 절차" on:change=move |e| scope.set(event_target_value(&e).parse().map_or(Scope::All, Scope::Only))>
                                <option value="">"모든 절차"</option>
                                {move || ed.doc.with(|d| d.procs.iter().map(|p| view! { <option value=p.id.to_string()>{format!("‘{}’만", p.name)}</option> }).collect_view())}
                            </select>
                            {check(title, "제목")}
                            <Show when=move || !still()>{check(captions, "설명")}</Show>
                            {check(dark, "어두운 배경")}
                        </div>
                    </Show>
                    <div class="row end">
                        <Show when=move || working.get() && kind.get() == Kind::Gif><progress max="1" prop:value=move || progress.get()></progress></Show>
                        <button class="b primary" on:click=save>{move || match (working.get(), kind.get()) {
                            (true, Kind::Gif) => format!("멈추기 ({}%)", (progress.get() * 100.0) as i32),
                            (true, _) => "만드는 중…".into(),
                            _ => "내려받기".to_string(),
                        }}</button>
                    </div>
                </div>
            </div>
        </Dialog>
    }
}
