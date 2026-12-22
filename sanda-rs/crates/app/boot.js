// claude.ai 안에서 미리 볼 때는 페이지가 직접 내려받기를 시작할 수 없어 그쪽 기능을 쓴다.
globalThis.sandaHostSave = async (blob, name) => {
  if (!globalThis.claude?.use) return false;
  const late = new Promise((done) => setTimeout(done, 4000, null));
  const host = await Promise.race([globalThis.claude.use("downloads"), late]);
  if (!host) return false;
  await host.save({ filename: name, data: blob });
  return true;
};

// 화면을 켠다. 나머지는 모두 Rust(wasm)로 되어 있다.
(async () => {
  const note = document.getElementById("sanda-loading");
  try {
    const packed = Uint8Array.from(atob(document.getElementById("sanda-wasm").textContent), (c) => c.charCodeAt(0));
    const stream = new Blob([packed]).stream().pipeThrough(new DecompressionStream("gzip"));
    await wasm_bindgen({ module_or_path: await new Response(stream).arrayBuffer() });
    note.remove();
  } catch (e) {
    console.error(e);
    note.textContent = "화면을 열지 못했습니다. 최신 Chrome, Edge, Safari, Firefox에서 열어 주세요. (" + e + ")";
  }
})();
