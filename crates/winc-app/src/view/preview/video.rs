//! 编辑区中的视频画面、播放按钮和进度条。

use cpui_render::{Color, Font, Frame, Rect};
use winc_i18n::t;

use crate::app::App;
use crate::app::preview::video::{Playback, controls};

pub(in crate::view) fn draw(
    app: &App,
    frame: &mut Frame<'_>,
    area: Rect,
    state: &Playback,
) -> Result<bool, String> {
    if let Some(error) = &state.error {
        return Err(error.clone());
    }
    if state.frame.is_none() && state.duration <= 0.0 {
        return Ok(false);
    }

    let (button, progress) = controls(area);
    let picture = Rect::new(area.x, area.y, area.w, (button.y - area.y - 8.0).max(0.0));
    if picture.w > 0.0 && picture.h > 0.0 {
        frame.rect_clipped(picture, 0.0, Color::hex(0), area);
        if let Some(pixels) = &state.frame {
            let width = pixels.width as f32;
            let height = pixels.height as f32;
            let scale = (picture.w / width).min(picture.h / height);
            let (w, h) = (width * scale, height * scale);
            let rect = Rect::new(
                picture.x + (picture.w - w) / 2.0,
                picture.y + (picture.h - h) / 2.0,
                w,
                h,
            );
            frame.pixels_scaled(rect, pixels.width, pixels.height, &pixels.rgba, picture);
        }
    }

    if button.y < area.y {
        return Ok(true);
    }
    let palette = &*app.palette;
    let label = if state.paused {
        t!("preview-video-play")
    } else {
        t!("preview-video-pause")
    };
    let size = app.fonts.ui_small;
    let font = Font::ui(size);
    let baseline = button.y + (button.h + size) / 2.0 - 2.0;
    frame.rect_clipped(button, 5.0, palette.hover, area);
    let label_width = frame.measure(font, label);
    frame.text(
        font,
        (button.x + (button.w - label_width) / 2.0, baseline),
        label,
        palette.text,
        area,
    );

    if progress.w > 0.0 {
        let track = Rect::new(
            progress.x,
            progress.y + (progress.h - 4.0) / 2.0,
            progress.w,
            4.0,
        );
        frame.rect_clipped(track, 2.0, palette.separator, area);
        if state.duration > 0.0 {
            let fraction = (state.position / state.duration).clamp(0.0, 1.0) as f32;
            frame.rect_clipped(
                Rect {
                    w: track.w * fraction,
                    ..track
                },
                2.0,
                palette.accent,
                area,
            );
        }
    }
    let time = format!(
        "{} / {}",
        time_label(state.position),
        time_label(state.duration)
    );
    frame.text(
        font,
        (progress.right() + 12.0, baseline),
        &time,
        palette.text_muted,
        area,
    );
    Ok(true)
}

fn time_label(seconds: f64) -> String {
    let seconds = seconds as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}
