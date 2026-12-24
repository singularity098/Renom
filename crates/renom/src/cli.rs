//! The command line: every panel's settings as options, the files or
//! folders to work on, and a preview (or, with `--apply`, the renaming).

use anyhow::{anyhow, bail, Context as _, Result};
use clap::{ArgAction, Parser, ValueEnum};
use std::path::{Path, PathBuf};

use renom_core::files::{self, FileInfo, SortKey, SortOptions};
use renom_core::rename::{self, Status};
use renom_core::rules::*;

const ABOUT: &str = "Renames many files at once: regular expressions, replacing, removing, \
case, numbering, dates, folder names, EXIF and MP3 tags, and more.\n\n\
Run without arguments for the window. With renaming options it previews the new names \
of the files given (folders given are listed, filters applied); add --apply to rename. \
The panels apply in the window's order: RegEx (1), Name (2), Replace (3), translations, \
Case (4), Remove (5), Move/Copy (6), Add (7), Auto Date (8), Folder name (9), \
Numbering (10), Extension (11), JavaScript.";

const AFTER: &str = "Examples:\n  \
renom --case title --ext lower ~/Music/*.MP3\n  \
renom --replace _ --with ' ' --trim -r ~/Documents --mask '*.pdf'\n  \
renom --name fixed --fixed-name Holiday --number suffix --number-sep - --number-pad 3 *.jpg --apply\n  \
renom --regex '^(\\d+) (.*)' --regex-replace '\\2 \\1' --regex-v2 .\n  \
renom --date prefix --date-type taken-original --date-format ymdhms --date-seg '' photos/\n  \
renom --preset tidy.json ~/Downloads --apply\n  \
renom --undo\n\n\
Without --apply nothing is changed. The exit status is 0 when every file can be (or was) \
renamed, 1 when some can't (a name taken, two the same, an invalid name), 2 for a bad \
command line.\n\nThe window's place: ~/.config/renom/window.json; the undo log: \
~/.local/state/renom/undo.json (RENOM_HOME overrides both).";

#[derive(Parser, Debug, Default)]
#[command(name = "renom", version, about = ABOUT, after_help = AFTER, max_term_width = 100)]
pub struct Args {
    /// Files to rename, or folders whose contents to list (see --directory).
    /// With no renaming options, a folder (or a preset) opens in the window.
    pub paths: Vec<PathBuf>,

    // ------------------------------------------------------------ actions
    /// Rename (without it, only show what would happen).
    #[arg(short = 'x', long, help_heading = "Actions")]
    pub apply: bool,
    /// Undo the last renaming (made here or in the window).
    #[arg(long, help_heading = "Actions")]
    pub undo: bool,
    /// Write a shell script that undoes the last renaming.
    #[arg(long, value_name = "FILE", help_heading = "Actions")]
    pub undo_script: Option<PathBuf>,
    /// Open the window, with these options and paths set.
    #[arg(long, help_heading = "Actions")]
    pub gui: bool,
    /// Load the rules from a preset (then the options given change them).
    #[arg(short, long, value_name = "FILE", help_heading = "Actions")]
    pub preset: Option<PathBuf>,
    /// Save the rules (preset and options together) to a preset.
    #[arg(long, value_name = "FILE", help_heading = "Actions")]
    pub save_preset: Option<PathBuf>,
    /// Rename from a text file of pairs: `old|new` or `old,new` per line.
    #[arg(long, value_name = "FILE", help_heading = "Actions")]
    pub pairs: Option<PathBuf>,
    /// Folders given are renamed themselves, not listed.
    #[arg(short = 'd', long, help_heading = "Actions")]
    pub directory: bool,
    /// Print the plan (or the result) as JSON.
    #[arg(long, help_heading = "Actions")]
    pub json: bool,
    /// Print only problems.
    #[arg(short, long, help_heading = "Actions")]
    pub quiet: bool,
    /// List files whose names don't change too.
    #[arg(short = 'a', long, help_heading = "Actions")]
    pub all: bool,
    /// Show how each new name was made, panel by panel.
    #[arg(long, help_heading = "Actions")]
    pub explain: bool,
    /// Append what was renamed to this log file.
    #[arg(long, value_name = "FILE", help_heading = "Actions")]
    pub log: Option<PathBuf>,
    /// The text <clip> stands for (the clipboard isn't read on the command line).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Actions")]
    pub clip: Option<String>,

    // ---------------------------------------------------------- RegEx (1)
    /// A regular expression to match.
    #[arg(long, value_name = "MATCH", allow_hyphen_values = true, help_heading = "RegEx (1)")]
    pub regex: Option<String>,
    /// What replaces the match: \1 or $1 for groups, \U \L \E \u \l for case.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "RegEx (1)")]
    pub regex_replace: Option<String>,
    /// Match the extension too.
    #[arg(long, help_heading = "RegEx (1)")]
    pub regex_ext: bool,
    /// Version 2: text outside the match kept, /g and /i, several joined by (?X).
    #[arg(long, help_heading = "RegEx (1)")]
    pub regex_v2: bool,
    /// Simple expressions: %1 … %9 match any text.
    #[arg(long, help_heading = "RegEx (1)")]
    pub regex_simple: bool,

    // ----------------------------------------------------------- Name (2)
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Name (2)")]
    pub name: Option<NameArg>,
    /// The fixed name (sets --name fixed).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Name (2)")]
    pub fixed_name: Option<String>,

    // -------------------------------------------------------- Replace (3)
    /// Text to replace (several: a|b; a position first: \first\ \last\ \start\ \end\ \second\…).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Replace (3)")]
    pub replace: Option<String>,
    /// What replaces it (several: 1|2).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Replace (3)")]
    pub with: Option<String>,
    #[arg(long, help_heading = "Replace (3)")]
    pub match_case: bool,
    /// Only the first occurrence.
    #[arg(long, help_heading = "Replace (3)")]
    pub replace_first: bool,

    // ----------------------------------------------------------- Case (4)
    #[arg(long, value_enum, value_name = "CASE", help_heading = "Case (4)")]
    pub case: Option<CaseArg>,
    /// Exceptions, separated by colons: PHP:doc, $word, $WORD, <clear>, <ic>, <rnup>, <rnlo>.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Case (4)")]
    pub case_except: Option<String>,

    // --------------------------------------------------------- Remove (5)
    #[arg(long, value_name = "N", help_heading = "Remove (5)")]
    pub remove_first: Option<u32>,
    #[arg(long, value_name = "N", help_heading = "Remove (5)")]
    pub remove_last: Option<u32>,
    /// From this character (counted from 1)…
    #[arg(long, value_name = "N", help_heading = "Remove (5)")]
    pub remove_from: Option<u32>,
    /// …to this one (0: the end).
    #[arg(long, value_name = "N", help_heading = "Remove (5)")]
    pub remove_to: Option<u32>,
    /// Each of these characters.
    #[arg(long, value_name = "CHARS", allow_hyphen_values = true, help_heading = "Remove (5)")]
    pub remove_chars: Option<String>,
    /// These words (separated by spaces).
    #[arg(long, value_name = "WORDS", allow_hyphen_values = true, help_heading = "Remove (5)")]
    pub remove_words: Option<String>,
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Remove (5)")]
    pub crop: Option<CropArg>,
    /// The text to crop at (special: * for anything, e.g. "[*]").
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Remove (5)")]
    pub crop_text: Option<String>,
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_digits: bool,
    /// All letters.
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_letters: bool,
    /// All symbols (anything but letters, digits and spaces).
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_symbols: bool,
    /// Characters 128–255.
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_high: bool,
    /// Accents off their letters (é → e).
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_accents: bool,
    /// Spaces at either end.
    #[arg(long, help_heading = "Remove (5)")]
    pub trim: bool,
    /// Double spaces made single.
    #[arg(long, help_heading = "Remove (5)")]
    pub remove_double_spaces: bool,
    #[arg(long, value_enum, value_name = "DOTS", help_heading = "Remove (5)")]
    pub lead_dots: Option<LeadDotsArg>,

    // ------------------------------------------------------ Move/Copy (6)
    #[arg(long, value_enum, value_name = "WHAT", help_heading = "Move/Copy (6)")]
    pub part: Option<PartArg>,
    #[arg(long, value_name = "N", help_heading = "Move/Copy (6)")]
    pub part_count: Option<u32>,
    #[arg(long, value_enum, value_name = "WHERE", help_heading = "Move/Copy (6)")]
    pub part_to: Option<PartToArg>,
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Move/Copy (6)")]
    pub part_pos: Option<i32>,
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Move/Copy (6)")]
    pub part_sep: Option<String>,

    // ------------------------------------------------------------ Add (7)
    /// Text before the name (tags: %ma %mo %r %t <(exif:Model)> <removed>…).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Add (7)")]
    pub prefix: Option<String>,
    /// Text put into the name (see --insert-at).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Add (7)")]
    pub insert: Option<String>,
    /// After this many characters (negative: from the end).
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Add (7)")]
    pub insert_at: Option<i32>,
    /// Text after the name (before the extension).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Add (7)")]
    pub suffix: Option<String>,
    /// A space before each capital letter.
    #[arg(long, help_heading = "Add (7)")]
    pub word_space: bool,

    // ------------------------------------------------------ Auto Date (8)
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Auto Date (8)")]
    pub date: Option<PlaceArg>,
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Auto Date (8)")]
    pub date_at: Option<i32>,
    #[arg(long, value_enum, value_name = "DATE", help_heading = "Auto Date (8)")]
    pub date_type: Option<DateSourceArg>,
    #[arg(long, value_enum, value_name = "FORMAT", help_heading = "Auto Date (8)")]
    pub date_format: Option<DateFormatArg>,
    /// A strftime format (sets --date-format custom): %Y %m %d %H %M %S %a %B…
    #[arg(long, value_name = "FMT", allow_hyphen_values = true, help_heading = "Auto Date (8)")]
    pub date_custom: Option<String>,
    /// Between the date and the name (default _).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Auto Date (8)")]
    pub date_sep: Option<String>,
    /// Between the date's parts (default -).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Auto Date (8)")]
    pub date_seg: Option<String>,
    /// Two-digit years.
    #[arg(long, help_heading = "Auto Date (8)")]
    pub date_short_year: bool,
    /// Hours added to the date.
    #[arg(long, value_name = "HOURS", allow_hyphen_values = true, help_heading = "Auto Date (8)")]
    pub date_offset: Option<i32>,

    // --------------------------------------------- Append Folder Name (9)
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Append Folder Name (9)")]
    pub folder: Option<FolderPlaceArg>,
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Append Folder Name (9)")]
    pub folder_sep: Option<String>,
    /// How many folders up (negative: that level's alone).
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Append Folder Name (9)")]
    pub folder_levels: Option<i32>,

    // ----------------------------------------------------- Numbering (10)
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Numbering (10)")]
    pub number: Option<PlaceArg>,
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Numbering (10)")]
    pub number_at: Option<i32>,
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Numbering (10)")]
    pub number_start: Option<i64>,
    #[arg(long, value_name = "N", allow_hyphen_values = true, help_heading = "Numbering (10)")]
    pub number_incr: Option<i64>,
    /// At least this many digits.
    #[arg(long, value_name = "N", help_heading = "Numbering (10)")]
    pub number_pad: Option<u32>,
    /// Between number and name (a : in it is replaced by the number).
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, help_heading = "Numbering (10)")]
    pub number_sep: Option<String>,
    /// Start again when this character of the new name changes.
    #[arg(long, value_name = "N", help_heading = "Numbering (10)")]
    pub number_break: Option<u32>,
    /// Start again in each folder.
    #[arg(long, help_heading = "Numbering (10)")]
    pub number_folder: bool,
    #[arg(long, value_enum, value_name = "TYPE", help_heading = "Numbering (10)")]
    pub number_type: Option<NumberTypeArg>,
    /// The base, 2–36 (default 10).
    #[arg(long, value_name = "N", help_heading = "Numbering (10)")]
    pub number_base: Option<u32>,
    #[arg(long, value_enum, value_name = "CASE", help_heading = "Numbering (10)")]
    pub number_case: Option<NumberCaseArg>,

    // ----------------------------------------------------- Extension (11)
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Extension (11)")]
    pub ext: Option<ExtArg>,
    /// The extension for fixed or extra (sets --ext fixed if --ext isn't given).
    #[arg(long, value_name = "EXT", allow_hyphen_values = true, help_heading = "Extension (11)")]
    pub ext_text: Option<String>,

    // ------------------------------------------------------- Filters (12)
    /// Wildcards: "*.jpg *.png", "!*.tmp" to leave out.
    #[arg(short, long, value_name = "MASK", help_heading = "Filters (12)")]
    pub mask: Option<String>,
    /// The mask is a regular expression.
    #[arg(long, help_heading = "Filters (12)")]
    pub mask_regex: bool,
    /// The mask tells capitals from small letters.
    #[arg(long, help_heading = "Filters (12)")]
    pub mask_case: bool,
    /// Don't list files.
    #[arg(long, help_heading = "Filters (12)")]
    pub no_files: bool,
    /// Don't list folders.
    #[arg(long, help_heading = "Filters (12)")]
    pub no_folders: bool,
    /// List hidden entries (starting with a dot).
    #[arg(long, help_heading = "Filters (12)")]
    pub hidden: bool,
    /// List the folders below too.
    #[arg(short, long, help_heading = "Filters (12)")]
    pub recursive: bool,
    /// How many levels below (0: all).
    #[arg(long, value_name = "N", help_heading = "Filters (12)")]
    pub levels: Option<u32>,
    #[arg(long, value_name = "N", help_heading = "Filters (12)")]
    pub name_min: Option<u32>,
    #[arg(long, value_name = "N", help_heading = "Filters (12)")]
    pub name_max: Option<u32>,
    #[arg(long, value_name = "N", help_heading = "Filters (12)")]
    pub path_min: Option<u32>,
    #[arg(long, value_name = "N", help_heading = "Filters (12)")]
    pub path_max: Option<u32>,
    /// A JavaScript condition, e.g. "object('size') > 10000".
    #[arg(long, value_name = "JS", allow_hyphen_values = true, help_heading = "Filters (12)")]
    pub condition: Option<String>,
    /// The order the files are numbered in.
    #[arg(long, value_enum, value_name = "KEY", help_heading = "Filters (12)")]
    pub sort: Option<SortArg>,
    /// Reverse the order.
    #[arg(long, help_heading = "Filters (12)")]
    pub reverse: bool,
    /// Sort 10 after 9 by text, not by number.
    #[arg(long, help_heading = "Filters (12)")]
    pub plain_sort: bool,
    /// Sort folders with the files, not before them.
    #[arg(long, help_heading = "Filters (12)")]
    pub mixed: bool,

    // -------------------------------------------------- New Location (13)
    /// Copy the files there under their new names.
    #[arg(long, value_name = "DIR", help_heading = "New Location (13)")]
    pub copy_to: Option<String>,
    /// Move the files there under their new names.
    #[arg(long, value_name = "DIR", help_heading = "New Location (13)")]
    pub move_to: Option<String>,

    // ------------------------------------------------------- Special (14)
    #[arg(long, value_enum, value_name = "SET", help_heading = "Special (14)")]
    pub read_only: Option<TriArg>,
    #[arg(long, value_enum, value_name = "SET", help_heading = "Special (14)")]
    pub executable: Option<TriArg>,
    /// Hide (a dot in front) or unhide.
    #[arg(long, value_enum, value_name = "SET", help_heading = "Special (14)")]
    pub hide: Option<TriArg>,
    /// New modification time: current, created, taken, or "YYYY-MM-DD HH:MM:SS".
    #[arg(long, value_name = "WHEN", help_heading = "Special (14)")]
    pub modified: Option<String>,
    /// Added to it: days, or "days HH:MM:SS" (negative to go back).
    #[arg(long, value_name = "DELTA", allow_hyphen_values = true, help_heading = "Special (14)")]
    pub modified_delta: Option<String>,
    /// New access time, as for --modified.
    #[arg(long, value_name = "WHEN", help_heading = "Special (14)")]
    pub accessed: Option<String>,
    #[arg(long, value_name = "DELTA", allow_hyphen_values = true, help_heading = "Special (14)")]
    pub accessed_delta: Option<String>,
    /// A character translation, FROM=TO (repeat for more): ß=s,s or 41=066.
    #[arg(long, value_name = "RULE", action = ArgAction::Append, allow_hyphen_values = true, help_heading = "Special (14)")]
    pub translate: Vec<String>,
    /// JavaScript to run for each name (sets newName, newExt, newLocation).
    #[arg(long, value_name = "CODE", allow_hyphen_values = true, help_heading = "Special (14)")]
    pub js: Option<String>,
    /// The JavaScript from a file.
    #[arg(long, value_name = "FILE", help_heading = "Special (14)")]
    pub js_file: Option<PathBuf>,

    // ------------------------------------------------------------ options
    /// Rename files' extensions as part of their names.
    #[arg(long, help_heading = "Renaming options")]
    pub ext_in_name: bool,
    /// Treat a dot in a folder's name as an extension.
    #[arg(long, help_heading = "Renaming options")]
    pub folder_ext: bool,
    /// A name taken gets a counter: format %name%_%count% (also %count00%, %counta%, %countA%).
    #[arg(long, value_name = "FORMAT", num_args = 0..=1, default_missing_value = "%name%_%count%", help_heading = "Renaming options")]
    pub prevent_duplicates: Option<String>,
    /// Replace files already called the new name (can't be undone).
    #[arg(long, help_heading = "Renaming options")]
    pub overwrite: bool,
    /// A / in a new name makes folders.
    #[arg(long, help_heading = "Renaming options")]
    pub make_folders: bool,
}

macro_rules! value_enum {
    ($arg:ident => $target:ty { $($v:ident => $t:expr),* $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
        pub enum $arg { $($v),* }
        impl From<$arg> for $target {
            fn from(a: $arg) -> Self { match a { $($arg::$v => $t),* } }
        }
    };
}

value_enum!(NameArg => NameMode { Keep => NameMode::Keep, Remove => NameMode::Remove, Fixed => NameMode::Fixed, Reverse => NameMode::Reverse });
value_enum!(CaseArg => CaseMode {
    Same => CaseMode::Same, Lower => CaseMode::Lower, Upper => CaseMode::Upper, Title => CaseMode::Title,
    TitleEnhanced => CaseMode::TitleEnhanced, Sentence => CaseMode::Sentence, Invert => CaseMode::Invert,
});
value_enum!(CropArg => Crop { None => Crop::None, Before => Crop::Before, After => Crop::After, Special => Crop::Special });
value_enum!(LeadDotsArg => LeadDots { None => LeadDots::None, One => LeadDots::One, Two => LeadDots::Two, All => LeadDots::All });
value_enum!(PartArg => PartSource {
    None => PartSource::None, CopyFirst => PartSource::CopyFirst, CopyLast => PartSource::CopyLast,
    MoveFirst => PartSource::MoveFirst, MoveLast => PartSource::MoveLast,
});
value_enum!(PartToArg => PartTarget { Start => PartTarget::Start, End => PartTarget::End, Position => PartTarget::Position });
value_enum!(PlaceArg => Placement {
    None => Placement::None, Prefix => Placement::Prefix, Suffix => Placement::Suffix, Both => Placement::Both, Insert => Placement::Insert,
});
value_enum!(FolderPlaceArg => Placement { None => Placement::None, Prefix => Placement::Prefix, Suffix => Placement::Suffix, Both => Placement::Both });
value_enum!(DateSourceArg => DateSource {
    Created => DateSource::Created, CreatedNew => DateSource::CreatedNew, Modified => DateSource::Modified,
    ModifiedNew => DateSource::ModifiedNew, Accessed => DateSource::Accessed, Current => DateSource::Current,
    TakenOriginal => DateSource::TakenOriginal, TakenDigitized => DateSource::TakenDigitized,
    TakenModified => DateSource::TakenModified, TakenRecent => DateSource::TakenRecent,
});
value_enum!(DateFormatArg => DateFormat {
    Dmy => DateFormat::Dmy, Dmyhm => DateFormat::Dmyhm, Dmyhms => DateFormat::Dmyhms,
    Mdy => DateFormat::Mdy, Mdyhm => DateFormat::Mdyhm, Mdyhms => DateFormat::Mdyhms,
    Ymd => DateFormat::Ymd, Ymdhm => DateFormat::Ymdhm, Ymdhms => DateFormat::Ymdhms, Custom => DateFormat::Custom,
});
value_enum!(NumberTypeArg => NumberStyle { Base => NumberStyle::Base, Letters => NumberStyle::Letters, Roman => NumberStyle::Roman });
value_enum!(NumberCaseArg => NumberCase { Default => NumberCase::Default, Upper => NumberCase::Upper, Lower => NumberCase::Lower });
value_enum!(ExtArg => ExtMode {
    Same => ExtMode::Same, Lower => ExtMode::Lower, Upper => ExtMode::Upper, Title => ExtMode::Title,
    Fixed => ExtMode::Fixed, Extra => ExtMode::Extra, Remove => ExtMode::Remove,
});
value_enum!(TriArg => Tri { Set => Tri::Set, Clear => Tri::Clear });
value_enum!(SortArg => SortKey {
    Name => SortKey::Name, Size => SortKey::Size, Type => SortKey::Kind, Modified => SortKey::Modified,
    Created => SortKey::Created, Accessed => SortKey::Accessed, Folder => SortKey::Subdir,
});

macro_rules! set {
    ($opt:expr => $field:expr) => {
        if let Some(v) = $opt.clone() {
            $field = v.into();
        }
    };
}

impl Args {
    /// The command line, read.
    pub fn read(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Self, clap::Error> {
        let mut a = Self::try_parse_from(args)?;
        // --prevent-duplicates may go without its format: what follows it
        // is then a file or folder, not a format (which has a % in it).
        if let Some(p) = a.prevent_duplicates.take_if(|f| !f.contains('%')) {
            a.prevent_duplicates = Some(Options::default().duplicate_format);
            a.paths.push(p.into());
        }
        Ok(a)
    }

    /// Whether anything asks for the command line rather than the window.
    pub fn wants_cli(&self) -> bool {
        if self.gui {
            return false;
        }
        let empty = Args {
            paths: self.paths.clone(),
            ..Default::default()
        };
        // Only paths (or nothing): the window. A single preset file opens
        // in the window as well.
        let mut plain = format!("{self:?}") != format!("{empty:?}");
        if self.preset.is_some() && !self.apply && self.paths.is_empty() && !self.json {
            let with_preset = Args {
                paths: self.paths.clone(),
                preset: self.preset.clone(),
                ..Default::default()
            };
            plain = format!("{self:?}") != format!("{with_preset:?}");
        }
        plain
    }

    /// The rules: the preset's (if any) with the options given on top.
    pub fn rules(&self) -> Result<Rules> {
        let mut r = match &self.preset {
            Some(p) => renom_core::preset::load(p)
                .with_context(|| format!("reading the preset {}", p.display()))?
                .rules,
            None => Rules::default(),
        };
        // RegEx (1)
        set!(self.regex => r.regex.pattern);
        set!(self.regex_replace => r.regex.replace);
        r.regex.include_ext |= self.regex_ext;
        r.regex.v2 |= self.regex_v2;
        r.regex.simple |= self.regex_simple;
        // Name (2)
        set!(self.name => r.name.mode);
        if let Some(f) = &self.fixed_name {
            r.name.fixed = f.clone();
            if self.name.is_none() {
                r.name.mode = NameMode::Fixed;
            }
        }
        // Replace (3)
        set!(self.replace => r.replace.find);
        set!(self.with => r.replace.with);
        r.replace.match_case |= self.match_case;
        r.replace.first |= self.replace_first;
        // Case (4)
        set!(self.case => r.case.mode);
        set!(self.case_except => r.case.except);
        // Remove (5)
        let m = &mut r.remove;
        set!(self.remove_first => m.first);
        set!(self.remove_last => m.last);
        set!(self.remove_from => m.from);
        set!(self.remove_to => m.to);
        set!(self.remove_chars => m.chars);
        set!(self.remove_words => m.words);
        set!(self.crop => m.crop);
        set!(self.crop_text => m.crop_text);
        if self.crop_text.is_some() && self.crop.is_none() && m.crop == Crop::None {
            m.crop = if self.crop_text.as_deref().unwrap_or("").contains('*') {
                Crop::Special
            } else {
                Crop::Before
            };
        }
        m.digits |= self.remove_digits;
        m.letters |= self.remove_letters;
        m.symbols |= self.remove_symbols;
        m.high |= self.remove_high;
        m.accents |= self.remove_accents;
        m.trim |= self.trim;
        m.double_spaces |= self.remove_double_spaces;
        set!(self.lead_dots => m.lead_dots);
        // Move/Copy (6)
        set!(self.part => r.move_copy.source);
        set!(self.part_count => r.move_copy.count);
        set!(self.part_to => r.move_copy.target);
        set!(self.part_pos => r.move_copy.pos);
        set!(self.part_sep => r.move_copy.sep);
        if r.move_copy.source != PartSource::None && r.move_copy.target == PartTarget::None {
            r.move_copy.target = PartTarget::End;
        }
        // Add (7)
        set!(self.prefix => r.add.prefix);
        set!(self.insert => r.add.insert);
        set!(self.insert_at => r.add.at);
        set!(self.suffix => r.add.suffix);
        r.add.word_space |= self.word_space;
        // Auto Date (8)
        let d = &mut r.auto_date;
        set!(self.date => d.mode);
        set!(self.date_at => d.at);
        set!(self.date_type => d.source);
        set!(self.date_format => d.format);
        if let Some(c) = &self.date_custom {
            d.custom = c.clone();
            if self.date_format.is_none() {
                d.format = DateFormat::Custom;
            }
        }
        set!(self.date_sep => d.sep);
        set!(self.date_seg => d.seg);
        if self.date_short_year {
            d.century = false;
        }
        set!(self.date_offset => d.offset);
        if d.mode == Placement::None
            && (self.date_type.is_some() || self.date_format.is_some() || self.date_custom.is_some())
        {
            d.mode = Placement::Suffix;
        }
        // Append Folder Name (9)
        set!(self.folder => r.folder.mode);
        set!(self.folder_sep => r.folder.sep);
        set!(self.folder_levels => r.folder.levels);
        // Numbering (10)
        let n = &mut r.numbering;
        set!(self.number => n.mode);
        set!(self.number_at => n.at);
        set!(self.number_start => n.start);
        set!(self.number_incr => n.incr);
        set!(self.number_pad => n.pad);
        set!(self.number_sep => n.sep);
        set!(self.number_break => n.brk);
        n.folder |= self.number_folder;
        set!(self.number_type => n.style);
        set!(self.number_base => n.base);
        set!(self.number_case => n.case);
        if let Some(b) = self.number_base {
            if !(2..=36).contains(&b) {
                bail!("--number-base must be from 2 to 36");
            }
        }
        // Extension (11)
        set!(self.ext => r.extension.mode);
        if let Some(t) = &self.ext_text {
            r.extension.text = t.clone();
            if self.ext.is_none() && !matches!(r.extension.mode, ExtMode::Fixed | ExtMode::Extra) {
                r.extension.mode = ExtMode::Fixed;
            }
        }
        // Filters (12)
        let f = &mut r.filters;
        set!(self.mask => f.mask);
        f.mask_is_regex |= self.mask_regex;
        f.match_case |= self.mask_case;
        if self.no_files {
            f.files = false;
        }
        if self.no_folders {
            f.folders = false;
        }
        f.hidden |= self.hidden;
        f.subfolders |= self.recursive;
        set!(self.levels => f.levels);
        set!(self.name_min => f.name_min);
        set!(self.name_max => f.name_max);
        set!(self.path_min => f.path_min);
        set!(self.path_max => f.path_max);
        set!(self.condition => f.condition);
        // New Location (13)
        match (&self.copy_to, &self.move_to) {
            (Some(_), Some(_)) => bail!("--copy-to and --move-to can't both be given"),
            (Some(p), None) => {
                r.location.mode = LocationMode::Copy;
                r.location.path = p.clone();
            }
            (None, Some(p)) => {
                r.location.mode = LocationMode::Move;
                r.location.path = p.clone();
            }
            _ => {}
        }
        // Special (14)
        let s = &mut r.special;
        set!(self.read_only => s.read_only);
        set!(self.executable => s.executable);
        set!(self.hide => s.hidden);
        if let Some(m) = &self.modified {
            s.modified = parse_stamp(m)?;
        }
        if let Some(m) = &self.accessed {
            s.accessed = parse_stamp(m)?;
        }
        for (delta, stamp) in [(&self.modified_delta, &mut s.modified), (&self.accessed_delta, &mut s.accessed)] {
            if let Some(d) = delta {
                if rename::parse_delta(d).is_none() {
                    bail!("a time delta is days, or \"days HH:MM:SS\": {d}");
                }
                stamp.delta = d.clone();
            }
        }
        if !self.translate.is_empty() {
            s.translations = self.translate.join("\n");
        }
        set!(self.js => s.javascript);
        if let Some(p) = &self.js_file {
            s.javascript = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        }
        // Options
        let o = &mut r.options;
        o.file_ext_in_name |= self.ext_in_name;
        if self.folder_ext {
            o.folder_ext_in_name = false;
        }
        if let Some(fmt) = &self.prevent_duplicates {
            o.prevent_duplicates = true;
            o.duplicate_format = fmt.clone();
        }
        o.overwrite |= self.overwrite;
        o.make_folders |= self.make_folders;
        // Rename pairs
        if let Some(p) = &self.pairs {
            r.pairs = renom_core::preset::read_pairs(p).with_context(|| format!("reading {}", p.display()))?;
        }
        Ok(r)
    }

    pub fn sort(&self) -> Option<SortOptions> {
        Some(SortOptions {
            key: self.sort.map(Into::into).unwrap_or(SortKey::Name),
            descending: self.reverse,
            natural: !self.plain_sort,
            mixed: self.mixed,
        })
    }
}

fn parse_stamp(s: &str) -> Result<Stamp> {
    let mode = match s.to_ascii_lowercase().as_str() {
        "keep" => StampMode::Keep,
        "current" | "now" => StampMode::Current,
        "created" => StampMode::Created,
        "taken" => StampMode::Taken,
        _ => {
            if rename::parse_time(s).is_none() {
                bail!("a time is current, created, taken or \"YYYY-MM-DD HH:MM:SS\": {s}");
            }
            return Ok(Stamp {
                mode: StampMode::Fixed,
                value: s.to_string(),
                delta: String::new(),
            });
        }
    };
    Ok(Stamp {
        mode,
        ..Default::default()
    })
}

/// A path as given, from the root: whatever folder this is run in, the
/// undo log and the folder names in it (Append Folder Name (9)) hold, and a
/// file given in two ways is one file.
fn from_root(p: &Path) -> std::io::Result<PathBuf> {
    let whole = std::path::absolute(p)?;
    if !whole.components().any(|c| c == std::path::Component::ParentDir) {
        return Ok(whole);
    }
    match (whole.parent(), whole.file_name()) {
        (Some(dir), Some(name)) => Ok(dir.canonicalize()?.join(name)),
        _ => whole.canonicalize(),
    }
}

/// The files to work on: files given as they are, folders listed with the
/// filters (or as they are, with --directory), sorted.
pub fn collect(paths: &[PathBuf], rules: &Rules, directory: bool, sort: SortOptions) -> Result<Vec<FileInfo>> {
    #[cfg(feature = "js")]
    let condition = if rules.filters.condition.trim().is_empty() {
        None
    } else {
        Some(renom_core::js::Script::new(&rules.filters.condition).map_err(|e| anyhow!("the filter condition: {e}"))?)
    };
    let test = |f: &FileInfo| -> bool {
        #[cfg(feature = "js")]
        if let Some(c) = &condition {
            return c.test(f).unwrap_or_else(|e| {
                log::warn!("the filter condition, for {}: {e}", f.name);
                false
            });
        }
        let _ = f;
        true
    };
    let mut out = Vec::new();
    let paths: Vec<PathBuf> = if paths.is_empty() { vec![PathBuf::from(".")] } else { paths.to_vec() };
    for p in &paths {
        let md = std::fs::symlink_metadata(p).with_context(|| format!("{}", p.display()))?;
        let p = &from_root(p).with_context(|| format!("{}", p.display()))?;
        if md.is_dir() && !directory {
            out.extend(files::list(p, &rules.filters, Some(&test)).map_err(|e| anyhow!(e))?);
        } else {
            let info = FileInfo::read(p, p.parent().unwrap_or(p))?;
            if test(&info) {
                out.push(info);
            }
        }
    }
    // The same file given twice (a folder and a file in it) only once.
    let mut seen = std::collections::HashSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    let mut order: Vec<usize> = (0..out.len()).collect();
    files::sort_indexes(&out, &mut order, sort, &|_| String::new());
    let mut sorted: Vec<Option<FileInfo>> = out.into_iter().map(Some).collect();
    Ok(order.into_iter().map(|i| sorted[i].take().unwrap()).collect())
}

/// Runs the command line; returns the exit status.
pub fn run(args: &Args) -> Result<i32> {
    if args.undo {
        let Some(log) = rename::load_undo() else {
            eprintln!("renom: there is no renaming to undo");
            return Ok(1);
        };
        let failed = rename::undo_saved(&log);
        for (p, e) in &failed {
            eprintln!("renom: {}: {e}", p.display());
        }
        if failed.is_empty() {
            if !args.quiet {
                println!("Undid the renaming of {} ({} steps).", log.when, log.steps.len());
            }
            return Ok(0);
        }
        return Ok(1);
    }
    if let Some(out) = &args.undo_script {
        let Some(log) = rename::load_undo() else {
            eprintln!("renom: there is no renaming to undo");
            return Ok(1);
        };
        std::fs::write(out, rename::undo_script(&log))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755));
        }
        return Ok(0);
    }

    let mut rules = args.rules()?;
    if let Some(p) = &args.save_preset {
        let folder = args.paths.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        renom_core::preset::save(p, &rules, &folder)?;
        if !args.quiet {
            println!("Saved the rules to {}.", p.display());
        }
        if args.paths.is_empty() {
            return Ok(0);
        }
    }

    let files = collect(&args.paths, &rules, args.directory, args.sort().unwrap())?;
    let env = Env {
        clipboard: args.clip.clone().unwrap_or_default(),
    };
    // From this folder, for the script as for the plan (one it sets itself
    // is from the file's own).
    let to = &mut rules.location.path;
    if !to.trim().is_empty() && !renom_core::remote::is_url(to) {
        *to = std::path::absolute(rename::expand_home(to))?.to_string_lossy().into_owned();
    }
    let compiled = rules.compile_with(env).map_err(|e| anyhow!("{e}"))?;
    let mut counter = Counter::default();
    let refs: Vec<&FileInfo> = files.iter().collect();
    let mut traces = Vec::new();
    let names: Vec<NewName> = refs
        .iter()
        .map(|f| {
            let mut t = Trace::new();
            let n = compiled.new_name(f, &mut counter, args.explain.then_some(&mut t));
            traces.push(t);
            n
        })
        .collect();
    let items = rename::plan(&refs, &names, &rules);
    let errors = items.iter().filter(|i| i.status.is_error()).count();
    let changing = items.iter().filter(|i| i.status == Status::Ready).count();
    // Paths are shown from here when any was given so.
    let here = (args.paths.is_empty() || args.paths.iter().any(|p| p.is_relative()))
        .then(std::env::current_dir)
        .and_then(Result::ok);
    let here = here.as_deref();

    if !args.apply {
        if args.json {
            print_json(&items, None, here)?;
        } else {
            print_plan(&items, &traces, args, here);
            if !args.quiet {
                println!(
                    "\n{} of {} would be renamed{}{}. Nothing was changed: add --apply to rename.",
                    changing,
                    items.len(),
                    if errors > 0 { format!(", {errors} can't be") } else { String::new() },
                    if rules.sets_attributes() {
                        format!("; {} would have attributes or times set", items.len() - errors)
                    } else {
                        String::new()
                    }
                );
            }
        }
        return Ok(if errors > 0 { 1 } else { 0 });
    }

    if !rules.acts() {
        if args.json {
            print_json(&[], None, here)?;
        } else if !args.quiet {
            println!("No renaming rules given: nothing to do (see renom --help).");
        }
        return Ok(0);
    }
    let report = rename::execute(&items, &rules);
    // The files are renamed by now: what goes wrong after is told, and the
    // rest still done.
    let mut undoable = false;
    if !report.undo.steps.is_empty() {
        match rename::save_undo(&report.undo) {
            Ok(()) => undoable = true,
            Err(e) => eprintln!("renom: the undo log could not be kept, so this can't be undone: {e}"),
        }
    }
    let mut log_failed = false;
    if let Some(log) = &args.log {
        if let Err(e) = rename::append_log(log, "renamed", &report.pairs(&items)) {
            eprintln!("renom: {}: {e}", log.display());
            log_failed = true;
        }
    }
    if args.json {
        print_json(&items, Some(&report), here)?;
    } else {
        if !args.quiet {
            print_plan(&items, &traces, args, here);
        }
        for (p, e) in &report.failed {
            eprintln!("renom: {}: {e}", display_path(p, here));
        }
        if !args.quiet {
            println!(
                "\nRenamed {} of {}{}{}{}.",
                report.renamed,
                items.len(),
                if errors > 0 { format!("; {errors} left alone (see above)") } else { String::new() },
                if report.changed > 0 {
                    format!("; attributes or times set on {}", report.changed)
                } else {
                    String::new()
                },
                if undoable { "; renom --undo puts them back" } else { "" }
            );
        }
    }
    Ok(if errors > 0 || !report.ok() || log_failed { 1 } else { 0 })
}

/// A path as shown: from the folder `here`, if it is below it.
fn display_path(p: &Path, here: Option<&Path>) -> String {
    let short = here.and_then(|h| p.strip_prefix(h).ok()).filter(|p| !p.as_os_str().is_empty());
    short.unwrap_or(p).to_string_lossy().into_owned()
}

fn print_plan(items: &[rename::Item], traces: &[Trace], args: &Args, here: Option<&Path>) {
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdout());
    let paint = |code: &str, s: &str| if tty { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() };
    let width = items
        .iter()
        .filter(|i| args.all || i.status != Status::Unchanged)
        .map(|i| display_path(&i.from, here).chars().count())
        .max()
        .unwrap_or(0)
        .min(60);
    for (i, item) in items.iter().enumerate() {
        let from = display_path(&item.from, here);
        match &item.status {
            Status::Unchanged if !args.all => continue,
            Status::Unchanged => println!("{}", paint("2", &format!("{from:width$}   (unchanged)"))),
            Status::Ready if args.quiet => {}
            Status::Ready => {
                let same_dir = item.from.parent() == item.to.parent();
                let to = if same_dir {
                    item.to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                } else {
                    display_path(&item.to, here)
                };
                let note = if item.adjusted { paint("33", "  (counter added: name taken)") } else { String::new() };
                println!("{from:width$} → {}{note}", paint("1;38;5;208", &to));
            }
            s => {
                let to = item.to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let to = if to.is_empty() || item.to == item.from { String::new() } else { format!("{to}: ") };
                eprintln!("{from:width$} ✗ {}", paint("31", &format!("{to}{}", s.describe())));
            }
        }
        if args.explain {
            if let Some(t) = traces.get(i) {
                for (panel, name) in t.iter().skip(1) {
                    println!("    {} {}", paint("2", &format!("{panel:>28}:")), name);
                }
            }
        }
    }
}

fn print_json(items: &[rename::Item], report: Option<&rename::Report>, here: Option<&Path>) -> Result<()> {
    let list: Vec<serde_json::Value> = items
        .iter()
        .map(|i| {
            let failed = report.and_then(|r| r.failed.iter().find(|(p, _)| *p == i.from)).map(|(_, e)| e.clone());
            serde_json::json!({
                "from": display_path(&i.from, here),
                "to": display_path(&i.to, here),
                "status": match &i.status {
                    Status::Unchanged => "unchanged",
                    Status::Ready => if report.is_some() { if failed.is_some() { "failed" } else { "renamed" } } else { "ready" },
                    Status::Invalid(_) => "invalid",
                    Status::Duplicate => "duplicate",
                    Status::Exists => "exists",
                },
                "problem": if i.status.is_error() { Some(i.status.describe()) } else { failed },
            })
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&list)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Args {
        Args::read(std::iter::once("renom").chain(args.iter().copied()).map(Into::into)).unwrap()
    }

    #[test]
    fn window_or_command_line() {
        assert!(!parse(&[]).wants_cli());
        assert!(!parse(&["/tmp"]).wants_cli());
        assert!(parse(&["--case", "upper", "/tmp"]).wants_cli());
        assert!(!parse(&["--gui", "--case", "upper"]).wants_cli());
        assert!(!parse(&["--preset", "x.json"]).wants_cli());
        assert!(parse(&["--preset", "x.json", "dir"]).wants_cli());
        assert!(parse(&["--undo"]).wants_cli());
    }

    #[test]
    fn options_make_rules() {
        let a = parse(&[
            "--replace", "_", "--with", " ", "--case", "title-enhanced", "--number", "suffix",
            "--number-pad", "3", "--number-start", "-5", "--insert-at", "-2", "--fixed-name", "x",
            "--date-custom", "%Y", "--ext-text", "jpg", "--translate", "a=b", "--translate", "c=d",
            "--prevent-duplicates", "--crop-text", "[*]",
        ]);
        let r = a.rules().unwrap();
        assert_eq!(r.replace.find, "_");
        assert_eq!(r.case.mode, CaseMode::TitleEnhanced);
        assert_eq!(r.numbering.mode, Placement::Suffix);
        assert_eq!(r.numbering.start, -5);
        assert_eq!(r.add.at, -2);
        assert_eq!(r.name.mode, NameMode::Fixed);
        assert_eq!(r.auto_date.format, DateFormat::Custom);
        assert_eq!(r.auto_date.mode, Placement::Suffix);
        assert_eq!(r.extension.mode, ExtMode::Fixed);
        assert_eq!(r.special.translations, "a=b\nc=d");
        assert!(r.options.prevent_duplicates);
        assert_eq!(r.options.duplicate_format, "%name%_%count%");
        assert_eq!(r.remove.crop, Crop::Special);
        assert!(parse(&["--modified", "yesterday"]).rules().is_err());
        assert!(parse(&["--copy-to", "a", "--move-to", "b"]).rules().is_err());
    }

    #[test]
    fn text_may_begin_with_a_dash() {
        let r = parse(&["--suffix", "-copy", "--number-sep", "- ", "--replace", "_", "--with", "--"]).rules().unwrap();
        assert_eq!((&*r.add.suffix, &*r.numbering.sep, &*r.replace.with), ("-copy", "- ", "--"));
    }

    #[test]
    fn a_folder_after_prevent_duplicates_is_not_its_format() {
        let a = parse(&["--case", "upper", "--prevent-duplicates", "photos/"]);
        assert_eq!(a.paths, [PathBuf::from("photos/")]);
        assert_eq!(a.rules().unwrap().options.duplicate_format, "%name%_%count%");
        let a = parse(&["--prevent-duplicates", "%name% (%count%)", "photos/"]);
        assert_eq!(a.paths, [PathBuf::from("photos/")]);
        assert_eq!(a.rules().unwrap().options.duplicate_format, "%name% (%count%)");
    }

    #[test]
    fn paths_from_the_root() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(from_root(Path::new("Cargo.toml")).unwrap(), here.join("Cargo.toml"));
        assert_eq!(from_root(Path::new("./src")).unwrap(), here.join("src"));
        assert_eq!(from_root(Path::new("src/../Cargo.toml")).unwrap(), here.canonicalize().unwrap().join("Cargo.toml"));
        let list = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            collect(&paths, &Rules::default(), false, SortOptions::default()).unwrap()
        };
        assert_eq!(list(&["Cargo.toml", "./Cargo.toml", "src/../Cargo.toml"]).len(), 1);
        assert_eq!(list(&["Cargo.toml"])[0].path, here.join("Cargo.toml"));
        assert_eq!(display_path(&here.join("a/b"), Some(&here)), "a/b");
        assert_eq!(display_path(&here.join("a/b"), None), here.join("a/b").to_string_lossy());
    }

    #[test]
    fn previews_and_applies() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a b.TXT"), b"").unwrap();
        std::fs::write(d.path().join("c.txt"), b"").unwrap();
        std::env::set_var("RENOM_HOME", d.path().join("state"));
        let dir = d.path().to_string_lossy().into_owned();
        let a = parse(&["--replace", " ", "--with", "_", "--ext", "lower", "--no-folders", "-q", &dir]);
        assert_eq!(run(&a).unwrap(), 0);
        assert!(d.path().join("a b.TXT").exists());
        let a = parse(&["--replace", " ", "--with", "_", "--ext", "lower", "-q", "--apply", &dir]);
        assert_eq!(run(&a).unwrap(), 0);
        assert!(d.path().join("a_b.txt").exists());
        assert_eq!(run(&parse(&["--undo", "-q"])).unwrap(), 0);
        assert!(d.path().join("a b.TXT").exists());
        // Two names the same: status 1, nothing renamed for that one.
        let a = parse(&["--name", "fixed", "--fixed-name", "same", "--ext", "lower", "-q", "--apply", &dir]);
        assert_eq!(run(&a).unwrap(), 1);
    }
}
