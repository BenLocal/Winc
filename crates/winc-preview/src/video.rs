//! 文件打开时识别常见的视频容器。

use std::path::Path;

/// `path` 的扩展名是否为常见的视频格式。
pub fn is_video(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    [
        "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpeg", "mpg", "ogv", "3gp",
    ]
    .iter()
    .any(|kind| extension.eq_ignore_ascii_case(kind))
}
