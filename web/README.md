# Winc Web Host

最小化的静态宿主服务与入口页，业务与浏览器桥接逻辑均封装在 `packages/winc-web`（`@winc/web`）与 `crates/winc-web`。

## 启动

```bash
cd web
npm run build:wasm          # 或 npm run build:wasm:release
npm run dev
```

浏览器打开 `http://127.0.0.1:8080`。
