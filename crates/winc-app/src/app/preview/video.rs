//! 当前视频标签的播放会话。解码和软件渲染由专用线程完成。

mod mpv;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use winc_editor::{DocumentId, Unsupported};
use winc_i18n::t;
use winc_preview::image::Pixels;

use super::{App, UserEvent};
use cpui_render::Rect;

type Key = (DocumentId, u64);

/// 播放器发布给界面的最新状态。
#[derive(Default)]
pub(crate) struct Playback {
    /// 最近一张已解码的画面。
    pub(crate) frame: Option<Pixels>,
    /// 当前位置，单位秒。
    pub(crate) position: f64,
    /// 视频时长，单位秒；未知时为零。
    pub(crate) duration: f64,
    /// 是否已暂停（包括播完后停在最后一帧）。
    pub(crate) paused: bool,
    /// 无法打开或播放时的错误。
    pub(crate) error: Option<String>,
}

#[derive(Default)]
struct Output {
    playback: Mutex<Playback>,
    redraw_pending: AtomicBool,
}

enum Control {
    Toggle,
    Seek(f64),
}

/// 一个窗口只播放当前标签的媒体。切走时断开控制通道并让后台释放播放器。
pub(crate) struct Session {
    key: Key,
    control: mpsc::Sender<Control>,
    output: Arc<Output>,
}

impl Session {
    /// 此会话正在播放的是这个文件版本。
    pub(crate) fn matches(&self, id: DocumentId, revision: u64) -> bool {
        self.key == (id, revision)
    }

    /// 读取画面或状态，渲染期间持有该状态。
    pub(crate) fn with_playback<R>(&self, use_state: impl FnOnce(&Playback) -> R) -> R {
        let playback = self
            .output
            .playback
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        use_state(&playback)
    }
}

impl App {
    /// 开始播放当前视频（或从失败状态重试）。
    pub(in crate::app) fn play_video(&mut self) {
        let Some(doc) = self
            .editor
            .active()
            .filter(|doc| doc.unsupported == Some(Unsupported::Video))
        else {
            return;
        };
        let Some(path) = doc.path.clone() else {
            return;
        };
        let key = (doc.id, doc.revision);
        let Some(path) = self.local_copy(&path, t!("workspace-remote-local-only")) else {
            return;
        };
        let Some(proxy) = self.link.proxy.clone() else {
            return;
        };

        let (control, requests) = mpsc::channel();
        let output = Arc::new(Output::default());
        self.preview.video = Some(Session {
            key,
            control,
            output: output.clone(),
        });
        winc_editor::background::spawn_blocking(move || {
            let update = || {
                if !output.redraw_pending.swap(true, Ordering::AcqRel) {
                    let _ = proxy.send_event(UserEvent::VideoReady);
                }
            };
            if let Err(error) = play(path, &requests, &output.playback, &update) {
                output
                    .playback
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .error = Some(error);
                update();
            }
        });
    }

    /// 切换标签、文件更新或编辑区隐藏后结束旧播放。
    pub(in crate::app) fn advance_video(&mut self) {
        let keep = self.preview.video.as_ref().is_some_and(|video| {
            self.layout.editor.w > 0.0
                && self.layout.editor.h > 0.0
                && self.editor.active().is_some_and(|doc| {
                    doc.unsupported == Some(Unsupported::Video)
                        && video.matches(doc.id, doc.revision)
                })
        });
        if !keep {
            self.preview.video = None;
        }
    }

    /// 允许后台再发一次刷新事件，界面绘制时读取最新一帧。
    pub(in crate::app) fn video_ready(&mut self) {
        if let Some(video) = &self.preview.video {
            video.output.redraw_pending.store(false, Ordering::Release);
            self.request_redraw();
        }
    }

    /// 点击编辑区内视频的播放按钮或进度条。
    pub(in crate::app) fn click_video(&self, x: f32, y: f32) -> bool {
        let Some(doc) = self
            .editor
            .active()
            .filter(|doc| doc.unsupported == Some(Unsupported::Video))
        else {
            return false;
        };
        if let Some(video) = self
            .preview
            .video
            .as_ref()
            .filter(|v| v.matches(doc.id, doc.revision))
        {
            let (button, progress) = controls(self.layout.editor);
            if button.y < self.layout.editor.y {
                return true;
            }
            let control = video.with_playback(|state| {
                if state.error.is_some() || (state.frame.is_none() && state.duration <= 0.0) {
                    None
                } else if button.contains(x, y) {
                    Some(Control::Toggle)
                } else if state.duration > 0.0 && progress.contains(x, y) {
                    let fraction = f64::from((x - progress.x) / progress.w).clamp(0.0, 1.0);
                    Some(Control::Seek(fraction))
                } else {
                    None
                }
            });
            if let Some(control) = control {
                let _ = video.control.send(control);
            }
        }
        true
    }
}

/// 返回按钮与进度条的点击区域，并给右边的时间显示留出位置。
pub(crate) fn controls(area: Rect) -> (Rect, Rect) {
    let y = area.bottom() - 36.0;
    let button = Rect::new(area.x + 12.0, y, 58.0, 28.0);
    let progress = Rect::new(button.right() + 12.0, y, (area.w - 210.0).max(0.0), 28.0);
    (button, progress)
}

fn play(
    path: PathBuf,
    requests: &mpsc::Receiver<Control>,
    playback: &Mutex<Playback>,
    update: &impl Fn(),
) -> Result<(), String> {
    let player = mpv::Player::open(&path)?;
    let mut raw = Vec::<u8>::new();

    loop {
        let paused = player.flag(c"pause");
        let delay = Duration::from_millis(if paused { 60 } else { 16 });
        match requests.recv_timeout(delay) {
            Ok(Control::Toggle) => player.toggle()?,
            Ok(Control::Seek(fraction)) => player.seek(fraction)?,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        player.poll_error()?;

        let mut frame = None;
        if player.frame_ready() {
            let (width, height) = (player.number(c"dwidth"), player.number(c"dheight"));
            if width > 0.0 && height > 0.0 {
                // 限制软件合成时写入的像素数，保持原画面比例。
                let scale = (1280.0 / width).min(720.0 / height).min(1.0);
                let width = (width * scale).round().max(1.0) as u32;
                let height = (height * scale).round().max(1.0) as u32;
                let stride = (width as usize * 4).next_multiple_of(64);
                raw.resize(stride * height as usize + 63, 0);
                let offset = raw.as_ptr().align_offset(64);
                let raw = &mut raw[offset..][..stride * height as usize];
                player.render([width as i32, height as i32], stride, raw)?;
                frame = Some((width, height, stride, &*raw));
            }
        }

        let position = player.number(c"time-pos").max(0.0);
        let duration = player.number(c"duration").max(0.0);
        let paused = player.flag(c"pause");
        let mut state = playback.lock().unwrap_or_else(|err| err.into_inner());
        let change = frame.is_some()
            || (state.position, state.duration, state.paused) != (position, duration, paused);
        if let Some((width, height, stride, raw)) = frame {
            let pixels = state.frame.get_or_insert_with(|| Pixels {
                width,
                height,
                rgba: Vec::new(),
            });
            pixels.width = width;
            pixels.height = height;
            let row_bytes = width as usize * 4;
            pixels.rgba.resize(row_bytes * height as usize, 0);
            for (source, target) in raw
                .chunks_exact(stride)
                .zip(pixels.rgba.chunks_exact_mut(row_bytes))
            {
                target.copy_from_slice(&source[..row_bytes]);
            }
            // libmpv 的 rgb0 没有有效 alpha。CPUI 需要不透明的 RGBA。
            for alpha in pixels.rgba[3..].iter_mut().step_by(4) {
                *alpha = 255;
            }
        }
        state.position = position;
        state.duration = duration;
        state.paused = paused;
        drop(state);

        if change {
            update();
        }
    }
}
