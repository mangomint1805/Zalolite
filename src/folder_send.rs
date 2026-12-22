//! Sending a whole folder the way Zalo PC does: a stored (uncompressed) zip with the folder as
//! its only top-level entry, posted as a file message with `fType` 2. Also unpacks such a
//! message into a real folder.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};

/// Zalo PC's `folderConfig.maxFolderSize`.
pub const MAX_FOLDER_BYTES: u64 = 800 * 1024 * 1024;
const MAX_FOLDER_FILES: usize = 20_000;
/// Zalo PC's `folderConfig.nameSuffix` / `replaceSuffixs`, dropped when showing the name.
const NAME_SUFFIX: &str = "[ZaloPC_Folder]";
const OLD_NAME_SUFFIX: &str = "[fromZaloPC]";
const FDATA_VERSION: u32 = 2;

/// What `asyncfile/msg` needs to know about a zipped folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderInfo {
    pub files: usize,
    pub images: usize,
}

impl FolderInfo {
    /// `fdata` of the file message. Type 2 is a photo album, 1 any other folder.
    pub fn fdata(&self) -> String {
        let album = self.files > 0 && self.files == self.images;
        serde_json::json!({
            "type": if album { 2 } else { 1 },
            "cntImg": self.images,
            "total": self.files,
            "ver": FDATA_VERSION,
            "suffix": NAME_SUFFIX,
        })
        .to_string()
    }
}

/// Zips made by [`zip_folder`] in this run, so the sender knows which files are folders.
static ZIPPED: Mutex<Option<HashMap<PathBuf, FolderInfo>>> = Mutex::new(None);

pub fn info_for(path: &Path) -> Option<FolderInfo> {
    ZIPPED.lock().ok()?.as_ref()?.get(path).copied()
}

/// Delete a zip made by [`zip_folder`] once it is sent or dropped. Other files are left alone.
pub fn discard(path: &Path) {
    let known = ZIPPED.lock().ok().and_then(|mut m| m.as_mut()?.remove(path)).is_some();
    if known {
        let _ = std::fs::remove_file(path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// `Tài liệu.zip`, `Tài liệu[ZaloPC_Folder].zip` → `Tài liệu`.
pub fn display_name(file_name: &str) -> &str {
    let stem = file_name.strip_suffix(".zip").unwrap_or(file_name);
    let stem = stem
        .strip_suffix(NAME_SUFFIX)
        .or_else(|| stem.strip_suffix(OLD_NAME_SUFFIX))
        .unwrap_or(stem);
    if stem.trim().is_empty() {
        file_name
    } else {
        stem
    }
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "jxl" | "heic"))
}

/// Regular files and directories below `root`, relative paths, parents first. Links are not
/// followed, so a folder cannot pull in files from elsewhere.
fn walk(root: &Path) -> Result<Vec<(PathBuf, bool)>> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    let mut bytes = 0u64;
    while let Some(rel) = stack.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(root.join(&rel))
            .with_context(|| format!("Không đọc được thư mục {}", root.join(&rel).display()))?
            .filter_map(io::Result::ok)
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let Ok(kind) = e.file_type() else { continue };
            let rel = rel.join(e.file_name());
            if kind.is_dir() {
                out.push((rel.clone(), true));
                stack.push(rel);
            } else if kind.is_file() {
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((rel, false));
            }
            if bytes > MAX_FOLDER_BYTES {
                bail!("Thư mục lớn hơn {} MB, Zalo không nhận", MAX_FOLDER_BYTES / 1024 / 1024);
            }
            if out.len() > MAX_FOLDER_FILES {
                bail!("Thư mục có quá nhiều file (trên {MAX_FOLDER_FILES})");
            }
        }
    }
    Ok(out)
}

fn zip_name(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Pack `dir` into a temporary `<name>.zip` ready to be queued as an attachment.
///
/// # Errors
/// Returns an error for an empty, oversized or unreadable folder.
pub fn zip_folder(dir: &Path) -> Result<PathBuf> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .context("Không gửi được cả ổ đĩa")?;
    let entries = walk(dir)?;
    let files: Vec<&Path> = entries.iter().filter(|(_, d)| !d).map(|(p, _)| p.as_path()).collect();
    if files.is_empty() {
        bail!("Thư mục \"{name}\" không có file nào");
    }
    let info = FolderInfo { files: files.len(), images: files.iter().filter(|p| is_image(p)).count() };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp = std::env::temp_dir().join(format!("zalolite-folder-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let out = tmp.join(format!("{name}.zip"));
    let write = || -> Result<()> {
        let mut zip = zip::ZipWriter::new(io::BufWriter::new(File::create(&out)?));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.add_directory(format!("{name}/"), opts)?;
        for (rel, is_dir) in &entries {
            let entry = format!("{name}/{}", zip_name(rel));
            if *is_dir {
                zip.add_directory(format!("{entry}/"), opts)?;
            } else {
                zip.start_file(entry, opts)?;
                io::copy(&mut File::open(dir.join(rel))?, &mut zip)?;
            }
        }
        zip.finish()?.flush()?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e.context(format!("Không nén được thư mục \"{name}\"")));
    }
    if let Ok(mut m) = ZIPPED.lock() {
        m.get_or_insert_with(HashMap::new).insert(out.clone(), info);
    }
    Ok(out)
}

/// First free `<dir>/<name>`, `<dir>/<name> (1)`…
fn free_dir(dir: &Path, name: &str) -> PathBuf {
    let base = dir.join(name);
    if !base.exists() {
        return base;
    }
    (1..)
        .map(|i| dir.join(format!("{name} ({i})")))
        .find(|p| !p.exists())
        .unwrap_or(base)
}

/// Unpack a received folder zip into a new folder inside `dest`; returns that folder.
///
/// Entry names come from the sender, so anything that would land outside the new folder is
/// skipped, and size and file count are capped.
///
/// # Errors
/// Returns an error when the zip is damaged, too large, or `dest` is not writable.
pub fn unpack(zip_path: &Path, dest: &Path, name: &str) -> Result<PathBuf> {
    let mut zip = zip::ZipArchive::new(io::BufReader::new(File::open(zip_path)?)).context("File thư mục bị hỏng")?;
    if zip.len() > MAX_FOLDER_FILES {
        bail!("Thư mục có quá nhiều file (trên {MAX_FOLDER_FILES})");
    }
    let safe: String = name
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let safe = safe.trim().trim_end_matches('.').to_string();
    let safe = if safe.is_empty() { "Thư mục Zalo".to_string() } else { safe };

    let names: Vec<Option<PathBuf>> = (0..zip.len())
        .map(|i| zip.by_index_raw(i).ok().and_then(|e| e.enclosed_name()))
        .collect();
    // Zalo wraps everything in one top-level folder; unpack its contents, not the wrapper.
    let top = |p: &PathBuf| p.components().next().map(|c| c.as_os_str().to_owned());
    let first = names.iter().flatten().find_map(top);
    let wrapped = first.is_some()
        && names.iter().flatten().all(|p| top(p) == first)
        && names.iter().flatten().any(|p| p.components().count() > 1);

    let root = free_dir(dest, &safe);
    std::fs::create_dir_all(&root)?;
    let mut budget = MAX_FOLDER_BYTES * 2;
    for (i, name) in names.into_iter().enumerate() {
        let Some(name) = name else { continue };
        let rel: PathBuf = name.components().skip(usize::from(wrapped)).collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let mut entry = zip.by_index(i)?;
        if entry.is_symlink() {
            continue;
        }
        let out = root.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let copied = io::copy(&mut entry.by_ref().take(budget + 1), &mut File::create(&out)?)?;
        if copied > budget {
            let _ = std::fs::remove_dir_all(&root);
            bail!("Thư mục giải nén ra quá lớn");
        }
        budget -= copied;
    }
    Ok(root)
}
