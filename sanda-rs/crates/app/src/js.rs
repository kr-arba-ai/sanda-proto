//! 브라우저 기능을 감싼 얇은 층: 저장소, 파일, 내려받기.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, File, HtmlAnchorElement, HtmlCanvasElement, HtmlImageElement, HtmlInputElement};

pub fn window() -> web_sys::Window {
    web_sys::window().expect("브라우저에서만 돈다")
}

pub fn document() -> web_sys::Document {
    window().document().expect("브라우저에서만 돈다")
}

pub fn now() -> f64 {
    js_sys::Date::now()
}

/// 저장이 막힌 곳(일부 미리보기, 시크릿 창)에서도 앱은 돌아야 하므로 실패를 값으로 다룬다.
fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok()?
}
pub fn load(key: &str) -> Option<String> {
    storage()?.get_item(key).ok()?
}
pub fn save(key: &str, value: &str) -> bool {
    storage().is_some_and(|s| s.set_item(key, value).is_ok())
}
pub fn forget(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

pub fn element_text(id: &str) -> String {
    document().get_element_by_id(id).and_then(|e| e.text_content()).unwrap_or_default()
}

pub fn after(ms: i32, f: impl FnOnce() + 'static) {
    let cb = Closure::once_into_js(f);
    let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
}

pub async fn pause(ms: i32) {
    let p = js_sys::Promise::new(&mut |done, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
    });
    let _ = JsFuture::from(p).await;
}

pub fn blob(bytes: &[u8], mime: &str) -> Result<Blob, JsValue> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let opt = BlobPropertyBag::new();
    opt.set_type(mime);
    Blob::new_with_u8_array_sequence_and_options(&parts, &opt)
}

#[wasm_bindgen]
extern "C" {
    /// `boot.js` 에 있다.
    #[wasm_bindgen(catch, js_name = sandaHostSave)]
    async fn host_save(blob: &Blob, name: &str) -> Result<JsValue, JsValue>;
}

pub async fn download(data: Blob, name: &str) -> Result<(), JsValue> {
    if host_save(&data, name).await?.as_bool() == Some(true) {
        return Ok(());
    }
    let url = web_sys::Url::create_object_url_with_blob(&data)?;
    let a: HtmlAnchorElement = document().create_element("a")?.unchecked_into();
    a.set_href(&url);
    a.set_download(name);
    document().body().ok_or("body")?.append_child(&a)?;
    a.click();
    a.remove();
    after(60_000, move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    Ok(())
}

/// 파일 선택 창을 연다. 사용자가 누른 순간에 불러야 한다.
pub fn pick_file(accept: &str, done: impl Fn(File) + 'static) {
    let Ok(el) = document().create_element("input") else { return };
    let input: HtmlInputElement = el.unchecked_into();
    input.set_type("file");
    input.set_accept(accept);
    let me = input.clone();
    let cb = Closure::<dyn Fn()>::new(move || {
        if let Some(f) = me.files().and_then(|f| f.get(0)) {
            done(f);
        }
    });
    input.set_onchange(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
    input.click();
}

pub async fn read_text(f: &File) -> Option<String> {
    JsFuture::from(f.text()).await.ok()?.as_string()
}

pub async fn load_image(url: &str) -> Result<HtmlImageElement, JsValue> {
    let img = HtmlImageElement::new()?;
    img.set_src(url);
    JsFuture::from(img.decode()).await?;
    Ok(img)
}

pub fn canvas(w: u32, h: u32) -> Result<(HtmlCanvasElement, web_sys::CanvasRenderingContext2d), JsValue> {
    let c: HtmlCanvasElement = document().create_element("canvas")?.unchecked_into();
    c.set_width(w);
    c.set_height(h);
    let ctx = {
        // GIF를 만들 때 점을 자주 읽는다.
        let opt = js_sys::Object::new();
        js_sys::Reflect::set(&opt, &"willReadFrequently".into(), &true.into())?;
        c.get_context_with_context_options("2d", &opt)?
    }.ok_or("canvas")?.unchecked_into();
    Ok((c, ctx))
}

/// 그림 파일을 문서에 넣기 알맞은 크기의 data URI로 바꾼다. SVG도 여기서 그림이 되므로 안전하다.
pub async fn shrink_image(f: &Blob) -> Result<String, JsValue> {
    const MAX: f64 = 480.0;
    let url = web_sys::Url::create_object_url_with_blob(f)?;
    let img = load_image(&url).await;
    let _ = web_sys::Url::revoke_object_url(&url);
    let img = img?;
    let (w, h) = (img.natural_width().max(1) as f64, img.natural_height().max(1) as f64);
    let k = (MAX / w.max(h)).min(1.0);
    let (w, h) = ((w * k).max(1.0), (h * k).max(1.0));
    let (c, ctx) = canvas(w as u32, h as u32)?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img, 0.0, 0.0, w, h)?;
    c.to_data_url_with_type("image/webp")
}

/// 지금 글자를 입력 중인 칸이 있는가.
pub fn typing() -> bool {
    document().active_element().is_some_and(|e| {
        matches!(e.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
    })
}

pub fn blur() {
    if let Some(e) = document().active_element().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = e.blur();
    }
}

pub fn fullscreen() {
    let d = document();
    if d.fullscreen_element().is_some() {
        d.exit_fullscreen();
    } else if let Some(e) = d.document_element() {
        let _ = e.request_fullscreen();
    }
}
