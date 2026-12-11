//! libmpv 的最小动态接口，播放器和渲染上下文只在其专用线程使用。
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::path::Path;
use std::ptr;

use libloading::Library;
use winc_i18n::t;

type Handle = *mut c_void;

const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;
const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const END_FILE_ERROR: c_int = 4;
const UPDATE_FRAME: u64 = 1;

// 与 mpv/render.h 的 mpv_render_param_type 一致。
const API_TYPE: c_int = 1;
const SW_SIZE: c_int = 17;
const SW_FORMAT: c_int = 18;
const SW_STRIDE: c_int = 19;
const SW_POINTER: c_int = 20;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

impl Param {
    fn new(kind: c_int, data: *const c_void) -> Self {
        Self {
            kind,
            data: data.cast_mut(),
        }
    }
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

/// 只读 `mpv_event_end_file` 在各 ABI 版本中都存在的头部。
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

macro_rules! api {
    ($($field:ident: $ty:ty),+ $(,)?) => {
        struct Api {
            $($field: $ty,)+
            _library: Library,
        }

        impl Api {
            fn load() -> Result<Self, String> {
                let library = LIB_NAMES.iter().find_map(|name| open_library(name).ok())
                    .ok_or_else(|| t!("preview-video-mpv-missing").to_owned())?;
                Self::from_library(library).map_err(|error| error.to_string())
            }

            fn from_library(library: Library) -> Result<Self, libloading::Error> {
                // SAFETY: 这些符号和签名来自 libmpv 的 client.h 与 render.h。
                // 库由 Api 持有，至少活到最后一次调用结束。
                unsafe {
                    Ok(Self {
                        $($field: *library.get::<$ty>(
                            concat!("mpv_", stringify!($field), "\0").as_bytes()
                        )?,)+
                        _library: library,
                    })
                }
            }
        }
    }
}

api! {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, c_double) -> *const Event,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    render_context_create: unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int,
    render_context_update: unsafe extern "C" fn(Handle) -> u64,
    render_context_render: unsafe extern "C" fn(Handle, *mut Param) -> c_int,
    render_context_free: unsafe extern "C" fn(Handle),
}

#[cfg(target_os = "macos")]
const LIB_NAMES: &[&str] = &[
    "libmpv.2.dylib",
    "/opt/homebrew/lib/libmpv.2.dylib",
    "/usr/local/lib/libmpv.2.dylib",
];
#[cfg(windows)]
const LIB_NAMES: &[&str] = &["libmpv-2.dll", "mpv-2.dll"];
#[cfg(not(any(windows, target_os = "macos")))]
const LIB_NAMES: &[&str] = &["libmpv.so.2"];

#[cfg(not(windows))]
fn open_library(name: &str) -> Result<Library, libloading::Error> {
    // SAFETY: 只按固定库名或已知的系统安装路径加载媒体运行库。
    unsafe { Library::new(name) }
}

#[cfg(windows)]
fn open_library(name: &str) -> Result<Library, libloading::Error> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, Library as WindowsLibrary};
    // SAFETY: 固定库名，使用受限搜索目录，排除当前工作目录。
    unsafe {
        WindowsLibrary::load_with_flags(name, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).map(Library::from)
    }
}

/// 在同一个线程上创建、调用和销毁播放与渲染句柄。
pub(super) struct Player {
    api: Api,
    handle: Handle,
    render: Handle,
}

impl Player {
    #[allow(
        clippy::disallowed_methods,
        reason = "调用者已把远端路径映射为本机文件，libmpv 只打开本机路径"
    )]
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(t!("preview-video-file-missing").to_owned());
        }
        let path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        let api = Api::load()?;
        // SAFETY: create 无参数，返回由 Player 管理的句柄或空指针。
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err(t!("preview-video-mpv-init").to_owned());
        }

        let mut player = Self {
            api,
            handle,
            render: ptr::null_mut(),
        };
        for (key, value) in [
            (c"config", c"no"),
            (c"terminal", c"no"),
            (c"load-scripts", c"no"),
            (c"ytdl", c"no"),
            (c"autoload-files", c"no"),
            (c"keep-open", c"yes"),
            (c"vo", c"libmpv"),
        ] {
            // SAFETY: 句柄已创建但尚未初始化，两个 C 字符串在调用期间有效。
            player.check(unsafe {
                (player.api.set_option_string)(handle, key.as_ptr(), value.as_ptr())
            })?;
        }

        // SAFETY: 句柄由 create 返回，尚未初始化。
        player.check(unsafe { (player.api.initialize)(handle) })?;
        let mut params = [
            Param::new(API_TYPE, c"sw".as_ptr().cast()),
            Param::new(0, ptr::null()),
        ];
        // SAFETY: 参数以零项终止，输出指针有效，已初始化的句柄还没有渲染上下文。
        let result = unsafe {
            (player.api.render_context_create)(&mut player.render, handle, params.as_mut_ptr())
        };
        player.check(result)?;
        player.command([c"loadfile", &path, c"replace"])?;
        Ok(player)
    }

    pub(super) fn toggle(&self) -> Result<(), String> {
        self.command([c"cycle", c"pause"])
    }

    pub(super) fn seek(&self, fraction: f64) -> Result<(), String> {
        let percent = CString::new(format!("{:.6}", fraction * 100.0)).expect("ASCII number");
        self.command([c"seek", &percent, c"absolute-percent+exact"])
    }

    fn command<const N: usize>(&self, words: [&CStr; N]) -> Result<(), String> {
        let mut args: Vec<_> = words.iter().map(|word| word.as_ptr()).collect();
        args.push(ptr::null());
        // SAFETY: 字符串、参数数组和句柄在调用期间有效，数组以空指针终止。
        self.check(unsafe { (self.api.command)(self.handle, args.as_ptr()) })
    }

    pub(super) fn poll_error(&self) -> Result<(), String> {
        loop {
            // SAFETY: 只能从本线程访问句柄；事件数据在下一次 wait_event 前有效。
            let event = unsafe { &*(self.api.wait_event)(self.handle, 0.0) };
            match event.id {
                EVENT_NONE => return Ok(()),
                EVENT_SHUTDOWN => return Err(t!("preview-video-mpv-init").to_owned()),
                EVENT_END_FILE if !event.data.is_null() => {
                    // SAFETY: END_FILE 附带 mpv_event_end_file，头部由 EndFile 表示。
                    let end = unsafe { &*event.data.cast::<EndFile>() };
                    if end.reason == END_FILE_ERROR {
                        return self.check(end.error);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn number(&self, name: &CStr) -> f64 {
        let mut value: c_double = 0.0;
        // SAFETY: FORMAT_DOUBLE 要求指向一个可写的 C double。
        let status = unsafe {
            (self.api.get_property)(
                self.handle,
                name.as_ptr(),
                FORMAT_DOUBLE,
                ptr::from_mut(&mut value).cast(),
            )
        };
        if status >= 0 && value.is_finite() {
            value
        } else {
            0.0
        }
    }

    pub(super) fn flag(&self, name: &CStr) -> bool {
        let mut value: c_int = 0;
        // SAFETY: FORMAT_FLAG 要求指向一个可写的 C int。
        let status = unsafe {
            (self.api.get_property)(
                self.handle,
                name.as_ptr(),
                FORMAT_FLAG,
                ptr::from_mut(&mut value).cast(),
            )
        };
        status >= 0 && value != 0
    }

    pub(super) fn frame_ready(&self) -> bool {
        // SAFETY: 渲染上下文只在此线程访问，Player::open 成功后始终有效。
        unsafe { (self.api.render_context_update)(self.render) & UPDATE_FRAME != 0 }
    }

    pub(super) fn render(
        &self,
        [width, height]: [c_int; 2],
        stride: usize,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        assert!(width > 0 && height > 0);
        assert!(stride >= width as usize * 4 && stride <= pixels.len() / height as usize);
        assert!(stride.is_multiple_of(4) && pixels.as_ptr().align_offset(4) == 0);
        let size = [width, height];
        let mut params = [
            Param::new(SW_SIZE, size.as_ptr().cast()),
            Param::new(SW_FORMAT, c"rgb0".as_ptr().cast()),
            Param::new(SW_STRIDE, ptr::from_ref(&stride).cast()),
            Param::new(SW_POINTER, pixels.as_mut_ptr().cast()),
            Param::new(0, ptr::null()),
        ];
        // SAFETY: 像素缓冲区按宽高和步长分配，参数存活到渲染结束，且以零项终止。
        self.check(unsafe { (self.api.render_context_render)(self.render, params.as_mut_ptr()) })
    }

    fn check(&self, status: c_int) -> Result<(), String> {
        if status >= 0 {
            return Ok(());
        }
        // SAFETY: mpv_error_string 返回静态且以 NUL 终止的字符串。
        let error = unsafe { CStr::from_ptr((self.api.error_string)(status)) };
        Err(error.to_string_lossy().into_owned())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: 两个句柄由 Player 独占，先释放渲染上下文，再终止客户端。
        unsafe {
            if !self.render.is_null() {
                (self.api.render_context_free)(self.render);
            }
            (self.api.terminate_destroy)(self.handle);
        }
    }
}
