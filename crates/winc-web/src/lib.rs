//! Winc 浏览器端 WASM 入口。
//!
//! 浏览器侧的 DOM 事件拦截（右键菜单、浏览器快捷键）、系统剪贴板写入、panic 日志均直接在此
//! 完成；需要异步浏览器权限的目录/文件选择与磁盘句柄回写通过 [`set_fs_callbacks`] 委托给
//! `@winc/web` npm 库。

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
use js_sys::{Function, Uint8Array};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
thread_local! {
    static ON_PICK: RefCell<Option<Function>> = const { RefCell::new(None) };
    static ON_SAVE: RefCell<Option<Function>> = const { RefCell::new(None) };
}

/// 注册浏览器文件系统桥接回调：文件/目录选择与保存写回。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_fs_callbacks(on_pick: Function, on_save: Function) {
    ON_PICK.with(|slot| *slot.borrow_mut() = Some(on_pick));
    ON_SAVE.with(|slot| *slot.borrow_mut() = Some(on_save));

    winc_app::web_bridge::set_picker(|id, mode| {
        ON_PICK.with(|slot| {
            if let Some(cb) = slot.borrow().as_ref() {
                let _ = cb.call2(
                    &JsValue::NULL,
                    &JsValue::from_f64(id as f64),
                    &JsValue::from_str(mode),
                );
            }
        });
    });

    winc_backend::memfs::set_on_save(|path, bytes| {
        ON_SAVE.with(|slot| {
            if let Some(cb) = slot.borrow().as_ref() {
                let arr = Uint8Array::from(bytes);
                let _ = cb.call2(&JsValue::NULL, &JsValue::from_str(path), &arr.into());
            }
        });
    });
}

/// 清空并重建浏览器内存虚拟文件系统中的挂载目录（如 `/web/my-project`）。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn memfs_reset_root(root: &str) {
    winc_backend::memfs::reset_root(root);
}

/// 在浏览器内存虚拟文件系统中创建目录。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn memfs_mkdir(path: &str) {
    winc_backend::memfs::mkdir_p(path);
}

/// 向浏览器内存虚拟文件系统写入文件。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn memfs_put_file(path: &str, bytes: Vec<u8>) {
    winc_backend::memfs::put_file(path, bytes);
}

/// 通知 Winc 文件/目录选择已完成，`path` 为挂载后的虚拟路径（取消时传 `undefined`/`null`）。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn complete_pick(id: f64, path: Option<String>) {
    winc_app::web_bridge::complete_pick(id as u64, path);
}

/// 安装浏览器剪贴板写入钩子与 DOM 交互保护（禁用默认右键菜单、拦截与编辑器冲突的浏览器快捷键）。
#[cfg(target_arch = "wasm32")]
fn install_browser_integrations() {
    winc_app::web_bridge::set_copy_hook(|text| {
        if let Some(window) = web_sys::window() {
            let clipboard = window.navigator().clipboard();
            let _ = clipboard.write_text(text);
        }
    });

    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };

    if let Some(canvas) = document.get_element_by_id("winc-canvas") {
        let on_contextmenu = Closure::<dyn FnMut(web_sys::Event)>::new(|e: web_sys::Event| {
            e.prevent_default();
        });
        let _ = canvas.add_event_listener_with_callback(
            "contextmenu",
            on_contextmenu.as_ref().unchecked_ref(),
        );
        on_contextmenu.forget();

        if let Ok(html) = canvas.dyn_into::<web_sys::HtmlElement>() {
            let _ = html.focus();
        }
    }

    let on_keydown =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|e: web_sys::KeyboardEvent| {
            let key = e.key();
            if (e.ctrl_key() || e.meta_key())
                && matches!(
                    key.to_ascii_lowercase().as_str(),
                    "s" | "f" | "o" | "p" | "g" | "h" | "b" | "k" | "/"
                )
            {
                e.prevent_default();
            } else if key == "Tab"
                && web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.active_element())
                    .is_some_and(|el| el.id() == "winc-canvas")
            {
                e.prevent_default();
            }
        });
    let _ = window.add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
    on_keydown.forget();
}

/// 启动 Winc Web 实例并挂载到页面 `<canvas id="winc-canvas">`。
///
/// 由 `@winc/web` 传入已 `fetch` 的 UI 字体、等宽字体、可选 CJK 回退字体字节（`.ttf`/`.otf`），
/// 以及可选的初始目录路径。
///
/// # Errors
///
/// 字体加载或 `winit` 事件循环初始化失败时返回 JS 错误字符串。
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn start_winc(
    ui_font: Vec<u8>,
    mono_font: Vec<u8>,
    cjk_font: Option<Vec<u8>>,
    initial_folder: Option<String>,
) -> Result<(), JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("winc-web panic: {info}")));
    }));

    install_browser_integrations();

    let ui: &'static [u8] = Box::leak(ui_font.into_boxed_slice());
    let mono: &'static [u8] = Box::leak(mono_font.into_boxed_slice());
    let mut ui_fonts = vec![ui];
    let mut mono_fonts = vec![mono];
    if let Some(cjk) = cjk_font
        && !cjk.is_empty()
    {
        let cjk: &'static [u8] = Box::leak(cjk.into_boxed_slice());
        ui_fonts.push(cjk);
        mono_fonts.push(cjk);
    }

    winc_app::run_web(ui_fonts, mono_fonts, initial_folder.as_deref())
        .map_err(|err| JsValue::from_str(&err))
}
