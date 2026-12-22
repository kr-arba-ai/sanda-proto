//! 혼자서 열리는 HTML 파일 하나를 조립한다.
//!
//! 앱을 묶을 때(`cargo bundle`)와, 앱이 "HTML로 내보내기"로 자기 자신을 복제할 때 같은 함수를 쓴다.

pub struct Page<'a> {
    pub title: &'a str,
    pub style: &'a str,
    /// 함께 담을 문서 (`.sanda` 글). 없으면 편집기로 열린다.
    pub doc: Option<&'a str>,
    /// gzip 후 base64로 바꾼 wasm
    pub wasm: &'a str,
    pub glue: &'a str,
    pub boot: &'a str,
}

/// `<script>` 안에 넣어도 안전하도록 `<` 를 감춘다.
pub fn encode(s: &str) -> String {
    s.replace('%', "%25").replace('<', "%3C")
}

pub fn decode(s: &str) -> String {
    s.replace("%3C", "<").replace("%25", "%")
}

impl Page<'_> {
    pub fn html(&self) -> String {
        let title = crate::svg::esc(self.title);
        let doc = self.doc.map(encode).unwrap_or_default();
        let Page { style, wasm, glue, boot, .. } = self;
        format!(
            "<!DOCTYPE html>\n<html lang=\"ko\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{title}</title>\n<style id=\"sanda-style\">{style}</style>\n</head>\n<body>\n\
             <div id=\"sanda-loading\">여는 중…</div>\n\
             <script id=\"sanda-doc\" type=\"text/plain\">{doc}</script>\n\
             <script id=\"sanda-wasm\" type=\"text/plain\">{wasm}</script>\n\
             <script id=\"sanda-glue\">{glue}</script>\n\
             <script id=\"sanda-boot\">{boot}</script>\n</body>\n</html>\n"
        )
    }
}

/// 이미 묶인 앱 HTML에 문서를 넣는다 (명령줄 도구용).
pub fn embed(app: &str, title: &str, doc: &str) -> Option<String> {
    let slot = "<script id=\"sanda-doc\" type=\"text/plain\">";
    let at = app.find(slot)? + slot.len();
    let end = at + app[at..].find("</script>")?;
    let html = format!("{}{}{}", &app[..at], encode(doc), &app[end..]);
    let (a, b) = (html.find("<title>")? + 7, html.find("</title>")?);
    Some(format!("{}{}{}", &html[..a], crate::svg::esc(title), &html[b..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_survives_embedding() {
        let page = Page { title: "산다", style: "", doc: None, wasm: "AA", glue: "", boot: "" };
        let doc = "제목 \"100%3C </script><script>alert(1)\"\n절차 a\n  a -> b";
        let html = embed(&page.html(), "a<b", doc).unwrap();
        assert!(!html.contains("alert(1)</"));
        assert_eq!(html.matches("</script>").count(), 4);
        let at = html.find("sanda-doc").unwrap();
        let body = &html[at..];
        let body = &body[body.find('>').unwrap() + 1..body.find("</script>").unwrap()];
        assert_eq!(decode(body), doc);
        assert!(html.contains("<title>a&lt;b</title>"));
    }
}
