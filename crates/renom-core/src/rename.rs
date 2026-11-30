//! Renaming for real: the new names checked (no two the same, none taken,
//! none impossible), then the files renamed, moved or copied, their
//! attributes and timestamps changed as Special (14) says, and a log kept
//! to undo it all.

use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::files::FileInfo;
use crate::rules::{LocationMode, NewName, Rules, Stamp, StampMode, Tri};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing to do to its name or place.
    Unchanged,
    /// Renamed (or moved, or copied) to `to`.
    Ready,
    /// The name can't be used (empty, a `/` in it…).
    Invalid(String),
    /// Another file in the batch gets the same name.
    Duplicate,
    /// A file not in the batch already has that name.
    Exists,
}

impl Status {
    pub fn is_error(&self) -> bool {
        matches!(self, Status::Invalid(_) | Status::Duplicate | Status::Exists)
    }

    pub fn describe(&self) -> String {
        match self {
            Status::Unchanged => "unchanged".into(),
            Status::Ready => "ok".into(),
            Status::Invalid(why) => why.clone(),
            Status::Duplicate => "another file gets the same name".into(),
            Status::Exists => "a file with that name already exists".into(),
        }
    }
}

/// One file's part in a renaming.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub from: PathBuf,
    pub to: PathBuf,
    pub is_dir: bool,
    pub status: Status,
    /// The name Prevent Duplicates gave it instead of the one asked for.
    pub adjusted: bool,
}

/// Checks the new names of `files` (in their order) and works out where
/// each goes.
pub fn plan(files: &[&FileInfo], names: &[NewName], rules: &Rules) -> Vec<Item> {
    let opts = &rules.options;
    let base_location = match rules.location.mode {
        LocationMode::None => None,
        _ => Some(expand_home(&rules.location.path)),
    };
    let mut items: Vec<Item> = files
        .iter()
        .zip(names)
        .map(|(f, n)| {
            let dir = match (&n.location, &base_location) {
                (Some(l), _) if !l.is_empty() => expand_home(l),
                (_, Some(l)) => l.clone(),
                _ => f.path.parent().map(Path::to_path_buf).unwrap_or_default(),
            };
            let status = match check_name(&n.name, opts.make_folders) {
                Some(why) => Status::Invalid(why),
                None => Status::Ready,
            };
            let to = if status == Status::Ready {
                dir.join(&n.name)
            } else {
                f.path.clone()
            };
            let status = if status == Status::Ready
                && to == f.path
                && rules.location.mode == LocationMode::None
            {
                Status::Unchanged
            } else {
                status
            };
            Item {
                from: f.path.clone(),
                to,
                is_dir: f.is_dir,
                status,
                adjusted: false,
            }
        })
        .collect();

    // Where the files that stay (or are copied) still are.
    let leaving: HashSet<PathBuf> = items
        .iter()
        .filter(|i| i.status == Status::Ready && rules.location.mode != LocationMode::Copy)
        .map(|i| i.from.clone())
        .collect();
    let mut taken: HashMap<PathBuf, usize> = HashMap::new();
    for i in &items {
        if i.status == Status::Unchanged || i.status.is_error() {
            taken.insert(i.from.clone(), usize::MAX);
        }
    }
    for idx in 0..items.len() {
        if items[idx].status != Status::Ready {
            continue;
        }
        let occupied = |to: &Path, taken: &HashMap<PathBuf, usize>| -> Option<Status> {
            if taken.contains_key(to) {
                return Some(Status::Duplicate);
            }
            let from = &items[idx].from;
            let exists = std::fs::symlink_metadata(to).is_ok();
            if exists && !leaving.contains(to) && !same_file(from, to) && !opts.overwrite {
                return Some(Status::Exists);
            }
            None
        };
        let mut to = items[idx].to.clone();
        let mut problem = occupied(&to, &taken);
        if problem.is_some() && opts.prevent_duplicates {
            for n in 1..=99 {
                let candidate = with_counter(&items[idx].to, &opts.duplicate_format, n, items[idx].is_dir);
                if occupied(&candidate, &taken).is_none() {
                    to = candidate;
                    problem = None;
                    items[idx].adjusted = true;
                    break;
                }
            }
        }
        match problem {
            Some(s) => items[idx].status = s,
            None => {
                items[idx].to = to.clone();
                taken.insert(to, idx);
            }
        }
    }
    items
}

/// Why a new name can't be used, if it can't.
pub fn check_name(name: &str, make_folders: bool) -> Option<String> {
    if name.is_empty() {
        return Some("the new name is empty".into());
    }
    if name.contains('\0') {
        return Some("the new name holds a NUL character".into());
    }
    if name.contains('/') {
        if !make_folders {
            return Some("a name can't hold a /".into());
        }
        let p = Path::new(name);
        if p.is_absolute()
            || p.components().any(|c| !matches!(c, Component::Normal(_)))
            || name.ends_with('/')
        {
            return Some("the folders in the new name must lie below its own".into());
        }
    }
    if name == "." || name == ".." {
        return Some("“.” and “..” can't be names".into());
    }
    if Path::new(name)
        .components()
        .any(|c| c.as_os_str().len() > 255)
    {
        return Some("the new name is longer than 255 bytes".into());
    }
    None
}

/// `to` with Prevent Duplicates' counter: `%name%_%count%` and its kin.
fn with_counter(to: &Path, format: &str, n: u32, is_dir: bool) -> PathBuf {
    let file_name = to
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (stem, ext) = if is_dir {
        (file_name, String::new())
    } else {
        crate::rules::split_name(&file_name)
    };
    let format = if format.contains("%name%") {
        format.to_string()
    } else {
        "%name%_%count%".to_string()
    };
    let mut s = format.replace("%name%", &stem);
    for zeros in (2..=4).rev() {
        let tag = format!("%count{}%", "0".repeat(zeros));
        s = s.replace(&tag, &format!("{n:0zeros$}"));
    }
    s = s
        .replace("%counta%", &crate::text::to_letters(n as u64, false))
        .replace("%countA%", &crate::text::to_letters(n as u64, true))
        .replace("%count%", &n.to_string());
    if !ext.is_empty() {
        s = format!("{s}.{ext}");
    }
    to.with_file_name(s)
}

fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a == b
    }
}

pub fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(p)
}

// ------------------------------------------------------------ timestamps

/// The time a Special (14) timestamp rule gives a file, starting from
/// `current`; None to leave it.
pub fn new_stamp(file: &FileInfo, s: &Stamp, current: Option<NaiveDateTime>) -> Option<NaiveDateTime> {
    let base = match s.mode {
        StampMode::Keep => current,
        StampMode::Current => Some(chrono::Local::now().naive_local()),
        StampMode::Fixed => parse_time(&s.value),
        StampMode::Created => file.created.or(current),
        StampMode::Taken => file.taken().or(current),
    }?;
    Some(base + parse_delta(&s.delta).unwrap_or_default())
}

pub fn parse_time(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    for f in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S", "%Y:%m:%d %H:%M:%S"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some(t);
        }
    }
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
}

/// `days` or `days HH:MM:SS` (or `HH:MM:SS`), negative to go back.
pub fn parse_delta(s: &str) -> Option<Duration> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, s.strip_prefix('+').unwrap_or(s).trim()),
    };
    let (days, time) = match s.split_once(' ') {
        Some((d, t)) => (d.trim(), Some(t.trim())),
        None if s.contains(':') => ("0", Some(s)),
        None => (s, None),
    };
    let mut total = Duration::days(days.parse().ok()?);
    if let Some(t) = time {
        let parts: Vec<i64> = t.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let (h, m, sec) = match parts.as_slice() {
            [h, m, s] => (*h, *m, *s),
            [h, m] => (*h, *m, 0),
            _ => return None,
        };
        total += Duration::hours(h) + Duration::minutes(m) + Duration::seconds(sec);
    }
    Some(if neg { -total } else { total })
}

// --------------------------------------------------------------- the log

/// What was done, step by step, to undo it in reverse.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct UndoLog {
    pub when: String,
    pub steps: Vec<Step>,
    /// The kio-fuse folder network paths were under (they move when
    /// kio-fuse starts again, in a later session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_root: Option<PathBuf>,
}

impl UndoLog {
    fn paths(&self) -> Vec<&Path> {
        self.steps
            .iter()
            .flat_map(|s| match s {
                Step::Rename { from, to } => vec![from.as_path(), to.as_path()],
                Step::Copy { to } => vec![to.as_path()],
                Step::MakeDir { path } | Step::Mode { path, .. } | Step::Times { path, .. } => vec![path.as_path()],
            })
            .collect()
    }

    fn map_paths(&mut self, f: impl Fn(&mut PathBuf)) {
        for s in &mut self.steps {
            match s {
                Step::Rename { from, to } => {
                    f(from);
                    f(to);
                }
                Step::Copy { to } => f(to),
                Step::MakeDir { path } | Step::Mode { path, .. } | Step::Times { path, .. } => f(path),
            }
        }
    }

    /// The log with network paths where kio-fuse shows them now (it may
    /// have started again under another folder since).
    pub fn current(&self) -> Result<std::borrow::Cow<'_, UndoLog>, String> {
        let Some(old) = &self.remote_root else { return Ok(std::borrow::Cow::Borrowed(self)) };
        match crate::remote::rebase_root(old, &self.paths()) {
            None => Ok(std::borrow::Cow::Borrowed(self)),
            Some(Err(e)) => Err(e),
            Some(Ok(new)) => {
                let mut log = self.clone();
                log.map_paths(|p| {
                    if let Ok(rest) = p.strip_prefix(old) {
                        *p = new.join(rest);
                    }
                });
                log.remote_root = Some(new);
                Ok(std::borrow::Cow::Owned(log))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "op")]
pub enum Step {
    Rename { from: PathBuf, to: PathBuf },
    Copy { to: PathBuf },
    MakeDir { path: PathBuf },
    Mode { path: PathBuf, old: u32 },
    Times { path: PathBuf, modified: Option<i64>, accessed: Option<i64> },
}

#[derive(Debug, Default)]
pub struct Report {
    pub renamed: usize,
    pub failed: Vec<(PathBuf, String)>,
    pub undo: UndoLog,
    /// Where each file of the batch ended up, by its old path.
    pub moved: HashMap<PathBuf, PathBuf>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Renames what `plan` made ready, then changes attributes and timestamps
/// of every file of it (renamed or not) as Special says. Items in error
/// are left alone.
pub fn execute(items: &[Item], rules: &Rules) -> Report {
    let mut report = Report {
        undo: UndoLog {
            when: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    let copy = rules.location.mode == LocationMode::Copy;
    let ready: Vec<&Item> = items.iter().filter(|i| i.status == Status::Ready).collect();

    // Deepest first, so a folder's contents go before the folder; each
    // depth in two passes (to a temporary name, then the new name) when
    // names are swapped within the batch.
    let mut by_depth: Vec<&Item> = ready.clone();
    by_depth.sort_by_key(|i| std::cmp::Reverse(i.from.components().count()));
    let sources: HashSet<&Path> = ready.iter().map(|i| i.from.as_path()).collect();
    let mut i = 0;
    while i < by_depth.len() {
        let depth = by_depth[i].from.components().count();
        let mut j = i;
        while j < by_depth.len() && by_depth[j].from.components().count() == depth {
            j += 1;
        }
        let level = &by_depth[i..j];
        let two_pass = !copy && level.iter().any(|it| sources.contains(it.to.as_path()) || is_case_change(it));
        let mut staged: Vec<(&Item, PathBuf)> = Vec::new();
        for (k, item) in level.iter().enumerate() {
            if let Err(e) = prepare_target(item, rules, &mut report.undo) {
                report.failed.push((item.from.clone(), e));
                continue;
            }
            if copy {
                match copy_any(&item.from, &item.to) {
                    Ok(()) => {
                        report.undo.steps.push(Step::Copy { to: item.to.clone() });
                        report.moved.insert(item.from.clone(), item.to.clone());
                        report.renamed += 1;
                    }
                    Err(e) => report.failed.push((item.from.clone(), e.to_string())),
                }
            } else if two_pass {
                let tmp = temp_name(&item.from, k);
                match move_any(&item.from, &tmp) {
                    Ok(()) => {
                        report.undo.steps.push(Step::Rename { from: item.from.clone(), to: tmp.clone() });
                        staged.push((item, tmp));
                    }
                    Err(e) => report.failed.push((item.from.clone(), e.to_string())),
                }
            } else {
                match move_any(&item.from, &item.to) {
                    Ok(()) => {
                        report.undo.steps.push(Step::Rename { from: item.from.clone(), to: item.to.clone() });
                        report.moved.insert(item.from.clone(), item.to.clone());
                        report.renamed += 1;
                    }
                    Err(e) => report.failed.push((item.from.clone(), e.to_string())),
                }
            }
        }
        for (item, tmp) in staged {
            match move_any(&tmp, &item.to) {
                Ok(()) => {
                    report.undo.steps.push(Step::Rename { from: tmp, to: item.to.clone() });
                    report.moved.insert(item.from.clone(), item.to.clone());
                    report.renamed += 1;
                }
                Err(e) => {
                    // Back to its own name if it can go.
                    let back = move_any(&tmp, &item.from);
                    if back.is_ok() {
                        report.undo.steps.push(Step::Rename { from: tmp, to: item.from.clone() });
                    }
                    report.failed.push((item.from.clone(), e.to_string()));
                }
            }
        }
        i = j;
    }

    // Attributes and timestamps, on every file of the batch that isn't in
    // error (copied ones on the copy).
    let s = &rules.special;
    let wants_mode = s.read_only != Tri::Keep || s.executable != Tri::Keep;
    let wants_times = s.modified != Stamp::default() || s.accessed != Stamp::default();
    let wants_hidden = s.hidden != Tri::Keep;
    if wants_mode || wants_times || wants_hidden {
        for item in items.iter().filter(|i| !i.status.is_error()) {
            if report.failed.iter().any(|(p, _)| *p == item.from) {
                continue;
            }
            let mut path = report.moved.get(&item.from).cloned().unwrap_or_else(|| item.from.clone());
            let Ok(info) = FileInfo::read(&path, Path::new("/")) else {
                continue;
            };
            if wants_mode {
                if let Err(e) = set_mode(&path, info.mode, s.read_only, s.executable, &mut report.undo) {
                    report.failed.push((item.from.clone(), e.to_string()));
                }
            }
            if wants_times {
                if let Err(e) = set_times(&path, &info, s, &mut report.undo) {
                    report.failed.push((item.from.clone(), e.to_string()));
                }
            }
            if wants_hidden {
                match set_hidden(&path, s.hidden, &mut report.undo) {
                    Ok(p) => {
                        path = p;
                        report.moved.insert(item.from.clone(), path.clone());
                    }
                    Err(e) => report.failed.push((item.from.clone(), e.to_string())),
                }
            }
        }
    }
    report
}

fn is_case_change(item: &Item) -> bool {
    item.from != item.to
        && item.from.parent() == item.to.parent()
        && item.from.to_string_lossy().to_lowercase() == item.to.to_string_lossy().to_lowercase()
}

/// Makes the folders the new name needs (and clears the way when
/// overwriting is allowed).
fn prepare_target(item: &Item, rules: &Rules, undo: &mut UndoLog) -> Result<(), String> {
    if let Some(parent) = item.to.parent() {
        if !parent.exists() {
            if !rules.options.make_folders && rules.location.mode == LocationMode::None {
                return Err(format!("{} does not exist", parent.display()));
            }
            let mut missing = Vec::new();
            let mut p = parent;
            while !p.exists() {
                missing.push(p.to_path_buf());
                match p.parent() {
                    Some(q) => p = q,
                    None => break,
                }
            }
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            for m in missing.into_iter().rev() {
                undo.steps.push(Step::MakeDir { path: m });
            }
        }
    }
    if rules.options.overwrite && !same_file(&item.from, &item.to) {
        if let Ok(md) = std::fs::symlink_metadata(&item.to) {
            if md.is_dir() {
                return Err(format!("{} is a folder: not overwritten", item.to.display()));
            }
            std::fs::remove_file(&item.to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn temp_name(from: &Path, k: usize) -> PathBuf {
    let dir = from.parent().unwrap_or(Path::new("."));
    let mut n = 0;
    loop {
        let p = dir.join(format!(".renom-{}-{k}-{n}.tmp", std::process::id()));
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

/// Renames, or moves between file systems by copying.
fn move_any(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(to).is_ok() && !same_file(from, to) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        ));
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) => {
            // EXDEV: another file system.
            copy_any(from, to)?;
            if std::fs::symlink_metadata(from)?.is_dir() {
                std::fs::remove_dir_all(from)
            } else {
                std::fs::remove_file(from)
            }
        }
        Err(e) => Err(e),
    }
}

fn copy_any(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        ));
    }
    let md = std::fs::symlink_metadata(from)?;
    if md.is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
    }
    if md.is_dir() {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_any(&e.path(), &to.join(e.file_name()))?;
        }
        std::fs::set_permissions(to, md.permissions())?;
        Ok(())
    } else {
        std::fs::copy(from, to)?;
        let mtime = filetime::FileTime::from_last_modification_time(&md);
        let atime = filetime::FileTime::from_last_access_time(&md);
        let _ = filetime::set_file_times(to, atime, mtime);
        Ok(())
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32, ro: Tri, exec: Tri, undo: &mut UndoLog) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::symlink_metadata(path)?.is_symlink() {
        return Ok(());
    }
    let mut m = mode & 0o7777;
    match ro {
        Tri::Keep => {}
        Tri::Set => m &= !0o222,
        Tri::Clear => m |= 0o200,
    }
    match exec {
        Tri::Keep => {}
        // Execute for whoever may read.
        Tri::Set => m |= (m & 0o444) >> 2,
        Tri::Clear => m &= !0o111,
    }
    if m != mode & 0o7777 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(m))?;
        undo.steps.push(Step::Mode {
            path: path.to_path_buf(),
            old: mode & 0o7777,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(path: &Path, _mode: u32, ro: Tri, _exec: Tri, _undo: &mut UndoLog) -> std::io::Result<()> {
    let mut p = std::fs::metadata(path)?.permissions();
    match ro {
        Tri::Keep => return Ok(()),
        Tri::Set => p.set_readonly(true),
        Tri::Clear => p.set_readonly(false),
    }
    std::fs::set_permissions(path, p)
}

fn set_times(path: &Path, info: &FileInfo, s: &crate::rules::Special, undo: &mut UndoLog) -> std::io::Result<()> {
    use chrono::TimeZone;
    let to_ft = |t: NaiveDateTime| {
        let secs = chrono::Local
            .from_local_datetime(&t)
            .earliest()
            .map(|d| d.timestamp())
            .unwrap_or_else(|| t.and_utc().timestamp());
        filetime::FileTime::from_unix_time(secs, 0)
    };
    let md = std::fs::symlink_metadata(path)?;
    let old_m = filetime::FileTime::from_last_modification_time(&md);
    let old_a = filetime::FileTime::from_last_access_time(&md);
    let m = new_stamp(info, &s.modified, info.modified).map(to_ft).unwrap_or(old_m);
    let a = new_stamp(info, &s.accessed, info.accessed).map(to_ft).unwrap_or(old_a);
    if m == old_m && a == old_a {
        return Ok(());
    }
    filetime::set_symlink_file_times(path, a, m)?;
    undo.steps.push(Step::Times {
        path: path.to_path_buf(),
        modified: Some(old_m.unix_seconds()),
        accessed: Some(old_a.unix_seconds()),
    });
    Ok(())
}

/// Hidden on Linux is a dot in front of the name.
fn set_hidden(path: &Path, hidden: Tri, undo: &mut UndoLog) -> std::io::Result<PathBuf> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let new = match hidden {
        Tri::Set if !name.starts_with('.') => format!(".{name}"),
        Tri::Clear if name.starts_with('.') => name.trim_start_matches('.').to_string(),
        _ => return Ok(path.to_path_buf()),
    };
    if new.is_empty() {
        return Ok(path.to_path_buf());
    }
    let to = path.with_file_name(new);
    move_any(path, &to)?;
    undo.steps.push(Step::Rename {
        from: path.to_path_buf(),
        to: to.clone(),
    });
    Ok(to)
}

/// Undoes a renaming: each step reversed, last first. Returns what could
/// not be undone.
pub fn undo(log: &UndoLog) -> Vec<(PathBuf, String)> {
    let log = match log.current() {
        Ok(l) => l,
        Err(e) => return vec![(log.remote_root.clone().unwrap_or_default(), e)],
    };
    let mut failed = Vec::new();
    for step in log.steps.iter().rev() {
        let r: Result<(), (PathBuf, String)> = match step {
            Step::Rename { from, to } => move_any(to, from).map_err(|e| (to.clone(), e.to_string())),
            Step::Copy { to } => {
                let r = match std::fs::symlink_metadata(to) {
                    Ok(md) if md.is_dir() => std::fs::remove_dir_all(to),
                    Ok(_) => std::fs::remove_file(to),
                    Err(e) => Err(e),
                };
                r.map_err(|e| (to.clone(), e.to_string()))
            }
            Step::MakeDir { path } => {
                // Only if nothing else went in.
                let _ = std::fs::remove_dir(path);
                Ok(())
            }
            Step::Mode { path, old } => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(*old))
                        .map_err(|e| (path.clone(), e.to_string()))
                }
                #[cfg(not(unix))]
                {
                    let _ = (path, old);
                    Ok(())
                }
            }
            Step::Times { path, modified, accessed } => {
                let md = std::fs::symlink_metadata(path);
                match md {
                    Ok(md) => {
                        let m = modified
                            .map(|s| filetime::FileTime::from_unix_time(s, 0))
                            .unwrap_or_else(|| filetime::FileTime::from_last_modification_time(&md));
                        let a = accessed
                            .map(|s| filetime::FileTime::from_unix_time(s, 0))
                            .unwrap_or_else(|| filetime::FileTime::from_last_access_time(&md));
                        filetime::set_symlink_file_times(path, a, m).map_err(|e| (path.clone(), e.to_string()))
                    }
                    Err(e) => Err((path.clone(), e.to_string())),
                }
            }
        };
        if let Err(e) = r {
            failed.push(e);
        }
    }
    failed
}

/// A shell script that undoes the renaming (Create Undo Batch File).
pub fn undo_script(log: &UndoLog) -> String {
    let log = log.current().unwrap_or(std::borrow::Cow::Borrowed(log));
    let q = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"));
    let mut out = format!(
        "#!/bin/sh\n# Undoes the renaming Renom did on {}.\nset -e\n",
        log.when
    );
    for step in log.steps.iter().rev() {
        match step {
            Step::Rename { from, to } => out += &format!("mv -n -- {} {}\n", q(to), q(from)),
            Step::Copy { to } => out += &format!("rm -r -- {}\n", q(to)),
            Step::MakeDir { path } => out += &format!("rmdir -- {} || true\n", q(path)),
            Step::Mode { path, old } => out += &format!("chmod {:o} -- {}\n", old, q(path)),
            Step::Times { path, modified, .. } => {
                if let Some(m) = modified {
                    out += &format!("touch -h -m -d @{m} -- {}\n", q(path));
                }
            }
        }
    }
    out
}

/// Where Renom keeps its state (the undo log): `$RENOM_HOME`, else
/// `$XDG_STATE_HOME/renom`, else `~/.local/state/renom`.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("RENOM_HOME") {
        return Some(PathBuf::from(h));
    }
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("renom"))
}

pub fn save_undo(log: &UndoLog) -> std::io::Result<()> {
    let mut log = log.clone();
    log.remote_root = log.paths().into_iter().find_map(crate::remote::root_of);
    let dir = state_dir().ok_or_else(|| std::io::Error::other("no home folder"))?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("undo.json"), serde_json::to_vec_pretty(&log)?)
}

pub fn load_undo() -> Option<UndoLog> {
    let data = std::fs::read(state_dir()?.join("undo.json")).ok()?;
    serde_json::from_slice(&data).ok()
}

pub fn clear_undo() {
    if let Some(d) = state_dir() {
        let _ = std::fs::remove_file(d.join("undo.json"));
    }
}

/// Appends what was renamed to a log file (Log Renaming Activity).
pub fn append_log(path: &Path, title: &str, pairs: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "== {} {title}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"))?;
    for (a, b) in pairs {
        writeln!(f, "{} -> {}", a.display(), b.display())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{CaseMode, Placement};

    fn setup(names: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for n in names {
            std::fs::write(dir.path().join(n), n.as_bytes()).unwrap();
        }
        dir
    }

    fn run(dir: &Path, names: &[&str], rules: &Rules) -> (Vec<Item>, Report) {
        let files: Vec<FileInfo> = names
            .iter()
            .map(|n| FileInfo::read(&dir.join(n), dir).unwrap())
            .collect();
        let refs: Vec<&FileInfo> = files.iter().collect();
        let c = rules.compile().unwrap();
        let mut counter = crate::rules::Counter::default();
        let new: Vec<NewName> = refs.iter().map(|f| c.new_name(f, &mut counter, None)).collect();
        let items = plan(&refs, &new, rules);
        let report = execute(&items, rules);
        (items, report)
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn renames_and_undoes() {
        let d = setup(&["a.txt", "b.txt"]);
        let mut r = Rules::default();
        r.case.mode = CaseMode::Upper;
        let (_, rep) = run(d.path(), &["a.txt", "b.txt"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(rep.renamed, 2);
        assert_eq!(listing(d.path()), ["A.txt", "B.txt"]);
        assert!(undo(&rep.undo).is_empty());
        assert_eq!(listing(d.path()), ["a.txt", "b.txt"]);
    }

    #[test]
    fn swapped_names_go_through_temporary_ones() {
        let d = setup(&["1.txt", "2.txt", "3.txt"]);
        let mut r = Rules::default();
        r.name.mode = crate::rules::NameMode::Remove;
        r.numbering.mode = Placement::Prefix;
        r.numbering.start = 2;
        let (items, rep) = run(d.path(), &["1.txt", "2.txt", "3.txt"], &r);
        assert!(items.iter().all(|i| i.status == Status::Ready), "{items:?}");
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(listing(d.path()), ["2.txt", "3.txt", "4.txt"]);
        assert_eq!(std::fs::read(d.path().join("4.txt")).unwrap(), b"3.txt");
        undo(&rep.undo);
        assert_eq!(std::fs::read(d.path().join("1.txt")).unwrap(), b"1.txt");
        assert_eq!(listing(d.path()), ["1.txt", "2.txt", "3.txt"]);
    }

    #[test]
    fn conflicts_are_found_and_prevented() {
        let d = setup(&["a1.txt", "a2.txt", "taken.txt", "x.txt"]);
        let mut r = Rules::default();
        r.remove.digits = true;
        let (items, rep) = run(d.path(), &["a1.txt", "a2.txt"], &r);
        assert_eq!(items[0].status, Status::Ready);
        assert_eq!(items[1].status, Status::Duplicate);
        assert_eq!(rep.renamed, 1);
        // A file outside the batch already has the name.
        let mut r = Rules::default();
        r.name.mode = crate::rules::NameMode::Fixed;
        r.name.fixed = "taken".into();
        let (items, _) = run(d.path(), &["x.txt"], &r);
        assert_eq!(items[0].status, Status::Exists);
        r.options.prevent_duplicates = true;
        r.options.duplicate_format = "%name% (%count00%)".into();
        let (items, rep) = run(d.path(), &["x.txt"], &r);
        assert!(rep.ok());
        assert!(items[0].adjusted);
        assert!(d.path().join("taken (01).txt").exists());
    }

    #[test]
    fn invalid_names() {
        assert!(check_name("", false).is_some());
        assert!(check_name("a/b", false).is_some());
        assert!(check_name("a/b", true).is_none());
        assert!(check_name("../b", true).is_some());
        assert!(check_name("..", false).is_some());
        assert!(check_name(&"x".repeat(256), false).is_some());
        assert!(check_name("fine name.txt", false).is_none());
    }

    #[test]
    fn make_folders_and_copy_to_location() {
        let d = setup(&["a.txt"]);
        let mut r = Rules::default();
        r.options.make_folders = true;
        r.add.prefix = "sub/".into();
        let (_, rep) = run(d.path(), &["a.txt"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert!(d.path().join("sub/a.txt").exists());
        undo(&rep.undo);
        assert_eq!(listing(d.path()), ["a.txt"]);

        let out = tempfile::tempdir().unwrap();
        let mut r = Rules::default();
        r.location.mode = LocationMode::Copy;
        r.location.path = out.path().join("new").to_string_lossy().into_owned();
        r.add.suffix = "-copy".into();
        let (_, rep) = run(d.path(), &["a.txt"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert!(d.path().join("a.txt").exists());
        assert!(out.path().join("new/a-copy.txt").exists());
        undo(&rep.undo);
        assert!(!out.path().join("new").exists());
    }

    #[test]
    fn folders_and_their_contents_together() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("dir")).unwrap();
        std::fs::write(d.path().join("dir/f.txt"), b"").unwrap();
        let mut r = Rules::default();
        r.case.mode = CaseMode::Upper;
        let (_, rep) = run(d.path(), &["dir", "dir/f.txt"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert!(d.path().join("DIR/F.txt").exists());
        assert!(undo(&rep.undo).is_empty());
        assert!(d.path().join("dir/f.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn attributes_and_timestamps() {
        use std::os::unix::fs::PermissionsExt;
        let d = setup(&["a.sh"]);
        let p = d.path().join("a.sh");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut r = Rules::default();
        r.special.executable = Tri::Set;
        r.special.read_only = Tri::Set;
        r.special.modified = Stamp {
            mode: StampMode::Fixed,
            value: "2020-01-02 03:04:05".into(),
            delta: "1 01:00:00".into(),
        };
        let (_, rep) = run(d.path(), &["a.sh"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        let md = std::fs::metadata(&p).unwrap();
        assert_eq!(md.permissions().mode() & 0o777, 0o555);
        let info = FileInfo::read(&p, d.path()).unwrap();
        assert_eq!(info.modified.unwrap().to_string(), "2020-01-03 04:04:05");
        undo(&rep.undo);
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o644);
    }

    #[test]
    fn deltas() {
        assert_eq!(parse_delta("2"), Some(Duration::days(2)));
        assert_eq!(parse_delta("-1 02:00:00"), Some(-(Duration::days(1) + Duration::hours(2))));
        assert_eq!(parse_delta("00:30"), Some(Duration::minutes(30)));
        assert_eq!(parse_delta("x"), None);
    }

    #[test]
    fn undo_script_reverses() {
        let log = UndoLog {
            when: "now".into(),
            steps: vec![Step::Rename { from: "/a/it's".into(), to: "/a/b".into() }],
            ..Default::default()
        };
        assert!(undo_script(&log).contains(r"mv -n -- '/a/b' '/a/it'\''s'"));
    }
}
