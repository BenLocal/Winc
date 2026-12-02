//! 浏览器（WASM）端的内存虚拟文件系统。
//!
//! 当用户在浏览器里通过 File System Access API 或 `<input webkitdirectory>` 选择本机文件夹/文件时，
//! 前端把目录树与文件内容挂载到这里，使 `winc-backend::fs` 的读写、列目录和保存可以同步工作。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use crate::fs::{Kind, Metadata, Stamp};

type SaveHook = Box<dyn Fn(&str, &[u8]) + Send + Sync>;

struct MemFs {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    on_save: Option<SaveHook>,
}

impl MemFs {
    fn new() -> Self {
        let mut dirs = BTreeSet::new();
        dirs.insert("/".to_owned());
        dirs.insert("/web".to_owned());
        Self {
            dirs,
            files: BTreeMap::new(),
            on_save: None,
        }
    }
}

fn store() -> &'static RwLock<MemFs> {
    static STORE: OnceLock<RwLock<MemFs>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(MemFs::new()))
}

fn normalize(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", parts.join("/"))
    }
}

fn insert_parents(dirs: &mut BTreeSet<String>, key: &str) {
    let mut cur = key;
    while let Some(slash) = cur.rfind('/') {
        let parent = if slash == 0 { "/" } else { &cur[..slash] };
        if !dirs.insert(parent.to_owned()) {
            break;
        }
        if slash == 0 {
            break;
        }
        cur = parent;
    }
}

/// 注册文件保存回调（用于把改动写回浏览器的 `FileSystemFileHandle`）。
pub fn set_on_save(hook: impl Fn(&str, &[u8]) + Send + Sync + 'static) {
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    fs.on_save = Some(Box::new(hook));
}

/// 清空并重建一个挂载目录（例如 `/web/my-project`）。
pub fn reset_root(root: &str) {
    let key = normalize(Path::new(root));
    let prefix = if key == "/" {
        "/".to_owned()
    } else {
        format!("{key}/")
    };
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    fs.files.retain(|k, _| !k.starts_with(&prefix) && k != &key);
    fs.dirs.retain(|k| !k.starts_with(&prefix) && k != &key);
    insert_parents(&mut fs.dirs, &key);
    fs.dirs.insert(key);
}

/// 确保目录及其所有父目录存在。
pub fn mkdir_p(path: &str) {
    let key = normalize(Path::new(path));
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    insert_parents(&mut fs.dirs, &key);
    fs.dirs.insert(key);
}

/// 向内存文件系统写入一个文件（自动创建父目录）。
pub fn put_file(path: &str, bytes: Vec<u8>) {
    let key = normalize(Path::new(path));
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    insert_parents(&mut fs.dirs, &key);
    fs.dirs.remove(&key);
    fs.files.insert(key, bytes);
}

fn now_stamp() -> Option<Stamp> {
    let dur = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .ok()?;
    Some(Stamp {
        secs: dur.as_secs().cast_signed(),
        nanos: dur.subsec_nanos(),
    })
}

pub(crate) fn metadata(path: &Path) -> io::Result<Metadata> {
    let key = normalize(path);
    let fs = store().read().unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = fs.files.get(&key) {
        return Ok(Metadata {
            kind: Kind::File,
            len: bytes.len() as u64,
            modified: now_stamp(),
            readonly: false,
            unix: None,
        });
    }
    if fs.dirs.contains(&key) {
        return Ok(Metadata {
            kind: Kind::Dir,
            len: 0,
            modified: now_stamp(),
            readonly: false,
            unix: None,
        });
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "not found in memfs",
    ))
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    let key = normalize(path);
    let fs = store().read().unwrap_or_else(|e| e.into_inner());
    fs.files
        .get(&key)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found in memfs"))
}

pub(crate) fn read_range(path: &Path, offset: u64, len: u32) -> io::Result<(Vec<u8>, bool)> {
    let key = normalize(path);
    let fs = store().read().unwrap_or_else(|e| e.into_inner());
    let bytes = fs
        .files
        .get(&key)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found in memfs"))?;
    let start = usize::try_from(offset)
        .unwrap_or(bytes.len())
        .min(bytes.len());
    let end = start.saturating_add(len as usize).min(bytes.len());
    let eof = end >= bytes.len();
    Ok((bytes[start..end].to_vec(), eof))
}

pub(crate) fn read_dir(path: &Path) -> io::Result<Vec<(OsString, Kind)>> {
    let key = normalize(path);
    let fs = store().read().unwrap_or_else(|e| e.into_inner());
    if !fs.dirs.contains(&key) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "directory not found in memfs",
        ));
    }
    let prefix = if key == "/" {
        "/".to_owned()
    } else {
        format!("{key}/")
    };
    let mut out = Vec::new();
    for dir in fs.dirs.range(prefix.clone()..) {
        let Some(rest) = dir.strip_prefix(&prefix) else {
            break;
        };
        if !rest.is_empty() && !rest.contains('/') {
            out.push((OsString::from(rest), Kind::Dir));
        }
    }
    for file in fs.files.keys().skip_while(|k| k.as_str() < prefix.as_str()) {
        let Some(rest) = file.strip_prefix(&prefix) else {
            break;
        };
        if !rest.is_empty() && !rest.contains('/') {
            out.push((OsString::from(rest), Kind::File));
        }
    }
    Ok(out)
}

pub(crate) fn save(path: &Path, bytes: Vec<u8>) -> io::Result<Metadata> {
    let key = normalize(path);
    let len = bytes.len() as u64;
    {
        let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
        insert_parents(&mut fs.dirs, &key);
        fs.dirs.remove(&key);
        fs.files.insert(key.clone(), bytes.clone());
    }
    let fs = store().read().unwrap_or_else(|e| e.into_inner());
    if let Some(hook) = &fs.on_save {
        hook(&key, &bytes);
    }
    Ok(Metadata {
        kind: Kind::File,
        len,
        modified: now_stamp(),
        readonly: false,
        unix: None,
    })
}

pub(crate) fn create_dir(path: &Path, all: bool) -> io::Result<()> {
    let key = normalize(path);
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    if fs.files.contains_key(&key) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "file exists in memfs",
        ));
    }
    if fs.dirs.contains(&key) {
        return if all {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "dir exists in memfs",
            ))
        };
    }
    if all {
        insert_parents(&mut fs.dirs, &key);
    } else if let Some(slash) = key.rfind('/') {
        let parent = if slash == 0 { "/" } else { &key[..slash] };
        if !fs.dirs.contains(parent) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "parent dir missing in memfs",
            ));
        }
    }
    fs.dirs.insert(key);
    Ok(())
}

pub(crate) fn create_new(path: &Path, contents: &[u8]) -> io::Result<()> {
    let key = normalize(path);
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    if fs.files.contains_key(&key) || fs.dirs.contains(&key) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "already exists in memfs",
        ));
    }
    insert_parents(&mut fs.dirs, &key);
    fs.files.insert(key.clone(), contents.to_vec());
    if let Some(hook) = &fs.on_save {
        hook(&key, contents);
    }
    Ok(())
}

pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
    let key = normalize(path);
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    fs.files
        .remove(&key)
        .map(|_| ())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found in memfs"))
}

pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let from_key = normalize(from);
    let to_key = normalize(to);
    let mut fs = store().write().unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = fs.files.remove(&from_key) {
        insert_parents(&mut fs.dirs, &to_key);
        fs.files.insert(to_key, bytes);
        return Ok(());
    }
    if fs.dirs.contains(&from_key) {
        let prefix = format!("{from_key}/");
        let moved_dirs: Vec<String> = fs
            .dirs
            .iter()
            .filter(|d| *d == &from_key || d.starts_with(&prefix))
            .cloned()
            .collect();
        let moved_files: Vec<(String, Vec<u8>)> = fs
            .files
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for d in &moved_dirs {
            fs.dirs.remove(d);
        }
        for (k, _) in &moved_files {
            fs.files.remove(k);
        }
        insert_parents(&mut fs.dirs, &to_key);
        for d in moved_dirs {
            let suffix = &d[from_key.len()..];
            fs.dirs.insert(format!("{to_key}{suffix}"));
        }
        for (k, v) in moved_files {
            let suffix = &k[from_key.len()..];
            fs.files.insert(format!("{to_key}{suffix}"), v);
        }
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "not found in memfs",
    ))
}

pub(crate) fn copy(from: &Path, to: &Path) -> io::Result<u64> {
    let bytes = read(from)?;
    let len = bytes.len() as u64;
    save(to, bytes)?;
    Ok(len)
}
