import init, { start_winc } from "./pkg/winc_web.js";

const SAMPLE_CODE = `// Winc running in the browser via WebAssembly + cpui-render (<canvas> 2D)
fn main() {
    let editor = "Winc";
    let target = "wasm32-unknown-unknown";
    println!("Hello from {editor} on {target}!");
}
`;

async function fetchBytes(url) {
  const res = await fetch(url);
  if (!res.ok) {
    throw new Error(`Failed to fetch ${url}: ${res.status} ${res.statusText}`);
  }
  return new Uint8Array(await res.arrayBuffer());
}

async function boot() {
  const statusEl = document.getElementById("status");
  try {
    const [, uiFont, monoFont] = await Promise.all([
      init(),
      fetchBytes("./fonts/LiberationSans-Regular.ttf"),
      fetchBytes("./fonts/LiberationMono-Regular.ttf"),
    ]);

    start_winc(uiFont, monoFont, SAMPLE_CODE);
    statusEl.classList.add("hidden");
    const canvas = document.getElementById("winc-canvas");
    if (canvas) {
      canvas.focus();
    }
  } catch (err) {
    console.error("Winc Web boot failed:", err);
    statusEl.classList.add("error");
    statusEl.textContent = `Winc Web boot failed:\n${err?.stack || err}`;
  }
}

boot();
