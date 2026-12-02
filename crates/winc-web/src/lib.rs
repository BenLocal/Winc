//! Winc 浏览器端 WASM 入口。

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// 启动 Winc Web 实例并挂载到页面 `<canvas id="winc-canvas">`。
///
/// 由前端 JS 传入已 `fetch` 的 UI 字体与等宽字体字节（`.ttf`/`.otf`），以及可选的初始文档内容。
///
/// # Errors
///
/// 字体加载或 `winit` 事件循环初始化失败时返回 JS 错误字符串。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn start_winc(
    ui_font: Vec<u8>,
    mono_font: Vec<u8>,
    initial_text: Option<String>,
) -> Result<(), JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("winc-web panic: {info}")));
    }));

    let ui: &'static [u8] = Box::leak(ui_font.into_boxed_slice());
    let mono: &'static [u8] = Box::leak(mono_font.into_boxed_slice());

    winc_app::run_web(vec![ui], vec![mono], initial_text.as_deref())
        .map_err(|err| JsValue::from_str(&err))
}
