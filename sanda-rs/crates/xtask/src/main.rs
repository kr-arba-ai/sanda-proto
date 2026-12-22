//! `cargo bundle`: 화면을 wasm으로 빌드해 `dist/sanda.html` 하나로 묶는다.
//! `cargo bundle --dev` 는 크기를 줄이지 않고 빨리 묶는다 (고치면서 볼 때).
//! Node.js도, 따로 설치할 도구도 필요 없다 (wasm32-unknown-unknown 타깃만 있으면 된다).

use base64::Engine;
use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::process::Command;

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).ok_or("작업 폴더를 찾지 못했습니다")?;
    let (profile, folder) = if std::env::args().any(|a| a == "--dev") { ("dev", "debug") } else { ("web", "web") };
    let ok = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(["build", "-p", "sanda-app", "--profile", profile, "--target", "wasm32-unknown-unknown"])
        .status()?
        .success();
    if !ok {
        return Err("화면을 빌드하지 못했습니다. `rustup target add wasm32-unknown-unknown` 을 했는지 확인해 주세요".into());
    }
    let mut out = wasm_bindgen_cli_support::Bindgen::new()
        .input_path(root.join(format!("target/wasm32-unknown-unknown/{folder}/sanda-app.wasm")))
        .no_modules(true)?
        .typescript(false)
        .remove_producers_section(true)
        .remove_name_section(true)
        .generate_output()?;
    let wasm = out.wasm_mut().emit_wasm();
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
    gz.write_all(&wasm)?;
    let packed = base64::engine::general_purpose::STANDARD.encode(gz.finish()?);
    let glue = out.js();
    if glue.contains("</script") {
        return Err("연결 코드에 </script 가 들어 있어 HTML에 넣을 수 없습니다".into());
    }
    let app = root.join("crates/app");
    let page = sanda_core::page::Page {
        title: "산다",
        style: &std::fs::read_to_string(app.join("style.css"))?,
        doc: None,
        wasm: &packed,
        glue,
        boot: &std::fs::read_to_string(app.join("boot.js"))?,
    };
    let html = page.html();
    std::fs::create_dir_all(root.join("dist"))?;
    std::fs::write(root.join("dist/sanda.html"), &html)?;
    println!("dist/sanda.html  {} KB (wasm {} KB)", html.len() / 1024, wasm.len() / 1024);
    Ok(())
}
