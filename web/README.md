# Winc Web

Winc 的浏览器端 WebAssembly 前端工程（`crates/winc-web` + `cpui-render` `<canvas>` 2D + `winit` `spawn_app`）。

## 构建与运行

```bash
cd web
npm run build:wasm
npm run dev
```

然后在浏览器打开 `http://localhost:8080`。

> Release 构建请运行 `npm run build:wasm:release`。
