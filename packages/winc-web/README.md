# @winc/web

Winc 浏览器端 WebAssembly 编辑器的 npm SDK：封装 WASM 初始化、字体加载与浏览器 File System Access API 虚拟文件系统桥接；DOM 交互保护（右键菜单/快捷键拦截）与剪贴板写入内置于 `crates/winc-web`。

## 构建 WASM 产物

```bash
cd packages/winc-web
npm run build:wasm          # dev 快速构建
npm run build:wasm:release  # release 压缩构建
```

## 使用示例

```js
import { mountWinc } from "@winc/web";

await mountWinc({
  fonts: {
    ui: "./fonts/LiberationSans-Regular.ttf",
    mono: "./fonts/LiberationMono-Regular.ttf",
  },
  // 可选：指定默认打开的服务端目录；不传时默认取 URL `?folder=` 或服务端 WINC_WORKSPACE
  // folder: "/path/on/server",
});
```
