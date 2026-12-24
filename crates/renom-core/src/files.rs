//! The files listed: what is known of each (name, size, dates, and on
//! demand its EXIF, ID3 and hash values), the folder read with the filters
//! applied, and the list sorted.

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::meta::{self, Meta};
use crate::rules::Filters;

/// One file or folder in the list.
#[derive(Clone, Debug)]
pub struct FileInfo {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<NaiveDateTime>,
    pub created: Option<NaiveDateTime>,
    pub accessed: Option<NaiveDateTime>,
    /// Unix permission bits.
    pub mode: u32,
    /// The folder it is in, relative to the folder listed ("" for that
    /// folder itself).
    pub subdir: String,
    lazy: Arc<Lazy>,
}

#[derive(Debug, Default)]
struct Lazy {
    meta: OnceLock<Meta>,
    hashes: Mutex<HashMap<String, String>>,
}

pub fn to_local(t: std::time::SystemTime) -> NaiveDateTime {
    chrono::DateTime::<chrono::Local>::from(t).naive_local()
}

impl FileInfo {
    /// What the file system says of `path` (not following a symbolic link
    /// at the end of it: the link itself is renamed).
    pub fn read(path: &Path, root: &Path) -> std::io::Result<Self> {
        let md = std::fs::symlink_metadata(path)?;
        // A link to a folder lists as a folder (its own name renamed).
        let is_dir = md.is_dir() || (md.is_symlink() && path.is_dir());
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            md.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode = if md.permissions().readonly() { 0o444 } else { 0o644 };
        let subdir = path
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_path_buf(),
            is_dir,
            size: if is_dir { 0 } else { md.len() },
            modified: md.modified().ok().map(to_local),
            created: md.created().ok().map(to_local),
            accessed: md.accessed().ok().map(to_local),
            mode,
            subdir,
            lazy: Arc::default(),
        })
    }

    /// A file that need not exist (tests, and names typed in).
    pub fn virtual_file(path: PathBuf, is_dir: bool) -> Self {
        Self {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path,
            is_dir,
            size: 0,
            modified: None,
            created: None,
            accessed: None,
            mode: 0o644,
            subdir: String::new(),
            lazy: Arc::default(),
        }
    }

    pub fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    /// The EXIF and ID3 tags, read the first time they are asked for.
    pub fn meta(&self) -> &Meta {
        self.lazy.meta.get_or_init(|| {
            if self.is_dir {
                Meta::default()
            } else {
                meta::read(&self.path)
            }
        })
    }

    /// When the photo was taken (EXIF DateTimeOriginal).
    pub fn taken(&self) -> Option<NaiveDateTime> {
        self.meta().taken_original
    }

    /// The file's hash (`crc32`, `md5`, `sha1`, `sha256`), worked out the
    /// first time it is asked for.
    pub fn hash(&self, kind: &str) -> String {
        if self.is_dir {
            return String::new();
        }
        let kind = kind.to_ascii_lowercase();
        if let Some(h) = self.lazy.hashes.lock().unwrap().get(&kind) {
            return h.clone();
        }
        let h = meta::hash_file(&self.path, &kind).unwrap_or_default();
        self.lazy
            .hashes
            .lock()
            .unwrap()
            .insert(kind, h.clone());
        h
    }

    /// The type shown in the list: the extension in capitals, or "Folder".
    pub fn kind(&self) -> String {
        if self.is_dir {
            return "Folder".into();
        }
        match self.name.rfind('.') {
            Some(i) if i > 0 => format!("{} file", self.name[i + 1..].to_uppercase()),
            _ => "File".into(),
        }
    }
}

// ------------------------------------------------------------------ masks

/// The Filters panel's mask: wildcards separated by spaces (or `;`), `!`
/// in front of one to leave out what it matches, `"…"` round one with
/// spaces in it. Or, with `regex`, one regular expression.
pub struct Mask {
    include: Vec<regex::Regex>,
    exclude: Vec<regex::Regex>,
}

impl Mask {
    pub fn new(text: &str, is_regex: bool, match_case: bool) -> Result<Self, String> {
        let build = |p: &str| {
            regex::RegexBuilder::new(p)
                .case_insensitive(!match_case)
                .build()
                .map_err(|e| e.to_string())
        };
        if is_regex {
            let t = text.trim();
            return Ok(Self {
                include: if t.is_empty() { vec![] } else { vec![build(t)?] },
                exclude: vec![],
            });
        }
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for word in split_mask(text) {
            let (neg, w) = match word.strip_prefix('!') {
                Some(w) => (true, w.to_string()),
                None => (false, word),
            };
            if w.is_empty() {
                continue;
            }
            // `*.*` means everything, as on Windows (names without a dot too).
            let re = if w == "*.*" || w == "*" {
                ".*".to_string()
            } else {
                glob_to_regex(&w)
            };
            let re = build(&format!("^{re}$"))?;
            if neg {
                exclude.push(re);
            } else {
                include.push(re);
            }
        }
        Ok(Self { include, exclude })
    }

    pub fn matches(&self, name: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|r| r.is_match(name)))
            && !self.exclude.iter().any(|r| r.is_match(name))
    }
}

fn split_mask(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ' ' | ';' | ',' if !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn glob_to_regex(glob: &str) -> String {
    let mut re = String::new();
    for c in glob.chars() {
        match c {
            '*' => re.push_str(".*"),
            '?' => re.push('.'),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
    }
    re
}

// ---------------------------------------------------------------- listing

/// The entries of `root` that pass `filters`, folders before files, each
/// group by name (sort them afterwards as shown). `condition`, if given,
/// is asked about each entry last (the JavaScript condition).
pub fn list(
    root: &Path,
    filters: &Filters,
    condition: Option<&dyn Fn(&FileInfo) -> bool>,
) -> Result<Vec<FileInfo>, String> {
    let mask = Mask::new(&filters.mask, filters.mask_is_regex, filters.match_case)?;
    let mut out = Vec::new();
    let max_depth = if filters.subfolders {
        if filters.levels == 0 {
            usize::MAX
        } else {
            filters.levels as usize
        }
    } else {
        0
    };
    walk(root, root, 0, max_depth, filters, &mask, condition, &mut out)
        .map_err(|e| format!("{}: {e}", root.display()))?;
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    filters: &Filters,
    mask: &Mask,
    condition: Option<&dyn Fn(&FileInfo) -> bool>,
    out: &mut Vec<FileInfo>,
) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    let mut subdirs = Vec::new();
    for path in entries {
        let Ok(info) = FileInfo::read(&path, root) else {
            continue;
        };
        if info.hidden() && !filters.hidden {
            continue;
        }
        let real_dir = info.is_dir && !path.is_symlink();
        if real_dir && depth < max_depth {
            subdirs.push(path.clone());
        }
        if passes(&info, filters, mask) && condition.is_none_or(|c| c(&info)) {
            out.push(info);
        }
    }
    for sub in subdirs {
        // An unreadable folder below is skipped, not an error.
        let _ = walk(root, &sub, depth + 1, max_depth, filters, mask, condition, out);
    }
    Ok(())
}

fn passes(info: &FileInfo, f: &Filters, mask: &Mask) -> bool {
    if info.is_dir && !f.folders || !info.is_dir && !f.files {
        return false;
    }
    // Folders are listed whatever the mask, as on Windows, unless the mask
    // is a regular expression.
    if (!info.is_dir || f.mask_is_regex) && !mask.matches(&info.name) {
        return false;
    }
    let len = info.name.chars().count() as u32;
    if len < f.name_min || (f.name_max > 0 && len > f.name_max) {
        return false;
    }
    let plen = info.path.to_string_lossy().chars().count() as u32;
    if plen < f.path_min || (f.path_max > 0 && plen > f.path_max) {
        return false;
    }
    true
}

// ---------------------------------------------------------------- sorting

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortKey {
    #[default]
    Name,
    NewName,
    Size,
    Kind,
    Modified,
    Created,
    Accessed,
    Subdir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct SortOptions {
    pub key: SortKey,
    pub descending: bool,
    /// 2.txt before 10.txt.
    pub natural: bool,
    /// Folders listed with the files instead of before them.
    pub mixed: bool,
}

impl Default for SortOptions {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            descending: false,
            natural: true,
            mixed: false,
        }
    }
}

/// Compares names as people read them: runs of digits by their value,
/// letters ignoring case. Only names the same otherwise go by their case
/// and their leading zeros.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let mut a = a.chars().peekable();
    let mut b = b.chars().peekable();
    let mut tie = Ordering::Equal;
    loop {
        match (a.peek(), b.peek()) {
            (None, None) => return tie,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = a.peek().filter(|c| c.is_ascii_digit()) {
                    na.push(*c);
                    a.next();
                }
                let mut nb = String::new();
                while let Some(c) = b.peek().filter(|c| c.is_ascii_digit()) {
                    nb.push(*c);
                    b.next();
                }
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let o = ta.len().cmp(&tb.len()).then(ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
                tie = tie.then(na.len().cmp(&nb.len()));
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                tie = tie.then(x.cmp(y));
                a.next();
                b.next();
            }
        }
    }
}

pub fn plain_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b))
}

/// Sorts the indexes of `files` as `opts` says; `new_names` (by index) for
/// sorting by the new name.
pub fn sort_indexes(
    files: &[FileInfo],
    order: &mut [usize],
    opts: SortOptions,
    new_names: &dyn Fn(usize) -> String,
) {
    let text = |a: &str, b: &str| {
        if opts.natural {
            natural_cmp(a, b)
        } else {
            plain_cmp(a, b)
        }
    };
    order.sort_by(|&i, &j| {
        let (a, b) = (&files[i], &files[j]);
        let dirs = if opts.mixed {
            std::cmp::Ordering::Equal
        } else {
            b.is_dir.cmp(&a.is_dir)
        };
        let o = match opts.key {
            SortKey::Name => text(&a.name, &b.name),
            SortKey::NewName => text(&new_names(i), &new_names(j)),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Kind => text(&a.kind(), &b.kind()),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Created => a.created.cmp(&b.created),
            SortKey::Accessed => a.accessed.cmp(&b.accessed),
            SortKey::Subdir => text(&a.subdir, &b.subdir),
        }
        .then_with(|| text(&a.subdir, &b.subdir))
        .then_with(|| text(&a.name, &b.name));
        dirs.then(if opts.descending { o.reverse() } else { o })
    });
}

/// A size as people read it: 1.2 MB.
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks() {
        let m = Mask::new("*.jpg *.PNG", false, false).unwrap();
        assert!(m.matches("a.JPG") && m.matches("b.png") && !m.matches("c.gif"));
        let m = Mask::new("* !*.doc", false, false).unwrap();
        assert!(m.matches("a.txt") && !m.matches("b.DOC"));
        let m = Mask::new("\"my file.*\"", false, true).unwrap();
        assert!(m.matches("my file.txt") && !m.matches("My file.txt"));
        let m = Mask::new("", false, false).unwrap();
        assert!(m.matches("anything"));
        let m = Mask::new(r"^\d+\.txt$", true, false).unwrap();
        assert!(m.matches("12.txt") && !m.matches("a12.txt"));
        assert!(Mask::new("(", true, false).is_err());
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["10.txt", "2.txt", "1.txt", "a", "B", "file02", "file1"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["1.txt", "2.txt", "10.txt", "a", "B", "file1", "file02"]);
    }

    #[test]
    fn listing_with_filters() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::write(p.join("a.jpg"), b"x").unwrap();
        std::fs::write(p.join("b.txt"), b"xy").unwrap();
        std::fs::write(p.join(".hidden"), b"").unwrap();
        std::fs::create_dir(p.join("sub")).unwrap();
        std::fs::write(p.join("sub/c.jpg"), b"").unwrap();
        std::fs::create_dir(p.join("sub/deeper")).unwrap();
        std::fs::write(p.join("sub/deeper/d.jpg"), b"").unwrap();

        let mut f = Filters::default();
        let names = |f: &Filters| -> Vec<String> {
            list(p, f, None).unwrap().into_iter().map(|i| i.name).collect()
        };
        assert_eq!(names(&f), ["a.jpg", "b.txt", "sub"]);
        f.hidden = true;
        assert_eq!(names(&f), [".hidden", "a.jpg", "b.txt", "sub"]);
        f.hidden = false;
        f.mask = "*.jpg".into();
        f.folders = false;
        f.subfolders = true;
        assert_eq!(names(&f), ["a.jpg", "c.jpg", "d.jpg"]);
        f.levels = 1;
        assert_eq!(names(&f), ["a.jpg", "c.jpg"]);
        let all = list(p, &f, None).unwrap();
        assert_eq!(all[1].subdir, "sub");
        f.levels = 0;
        f.name_max = 4;
        f.mask.clear();
        f.subfolders = false;
        assert_eq!(names(&f), Vec::<String>::new());
        f.name_max = 0;
        let only_b = |i: &FileInfo| i.size == 2;
        let got: Vec<String> = list(p, &f, Some(&only_b)).unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(got, ["b.txt"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(10), "10 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(50 * 1024 * 1024), "50 MB");
    }

    #[test]
    fn case_only_settles_names_otherwise_the_same() {
        let mut v = vec!["img_2", "IMG_10", "IMG_1", "img_1", "a02", "a2b", "a2"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a2", "a02", "a2b", "IMG_1", "img_1", "img_2", "IMG_10"]);
    }
}
