//! Renaming for real: the new names checked (no two the same, none taken,
//! none impossible), then the files renamed, moved or copied, their
//! attributes and timestamps changed as Special (14) says, and a log kept
//! to undo it all.

use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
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
    let copy = rules.location.mode == LocationMode::Copy;
    let (base_location, no_location) = match rules.location.mode {
        LocationMode::None => (None, None),
        _ if rules.location.path.trim().is_empty() => (None, Some("New Location has no folder".to_string())),
        _ if crate::remote::is_url(&rules.location.path) => {
            (None, Some("New Location takes a folder, not an address".to_string()))
        }
        _ => {
            let p = expand_home(&rules.location.path);
            let p = std::path::absolute(&p).unwrap_or(p);
            let why = (p.exists() && !p.is_dir()).then(|| format!("{} is not a folder", p.display()));
            (Some(p), why)
        }
    };
    let mut items: Vec<Item> = files
        .iter()
        .zip(names)
        .map(|(f, n)| {
            let own = n.location.as_deref().filter(|l| !l.is_empty());
            let dir = match (own, &base_location) {
                // From the script; one not from the root, from its own folder.
                (Some(l), _) => folder_of(&f.path).join(expand_home(l)),
                (_, Some(l)) => l.clone(),
                _ => f.path.parent().map(Path::to_path_buf).unwrap_or_default(),
            };
            // A name that isn't changed stays byte for byte what it was,
            // even one that isn't Unicode (which `name` can't quite show).
            let raw = f.path.file_name().filter(|_| n.name == f.name && !n.name.is_empty());
            let to = match raw {
                Some(raw) => dir.join(raw),
                None => dir.join(&n.name),
            };
            let problem = n
                .error
                .clone()
                .or_else(|| no_location.clone().filter(|_| own.is_none()))
                .or_else(|| raw.is_none().then(|| check_name(&n.name, opts.make_folders)).flatten())
                .or_else(|| {
                    (f.is_dir && to != f.path && inside(&f.path, &to)).then(|| "a folder can't go inside itself".into())
                });
            let (to, status) = match problem {
                Some(why) => (f.path.clone(), Status::Invalid(why)),
                None if !copy && to == f.path => (to, Status::Unchanged),
                None => (to, Status::Ready),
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

    // The places the batch frees, those it keeps, and those it takes (by
    // which file; usize::MAX for one that keeps its name).
    let mut leaving: HashSet<PathBuf> = HashSet::new();
    let mut staying: HashSet<PathBuf> = HashSet::new();
    let mut taken: HashMap<PathBuf, usize> = HashMap::new();
    for i in &items {
        match i.status {
            Status::Unchanged => {
                taken.insert(i.from.clone(), usize::MAX);
            }
            Status::Ready if !copy => {
                leaving.insert(i.from.clone());
            }
            _ => {
                staying.insert(i.from.clone());
            }
        }
    }
    let wanted: Vec<PathBuf> = items.iter().map(|i| i.to.clone()).collect();
    let mut queue: VecDeque<usize> = (0..items.len()).filter(|&i| items[i].status == Status::Ready).collect();
    while let Some(idx) = queue.pop_front() {
        let from = items[idx].from.clone();
        let occupied = |to: &Path| -> Option<Status> {
            if taken.contains_key(to) {
                return Some(Status::Duplicate);
            }
            if staying.contains(to) {
                return Some(Status::Exists);
            }
            let there = std::fs::symlink_metadata(to).ok()?;
            let free = if same_file(&from, to) {
                !copy
            } else {
                leaving.contains(to) || (opts.overwrite && !there.is_dir())
            };
            (!free).then_some(Status::Exists)
        };
        let mut to = wanted[idx].clone();
        let mut problem = occupied(&to);
        let mut adjusted = false;
        if problem.is_some() && opts.prevent_duplicates {
            for n in 1..=99 {
                let candidate = with_counter(&wanted[idx], &opts.duplicate_format, n, items[idx].is_dir);
                let name = candidate.file_name().unwrap_or_default().to_string_lossy();
                if check_name(&name, false).is_none() && occupied(&candidate).is_none() {
                    to = candidate;
                    problem = None;
                    adjusted = true;
                    break;
                }
            }
        }
        let item = &mut items[idx];
        item.adjusted = adjusted;
        match problem {
            None if to == from => {
                // The counter led back to the name it has.
                item.to = to;
                item.status = Status::Unchanged;
                leaving.remove(&from);
                taken.insert(from, usize::MAX);
            }
            None => {
                item.to = to.clone();
                taken.insert(to, idx);
            }
            Some(s) => {
                item.to = to;
                item.status = s;
                // It stays where it is after all: whoever was to have its
                // name must look again.
                leaving.remove(&from);
                if let Some(other) = taken.remove(&from) {
                    queue.push_front(other);
                }
                staying.insert(from);
            }
        }
    }
    items
}

/// Whether `to` lies below the folder `dir` (which can't then become it).
fn inside(dir: &Path, to: &Path) -> bool {
    if to.starts_with(dir) {
        return true;
    }
    if to.parent() == dir.parent() {
        return false;
    }
    // Links and `..` seen through, as far as `to` exists yet.
    let Some(name) = dir.file_name() else { return true };
    let Ok(real) = folder_of(dir).canonicalize() else { return false };
    to.ancestors()
        .skip(1)
        .find_map(|p| p.canonicalize().ok())
        .is_some_and(|p| p.starts_with(real.join(name)))
}

/// The folder holding `p`: `.` for a name alone.
fn folder_of(p: &Path) -> &Path {
    match p.parent() {
        Some(q) if !q.as_os_str().is_empty() => q,
        _ => Path::new("."),
    }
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
    let mut s = format;
    for zeros in (2..=4).rev() {
        let tag = format!("%count{}%", "0".repeat(zeros));
        s = s.replace(&tag, &format!("{n:0zeros$}"));
    }
    s = s
        .replace("%counta%", &crate::text::to_letters(n as u64, false))
        .replace("%countA%", &crate::text::to_letters(n as u64, true))
        .replace("%count%", &n.to_string())
        .replace("%name%", &stem);
    if !ext.is_empty() {
        s = format!("{s}.{ext}");
    }
    to.with_file_name(s)
}

/// Whether two paths are one entry of a folder (as `a` and `A` are where
/// case doesn't count), not two links to the same data.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
            (Ok(x), Ok(y)) => {
                x.dev() == y.dev() && x.ino() == y.ino() && (a == b || x.is_dir() || x.nlink() <= 1)
            }
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a == b
    }
}

pub fn expand_home(p: &str) -> PathBuf {
    if p == "~" || p.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(p[1..].trim_start_matches('/'));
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
    base.checked_add_signed(parse_delta(&s.delta).unwrap_or_default())
        .filter(writable)
}

/// Whether a date is one to give a file or write in a name: in a year of
/// four digits.
pub(crate) fn writable(t: &NaiveDateTime) -> bool {
    use chrono::Datelike;
    (0..=9999).contains(&t.year())
}

/// What is wrong with a timestamp rule as written, if anything.
pub fn stamp_problem(s: &Stamp) -> Option<String> {
    if s.mode == StampMode::Fixed && parse_time(&s.value).is_none() {
        return Some(if s.value.trim().is_empty() {
            "no time given (YYYY-MM-DD HH:MM:SS)".into()
        } else {
            format!("“{}” is not a time (YYYY-MM-DD HH:MM:SS)", s.value)
        });
    }
    if !s.delta.trim().is_empty() && parse_delta(&s.delta).is_none() {
        return Some(format!("“{}” is not a number of days, or HH:MM:SS", s.delta));
    }
    None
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
    let mut total = Duration::try_days(days.parse().ok()?)?;
    if let Some(t) = time {
        let parts: Vec<i64> = t.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let (h, m, sec) = match parts.as_slice() {
            [h, m, s] => (*h, *m, *s),
            [h, m] => (*h, *m, 0),
            _ => return None,
        };
        for part in [Duration::try_hours(h)?, Duration::try_minutes(m)?, Duration::try_seconds(sec)?] {
            total = total.checked_add(&part)?;
        }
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
    /// What `path` was called before the renaming, by way of whatever
    /// temporary names it had.
    pub fn original(&self, path: &Path) -> PathBuf {
        let mut at = path.to_path_buf();
        for s in self.steps.iter().rev() {
            if let Step::Rename { from, to } = s {
                match at.strip_prefix(to) {
                    Ok(rest) if rest.as_os_str().is_empty() => at = from.clone(),
                    Ok(rest) => at = from.join(rest),
                    Err(_) => {}
                }
            }
        }
        at
    }

    fn paths(&self) -> Vec<&Path> {
        self.steps
            .iter()
            .flat_map(|s| match s {
                Step::Rename { from, to } => vec![from.as_path(), to.as_path()],
                Step::Copy { to, source } => {
                    std::iter::once(to.as_path()).chain(source.as_ref().map(|s| s.from.as_path())).collect()
                }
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
                Step::Copy { to, source } => {
                    f(to);
                    if let Some(s) = source {
                        f(&mut s.from);
                    }
                }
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
    Rename {
        #[serde(with = "path_text")]
        from: PathBuf,
        #[serde(with = "path_text")]
        to: PathBuf,
    },
    Copy {
        #[serde(with = "path_text")]
        to: PathBuf,
        /// Missing in the logs of older builds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<Source>,
    },
    MakeDir {
        #[serde(with = "path_text")]
        path: PathBuf,
    },
    Mode {
        #[serde(with = "path_text")]
        path: PathBuf,
        old: u32,
    },
    /// The times before, in seconds and the nanoseconds past them.
    Times {
        #[serde(with = "path_text")]
        path: PathBuf,
        modified: Option<i64>,
        accessed: Option<i64>,
        #[serde(default)]
        modified_ns: u32,
        #[serde(default)]
        accessed_ns: u32,
    },
}

/// Where a copy came from and how the renaming left it: undoing deletes the
/// copy only if nothing is lost with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    #[serde(with = "path_text")]
    pub from: PathBuf,
    /// See `seal`.
    pub seal: String,
}

/// A path in the log: text, or its bytes for a name that isn't Unicode
/// (JSON has no other way to say it, and the log must keep it exactly).
mod path_text {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::path::{Path, PathBuf};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Text {
        Text(String),
        Bytes(Vec<u8>),
    }

    pub fn serialize<S: Serializer>(p: &Path, s: S) -> Result<S::Ok, S::Error> {
        #[cfg(unix)]
        if p.to_str().is_none() {
            use std::os::unix::ffi::OsStrExt;
            return Text::Bytes(p.as_os_str().as_bytes().to_vec()).serialize(s);
        }
        Text::Text(p.to_string_lossy().into_owned()).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(match Text::deserialize(d)? {
            Text::Text(t) => PathBuf::from(t),
            #[cfg(unix)]
            Text::Bytes(b) => {
                use std::os::unix::ffi::OsStringExt;
                PathBuf::from(std::ffi::OsString::from_vec(b))
            }
            #[cfg(not(unix))]
            Text::Bytes(b) => PathBuf::from(String::from_utf8_lossy(&b).into_owned()),
        })
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub renamed: usize,
    /// Files whose attributes, timestamps or hiding were changed.
    pub changed: usize,
    pub failed: Vec<(PathBuf, String)>,
    pub undo: UndoLog,
    /// Where each file of the batch ended up, by its old path.
    pub moved: HashMap<PathBuf, PathBuf>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }

    /// The files renamed, old path and new, in the batch's order.
    pub fn pairs(&self, items: &[Item]) -> Vec<(PathBuf, PathBuf)> {
        items
            .iter()
            .filter_map(|i| self.moved.get(&i.from).map(|to| (i, to)))
            .filter(|(i, to)| i.status == Status::Ready || i.from.file_name() != to.file_name())
            .map(|(i, to)| (i.from.clone(), to.clone()))
            .collect()
    }
}

/// Every move made, in order, to tell where a path is by now (a folder
/// renamed takes what is in it along).
#[derive(Default)]
struct Moves {
    log: Vec<(PathBuf, PathBuf)>,
    by_old: HashMap<PathBuf, Vec<usize>>,
}

impl Moves {
    fn push(&mut self, from: PathBuf, to: PathBuf) {
        self.by_old.entry(from.clone()).or_default().push(self.log.len());
        self.log.push((from, to));
    }

    /// Where what was at `path` before the renaming is now.
    fn now(&self, path: &Path) -> PathBuf {
        let mut p = path.to_path_buf();
        let mut since = 0;
        loop {
            let next = p
                .ancestors()
                .filter_map(|a| self.by_old.get(a)?.iter().copied().find(|&i| i >= since))
                .min();
            let Some(i) = next else { return p };
            let (old, new) = &self.log[i];
            p = match p.strip_prefix(old) {
                Ok(rest) if !rest.as_os_str().is_empty() => new.join(rest),
                _ => new.clone(),
            };
            since = i + 1;
        }
    }

    /// Where a file of the batch is to go, its folder being renamed too.
    fn target(&self, item: &Item) -> PathBuf {
        let own = item.from.parent().unwrap_or(Path::new(""));
        match item.to.strip_prefix(own) {
            Ok(rest) if !rest.as_os_str().is_empty() => self.now(own).join(rest),
            _ => item.to.clone(),
        }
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
    // Deepest first, so a folder's contents go before the folder.
    let deepest = |i: &&Item| std::cmp::Reverse(i.from.components().count());
    let mut ready: Vec<&Item> = items.iter().filter(|i| i.status == Status::Ready).collect();
    ready.sort_by_key(deepest);
    let mut moves = Moves::default();
    let mut failed: HashSet<&Path> = HashSet::new();
    let batch = if rules.options.overwrite { Batch::of(items) } else { Batch::default() };

    // First, whatever has a name another file is to get makes way, under a
    // temporary one (so does a name only changing its case, which some
    // file systems take for the same).
    let mut staged: HashSet<&Path> = HashSet::new();
    if !copy {
        let targets: HashSet<&Path> = ready.iter().map(|i| i.to.as_path()).collect();
        for (k, item) in ready.iter().enumerate() {
            if !targets.contains(item.from.as_path()) && !is_case_change(item) {
                continue;
            }
            let from = moves.now(&item.from);
            let tmp = temp_name(&from, k);
            match move_any(&from, &tmp) {
                Ok(()) => {
                    report.undo.steps.push(Step::Rename { from: from.clone(), to: tmp.clone() });
                    moves.push(from, tmp);
                    staged.insert(&item.from);
                }
                Err(e) => {
                    report.failed.push((item.from.clone(), e.to_string()));
                    failed.insert(&item.from);
                }
            }
        }
    }

    // Then each to its new name.
    for item in &ready {
        if failed.contains(item.from.as_path()) {
            continue;
        }
        if copy {
            match put(&item.from, &item.to, true, rules, &batch, &mut report.undo) {
                Ok(()) => {
                    let source = Source { from: item.from.clone(), seal: String::new() };
                    report.undo.steps.push(Step::Copy { to: item.to.clone(), source: Some(source) });
                    report.moved.insert(item.from.clone(), item.to.clone());
                    report.renamed += 1;
                }
                Err(e) => {
                    report.failed.push((item.from.clone(), e));
                    failed.insert(&item.from);
                }
            }
            continue;
        }
        let (from, to) = (moves.now(&item.from), moves.target(item));
        // A file that couldn't leave keeps its name, overwriting or not.
        let r = if failed.contains(item.to.as_path()) {
            Err(format!("{} already exists", to.display()))
        } else {
            put(&from, &to, false, rules, &batch, &mut report.undo)
        };
        match r {
            Ok(()) => {
                report.undo.steps.push(Step::Rename { from: from.clone(), to: to.clone() });
                moves.push(from, to);
                report.renamed += 1;
            }
            Err(mut e) => {
                if staged.contains(item.from.as_path()) {
                    // Back to its own name, if that is still free.
                    let own = moves.now(folder_of(&item.from)).join(item.from.file_name().unwrap_or_default());
                    if move_any(&from, &own).is_ok() {
                        report.undo.steps.push(Step::Rename { from: from.clone(), to: own.clone() });
                        moves.push(from, own);
                    } else {
                        e = format!("{e}; it is called {} for now (undoing puts it back)", from.display());
                    }
                }
                report.failed.push((item.from.clone(), e));
                failed.insert(&item.from);
            }
        }
    }

    // Attributes and timestamps, on every file of the batch that isn't in
    // error (copied ones on the copy).
    let s = &rules.special;
    let wants_mode = s.read_only != Tri::Keep || s.executable != Tri::Keep;
    let wants_times = s.modified != Stamp::default() || s.accessed != Stamp::default();
    let wants_hidden = s.hidden != Tri::Keep;
    if wants_mode || wants_times || wants_hidden {
        let mut rest: Vec<&Item> = items
            .iter()
            .filter(|i| !i.status.is_error() && !failed.contains(i.from.as_path()))
            .collect();
        rest.sort_by_key(deepest);
        let mut changed: HashSet<&Path> = HashSet::new();
        // Hiding is a renaming: before the folders' times are set, or they
        // are made read-only.
        for item in rest.iter().filter(|_| wants_hidden) {
            let path = if copy { report.moved.get(&item.from).cloned().unwrap_or_default() } else { moves.now(&item.from) };
            match set_hidden(&path, s.hidden, &mut report.undo) {
                Ok(p) if p != path => {
                    changed.insert(&item.from);
                    if copy {
                        report.moved.insert(item.from.clone(), p);
                    } else {
                        moves.push(path, p);
                    }
                }
                Ok(_) => {}
                Err(e) => report.failed.push((item.from.clone(), e.to_string())),
            }
        }
        for item in rest.iter().filter(|_| wants_mode || wants_times) {
            let path = if copy { report.moved.get(&item.from).cloned().unwrap_or_default() } else { moves.now(&item.from) };
            let info = match FileInfo::read(&path, Path::new("/")) {
                Ok(info) => info,
                Err(e) => {
                    report.failed.push((item.from.clone(), e.to_string()));
                    continue;
                }
            };
            let before = report.undo.steps.len();
            if wants_mode {
                // Execute is for files: a folder without it can't be opened.
                let exec = if info.is_dir { Tri::Keep } else { s.executable };
                if let Err(e) = set_mode(&path, info.mode, s.read_only, exec, &mut report.undo) {
                    report.failed.push((item.from.clone(), e.to_string()));
                }
            }
            if wants_times {
                if let Err(e) = set_times(&path, &info, s, &mut report.undo) {
                    report.failed.push((item.from.clone(), e.to_string()));
                }
            }
            if report.undo.steps.len() > before {
                changed.insert(&item.from);
            }
        }
        report.changed = changed.len();
    }
    // The copies as they are now, to tell later if they were worked on.
    for (i, at) in Copies::of(&report.undo.steps).at {
        if let Step::Copy { source: Some(s), .. } = &mut report.undo.steps[i] {
            s.seal = seal(&at).unwrap_or_default();
        }
    }
    if !copy {
        for item in items {
            let now = moves.now(&item.from);
            if now != item.from {
                report.moved.insert(item.from.clone(), now);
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

/// The files of a renaming, which overwriting must never touch: by what
/// they are on the disk, whatever name they have by now.
#[derive(Default)]
struct Batch {
    ids: HashSet<(u64, u64)>,
}

impl Batch {
    fn of(items: &[Item]) -> Self {
        Self {
            ids: items
                .iter()
                .filter_map(|i| Self::id(&std::fs::symlink_metadata(&i.from).ok()?))
                .collect(),
        }
    }

    /// None for a file with several links: taking one away loses nothing.
    #[cfg(unix)]
    fn id(md: &std::fs::Metadata) -> Option<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        (md.nlink() <= 1).then(|| (md.dev(), md.ino()))
    }

    #[cfg(not(unix))]
    fn id(_: &std::fs::Metadata) -> Option<(u64, u64)> {
        None
    }

    fn holds(&self, md: &std::fs::Metadata) -> bool {
        Self::id(md).is_some_and(|id| self.ids.contains(&id))
    }
}

/// Moves (or copies) a file to its new place: the folders it needs made,
/// and a file in the way overwritten if that is allowed, once the new one
/// is there.
fn put(from: &Path, to: &Path, copy: bool, rules: &Rules, batch: &Batch, undo: &mut UndoLog) -> Result<(), String> {
    let parent = folder_of(to);
    if !parent.exists() {
        if !rules.options.make_folders && rules.location.mode == LocationMode::None {
            return Err(format!("{} does not exist", parent.display()));
        }
        let missing: Vec<PathBuf> = parent
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty() && !p.exists())
            .map(Path::to_path_buf)
            .collect();
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        for m in missing.into_iter().rev() {
            undo.steps.push(Step::MakeDir { path: m });
        }
    }
    let act = || if copy { copy_any(from, to) } else { move_any(from, to) }.map_err(|e| e.to_string());
    let in_the_way = match std::fs::symlink_metadata(to) {
        Ok(md) if rules.options.overwrite && !same_file(from, to) => md,
        _ => return act(),
    };
    if in_the_way.is_dir() {
        return Err(format!("{} is a folder: not overwritten", to.display()));
    }
    if batch.holds(&in_the_way) {
        return Err(format!("{} is being renamed too: not overwritten", to.display()));
    }
    let aside = temp_name(to, 0);
    std::fs::rename(to, &aside).map_err(|e| e.to_string())?;
    match act() {
        Ok(()) => {
            if let Err(e) = std::fs::remove_file(&aside) {
                log::warn!("{}, overwritten, is left over: {e}", aside.display());
            }
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::rename(&aside, to);
            Err(e)
        }
    }
}

fn temp_name(from: &Path, k: usize) -> PathBuf {
    let dir = from.parent().unwrap_or(Path::new(""));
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
    let times = |to: &Path| {
        let mtime = filetime::FileTime::from_last_modification_time(&md);
        let atime = filetime::FileTime::from_last_access_time(&md);
        let _ = filetime::set_file_times(to, atime, mtime);
    };
    if md.is_dir() {
        std::fs::create_dir(to)?;
        let contents = || -> std::io::Result<()> {
            for e in std::fs::read_dir(from)? {
                let e = e?;
                copy_any(&e.path(), &to.join(e.file_name()))?;
            }
            std::fs::set_permissions(to, md.permissions())
        };
        // Half a copy is no use: all of it, or none.
        contents().inspect_err(|_| {
            let _ = std::fs::remove_dir_all(to);
        })?;
        times(to);
        Ok(())
    } else if !md.is_file() {
        // Reading a pipe or a device would never end.
        Err(std::io::Error::other(format!("{} is not an ordinary file: it can't be copied", from.display())))
    } else {
        std::fs::copy(from, to).inspect_err(|_| {
            let _ = std::fs::remove_file(to);
        })?;
        times(to);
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
        filetime::FileTime::from_unix_time(secs, t.and_utc().timestamp_subsec_nanos().min(999_999_999))
    };
    let md = std::fs::symlink_metadata(path)?;
    let old_m = filetime::FileTime::from_last_modification_time(&md);
    let old_a = filetime::FileTime::from_last_access_time(&md);
    let new = |stamp: &Stamp, current, old| {
        if stamp.mode == StampMode::Keep && stamp.delta.trim().is_empty() {
            return Ok(old);
        }
        new_stamp(info, stamp, current)
            .map(to_ft)
            .ok_or_else(|| std::io::Error::other("the new time is not one a file can have"))
    };
    let m = new(&s.modified, info.modified, old_m)?;
    let a = new(&s.accessed, info.accessed, old_a)?;
    if m == old_m && a == old_a {
        return Ok(());
    }
    filetime::set_symlink_file_times(path, a, m)?;
    undo.steps.push(Step::Times {
        path: path.to_path_buf(),
        modified: Some(old_m.unix_seconds()),
        accessed: Some(old_a.unix_seconds()),
        modified_ns: old_m.nanoseconds(),
        accessed_ns: old_a.nanoseconds(),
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

/// The copies a log tells of: where each is by the end (hiding renames
/// it), and which later steps were done to it.
#[derive(Default)]
struct Copies {
    /// By the copy's step.
    at: BTreeMap<usize, PathBuf>,
    /// By the later step, the copy's.
    of: HashMap<usize, usize>,
}

impl Copies {
    fn of(steps: &[Step]) -> Self {
        let mut copies = Self::default();
        let mut here: HashMap<&Path, usize> = HashMap::new();
        for (i, step) in steps.iter().enumerate() {
            let copy = match step {
                Step::Copy { to, .. } => {
                    here.insert(to, i);
                    continue;
                }
                Step::Rename { from, to } => here.remove(from.as_path()).inspect(|&c| {
                    here.insert(to, c);
                }),
                Step::Mode { path, .. } | Step::Times { path, .. } => here.get(path.as_path()).copied(),
                Step::MakeDir { .. } => None,
            };
            if let Some(c) = copy {
                copies.of.insert(i, c);
            }
        }
        copies.at = here.into_iter().map(|(p, i)| (i, p.to_path_buf())).collect();
        copies
    }
}

/// A file as it is now, or a folder with all that is in it: names, sizes and
/// modification times, as a hash.
fn seal(path: &Path) -> std::io::Result<String> {
    use sha1::{Digest, Sha1};
    fn add(h: &mut Sha1, path: &Path) -> std::io::Result<()> {
        let md = std::fs::symlink_metadata(path)?;
        if md.is_dir() {
            let mut names = std::fs::read_dir(path)?.map(|e| Ok(e?.file_name())).collect::<std::io::Result<Vec<_>>>()?;
            names.sort();
            h.update(b"(");
            for n in names {
                h.update(n.as_encoded_bytes());
                h.update(b"/");
                add(h, &path.join(n))?;
            }
            h.update(b")");
            return Ok(());
        }
        let m = filetime::FileTime::from_last_modification_time(&md);
        h.update(format!("{} {}.{:09} ", md.len(), m.unix_seconds(), m.nanoseconds()));
        if md.is_symlink() {
            h.update(std::fs::read_link(path)?.as_os_str().as_encoded_bytes());
        }
        Ok(())
    }
    let mut h = Sha1::new();
    add(&mut h, path)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Why undoing must leave a copy alone, if it must: it holds something
/// that is nowhere else.
fn why_keep(copy: &Path, source: Option<&Source>) -> Option<String> {
    // (Nothing there: its step will say so.)
    std::fs::symlink_metadata(copy).ok()?;
    let Some(s) = source else {
        return Some("kept, as there is no telling whether it has changed since it was copied".into());
    };
    if seal(copy).is_ok_and(|now| now == s.seal) {
        let all = within(copy, &s.from, &|_, _| Ok(true)).unwrap_or(false);
        return (!all).then(|| format!("kept, as what it was copied from is gone ({})", s.from.display()));
    }
    // Only touched, or on a file system that rounds the times?
    let same = within(copy, &s.from, &same_contents).unwrap_or(false);
    (!same).then(|| "kept, as it has changed since it was copied".into())
}

/// Whether all that is in `copy` is in `from` too, by name and kind, each
/// file as `same` has it.
fn within(copy: &Path, from: &Path, same: &dyn Fn(&Path, &Path) -> std::io::Result<bool>) -> std::io::Result<bool> {
    let (a, b) = (std::fs::symlink_metadata(copy)?.file_type(), std::fs::symlink_metadata(from)?.file_type());
    if a != b {
        return Ok(false);
    }
    if a.is_symlink() {
        return Ok(std::fs::read_link(copy)? == std::fs::read_link(from)?);
    }
    if !a.is_dir() {
        return same(copy, from);
    }
    for e in std::fs::read_dir(copy)? {
        let name = e?.file_name();
        if !within(&copy.join(&name), &from.join(&name), same)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_contents(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (Vec::new(), Vec::new());
    loop {
        x.clear();
        y.clear();
        a.by_ref().take(1 << 20).read_to_end(&mut x)?;
        b.by_ref().take(1 << 20).read_to_end(&mut y)?;
        if x != y {
            return Ok(false);
        }
        if x.is_empty() {
            return Ok(true);
        }
    }
}

/// Undoes a renaming: each step reversed, last first. Returns what could
/// not be undone, and the copies kept as they have been worked on since.
pub fn undo(log: &UndoLog) -> Vec<(PathBuf, String)> {
    undo_steps(log).0
}

/// Undoes a renaming, and keeps in the log only what could not be undone
/// (nothing left: no log). Returns that.
pub fn undo_saved(log: &UndoLog) -> Vec<(PathBuf, String)> {
    let (failed, rest) = undo_steps(log);
    if rest.steps.is_empty() {
        clear_undo();
    } else if rest.steps.len() < log.steps.len() {
        if let Err(e) = save_undo(&rest) {
            log::warn!("could not keep the undo log: {e}");
        }
    }
    failed
}

/// `undo`, with the log of the steps still to undo.
fn undo_steps(log: &UndoLog) -> (Vec<(PathBuf, String)>, UndoLog) {
    let log = match log.current() {
        Ok(l) => l,
        Err(e) => return (vec![(log.remote_root.clone().unwrap_or_default(), e)], log.clone()),
    };
    let mut failed = Vec::new();
    let mut left: BTreeSet<usize> = BTreeSet::new();
    // The files at a place a step just undone put them, by that step: of a
    // file that went by a temporary name, both steps are undone or neither.
    let mut back_at: HashMap<&Path, usize> = HashMap::new();
    // Before any step is undone: setting a time back would hide a change.
    let copies = Copies::of(&log.steps);
    let mut keep: HashSet<usize> = HashSet::new();
    for (&i, at) in &copies.at {
        let Step::Copy { source, .. } = &log.steps[i] else { continue };
        if let Some(why) = why_keep(at, source.as_ref()) {
            keep.insert(i);
            failed.push((at.clone(), why));
        }
    }
    for (idx, step) in log.steps.iter().enumerate().rev() {
        // A copy that is kept stays just as it is, and is done with.
        if keep.contains(copies.of.get(&idx).unwrap_or(&idx)) {
            continue;
        }
        let r: Result<(), (PathBuf, String)> = match step {
            Step::Rename { from, to } => match move_any(to, from) {
                Ok(()) => {
                    back_at.remove(to.as_path());
                    back_at.insert(from, idx);
                    Ok(())
                }
                Err(e) => {
                    let mut at = to;
                    if let Some(&before) = back_at.get(to.as_path()) {
                        if let Step::Rename { to: again, .. } = &log.steps[before] {
                            if move_any(to, again).is_ok() {
                                left.insert(before);
                                at = again;
                            }
                        }
                    }
                    Err((at.clone(), e.to_string()))
                }
            },
            Step::Copy { to, .. } => {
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
            Step::Times { path, modified, accessed, modified_ns, accessed_ns } => {
                let md = std::fs::symlink_metadata(path);
                match md {
                    Ok(md) => {
                        let m = modified
                            .map(|s| filetime::FileTime::from_unix_time(s, *modified_ns))
                            .unwrap_or_else(|| filetime::FileTime::from_last_modification_time(&md));
                        let a = accessed
                            .map(|s| filetime::FileTime::from_unix_time(s, *accessed_ns))
                            .unwrap_or_else(|| filetime::FileTime::from_last_access_time(&md));
                        filetime::set_symlink_file_times(path, a, m).map_err(|e| (path.clone(), e.to_string()))
                    }
                    Err(e) => Err((path.clone(), e.to_string())),
                }
            }
        };
        if let Err(e) = r {
            failed.push(e);
            left.insert(idx);
        }
    }
    let rest = UndoLog {
        steps: left.into_iter().map(|i| log.steps[i].clone()).collect(),
        ..log.into_owned()
    };
    (failed, rest)
}

/// A path as one word of a shell script.
fn shell_word(p: &Path) -> String {
    #[cfg(unix)]
    if p.to_str().is_none() {
        // Not Unicode: its bytes, as printf writes them.
        use std::os::unix::ffi::OsStrExt;
        let bytes: String = p
            .as_os_str()
            .as_bytes()
            .iter()
            .map(|&b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'_' | b'-' | b' ' => (b as char).to_string(),
                b => format!("\\{b:03o}"),
            })
            .collect();
        return format!("\"$(printf -- '{bytes}')\"");
    }
    format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"))
}

/// A shell script that undoes the renaming (Create Undo Batch File).
pub fn undo_script(log: &UndoLog) -> String {
    let log = log.current().unwrap_or(std::borrow::Cow::Borrowed(log));
    let q = shell_word;
    let mut out = format!(
        "#!/bin/sh\n# Undoes the renaming Renom did on {}.\nset -e\n",
        log.when
    );
    let stamp = |secs: i64, ns: u32| {
        // touch reads -1.5 as a second and a half before 1970, not after -1.
        if secs < 0 || ns == 0 { format!("@{secs}") } else { format!("@{secs}.{ns:09}") }
    };
    let line = |step: &Step| match step {
        Step::Rename { from, to } => format!("mv -n -- {} {}\n", q(to), q(from)),
        Step::Copy { to, .. } => format!("rm -r -- {}\n", q(to)),
        Step::MakeDir { path } => format!("rmdir -- {} 2>/dev/null || true\n", q(path)),
        Step::Mode { path, old } => format!("chmod {:o} -- {}\n", old, q(path)),
        Step::Times { path, modified, accessed, modified_ns, accessed_ns } => {
            let touch = |which: &str, secs: &Option<i64>, ns: u32| {
                secs.map(|s| format!("touch -h {which} -d {} -- {}\n", stamp(s, ns), q(path))).unwrap_or_default()
            };
            touch("-m", modified, *modified_ns) + &touch("-a", accessed, *accessed_ns)
        }
    };
    let copies = Copies::of(&log.steps);
    let mut done_to: HashMap<usize, String> = HashMap::new();
    for (i, step) in log.steps.iter().enumerate().rev() {
        if let Some(&copy) = copies.of.get(&i) {
            *done_to.entry(copy).or_default() += &line(step);
            continue;
        }
        let Step::Copy { to, source } = step else {
            out += &line(step);
            continue;
        };
        // A copy goes only while it is the same as what it was made from.
        let at = q(copies.at.get(&i).unwrap_or(to));
        let (same, why) = match source {
            Some(s) => (
                format!("[ -L {at} ] || diff -r -- {} {at} >/dev/null 2>&1", q(&s.from)),
                "it differs from what it was copied from",
            ),
            None => ("false".into(), "there is no telling whether it has changed since it was copied"),
        };
        out += &format!(
            "if {same}; then\n{}{}else\n  printf '%s: kept, as {why}\\n' {at}\nfi\n",
            done_to.remove(&i).unwrap_or_default(),
            line(step),
        );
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
    // Written whole before it takes the old one's place.
    let new = dir.join(format!("undo.json.{}", std::process::id()));
    std::fs::write(&new, serde_json::to_vec_pretty(&log)?)?;
    std::fs::rename(&new, dir.join("undo.json"))
}

pub fn load_undo() -> Option<UndoLog> {
    let data = std::fs::read(state_dir()?.join("undo.json")).ok()?;
    serde_json::from_slice(&data).ok()
}

/// Whether there is a renaming to undo.
pub fn has_undo() -> bool {
    state_dir().is_some_and(|d| d.join("undo.json").is_file())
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

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| format!("({name}: {e})"))
    }

    /// Runs a renaming by pairs of names (each file holds its old name).
    fn pairs(dir: &Path, pairs: &[(&str, &str)], change: impl Fn(&mut Rules)) -> (Vec<Item>, Report) {
        let mut r = Rules::default();
        r.pairs = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        r.options.file_ext_in_name = true;
        r.options.folder_ext_in_name = true;
        change(&mut r);
        run(dir, &pairs.iter().map(|(a, _)| *a).collect::<Vec<_>>(), &r)
    }

    #[test]
    fn overwriting_never_takes_a_file_of_the_batch() {
        let names = ["1", "2", "3", "4"];
        let d = setup(&names);
        let (_, rep) = pairs(d.path(), &[("1", "2"), ("2", "3"), ("3", "4")], |r| r.options.overwrite = true);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(listing(d.path()), ["2", "3", "4"]);
        assert_eq!([read(d.path(), "2"), read(d.path(), "3"), read(d.path(), "4")], ["1", "2", "3"]);

        // b can't leave (c has z first): a must not land on it.
        let d = setup(&["a", "b", "c", "z"]);
        let (items, rep) = pairs(d.path(), &[("c", "z"), ("b", "z"), ("a", "b")], |r| r.options.overwrite = true);
        assert_eq!(items[1].status, Status::Duplicate);
        assert_eq!(items[2].status, Status::Exists);
        assert_eq!(listing(d.path()), ["a", "b", "z"]);
        assert_eq!([read(d.path(), "a"), read(d.path(), "b"), read(d.path(), "z")], ["a", "b", "c"]);
        assert_eq!(rep.renamed, 1);
    }

    #[test]
    fn a_file_in_the_way_is_kept_when_the_move_fails() {
        let d = setup(&["a", "b"]);
        let mut r = Rules::default();
        r.options.overwrite = true;
        let item = Item {
            from: d.path().join("gone"),
            to: d.path().join("b"),
            is_dir: false,
            status: Status::Ready,
            adjusted: false,
        };
        assert!(!execute(&[item], &r).ok());
        assert_eq!(listing(d.path()), ["a", "b"]);
        assert_eq!(read(d.path(), "b"), "b");
    }

    #[test]
    fn a_name_that_stays_taken_stops_those_after_it() {
        let d = setup(&["a", "b", "c", "z"]);
        let (items, rep) = pairs(d.path(), &[("a", "b"), ("b", "c"), ("c", "z")], |_| {});
        assert!(items.iter().all(|i| i.status == Status::Exists), "{items:?}");
        assert_eq!((rep.renamed, rep.failed.len()), (0, 0));
        // Prevent Duplicates finds each another name instead.
        let (items, rep) = pairs(d.path(), &[("a", "b"), ("b", "c"), ("c", "z")], |r| r.options.prevent_duplicates = true);
        assert!(rep.ok() && items[2].adjusted && !items[0].adjusted, "{items:?}");
        assert_eq!(listing(d.path()), ["b", "c", "z", "z_1"]);
        assert_eq!(read(d.path(), "z_1"), "c");
    }

    #[test]
    fn the_counter_may_lead_back_to_the_name_it_has() {
        let d = setup(&["x", "x_1"]);
        let (items, rep) = pairs(d.path(), &[("x_1", "x")], |r| r.options.prevent_duplicates = true);
        assert_eq!(items[0].status, Status::Unchanged);
        assert_eq!((rep.renamed, listing(d.path())), (0, vec!["x".to_string(), "x_1".into()]));
    }

    #[test]
    fn a_name_freed_in_a_folder_further_up() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/x"), "deep").unwrap();
        std::fs::write(d.path().join("y"), "y").unwrap();
        let item = |a: &str, b: &str| Item {
            from: d.path().join(a),
            to: d.path().join(b),
            is_dir: a == "sub",
            status: Status::Ready,
            adjusted: false,
        };
        let items = [item("sub/x", "y"), item("y", "z"), item("sub", "SUB")];
        let rep = execute(&items, &Rules::default());
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(listing(d.path()), ["SUB", "y", "z"]);
        assert_eq!([read(d.path(), "y"), read(d.path(), "z")], ["deep", "y"]);
        assert!(undo(&rep.undo).is_empty());
        assert_eq!([read(d.path(), "y"), read(d.path(), "sub/x")], ["y", "deep"]);
    }

    #[test]
    fn swapped_folders_take_their_contents_along() {
        let d = tempfile::tempdir().unwrap();
        for n in ["a", "b"] {
            std::fs::create_dir(d.path().join(n)).unwrap();
            std::fs::write(d.path().join(n).join("f"), n).unwrap();
            std::fs::write(d.path().join(n).join("same"), n).unwrap();
        }
        let mut r = Rules::default();
        r.pairs = vec![("a".into(), "b".into()), ("b".into(), "a".into()), ("f".into(), "g".into())];
        r.special.modified = Stamp { mode: StampMode::Fixed, value: "2020-01-02".into(), delta: String::new() };
        let (_, rep) = run(d.path(), &["a", "b", "a/f", "a/same", "b/f", "b/same"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!([read(d.path(), "b/g"), read(d.path(), "a/g")], ["a", "b"]);
        assert_eq!(rep.moved[&d.path().join("a/f")], d.path().join("b/g"));
        assert_eq!(rep.moved[&d.path().join("a/same")], d.path().join("b/same"));
        assert_eq!(rep.changed, 6);
        for n in ["a", "b", "a/g", "a/same", "b/g", "b/same"] {
            let info = FileInfo::read(&d.path().join(n), d.path()).unwrap();
            assert_eq!(info.modified.unwrap().to_string(), "2020-01-02 00:00:00", "{n}");
        }
        assert!(undo(&rep.undo).is_empty());
        assert_eq!([read(d.path(), "a/f"), read(d.path(), "b/f")], ["a", "b"]);
    }

    #[test]
    fn copying_and_moving_that_cannot_be() {
        let d = setup(&["a.txt"]);
        std::fs::create_dir_all(d.path().join("dir/sub")).unwrap();
        let mut r = Rules::default();
        // Nowhere to go.
        for mode in [LocationMode::Move, LocationMode::Copy] {
            r.location.mode = mode;
            let (items, rep) = run(d.path(), &["a.txt"], &r);
            assert!(matches!(items[0].status, Status::Invalid(_)));
            assert!(rep.undo.steps.is_empty());
        }
        // A copy over itself, even with overwriting on.
        r.location.path = d.path().to_string_lossy().into_owned();
        r.options.overwrite = true;
        let (items, _) = run(d.path(), &["a.txt"], &r);
        assert_eq!(items[0].status, Status::Exists);
        assert_eq!(read(d.path(), "a.txt"), "a.txt");
        r.options.prevent_duplicates = true;
        let (_, rep) = run(d.path(), &["a.txt"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(read(d.path(), "a_1.txt"), "a.txt");
        // Moved where it is: nothing to do.
        r.location.mode = LocationMode::Move;
        let (items, _) = run(d.path(), &["a.txt"], &r);
        assert_eq!(items[0].status, Status::Unchanged);
        // A folder into itself.
        for mode in [LocationMode::Move, LocationMode::Copy] {
            r.location.mode = mode;
            for to in ["dir", "dir/sub", "dir/sub/../sub/new"] {
                r.location.path = d.path().join(to).to_string_lossy().into_owned();
                let (items, _) = run(d.path(), &["dir"], &r);
                assert!(matches!(items[0].status, Status::Invalid(_)), "{to}");
            }
        }
        assert_eq!(listing(&d.path().join("dir/sub")), [""; 0]);
    }

    #[test]
    fn names_alone_are_in_this_folder() {
        assert_eq!(folder_of(Path::new("a.txt")), Path::new("."));
        assert_eq!(folder_of(Path::new("d/a.txt")), Path::new("d"));
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand_home("~"), Path::new(&home));
        assert_eq!(expand_home("~/x"), Path::new(&home).join("x"));
        assert_eq!(expand_home("~x"), Path::new("~x"));
    }

    #[cfg(unix)]
    #[test]
    fn links_to_the_same_data_are_files_of_their_own() {
        let d = setup(&["a"]);
        std::fs::hard_link(d.path().join("a"), d.path().join("b")).unwrap();
        let (items, _) = pairs(d.path(), &[("a", "b")], |_| {});
        assert_eq!(items[0].status, Status::Exists);
        let (_, rep) = pairs(d.path(), &[("a", "b"), ("b", "c")], |_| {});
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(listing(d.path()), ["b", "c"]);
    }

    #[cfg(unix)]
    #[test]
    fn names_that_are_not_unicode() {
        use std::os::unix::ffi::OsStrExt;
        let d = setup(&["a"]);
        let odd = d.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9.txt"));
        std::fs::write(&odd, "odd").unwrap();
        let files = [FileInfo::read(&odd, d.path()).unwrap(), FileInfo::read(&d.path().join("a"), d.path()).unwrap()];
        let refs: Vec<&FileInfo> = files.iter().collect();
        let plan_with = |r: &Rules| plan(&refs, &refs.iter().map(|f| r.compile().unwrap().new_name(f, &mut Default::default(), None)).collect::<Vec<_>>(), r);
        assert_eq!(plan_with(&Rules::default())[0].status, Status::Unchanged);
        let mut r = Rules::default();
        r.add.prefix = "x".into();
        let rep = execute(&plan_with(&r), &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        // The log is kept, and has the name's very bytes.
        let json = serde_json::to_string(&rep.undo).unwrap();
        let log: UndoLog = serde_json::from_str(&json).unwrap();
        assert_eq!(log, rep.undo);
        assert!(undo_script(&log).contains(r"caf\351.txt"));
        assert!(undo(&log).is_empty());
        assert_eq!(std::fs::read(&odd).unwrap(), b"odd");
    }

    #[test]
    fn logs_of_earlier_versions_are_read() {
        let log: UndoLog = serde_json::from_str(
            r#"{"when":"x","steps":[{"op":"rename","from":"/a","to":"/b"},{"op":"times","path":"/b","modified":5,"accessed":null}]}"#,
        )
        .unwrap();
        assert_eq!(log.steps[0], Step::Rename { from: "/a".into(), to: "/b".into() });
        assert!(matches!(log.steps[1], Step::Times { modified: Some(5), accessed: None, modified_ns: 0, .. }));
    }

    #[test]
    fn what_could_not_be_undone_can_be_later() {
        let d = setup(&["1", "2", "3"]);
        let (_, rep) = pairs(d.path(), &[("1", "2"), ("2", "4"), ("3", "5")], |_| {});
        assert!(rep.ok());
        // Another file has taken 2's old name... which is 1's new one, so
        // it is put in 1's way instead.
        std::fs::write(d.path().join("1"), "new").unwrap();
        let (failed, rest) = undo_steps(&rep.undo);
        assert!(!failed.is_empty());
        // Nothing is left under a temporary name.
        assert!(listing(d.path()).iter().all(|n| !n.starts_with('.')), "{:?}", listing(d.path()));
        assert_eq!(read(d.path(), "3"), "3");
        std::fs::remove_file(d.path().join("1")).unwrap();
        let (failed, rest) = undo_steps(&rest);
        assert!(failed.is_empty() && rest.steps.is_empty(), "{failed:?}");
        assert_eq!([read(d.path(), "1"), read(d.path(), "2"), read(d.path(), "3")], ["1", "2", "3"]);
    }

    #[test]
    fn times_to_the_nanosecond() {
        let d = setup(&["a"]);
        let p = d.path().join("a");
        let old = filetime::FileTime::from_unix_time(1_600_000_000, 123_456_789);
        filetime::set_file_times(&p, old, old).unwrap();
        let mut r = Rules::default();
        r.special.accessed = Stamp { mode: StampMode::Fixed, value: "2020-01-02".into(), delta: String::new() };
        let (_, rep) = run(d.path(), &["a"], &r);
        let md = std::fs::metadata(&p).unwrap();
        assert_eq!(filetime::FileTime::from_last_modification_time(&md), old);
        assert_ne!(filetime::FileTime::from_last_access_time(&md), old);
        undo(&rep.undo);
        let md = std::fs::metadata(&p).unwrap();
        assert_eq!(filetime::FileTime::from_last_access_time(&md), old);
        assert!(undo_script(&rep.undo).contains("touch -h -a -d @1600000000.123456789 --"));
    }

    #[test]
    fn times_out_of_reach() {
        for huge in ["999999999", "-999999999", "99999999999999", "9223372036854775807", "0 9999999999999999:00"] {
            let mut r = Rules::default();
            r.special.modified.delta = huge.into();
            r.auto_date.mode = Placement::Suffix;
            r.auto_date.source = crate::rules::DateSource::ModifiedNew;
            r.auto_date.offset = i32::MAX;
            let d = setup(&["a"]);
            if stamp_problem(&r.special.modified).is_some() {
                assert!(r.compile().is_err());
                continue;
            }
            let (_, rep) = run(d.path(), &["a"], &r);
            assert_eq!(rep.failed.len(), 1, "{huge}");
            assert_eq!(listing(d.path()), ["a"]);
        }
        let stamp = |mode, value: &str, delta: &str| Stamp { mode, value: value.into(), delta: delta.into() };
        assert!(stamp_problem(&stamp(StampMode::Fixed, "", "")).is_some());
        assert!(stamp_problem(&stamp(StampMode::Fixed, "soon", "")).is_some());
        assert!(stamp_problem(&stamp(StampMode::Keep, "soon", "-1 02:00")).is_none());
        assert!(stamp_problem(&stamp(StampMode::Keep, "", "a day")).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_stays_open_without_execute() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("dir")).unwrap();
        let mut r = Rules::default();
        r.special.executable = Tri::Clear;
        r.special.hidden = Tri::Set;
        let (_, rep) = run(d.path(), &["dir"], &r);
        assert!(rep.ok(), "{:?}", rep.failed);
        assert_eq!(std::fs::metadata(d.path().join(".dir")).unwrap().permissions().mode() & 0o100, 0o100);
        assert_eq!(rep.changed, 1);
    }

    #[cfg(feature = "js")]
    #[test]
    fn a_script_that_fails_renames_nothing() {
        let d = setup(&["a", "b"]);
        let mut r = Rules::default();
        r.add.prefix = "x".into();
        r.special.javascript = "if (name == 'xa') newName = nothere;".into();
        let (items, _) = run(d.path(), &["a", "b"], &r);
        assert!(matches!(&items[0].status, Status::Invalid(why) if why.contains("nothere")), "{:?}", items[0]);
        assert_eq!(listing(d.path()), ["a", "xb"]);
    }

    /// Undoing a copy, by Renom or by its script, takes away only what is
    /// still somewhere else.
    #[cfg(unix)]
    #[test]
    fn undoing_a_copy_loses_no_work() {
        let names = ["same", "edited", "touched", "orphan", "link", "dir", "added", "emptied"];
        let left = ["added", "added/f", "added/mine", "edited", "emptied", "emptied/f", "orphan"];
        for (script, special) in [(false, false), (false, true), (true, false), (true, true)] {
            let d = setup(&names[..4]);
            let (here, new) = (d.path(), d.path().join("new"));
            std::os::unix::fs::symlink("nowhere", here.join("link")).unwrap();
            for n in &names[5..] {
                std::fs::create_dir(here.join(n)).unwrap();
                std::fs::write(here.join(n).join("f"), n).unwrap();
            }
            let mut r = Rules::default();
            r.location.mode = LocationMode::Copy;
            r.location.path = new.to_string_lossy().into_owned();
            if special {
                // Undoing these first would hide that a copy was edited.
                r.special.modified = Stamp { mode: StampMode::Fixed, value: "2020-01-02 03:04:05".into(), ..Default::default() };
                r.special.read_only = Tri::Set;
                r.special.hidden = Tri::Set;
            }
            let (_, rep) = run(here, &names, &r);
            assert!(rep.ok(), "{:?}", rep.failed);
            // The log as it is kept.
            let log: UndoLog = serde_json::from_slice(&serde_json::to_vec(&rep.undo).unwrap()).unwrap();
            assert_eq!(log, rep.undo);

            let at = |n: &str| new.join(if special { format!(".{n}") } else { n.into() });
            use std::os::unix::fs::PermissionsExt;
            for n in &names[5..] {
                std::fs::set_permissions(at(n), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            for n in ["edited", "touched"] {
                std::fs::remove_file(at(n)).unwrap();
            }
            std::fs::write(at("edited"), "EDITED").unwrap();
            std::fs::write(at("touched"), "touched").unwrap();
            std::fs::remove_file(here.join("orphan")).unwrap();
            std::fs::write(at("added").join("mine"), "mine").unwrap();
            std::fs::remove_file(here.join("emptied/f")).unwrap();
            let edited = std::fs::metadata(at("edited")).unwrap().modified().unwrap();

            if script {
                let out = std::process::Command::new("sh").arg("-c").arg(undo_script(&log)).output().unwrap();
                assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
                assert_eq!(String::from_utf8_lossy(&out.stdout).matches(": kept, as").count(), 4, "{out:?}");
            } else {
                let (failed, rest) = undo_steps(&log);
                let mut kept: Vec<_> = failed.iter().map(|(p, _)| p.clone()).collect();
                kept.sort();
                assert_eq!(kept, ["added", "edited", "emptied", "orphan"].map(at));
                assert!(failed.iter().all(|(_, why)| why.starts_with("kept, as")), "{failed:?}");
                assert!(rest.steps.is_empty(), "{:?}", rest.steps);
            }
            let mut there: Vec<PathBuf> = contents(&new).into_keys().collect();
            there.sort();
            let want = left.map(|p| match p.split_once('/') {
                Some((dir, f)) => at(dir).join(f),
                None => at(p),
            });
            assert_eq!(there, want, "script: {script}, special: {special}");
            assert_eq!(std::fs::read(at("edited")).unwrap(), b"EDITED");
            assert_eq!(std::fs::metadata(at("edited")).unwrap().modified().unwrap(), edited);
        }
    }

    /// A log of an older build doesn't say what a copy was made from.
    #[test]
    fn a_copy_of_an_older_log_is_kept() {
        let d = setup(&["a"]);
        let a = d.path().join("a");
        let json = serde_json::json!({ "when": "", "steps": [{ "op": "copy", "to": a }] });
        let log: UndoLog = serde_json::from_value(json).unwrap();
        assert_eq!(undo(&log).len(), 1);
        assert!(undo_script(&log).starts_with("#!/bin/sh") && undo_script(&log).contains("if false; then"));
        assert!(a.exists());
    }

    /// Every file below `dir`, by its path, with what is in it.
    fn contents(dir: &Path) -> std::collections::BTreeMap<PathBuf, String> {
        let mut out = std::collections::BTreeMap::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.insert(p.clone(), "(folder)".into());
                out.extend(contents(&p));
            } else {
                out.insert(p.clone(), std::fs::read_to_string(&p).unwrap());
            }
        }
        out
    }

    /// Batches of all kinds (chains, swaps, folders with their contents,
    /// moves, copies, overwriting, counters), few names among many files: what
    /// was planned is what happens, no file is lost, and undoing puts all
    /// back.
    #[test]
    fn random_renamings_lose_nothing() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        const NAMES: [&str; 6] = ["a", "b", "c", "d", "A", "e"];
        for round in 0..400 {
            let d = tempfile::tempdir().unwrap();
            let root = d.path();
            // Some files and folders, two folders deep.
            let mut dirs = vec![root.to_path_buf()];
            let mut all = Vec::new();
            let mut k = 0;
            while k < dirs.len() {
                let dir = dirs[k].clone();
                for n in NAMES.iter().take(5) {
                    let p = dir.join(n);
                    match roll(6) {
                        0 if k < 4 => {
                            std::fs::create_dir(&p).unwrap();
                            dirs.push(p.clone());
                        }
                        0..=3 => std::fs::write(&p, format!("{}", p.strip_prefix(root).unwrap().display())).unwrap(),
                        _ => continue,
                    }
                    all.push(p);
                }
                k += 1;
            }
            let before = contents(root);
            let mut rules = Rules::default();
            rules.options.overwrite = roll(3) == 0;
            rules.options.prevent_duplicates = roll(3) == 0;
            rules.location.mode = [LocationMode::None, LocationMode::None, LocationMode::Move, LocationMode::Copy][roll(4)];
            // (a new folder, or one of the batch's own)
            let place = if roll(2) == 0 { root.join("new/place") } else { dirs[roll(dirs.len())].clone() };
            rules.location.path = place.to_string_lossy().into_owned();
            let batch: Vec<FileInfo> =
                all.iter().filter(|_| roll(3) > 0).map(|p| FileInfo::read(p, root).unwrap()).collect();
            let names: Vec<NewName> = batch
                .iter()
                .map(|_| NewName { name: NAMES[roll(6)].into(), ..Default::default() })
                .collect();
            let files: Vec<&FileInfo> = batch.iter().collect();
            let items = plan(&files, &names, &rules);
            let rep = execute(&items, &rules);
            let after = contents(root);
            let what = || format!("round {round}: {rules:?}\n{items:#?}\n{before:#?}\n{after:#?}\n{:#?}", rep.failed);
            let copy = rules.location.mode == LocationMode::Copy;

            assert!(rep.ok(), "{}", what());
            assert!(!after.keys().any(|p| p.to_string_lossy().contains(".renom-")), "{}", what());
            let mut moves: HashMap<&Path, &Path> = HashMap::new();
            for i in &items {
                let now = rep.moved.get(&i.from).unwrap_or(&i.from);
                assert!(copy || rep.undo.original(now) == i.from, "{} {}", i.from.display(), what());
                assert_eq!(after.get(now), before.get(&i.from), "{} {}", i.from.display(), what());
                if i.status == Status::Ready {
                    assert_eq!(now.file_name(), i.to.file_name(), "{}", what());
                    moves.insert(&i.to, &i.from);
                } else if copy {
                    assert!(!rep.moved.contains_key(&i.from), "{}", what());
                }
            }
            // Nothing is gone but what was overwritten, of files not in it.
            let mut left: Vec<&String> = after.values().collect();
            for (p, was) in before.iter().filter(|(_, c)| *c != "(folder)") {
                match left.iter().position(|c| *c == was) {
                    Some(at) => {
                        left.remove(at);
                    }
                    None => {
                        assert!(rules.options.overwrite && moves.contains_key(p.as_path()), "{} {}", p.display(), what());
                        assert!(!items.iter().any(|i| i.from == *p), "{} {}", p.display(), what());
                    }
                }
            }
            let failed = undo(&rep.undo);
            assert!(failed.is_empty(), "{failed:?} {}", what());
            let back = contents(root);
            for (p, was) in &before {
                assert!(
                    back.get(p) == Some(was) || (rules.options.overwrite && moves.contains_key(p.as_path())),
                    "{} {back:#?} {}",
                    p.display(),
                    what()
                );
            }
            assert!(back.keys().all(|p| before.contains_key(p)), "{back:#?} {}", what());
        }
    }
}
