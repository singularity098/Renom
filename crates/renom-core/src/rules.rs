//! The renaming rules: every panel of the window (and every option of the
//! command line) as one serialisable value, and the code that turns a file's
//! name into its new name.
//!
//! The steps run in this order: imported rename
//! pairs, RegEx (1), Name (2), Replace (3), Special's character
//! translations (14), Case (4), Remove (5), Move/Copy (6), Add (7),
//! Auto Date (8), Append Folder Name (9), Numbering (10), Extension (11),
//! and Special's JavaScript (14) last. Filters (12) choose the files
//! listed; New Location (13) and Special's attributes and timestamps act
//! when renaming.
//!
//! Every panel but Extension works on the name without its extension,
//! unless the options say the extension is part of the name.

use chrono::{Datelike, Duration, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::files::FileInfo;
use crate::text::{self, Replacement};

/// Everything Renom can be told: a preset (favourite) file holds one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Rules {
    pub regex: RegexRule,
    pub name: NameRule,
    pub replace: ReplaceRule,
    pub case: CaseRule,
    pub remove: RemoveRule,
    pub move_copy: MoveCopyRule,
    pub add: AddRule,
    pub auto_date: AutoDateRule,
    pub folder: FolderRule,
    pub numbering: NumberingRule,
    pub extension: ExtensionRule,
    pub filters: Filters,
    pub location: Location,
    pub special: Special,
    pub options: Options,
    /// Imported rename pairs: an old name (or full path), any case, and its
    /// new name.
    pub pairs: Vec<(String, String)>,
}

// ------------------------------------------------------------------ panels

/// RegEx (1).
///
/// Classic expressions (the default) give the replacement alone where the
/// expression matches: text outside the match is dropped, so `(.*)` is
/// often wanted at the end. Version 2 copies the text outside the match,
/// replaces the first match (every match with `/g` after the expression;
/// `/i` ignores case) and takes several expressions separated by `(?X)`.
/// Simple expressions use `%1` … `%9` for any run of text.
///
/// In the replacement `\1` (or `$1`) is a group; `\U` and `\L` put what
/// follows in capitals or small letters until `\E`; `\u` and `\l` the next
/// letter only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RegexRule {
    pub pattern: String,
    pub replace: String,
    /// Match against the whole name, extension included.
    pub include_ext: bool,
    pub simple: bool,
    pub v2: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameMode {
    #[default]
    Keep,
    /// The name erased (the other panels build a new one).
    Remove,
    /// The name replaced by the text given.
    Fixed,
    /// The name written backwards.
    Reverse,
}

/// Name (2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct NameRule {
    pub mode: NameMode,
    pub fixed: String,
}

/// Replace (3): plain text replaced wherever it occurs. Several at once are
/// separated by `|` (`1|2` with `3|4`; `1|2` with `3` replaces both with 3;
/// `\|` is a `|` itself). A position written first, between backslashes,
/// picks one occurrence: `\first\`, `\last\`, `\start\`, `\end\`,
/// `\second\` … `\ninth\`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ReplaceRule {
    pub find: String,
    pub with: String,
    pub match_case: bool,
    /// Only the first occurrence.
    pub first: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaseMode {
    #[default]
    Same,
    Lower,
    Upper,
    /// Each Word Capitalised.
    Title,
    /// Each Word Capitalised but the Small Words (a, of, the…), unless first
    /// or last.
    TitleEnhanced,
    /// The first letter after each full stop capitalised.
    Sentence,
    /// iNVERTED: each letter's case swapped.
    Invert,
}

/// Case (4). Exceptions are separated by colons: text always written as
/// given there (`PHP:ASP:doc`, spaces count: `: book :`); for Title
/// Enhanced also `$word` (another small word), `$WORD` (always capitals),
/// `<clear>` (no default small words) and `<ic>` (words in capitals left
/// alone); for every case `<rnup>` and `<rnlo>` (roman numerals in capitals
/// or small letters).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CaseRule {
    pub mode: CaseMode,
    pub except: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Crop {
    #[default]
    None,
    /// Everything before the text taken away (the text kept).
    Before,
    /// Everything after the text taken away (the text kept).
    After,
    /// The text taken away, `*` in it standing for anything: `[*]` takes
    /// out the brackets and what's between them.
    Special,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeadDots {
    #[default]
    None,
    /// A leading `.`.
    One,
    /// A leading `..`.
    Two,
    /// Every leading dot.
    All,
}

/// Remove (5).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RemoveRule {
    /// The first n characters.
    pub first: u32,
    /// The last n characters.
    pub last: u32,
    /// From the `from`th to the `to`th character (counted from 1, both
    /// taken); 0 for `to`: to the end.
    pub from: u32,
    pub to: u32,
    /// Each of these characters, wherever it is.
    pub chars: String,
    /// These words (separated by spaces), where they stand as words.
    pub words: String,
    pub crop: Crop,
    pub crop_text: String,
    /// All digits 0–9.
    pub digits: bool,
    /// All letters ("Chars").
    pub letters: bool,
    /// Symbols ("Sym."): anything but letters, digits and spaces.
    pub symbols: bool,
    /// Characters beyond ASCII ("High").
    pub high: bool,
    /// Accents taken off their letters (é → e), the letters kept.
    pub accents: bool,
    /// Spaces at either end.
    pub trim: bool,
    /// Double spaces made single ("D/S").
    pub double_spaces: bool,
    pub lead_dots: LeadDots,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartSource {
    #[default]
    None,
    CopyFirst,
    CopyLast,
    MoveFirst,
    MoveLast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartTarget {
    #[default]
    None,
    Start,
    End,
    /// After `pos` characters.
    Position,
}

/// Move/Copy (6): some characters at one end of the name copied or moved to
/// the start, the end or a position, `sep` between.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct MoveCopyRule {
    pub source: PartSource,
    pub count: u32,
    pub target: PartTarget,
    pub pos: i32,
    pub sep: String,
}

/// Add (7). The texts may hold tags: `%ma` `%mo` (camera make, model),
/// `%a` `%e` `%f` `%xb` `%c` (aperture, exposure, focal length, exposure
/// bias, comments), `%r` `%l` `%t` `%k` (MP3 artist, album, title, track),
/// `%z` (size), `<removed>` (what Remove took), `<clip>` (the clipboard),
/// `<(hash:md5)>` (also crc32, sha1, sha256), `<(exif:Model)>` (any EXIF
/// tag; `$` before it formats a date as Auto Date does, `#` keeps only its
/// number), and text round a tag inside `<…>` is left out with an empty
/// tag: `<(exif:Make) - >`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AddRule {
    pub prefix: String,
    /// Put after `at` characters (negative: counted from the end).
    pub insert: String,
    pub at: i32,
    pub suffix: String,
    /// A space before each capital letter but the first, unless there is
    /// one already: `MyHoliday Photos` → `My Holiday Photos`.
    pub word_space: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Placement {
    #[default]
    None,
    Prefix,
    Suffix,
    /// Before and after.
    Both,
    /// After `at` characters.
    Insert,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DateSource {
    Created,
    /// The creation time Special sets (else as it is).
    CreatedNew,
    #[default]
    Modified,
    /// The modification time Special sets (else as it is).
    ModifiedNew,
    Accessed,
    /// Now.
    Current,
    /// EXIF DateTimeOriginal: when the photo was taken.
    TakenOriginal,
    /// EXIF DateTimeDigitized.
    TakenDigitized,
    /// EXIF DateTime: usually when the photo was last edited.
    TakenModified,
    /// The latest of the three.
    TakenRecent,
}

/// The order of the date's parts. `Custom` uses `custom`, with `%Y` `%y`
/// `%m` `%B` `%b` `%d` `%j` `%A` `%a` `%w` `%U` `%W` `%H` `%I` `%p` `%M`
/// `%S` `%z` `%%`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DateFormat {
    Dmy,
    Dmyhm,
    Dmyhms,
    Mdy,
    Mdyhm,
    Mdyhms,
    #[default]
    Ymd,
    Ymdhm,
    Ymdhms,
    Custom,
}

/// Auto Date (8).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AutoDateRule {
    pub mode: Placement,
    pub at: i32,
    pub source: DateSource,
    pub format: DateFormat,
    /// Between the date and the name.
    pub sep: String,
    /// Between the date's parts.
    pub seg: String,
    pub custom: String,
    /// Four-digit years.
    pub century: bool,
    /// Hours added (negative: taken away), for a camera clock in another
    /// time zone.
    pub offset: i32,
}

impl Default for AutoDateRule {
    fn default() -> Self {
        Self {
            mode: Placement::None,
            at: 0,
            source: DateSource::Modified,
            format: DateFormat::Ymd,
            sep: "_".into(),
            seg: "-".into(),
            custom: "%Y-%m-%d".into(),
            century: true,
            offset: 0,
        }
    }
}

/// Append Folder Name (9): the folders holding the file, nearest last,
/// `levels` of them; a negative level appends that level's folder alone
/// (−2: the folder above the file's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct FolderRule {
    pub mode: Placement,
    pub sep: String,
    pub levels: i32,
}

impl Default for FolderRule {
    fn default() -> Self {
        Self {
            mode: Placement::None,
            sep: "_".into(),
            levels: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NumberStyle {
    /// In base `base`: 10 by default, any from 2 to 36.
    #[default]
    Base,
    /// A, B … Z, AA, AB … (a, b … with small letters).
    Letters,
    /// I, II, III, IV … (up to 3999; decimal beyond).
    Roman,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NumberCase {
    /// Small digits for bases above 10, capitals for letters and roman.
    #[default]
    Default,
    Upper,
    Lower,
}

/// Numbering (10): a number for each file, in the order listed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct NumberingRule {
    pub mode: Placement,
    pub at: i32,
    pub start: i64,
    pub incr: i64,
    /// At least this many digits (zeros, or A/a for letters, in front).
    pub pad: u32,
    /// Between the number and the name. A `:` in it is replaced by the
    /// number instead (`ABC:DEF:` gives ABC1DEF1).
    pub sep: String,
    /// Start again when the `brk`th character of the new name changes; 0
    /// never.
    pub brk: u32,
    /// Start again in each folder.
    pub folder: bool,
    pub style: NumberStyle,
    pub base: u32,
    pub case: NumberCase,
}

impl Default for NumberingRule {
    fn default() -> Self {
        Self {
            mode: Placement::None,
            at: 0,
            start: 1,
            incr: 1,
            pad: 0,
            sep: String::new(),
            brk: 0,
            folder: false,
            style: NumberStyle::Base,
            base: 10,
            case: NumberCase::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExtMode {
    #[default]
    Same,
    Lower,
    Upper,
    Title,
    /// Replaced by the text given.
    Fixed,
    /// The text given added as another extension (`a.txt` → `a.txt.bak`).
    Extra,
    /// Taken away.
    Remove,
}

/// Extension (11).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ExtensionRule {
    pub mode: ExtMode,
    pub text: String,
}

/// Filters (12): which of the folder's entries are listed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Filters {
    /// Wildcards separated by spaces: `*.jpg *.png`; `!*.tmp` leaves those
    /// out; `"…"` round one with spaces. Empty lists everything.
    pub mask: String,
    /// The mask is a regular expression.
    pub mask_is_regex: bool,
    pub match_case: bool,
    pub files: bool,
    pub folders: bool,
    /// Names starting with a dot.
    pub hidden: bool,
    /// The folders below too.
    pub subfolders: bool,
    /// How many levels below (0: all).
    pub levels: u32,
    pub name_min: u32,
    /// 0: no limit.
    pub name_max: u32,
    pub path_min: u32,
    pub path_max: u32,
    /// A JavaScript condition: only entries it is true for are listed.
    pub condition: String,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            mask: String::new(),
            mask_is_regex: false,
            match_case: false,
            files: true,
            folders: true,
            hidden: false,
            subfolders: false,
            levels: 0,
            name_min: 0,
            name_max: 0,
            path_min: 0,
            path_max: 0,
            condition: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocationMode {
    /// Renamed where they are.
    #[default]
    None,
    /// Copied to the folder under their new names, the originals kept.
    Copy,
    /// Moved to the folder under their new names.
    Move,
}

/// New Location (13).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Location {
    pub mode: LocationMode,
    pub path: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tri {
    /// Left as it is.
    #[default]
    Keep,
    Set,
    Clear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StampMode {
    /// Left as it is (the delta still applies).
    #[default]
    Keep,
    /// The time of renaming.
    Current,
    /// The time given.
    Fixed,
    /// Its creation time.
    Created,
    /// When the photo was taken (EXIF).
    Taken,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Stamp {
    pub mode: StampMode,
    /// For `Fixed`: `YYYY-MM-DD HH:MM:SS`.
    pub value: String,
    /// Added afterwards: `days` or `days HH:MM:SS`, negative to take away
    /// (`-1 02:00:00`).
    pub delta: String,
}

/// Special (14).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Special {
    /// Write permission taken from everyone (set) or given back to the
    /// owner (clear).
    pub read_only: Tri,
    /// Execute permission for whoever may read it (set), or for nobody.
    pub executable: Tri,
    /// Hidden: a dot in front of the name (set) or none (clear).
    pub hidden: Tri,
    pub modified: Stamp,
    pub accessed: Stamp,
    /// One per line: `FROM=TO`, each side characters separated by commas,
    /// each a character (`A`), two hex digits (`41`) or three decimal ones
    /// (`065`), else the text itself.
    pub translations: String,
    /// JavaScript run for each name last of all: it may change `newName`,
    /// `newExt` and `newLocation`.
    pub javascript: String,
}

/// The Renaming Options menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Options {
    /// Files' extensions renamed as part of their names.
    pub file_ext_in_name: bool,
    /// Folders' "extensions" renamed as part of their names.
    pub folder_ext_in_name: bool,
    /// A name already taken gets a counter instead of failing.
    pub prevent_duplicates: bool,
    /// `%name%` and a counter: `%count%`, `%count00%` (two digits, up to
    /// four zeros), `%counta%`, `%countA%`.
    pub duplicate_format: String,
    /// A file already called the new name is replaced (cannot be undone).
    pub overwrite: bool,
    /// A `/` in a new name makes folders.
    pub make_folders: bool,
    /// After renaming, Numbering's start becomes the next number.
    pub retain_number: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            file_ext_in_name: false,
            folder_ext_in_name: true,
            prevent_duplicates: false,
            duplicate_format: "%name%_%count%".into(),
            overwrite: false,
            make_folders: false,
            retain_number: false,
        }
    }
}

// ------------------------------------------------------------ the renaming

/// A rule that can't be used as given (a regular expression that doesn't
/// compile), for the window to show.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleError {
    pub panel: &'static str,
    pub message: String,
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.panel, self.message)
    }
}

/// What the renaming may look at besides the file.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// The clipboard's text, for `<clip>`.
    pub clipboard: String,
}

/// One regular expression of RegEx (1), compiled.
enum Expr {
    Classic(fancy_regex::Regex, Replacement),
    V2 {
        re: fancy_regex::Regex,
        replace: Replacement,
        global: bool,
    },
}

/// A new name, with the location Special's JavaScript gave it (if any).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewName {
    pub name: String,
    pub location: Option<String>,
    /// Why there is no new name, when the JavaScript failed.
    pub error: Option<String>,
}

/// The rules made ready to apply to many names: expressions compiled once.
pub struct Compiled<'a> {
    rules: &'a Rules,
    env: Env,
    exprs: Vec<Expr>,
    replaces: Vec<text::Replace>,
    translations: Vec<(String, String)>,
    case: text::CaseExceptions,
    #[cfg(feature = "js")]
    js: Option<crate::js::Script>,
}

impl Rules {
    /// Whether the rules change any name.
    pub fn renames(&self) -> bool {
        let d = Rules::default();
        !self.regex.pattern.is_empty()
            || self.name != d.name
            || !self.replace.find.is_empty()
            || self.case.mode != CaseMode::Same
            || !self.case.except.trim().is_empty()
            || self.remove != d.remove
            || (self.move_copy.source != PartSource::None
                && self.move_copy.count > 0
                && self.move_copy.target != PartTarget::None)
            || self.add != d.add
            || self.auto_date.mode != Placement::None
            || self.folder.mode != Placement::None
            || self.numbering.mode != Placement::None
            || self.extension.mode != ExtMode::Same
            || !self.special.translations.trim().is_empty()
            || !self.special.javascript.trim().is_empty()
            || !self.pairs.is_empty()
    }

    /// Whether the rules do anything when renaming (a new name, a new
    /// place, attributes or timestamps).
    pub fn acts(&self) -> bool {
        self.renames() || self.location.mode != LocationMode::None || self.sets_attributes()
    }

    /// Whether they set attributes or timestamps (hiding is setting one
    /// here, though it is done by the name).
    pub fn sets_attributes(&self) -> bool {
        let s = &self.special;
        s.read_only != Tri::Keep
            || s.executable != Tri::Keep
            || s.hidden != Tri::Keep
            || s.modified != Stamp::default()
            || s.accessed != Stamp::default()
    }

    /// The renaming rules (not Filters, New Location or the options) back
    /// to their defaults.
    pub fn reset_renaming(&mut self) {
        let keep = (
            self.filters.clone(),
            self.location.clone(),
            self.options.clone(),
        );
        *self = Rules::default();
        (self.filters, self.location, self.options) = keep;
    }

    pub fn compile(&self) -> Result<Compiled<'_>, RuleError> {
        self.compile_with(Env::default())
    }

    pub fn compile_with(&self, env: Env) -> Result<Compiled<'_>, RuleError> {
        let err = |panel: &'static str| move |message: String| RuleError { panel, message };
        let exprs = compile_regex(&self.regex).map_err(err("RegEx (1)"))?;
        for (what, stamp) in [("Modified", &self.special.modified), ("Accessed", &self.special.accessed)] {
            if let Some(why) = crate::rename::stamp_problem(stamp) {
                return Err(err("Special (14)")(format!("{what}: {why}")));
            }
        }
        Ok(Compiled {
            rules: self,
            env,
            exprs,
            replaces: text::parse_replace(&self.replace.find, &self.replace.with),
            translations: text::parse_translations(&self.special.translations),
            case: text::CaseExceptions::parse(&self.case.except),
            #[cfg(feature = "js")]
            js: if self.special.javascript.trim().is_empty() {
                None
            } else {
                Some(
                    crate::js::Script::new(&self.special.javascript)
                        .map_err(err("Special (14): JavaScript"))?,
                )
            },
        })
    }
}

fn compile_regex(r: &RegexRule) -> Result<Vec<Expr>, String> {
    if r.pattern.is_empty() {
        return Ok(vec![]);
    }
    let build = |p: &str| fancy_regex::Regex::new(p).map_err(|e| e.to_string());
    if r.simple {
        let patterns = text::split_unescaped(&r.pattern, "(?X)");
        let replaces = text::split_unescaped(&r.replace, "(?X)");
        return patterns
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let rep = replaces.get(i).or(replaces.last()).cloned().unwrap_or_default();
                Ok(Expr::Classic(
                    build(&text::simple_to_regex(p))?,
                    Replacement::parse(&rep, true),
                ))
            })
            .collect();
    }
    if r.v2 {
        let patterns = text::split_unescaped(&r.pattern, "(?X)");
        let replaces = text::split_unescaped(&r.replace, "(?X)");
        return patterns
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (p, global, ignore) = text::strip_modifiers(p);
                let p = if ignore { format!("(?i){p}") } else { p };
                let rep = replaces.get(i).or(replaces.last()).cloned().unwrap_or_default();
                Ok(Expr::V2 {
                    re: build(&p)?,
                    replace: Replacement::parse(&rep, false),
                    global,
                })
            })
            .collect();
    }
    Ok(vec![Expr::Classic(
        build(&r.pattern)?,
        Replacement::parse(&r.replace, false),
    )])
}

/// A name split at its extension: the last dot, unless that is its first
/// character (`.bashrc` has none) or its last (`Wait...` has none either).
pub fn split_name(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => (name[..i].to_string(), name[i + 1..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

fn join_name(stem: &str, ext: &str) -> String {
    if ext.is_empty() {
        stem.to_string()
    } else {
        format!("{stem}.{ext}")
    }
}

/// Where the numbering stands as the files are renamed in turn.
#[derive(Default)]
pub struct Counter {
    value: Option<i64>,
    folder: Option<std::path::PathBuf>,
    brk: Option<Option<char>>,
    /// Counts every file (JavaScript's `counter`).
    pub count: u64,
}

impl Counter {
    /// The number the next file would get (for "retain autonumber").
    pub fn next(&self, n: &NumberingRule) -> Option<i64> {
        self.value.map(|v| v.saturating_add(n.incr))
    }
}

/// The steps a name went through (Debug New Name).
pub type Trace = Vec<(&'static str, String)>;

impl Compiled<'_> {
    pub fn rules(&self) -> &Rules {
        self.rules
    }

    /// The new names of `files`, in their order (the numbering counts
    /// through them).
    pub fn new_names(&self, files: &[&FileInfo]) -> Vec<String> {
        let mut counter = Counter::default();
        files
            .iter()
            .map(|f| self.new_name(f, &mut counter, None).name)
            .collect()
    }

    /// One file's new name; `counter` carries the numbering on to the next.
    /// `trace` collects each step that changed it.
    pub fn new_name(
        &self,
        file: &FileInfo,
        counter: &mut Counter,
        mut trace: Option<&mut Trace>,
    ) -> NewName {
        let r = self.rules;
        counter.count += 1;
        let whole = if file.is_dir {
            r.options.folder_ext_in_name
        } else {
            r.options.file_ext_in_name
        };
        let split = |name: &str| -> (String, String) {
            if whole {
                (name.to_string(), String::new())
            } else {
                split_name(name)
            }
        };
        let (orig_stem, orig_ext) = split(&file.name);
        let (mut stem, mut ext) = (orig_stem.clone(), orig_ext.clone());
        let mut step = |panel: &'static str, stem: &str, ext: &str| {
            if let Some(t) = trace.as_deref_mut() {
                let now = join_name(stem, ext);
                if t.last().is_none_or(|(_, last)| *last != now) {
                    t.push((panel, now));
                }
            }
        };
        step("Original", &stem, &ext);

        // Imported rename pairs.
        if !r.pairs.is_empty() {
            let path = file.path.to_string_lossy();
            if let Some((_, new)) = r.pairs.iter().find(|(old, _)| {
                old.eq_ignore_ascii_case(&file.name) || old.eq_ignore_ascii_case(&path)
            }) {
                (stem, ext) = split(new);
                step("Rename pairs", &stem, &ext);
            }
        }

        // RegEx (1)
        if !self.exprs.is_empty() {
            if r.regex.include_ext {
                let mut all = join_name(&stem, &ext);
                for e in &self.exprs {
                    all = apply_expr(e, &all);
                }
                (stem, ext) = split(&all);
            } else {
                for e in &self.exprs {
                    stem = apply_expr(e, &stem);
                }
            }
            step("RegEx (1)", &stem, &ext);
        }

        // Name (2)
        match r.name.mode {
            NameMode::Keep => {}
            NameMode::Remove => stem.clear(),
            NameMode::Fixed => stem = r.name.fixed.clone(),
            NameMode::Reverse => stem = stem.chars().rev().collect(),
        }
        step("Name (2)", &stem, &ext);

        // Replace (3)
        for rep in &self.replaces {
            stem = rep.apply(&stem, r.replace.match_case, r.replace.first, &self.env.clipboard);
        }
        step("Replace (3)", &stem, &ext);

        // Special (14): character translations
        for (from, to) in &self.translations {
            stem = stem.replace(from.as_str(), to);
        }
        step("Character translations (14)", &stem, &ext);

        // Case (4)
        stem = text::change_case(&stem, r.case.mode, &self.case);
        step("Case (4)", &stem, &ext);

        // Remove (5)
        let removed;
        (stem, removed) = text::remove(&stem, &r.remove);
        step("Remove (5)", &stem, &ext);

        // Move/Copy (6)
        stem = text::move_copy(&stem, &r.move_copy);
        step("Move/Copy (6)", &stem, &ext);

        // Add (7)
        let tags = |t: &str| crate::tags::expand(t, file, &removed, &self.env, &r.auto_date);
        stem = text::add(&stem, &tags(&r.add.prefix), &tags(&r.add.insert), r.add.at, &tags(&r.add.suffix), r.add.word_space);
        step("Add (7)", &stem, &ext);

        // Auto Date (8)
        let auto_date = format_date(file, &r.auto_date, &r.special);
        if r.auto_date.mode != Placement::None && !auto_date.is_empty() {
            let d = &r.auto_date;
            stem = place(&stem, &auto_date, &d.sep, d.mode, d.at);
            step("Auto Date (8)", &stem, &ext);
        }

        // Append Folder Name (9)
        if r.folder.mode != Placement::None {
            let f = &r.folder;
            let text = folder_names(&file.path, f.levels, &f.sep);
            if !text.is_empty() {
                stem = place(&stem, &text, &f.sep, f.mode, 0);
            }
            step("Append Folder Name (9)", &stem, &ext);
        }

        // Numbering (10)
        let mut number = String::new();
        if r.numbering.mode != Placement::None {
            let n = &r.numbering;
            let folder = file.path.parent().map(Path::to_path_buf);
            let brk = (n.brk > 0).then(|| stem.chars().nth(n.brk as usize - 1));
            let restart = counter.value.is_none()
                || (n.folder && counter.folder != folder)
                || (n.brk > 0 && counter.brk != brk);
            let value = match counter.value {
                Some(v) if !restart => v.saturating_add(n.incr),
                _ => n.start,
            };
            counter.value = Some(value);
            counter.folder = folder;
            counter.brk = brk;
            number = format_number(value, n);
            stem = if n.sep.contains(':') {
                let text = n.sep.replace(':', &number);
                place(&stem, &text, "", n.mode, n.at)
            } else {
                place(&stem, &number, &n.sep, n.mode, n.at)
            };
            step("Numbering (10)", &stem, &ext);
        }

        // Extension (11)
        let e = &r.extension;
        match e.mode {
            ExtMode::Same => {}
            ExtMode::Lower => ext = ext.to_lowercase(),
            ExtMode::Upper => ext = ext.to_uppercase(),
            ExtMode::Title => {
                ext = text::change_case(&ext, CaseMode::Title, &text::CaseExceptions::default())
            }
            ExtMode::Fixed => ext = e.text.trim_start_matches('.').to_string(),
            ExtMode::Extra => {
                let extra = e.text.trim_start_matches('.');
                if !extra.is_empty() {
                    ext = if ext.is_empty() {
                        extra.to_string()
                    } else {
                        format!("{ext}.{extra}")
                    };
                }
            }
            ExtMode::Remove => ext.clear(),
        }
        step("Extension (11)", &stem, &ext);

        // Special (14): JavaScript, last of all.
        #[allow(unused_mut)]
        let (mut location, mut error) = (None, None);
        #[cfg(feature = "js")]
        if let Some(js) = &self.js {
            let out = js.run(&crate::js::Input {
                file,
                name: &stem,
                ext: &ext,
                orig_name: &orig_stem,
                orig_ext: &orig_ext,
                location: &r.location.path,
                counter: counter.count,
                autonumber: &number,
                autodate: &auto_date,
                clipboard: &self.env.clipboard,
            });
            match out {
                Ok(o) => {
                    stem = o.name;
                    ext = o.ext;
                    location = o.location;
                }
                Err(e) => error = Some(format!("JavaScript: {e}")),
            }
            step("JavaScript (14)", &stem, &ext);
        }
        let _ = (&orig_ext, &number);

        NewName {
            name: join_name(&stem, &ext),
            location,
            error,
        }
    }
}

fn apply_expr(e: &Expr, s: &str) -> String {
    match e {
        Expr::Classic(re, rep) => match re.captures(s) {
            Ok(Some(caps)) => rep.expand(&caps),
            _ => s.to_string(),
        },
        Expr::V2 { re, replace, global } => {
            let mut out = String::new();
            let mut last = 0;
            for caps in re.captures_iter(s) {
                let Ok(caps) = caps else { break };
                let m = caps.get(0).unwrap();
                out.push_str(&s[last..m.start()]);
                out.push_str(&replace.expand(&caps));
                last = m.end();
                if !global {
                    break;
                }
            }
            out.push_str(&s[last..]);
            out
        }
    }
}

/// `text` put with the name as `mode` says, `sep` between them (left out
/// when the name is empty).
fn place(stem: &str, text: &str, sep: &str, mode: Placement, at: i32) -> String {
    let sep = if stem.is_empty() { "" } else { sep };
    match mode {
        Placement::None => stem.to_string(),
        Placement::Prefix => format!("{text}{sep}{stem}"),
        Placement::Suffix => format!("{stem}{sep}{text}"),
        Placement::Both => format!("{text}{sep}{stem}{sep}{text}"),
        Placement::Insert => text::insert_at(stem, text, at),
    }
}

/// The date of `file` the rule asks for, written as it says ("" when there
/// is none, as for a photo date of a file that isn't a photo).
pub fn format_date(file: &FileInfo, d: &AutoDateRule, special: &Special) -> String {
    match file_date(file, d.source, special) {
        Some(date) => date
            .checked_add_signed(Duration::hours(d.offset as i64))
            .filter(crate::rename::writable)
            .map(|date| write_date(&date, d))
            .unwrap_or_default(),
        None => String::new(),
    }
}

pub fn file_date(file: &FileInfo, source: DateSource, special: &Special) -> Option<NaiveDateTime> {
    match source {
        DateSource::Created => file.created.or(file.modified),
        DateSource::Modified => file.modified,
        DateSource::Accessed => file.accessed,
        DateSource::Current => Some(chrono::Local::now().naive_local()),
        // Linux can't set a creation time: it stays as it is.
        DateSource::CreatedNew => file.created.or(file.modified),
        DateSource::ModifiedNew => {
            crate::rename::new_stamp(file, &special.modified, file.modified)
        }
        DateSource::TakenOriginal => file.meta().taken_original,
        DateSource::TakenDigitized => file.meta().taken_digitized,
        DateSource::TakenModified => file.meta().taken_modified,
        DateSource::TakenRecent => file.meta().taken_recent(),
    }
}

pub fn write_date(date: &NaiveDateTime, d: &AutoDateRule) -> String {
    let year = if d.century {
        format!("{:04}", date.year())
    } else {
        format!("{:02}", date.year().rem_euclid(100))
    };
    let two = |n: u32| format!("{n:02}");
    let (dd, mm) = (two(date.day()), two(date.month()));
    let (h, mi, sec) = (two(date.hour()), two(date.minute()), two(date.second()));
    let parts: Vec<String> = match d.format {
        DateFormat::Dmy => vec![dd, mm, year],
        DateFormat::Dmyhm => vec![dd, mm, year, h, mi],
        DateFormat::Dmyhms => vec![dd, mm, year, h, mi, sec],
        DateFormat::Mdy => vec![mm, dd, year],
        DateFormat::Mdyhm => vec![mm, dd, year, h, mi],
        DateFormat::Mdyhms => vec![mm, dd, year, h, mi, sec],
        DateFormat::Ymd => vec![year, mm, dd],
        DateFormat::Ymdhm => vec![year, mm, dd, h, mi],
        DateFormat::Ymdhms => vec![year, mm, dd, h, mi, sec],
        DateFormat::Custom => return custom_date(date, &d.custom),
    };
    parts.join(&d.seg)
}

/// A date written with strftime codes (`%z`, the time zone,
/// becomes the offset).
pub fn custom_date(date: &NaiveDateTime, pattern: &str) -> String {
    use chrono::TimeZone;
    use std::fmt::Write;
    // (`%%z` is a % and a z.)
    let mut zoned = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        zoned.push(c);
        if c == '%' {
            match chars.next() {
                Some('z') => zoned.push_str(":z"),
                Some(c) => zoned.push(c),
                None => {}
            }
        }
    }
    let pattern = zoned;
    let local = chrono::Local
        .from_local_datetime(date)
        .earliest()
        .unwrap_or_else(|| chrono::Local.from_utc_datetime(date));
    let mut out = String::new();
    // An unknown code gives an error rather than a panic.
    let items = chrono::format::StrftimeItems::new(&pattern);
    if write!(out, "{}", local.format_with_items(items)).is_err() {
        return String::new();
    }
    out
}

/// The names of the folders holding `path`, the nearest last, `levels` of
/// them joined by `sep`; a negative level: that level's alone.
fn folder_names(path: &Path, levels: i32, sep: &str) -> String {
    let all: Vec<String> = path
        .ancestors()
        .skip(1)
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    if levels < 0 {
        return all
            .get(levels.unsigned_abs() as usize - 1)
            .cloned()
            .unwrap_or_default();
    }
    let mut names: Vec<String> = all.into_iter().take(levels.max(1) as usize).collect();
    names.reverse();
    names.join(sep)
}

pub fn format_number(value: i64, n: &NumberingRule) -> String {
    let negative = value < 0;
    let v = value.unsigned_abs();
    let upper = match n.case {
        NumberCase::Upper => true,
        NumberCase::Lower => false,
        NumberCase::Default => n.style != NumberStyle::Base,
    };
    let digits = match n.style {
        NumberStyle::Base => text::to_base(v, n.base.clamp(2, 36), upper),
        NumberStyle::Letters if v == 0 => "0".into(),
        NumberStyle::Letters => text::to_letters(v, upper),
        NumberStyle::Roman => match text::to_roman(v) {
            Some(r) if upper => r,
            Some(r) => r.to_lowercase(),
            None => v.to_string(),
        },
    };
    let len = digits.chars().count();
    // No name is longer than 255.
    let pad = (n.pad as usize).min(255);
    let padded = if len < pad {
        let fill = match n.style {
            NumberStyle::Letters if v > 0 => {
                if upper {
                    'A'
                } else {
                    'a'
                }
            }
            _ => '0',
        };
        let mut s: String = std::iter::repeat_n(fill, pad - len).collect();
        s.push_str(&digits);
        s
    } else {
        digits
    };
    if negative {
        format!("-{padded}")
    } else {
        padded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(path: &str) -> FileInfo {
        FileInfo::virtual_file(PathBuf::from(path), false)
    }

    fn rename(rules: &Rules, names: &[&str]) -> Vec<String> {
        let files: Vec<FileInfo> = names.iter().map(|n| file(&format!("/x/dir/{n}"))).collect();
        let refs: Vec<&FileInfo> = files.iter().collect();
        rules.compile().unwrap().new_names(&refs)
    }

    fn one(rules: &Rules, name: &str) -> String {
        rename(rules, &[name]).remove(0)
    }

    #[test]
    fn nothing_changes_by_default() {
        let r = Rules::default();
        assert!(!r.renames() && !r.acts());
        assert_eq!(one(&r, "Some File.TXT"), "Some File.TXT");
        assert_eq!(one(&r, ".bashrc"), ".bashrc");
    }

    #[test]
    fn classic_regex_keeps_only_the_replacement() {
        let mut r = Rules::default();
        r.regex.pattern = r"^([A-Z][a-z]*) ([A-Z][a-z]*)".into();
        r.regex.replace = r"\2 \1".into();
        assert_eq!(one(&r, "Program Files extra.txt"), "Files Program.txt");
        r.regex.pattern = r"^([A-Z][a-z]*) ([A-Z][a-z]*)(.*)".into();
        r.regex.replace = r"\2 \1\3".into();
        assert_eq!(one(&r, "Program Files extra.txt"), "Files Program extra.txt");
        // No match: unchanged.
        assert_eq!(one(&r, "lower case.txt"), "lower case.txt");
    }

    #[test]
    fn v2_regex_with_modifiers_and_several() {
        let mut r = Rules::default();
        r.regex.v2 = true;
        r.regex.pattern = r"(\w)/g".into();
        r.regex.replace = r"\L$1".into();
        assert_eq!(one(&r, "ABC Def.TXT"), "abc def.TXT");
        r.regex.pattern = "(S)(?X)(P)".into();
        r.regex.replace = "A(?X)R".into();
        assert_eq!(one(&r, "SPx.txt"), "ARx.txt");
        r.regex.replace = "A".into();
        assert_eq!(one(&r, "SPx.txt"), "AAx.txt");
        r.regex.pattern = r"(?<=x)\d/g".into();
        r.regex.replace = "#".into();
        assert_eq!(one(&r, "x1yx2.txt"), "x#yx#.txt");
        r.regex.pattern = "abc/i".into();
        r.regex.replace = "-".into();
        assert_eq!(one(&r, "xABCx.txt"), "x-x.txt");
    }

    #[test]
    fn regex_including_extension() {
        let mut r = Rules::default();
        r.regex.v2 = true;
        r.regex.pattern = r"\.jpe?g$/i".into();
        r.regex.replace = ".jpg".into();
        r.regex.include_ext = true;
        assert_eq!(one(&r, "a.JPEG"), "a.jpg");
    }

    #[test]
    fn simple_regex() {
        let mut r = Rules::default();
        r.regex.simple = true;
        r.regex.pattern = "%1-%2".into();
        r.regex.replace = "%2-%1".into();
        assert_eq!(one(&r, "abc-def.txt"), "def-abc.txt");
        r.regex.pattern = "%1-%2-%3 %4".into();
        r.regex.replace = "%3-%2-%1 %4".into();
        assert_eq!(one(&r, "2020-03-12 Boston.txt"), "12-03-2020 Boston.txt");
        r.regex.pattern = "%1%2%3%4".into();
        r.regex.replace = "ABC%4".into();
        assert_eq!(one(&r, "xyzrest.txt"), "ABCrest.txt");
        r.regex.pattern = "%1_%2".into();
        r.regex.replace = r"\U%1\E_\L%2".into();
        assert_eq!(one(&r, "abc_DEF.txt"), "ABC_def.txt");
        r.regex.pattern = "%1(%2)".into();
        r.regex.replace = "%2".into();
        assert_eq!(one(&r, "song(live).mp3"), "live.mp3");
    }

    #[test]
    fn bad_regex_is_an_error() {
        let mut r = Rules::default();
        r.regex.pattern = "(".into();
        assert_eq!(r.compile().err().unwrap().panel, "RegEx (1)");
    }

    #[test]
    fn name_modes() {
        let mut r = Rules::default();
        r.name.mode = NameMode::Reverse;
        assert_eq!(one(&r, "12345.txt"), "54321.txt");
        r.name.mode = NameMode::Fixed;
        r.name.fixed = "photo".into();
        r.numbering.mode = Placement::Suffix;
        r.numbering.sep = "-".into();
        assert_eq!(rename(&r, &["x.jpg", "y.jpg"]), ["photo-1.jpg", "photo-2.jpg"]);
        r.name.mode = NameMode::Remove;
        assert_eq!(rename(&r, &["x.jpg", "y.jpg"]), ["1.jpg", "2.jpg"]);
    }

    #[test]
    fn replace() {
        let mut r = Rules::default();
        r.replace.find = "_".into();
        r.replace.with = " ".into();
        assert_eq!(one(&r, "a_b_c.txt"), "a b c.txt");
        r.replace.first = true;
        assert_eq!(one(&r, "a_b_c.txt"), "a b_c.txt");
        r.replace.first = false;
        r.replace.find = "1|2".into();
        r.replace.with = "3|4".into();
        assert_eq!(one(&r, "12.txt"), "34.txt");
        r.replace.with = "3".into();
        assert_eq!(one(&r, "12.txt"), "33.txt");
        r.replace.find = r"1\|2".into();
        assert_eq!(one(&r, "x1|2.txt"), "x3.txt");
        r.replace.find = "A".into();
        r.replace.with = "b".into();
        assert_eq!(one(&r, "aaa.txt"), "bbb.txt");
        r.replace.match_case = true;
        assert_eq!(one(&r, "aaa.txt"), "aaa.txt");
        r.replace.match_case = false;
        r.replace.find = r"\last\a".into();
        assert_eq!(one(&r, "aaa.txt"), "aab.txt");
        r.replace.find = r"\second\a".into();
        assert_eq!(one(&r, "aaa.txt"), "aba.txt");
        r.replace.find = r"\start\a".into();
        assert_eq!(one(&r, "aaa.txt"), "baa.txt");
        assert_eq!(one(&r, "xaa.txt"), "xaa.txt");
        r.replace.find = r"\end\a".into();
        assert_eq!(one(&r, "aax.txt"), "aax.txt");
        assert_eq!(one(&r, "xaa.txt"), "xab.txt");
        // Regex characters are plain text here.
        r.replace.find = "(1)".into();
        r.replace.with = "$1".into();
        assert_eq!(one(&r, "x (1).txt"), "x $1.txt");
    }

    #[test]
    fn cases() {
        let mut r = Rules::default();
        r.case.mode = CaseMode::Title;
        assert_eq!(one(&r, "the QUICK brown-fox's (red).TXT"), "The Quick Brown-Fox's (Red).TXT");
        r.case.mode = CaseMode::Sentence;
        assert_eq!(
            one(&r, "hello EVERYONE. MY name IS FreD.txt"),
            "Hello everyone. My name is fred.txt"
        );
        r.case.mode = CaseMode::Invert;
        assert_eq!(one(&r, "aBc.txt"), "AbC.txt");
        r.case.mode = CaseMode::Upper;
        assert_eq!(one(&r, "straße.txt"), "STRASSE.txt");
        r.case.mode = CaseMode::TitleEnhanced;
        assert_eq!(one(&r, "the lord of the rings.txt"), "The Lord of the Rings.txt");
        assert_eq!(one(&r, "what are you for.txt"), "What Are You For.txt");
        r.case.except = "<clear>:$rings".into();
        assert_eq!(one(&r, "the lord of the rings now.txt"), "The Lord Of The rings Now.txt");
        r.case.except = "<ic>".into();
        assert_eq!(one(&r, "NASA and the moon.txt"), "NASA and the Moon.txt");
        r.case.except = "$BOOK".into();
        assert_eq!(one(&r, "my book here.txt"), "My BOOK Here.txt");
    }

    #[test]
    fn case_exceptions() {
        let mut r = Rules::default();
        r.case.mode = CaseMode::Lower;
        r.case.except = "PHP:ASP:doc".into();
        assert_eq!(one(&r, "My php and DoC.txt"), "my PHP and doc.txt");
        r.case.mode = CaseMode::Same;
        r.case.except = ": book :".into();
        assert_eq!(one(&r, "A BOOK Booking.txt"), "A book Booking.txt");
        r.case.mode = CaseMode::Title;
        r.case.except = "<rnup>".into();
        assert_eq!(one(&r, "beethoven's niNTH syMPHONY part iii.txt"), "Beethoven's Ninth Symphony Part III.txt");
        r.case.mode = CaseMode::Upper;
        r.case.except = "<rnlo>".into();
        assert_eq!(one(&r, "part iv.txt"), "PART iv.txt");
    }

    #[test]
    fn translations_before_case() {
        let mut r = Rules::default();
        r.special.translations = "ß=s,s\n41=066\n$=DOLLAR\nbroken line".into();
        r.case.mode = CaseMode::Upper;
        assert_eq!(one(&r, "Straße A$.txt"), "STRASSE BDOLLAR.txt");
    }

    #[test]
    fn removing() {
        let mut r = Rules::default();
        r.remove.first = 2;
        assert_eq!(one(&r, "Joe Public.txt"), "e Public.txt");
        r.remove.first = 0;
        r.remove.last = 2;
        assert_eq!(one(&r, "Joe Public.txt"), "Joe Publ.txt");
        let mut r = Rules::default();
        r.remove.from = 2;
        r.remove.to = 3;
        assert_eq!(one(&r, "abcdef.txt"), "adef.txt");
        r.remove.to = 0;
        assert_eq!(one(&r, "abcdef.txt"), "a.txt");
        let mut r = Rules::default();
        r.remove.chars = "QW:#".into();
        assert_eq!(one(&r, "aQ:b#W.txt"), "ab.txt");
        let mut r = Rules::default();
        r.remove.words = "copy the".into();
        r.remove.trim = true;
        r.remove.double_spaces = true;
        assert_eq!(one(&r, "the copy cat copy copy.txt"), "cat.txt");
        let mut r = Rules::default();
        r.remove.digits = true;
        r.remove.symbols = true;
        r.remove.accents = true;
        assert_eq!(one(&r, "Café (2019)!.txt"), "Cafe .txt");
        let mut r = Rules::default();
        r.remove.letters = true;
        assert_eq!(one(&r, "ab12c.txt"), "12.txt");
        let mut r = Rules::default();
        r.remove.high = true;
        assert_eq!(one(&r, "naïve.txt"), "nave.txt");
        let mut r = Rules::default();
        r.remove.lead_dots = LeadDots::One;
        assert_eq!(one(&r, "..x.txt"), ".x.txt");
        r.remove.lead_dots = LeadDots::All;
        assert_eq!(one(&r, "..x.txt"), "x.txt");
    }

    #[test]
    fn crop() {
        let mut r = Rules::default();
        r.remove.crop = Crop::Before;
        r.remove.crop_text = "IMG".into();
        assert_eq!(one(&r, "holiday img_001.jpg"), "img_001.jpg");
        r.remove.crop = Crop::After;
        r.remove.crop_text = " - ".into();
        assert_eq!(one(&r, "Song - extra junk.mp3"), "Song - .mp3");
        r.remove.crop = Crop::Special;
        r.remove.crop_text = "[*]".into();
        assert_eq!(one(&r, "Hello[ABC] Joe[x].txt"), "Hello Joe.txt");
    }

    #[test]
    fn removed_text_added_back() {
        let mut r = Rules::default();
        r.remove.first = 4;
        r.add.suffix = " <removed>".into();
        assert_eq!(one(&r, "2019Holiday.jpg"), "Holiday 2019.jpg");
    }

    #[test]
    fn move_and_copy_parts() {
        let mut r = Rules::default();
        r.move_copy = MoveCopyRule {
            source: PartSource::MoveFirst,
            count: 4,
            target: PartTarget::End,
            pos: 0,
            sep: " ".into(),
        };
        assert_eq!(one(&r, "2019 Holiday.jpg"), " Holiday 2019.jpg");
        r.move_copy.source = PartSource::CopyLast;
        r.move_copy.target = PartTarget::Start;
        r.move_copy.count = 3;
        r.move_copy.sep = "-".into();
        assert_eq!(one(&r, "abcdef.txt"), "def-abcdef.txt");
        r.move_copy.source = PartSource::MoveLast;
        r.move_copy.target = PartTarget::Position;
        r.move_copy.pos = 1;
        assert_eq!(one(&r, "abcdef.txt"), "a-def-bc.txt");
        r.move_copy.target = PartTarget::None;
        assert_eq!(one(&r, "abcdef.txt"), "abcdef.txt");
    }

    #[test]
    fn adding() {
        let mut r = Rules::default();
        r.add.prefix = "pre_".into();
        r.add.suffix = "_suf".into();
        r.add.insert = "+".into();
        r.add.at = 2;
        assert_eq!(one(&r, "abcd.txt"), "pre_ab+cd_suf.txt");
        r.add.at = -1;
        assert_eq!(one(&r, "abcd.txt"), "pre_abc+d_suf.txt");
        let mut r = Rules::default();
        r.add.word_space = true;
        assert_eq!(one(&r, "MyHoliday Photographs.jpg"), "My Holiday Photographs.jpg");
    }

    #[test]
    fn dates() {
        let date = chrono::NaiveDate::from_ymd_opt(2024, 5, 1)
            .unwrap()
            .and_hms_opt(13, 4, 5)
            .unwrap();
        let mut d = AutoDateRule::default();
        assert_eq!(write_date(&date, &d), "2024-05-01");
        d.format = DateFormat::Dmyhms;
        d.seg = ".".into();
        d.century = false;
        assert_eq!(write_date(&date, &d), "01.05.24.13.04.05");
        d.format = DateFormat::Custom;
        d.custom = "%Y%m%d_%H%M %a %B %%".into();
        assert_eq!(write_date(&date, &d), "20240501_1304 Wed May %");
        d.custom = "%Q".into();
        assert_eq!(write_date(&date, &d), "");

        let mut f = file("/x/a.jpg");
        f.modified = Some(date);
        let mut r = Rules::default();
        r.auto_date.mode = Placement::Prefix;
        r.auto_date.offset = 12;
        let c = r.compile().unwrap();
        assert_eq!(c.new_name(&f, &mut Counter::default(), None).name, "2024-05-02_a.jpg");
        // No photo date: nothing added.
        r.auto_date.source = DateSource::TakenOriginal;
        let c = r.compile().unwrap();
        assert_eq!(c.new_name(&f, &mut Counter::default(), None).name, "a.jpg");
    }

    #[test]
    fn folder_names_appended() {
        let mut r = Rules::default();
        r.folder.mode = Placement::Prefix;
        r.folder.levels = 2;
        r.folder.sep = "-".into();
        assert_eq!(one(&r, "a.txt"), "x-dir-a.txt");
        r.folder.levels = -2;
        assert_eq!(one(&r, "a.txt"), "x-a.txt");
        r.folder.levels = -1;
        assert_eq!(one(&r, "a.txt"), "dir-a.txt");
    }

    #[test]
    fn numbering() {
        let mut r = Rules::default();
        r.numbering.mode = Placement::Suffix;
        r.numbering.pad = 4;
        r.numbering.sep = "-".into();
        assert_eq!(rename(&r, &["a.txt", "b.txt"]), ["a-0001.txt", "b-0002.txt"]);
        r.numbering.pad = 0;
        r.numbering.sep = "ABC:DEF:".into();
        r.numbering.mode = Placement::Prefix;
        assert_eq!(rename(&r, &["x.txt", "y.txt"]), ["ABC1DEF1x.txt", "ABC2DEF2y.txt"]);
        r.numbering.sep = " ".into();
        r.numbering.start = 9;
        r.numbering.incr = -2;
        assert_eq!(rename(&r, &["a.txt", "b.txt"]), ["9 a.txt", "7 b.txt"]);
        r.numbering.start = 1;
        r.numbering.incr = 1;
        r.numbering.brk = 1;
        assert_eq!(
            rename(&r, &["a1.txt", "a2.txt", "b1.txt"]),
            ["1 a1.txt", "2 a2.txt", "1 b1.txt"]
        );
        let mut n = NumberingRule::default();
        assert_eq!(format_number(26, &{ let mut n = n.clone(); n.base = 16; n }), "1a");
        n.style = NumberStyle::Roman;
        assert_eq!(format_number(14, &n), "XIV");
        n.case = NumberCase::Lower;
        assert_eq!(format_number(4000, &n), "4000");
        assert_eq!(format_number(9, &n), "ix");
        n.style = NumberStyle::Letters;
        n.case = NumberCase::Default;
        n.pad = 3;
        assert_eq!(format_number(28, &n), "AAB");
        n.style = NumberStyle::Base;
        n.base = 16;
        n.case = NumberCase::Upper;
        n.pad = 4;
        assert_eq!(format_number(255, &n), "00FF");
        n.base = 10;
        assert_eq!(format_number(-3, &n), "-0003");
    }

    #[test]
    fn numbering_restarts_per_folder() {
        let mut r = Rules::default();
        r.numbering.mode = Placement::Suffix;
        r.numbering.folder = true;
        let files = [file("/a/x.txt"), file("/a/y.txt"), file("/b/z.txt")];
        let refs: Vec<&FileInfo> = files.iter().collect();
        assert_eq!(r.compile().unwrap().new_names(&refs), ["x1.txt", "y2.txt", "z1.txt"]);
    }

    #[test]
    fn extensions() {
        let mut r = Rules::default();
        r.extension.mode = ExtMode::Lower;
        assert_eq!(one(&r, "A.JPG"), "A.jpg");
        r.extension.mode = ExtMode::Title;
        assert_eq!(one(&r, "A.JPEG"), "A.Jpeg");
        r.extension.mode = ExtMode::Fixed;
        r.extension.text = ".doc".into();
        assert_eq!(one(&r, "A.JPG"), "A.doc");
        r.extension.mode = ExtMode::Extra;
        r.extension.text = "gif".into();
        assert_eq!(one(&r, "my.holiday"), "my.holiday.gif");
        r.extension.mode = ExtMode::Remove;
        assert_eq!(one(&r, "My.Holiday"), "My");
    }

    #[test]
    fn extensions_as_part_of_the_name() {
        let mut r = Rules::default();
        r.remove.last = 2;
        let folder = FileInfo::virtual_file(PathBuf::from("/x/Holidays.2004"), true);
        let c = r.compile().unwrap();
        assert_eq!(c.new_name(&folder, &mut Counter::default(), None).name, "Holidays.20");
        r.options.folder_ext_in_name = false;
        let c = r.compile().unwrap();
        assert_eq!(c.new_name(&folder, &mut Counter::default(), None).name, "Holida.2004");
        r.options.file_ext_in_name = true;
        assert_eq!(one(&r, "a.txt"), "a.t");
    }

    #[test]
    fn rename_pairs() {
        let mut r = Rules::default();
        r.pairs = vec![("TRACK001.mp3".into(), "Headlong.mp3".into())];
        r.case.mode = CaseMode::Upper;
        assert_eq!(rename(&r, &["Track001.mp3", "x.mp3"]), ["HEADLONG.mp3", "X.mp3"]);
    }

    #[test]
    fn trace_lists_the_steps() {
        let mut r = Rules::default();
        r.replace.find = "a".into();
        r.replace.with = "b".into();
        r.case.mode = CaseMode::Upper;
        let c = r.compile().unwrap();
        let mut t = Trace::new();
        c.new_name(&file("/x/a.txt"), &mut Counter::default(), Some(&mut t));
        assert_eq!(
            t,
            [("Original", "a.txt".to_string()), ("Replace (3)", "b.txt".into()), ("Case (4)", "B.txt".into())]
        );
    }

    #[test]
    fn rules_round_trip_as_json() {
        let mut r = Rules::default();
        r.numbering.mode = Placement::Insert;
        r.remove.lead_dots = LeadDots::One;
        r.pairs.push(("a".into(), "b".into()));
        let json = serde_json::to_string_pretty(&r).unwrap();
        let back: Rules = serde_json::from_str(&json).unwrap();
        assert_eq!(r, back);
        let partial: Rules = serde_json::from_str(r#"{"add":{"prefix":"x"}}"#).unwrap();
        assert_eq!(partial.add.prefix, "x");
        assert_eq!(partial.numbering.start, 1);
    }

    #[test]
    fn dots_at_the_end_stay() {
        assert_eq!(split_name("Wait..."), ("Wait...".to_string(), String::new()));
        let mut r = Rules::default();
        assert_eq!(rename(&r, &["Wait...", "x.", "a.b."]), ["Wait...", "x.", "a.b."]);
        r.add.prefix = "p_".into();
        assert_eq!(rename(&r, &["Wait...", "x."]), ["p_Wait...", "p_x."]);
    }

    #[test]
    fn numbers_past_the_end() {
        let mut r = Rules::default();
        r.numbering.mode = Placement::Prefix;
        r.numbering.start = i64::MAX - 1;
        r.numbering.pad = 4_000_000_000;
        let names = rename(&r, &["a", "b", "c"]);
        assert!(names[2].ends_with(&format!("{}c", i64::MAX)) && names[2].len() <= 256);
    }

    #[test]
    fn a_percent_before_a_z() {
        let t = chrono::NaiveDate::from_ymd_opt(2024, 5, 6).unwrap().and_hms_opt(1, 2, 3).unwrap();
        assert_eq!(custom_date(&t, "%Y%%z"), "2024%z");
        assert!(custom_date(&t, "%z").contains(':'));
        assert_eq!(custom_date(&t, "100%"), "");
    }
}
