//! The text work behind the panels: regular-expression replacements with
//! case changes, Replace's several replacements and positions, character
//! translations, case and its exceptions, removing, moving and adding.

use crate::rules::{CaseMode, Crop, LeadDots, MoveCopyRule, PartSource, PartTarget, RemoveRule};

// ------------------------------------------------------------ characters

pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// The byte index of the `n`th character (the end if there are fewer).
pub fn byte_at(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// A position in characters: `at` from the start, or from the end when
/// negative, kept within the text.
pub fn position(len: usize, at: i32) -> usize {
    if at < 0 {
        len.saturating_sub(at.unsigned_abs() as usize)
    } else {
        (at as usize).min(len)
    }
}

pub fn insert_at(s: &str, text: &str, at: i32) -> String {
    let i = byte_at(s, position(char_len(s), at));
    format!("{}{}{}", &s[..i], text, &s[i..])
}

/// `s` split at each `sep` not preceded by a backslash (the backslash
/// dropped there).
pub fn split_unescaped(s: &str, sep: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('\\').and_then(|r| r.strip_prefix(sep)) {
            out.last_mut().unwrap().push_str(sep);
            rest = after;
        } else if let Some(after) = rest.strip_prefix(sep) {
            out.push(String::new());
            rest = after;
        } else {
            let c = rest.chars().next().unwrap();
            out.last_mut().unwrap().push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

// ---------------------------------------------------- regex replacements

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Group(usize),
    /// `\10` or `$10`: group 10, or group 1 and a 0 when there is none.
    Digits(usize),
    Named(String),
    Upper,
    Lower,
    End,
    NextUpper,
    NextLower,
}

/// A replacement for RegEx (1): text, groups (`\1`, `$1`, `${name}`, `$&`;
/// `%1` in simple expressions) and case changes (`\U` `\L` until `\E`, `\u`
/// `\l` for the next letter).
#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pieces: Vec<Piece>,
    simple: bool,
}

impl Replacement {
    pub fn parse(s: &str, simple: bool) -> Self {
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut chars = s.chars().peekable();
        let digits = |chars: &mut std::iter::Peekable<std::str::Chars>| {
            let mut n = String::new();
            while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit() && n.len() < 2) {
                n.push(*d);
                chars.next();
            }
            n.parse::<usize>().ok()
        };
        macro_rules! push {
            ($p:expr) => {{
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                pieces.push($p);
            }};
        }
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.peek().copied() {
                    Some(d) if d.is_ascii_digit() => push!(Piece::Digits(digits(&mut chars).unwrap())),
                    Some('U') => {
                        chars.next();
                        push!(Piece::Upper)
                    }
                    Some('L') => {
                        chars.next();
                        push!(Piece::Lower)
                    }
                    Some('E') => {
                        chars.next();
                        push!(Piece::End)
                    }
                    Some('u') => {
                        chars.next();
                        push!(Piece::NextUpper)
                    }
                    Some('l') => {
                        chars.next();
                        push!(Piece::NextLower)
                    }
                    Some(other) => {
                        chars.next();
                        text.push(other);
                    }
                    None => text.push('\\'),
                },
                '$' => match chars.peek().copied() {
                    Some(d) if d.is_ascii_digit() => push!(Piece::Digits(digits(&mut chars).unwrap())),
                    Some('&') => {
                        chars.next();
                        push!(Piece::Group(0))
                    }
                    Some('$') => {
                        chars.next();
                        text.push('$');
                    }
                    Some('{') => {
                        let mut name = String::new();
                        let mut probe = chars.clone();
                        probe.next();
                        let mut closed = false;
                        for c in probe.by_ref() {
                            if c == '}' {
                                closed = true;
                                break;
                            }
                            name.push(c);
                        }
                        if closed && !name.is_empty() {
                            chars = probe;
                            match name.parse::<usize>() {
                                Ok(n) => push!(Piece::Group(n)),
                                Err(_) => push!(Piece::Named(name)),
                            }
                        } else {
                            text.push('$');
                        }
                    }
                    _ => text.push('$'),
                },
                '%' if simple && chars.peek().is_some_and(|d| ('1'..='9').contains(d)) => {
                    let d = chars.next().unwrap();
                    push!(Piece::Named(format!("g{d}")))
                }
                c => text.push(c),
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Self { pieces, simple }
    }

    pub fn expand(&self, caps: &fancy_regex::Captures) -> String {
        #[derive(Clone, Copy, PartialEq)]
        enum Mode {
            Same,
            Upper,
            Lower,
        }
        let mut out = String::new();
        let mut mode = Mode::Same;
        let mut next = Mode::Same;
        let emit = |s: &str, mode: Mode, next: &mut Mode, out: &mut String| {
            for c in s.chars() {
                let m = if *next != Mode::Same {
                    std::mem::replace(next, Mode::Same)
                } else {
                    mode
                };
                match m {
                    Mode::Same => out.push(c),
                    Mode::Upper => out.extend(c.to_uppercase()),
                    Mode::Lower => out.extend(c.to_lowercase()),
                }
            }
        };
        for p in &self.pieces {
            match p {
                Piece::Text(t) => emit(t, mode, &mut next, &mut out),
                Piece::Group(n) => {
                    let g = if self.simple {
                        caps.name(&format!("g{n}")).or_else(|| caps.get(*n))
                    } else {
                        caps.get(*n)
                    };
                    if let Some(m) = g {
                        emit(m.as_str(), mode, &mut next, &mut out);
                    }
                }
                Piece::Digits(n) => {
                    let (n, digit) = if *n >= 10 && *n >= caps.len() { (n / 10, Some(n % 10)) } else { (*n, None) };
                    if let Some(m) = caps.get(n) {
                        emit(m.as_str(), mode, &mut next, &mut out);
                    }
                    if let Some(d) = digit {
                        emit(&d.to_string(), mode, &mut next, &mut out);
                    }
                }
                Piece::Named(name) => {
                    if let Some(m) = caps.name(name) {
                        emit(m.as_str(), mode, &mut next, &mut out);
                    }
                }
                Piece::Upper => mode = Mode::Upper,
                Piece::Lower => mode = Mode::Lower,
                Piece::End => mode = Mode::Same,
                Piece::NextUpper => next = Mode::Upper,
                Piece::NextLower => next = Mode::Lower,
            }
        }
        out
    }
}

/// A simple expression (`%1-%2`) as a regular expression: each `%n` a named
/// group of any text (one character when another tag follows at once, as
/// much as possible when last), the rest literal, the whole name matched.
pub fn simple_to_regex(p: &str) -> String {
    enum Tok {
        Lit(char),
        Tag(char),
    }
    let mut toks = Vec::new();
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' && chars.peek().is_some_and(|d| ('1'..='9').contains(d)) {
            toks.push(Tok::Tag(chars.next().unwrap()));
        } else {
            toks.push(Tok::Lit(c));
        }
    }
    let mut re = String::from("^");
    let mut seen = std::collections::HashSet::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(c) => re.push_str(&fancy_regex::escape(&c.to_string())),
            Tok::Tag(d) => {
                let body = match toks.get(i + 1) {
                    Some(Tok::Tag(_)) => ".",
                    None => ".*",
                    Some(Tok::Lit(_)) => ".*?",
                };
                if seen.insert(*d) {
                    re.push_str(&format!("(?P<g{d}>{body})"));
                } else {
                    re.push_str(&format!("(?:{body})"));
                }
            }
        }
    }
    re.push('$');
    re
}

/// `/g` and `/i` at the end of a version 2 expression: (pattern, global,
/// ignore case).
pub fn strip_modifiers(p: &str) -> (String, bool, bool) {
    let mut p = p.to_string();
    let (mut global, mut ignore) = (false, false);
    loop {
        if let Some(rest) = p.strip_suffix("/g") {
            global = true;
            p = rest.to_string();
        } else if let Some(rest) = p.strip_suffix("/i") {
            ignore = true;
            p = rest.to_string();
        } else if let Some(rest) = p.strip_suffix("/gi").or_else(|| p.strip_suffix("/ig")) {
            global = true;
            ignore = true;
            p = rest.to_string();
        } else {
            break;
        }
    }
    (p, global, ignore)
}

// ------------------------------------------------------------- Replace

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    All,
    First,
    Last,
    Start,
    End,
    Nth(usize),
}

/// One replacement of Replace (3).
#[derive(Clone, Debug, PartialEq)]
pub struct Replace {
    pub find: String,
    pub with: String,
    pub which: Which,
}

pub fn parse_replace(find: &str, with: &str) -> Vec<Replace> {
    if find.is_empty() {
        return vec![];
    }
    let finds = split_unescaped(find, "|");
    let withs = split_unescaped(with, "|");
    finds
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let (which, f) = position_modifier(f);
            if f.is_empty() {
                return None;
            }
            let with = withs.get(i).or(withs.last()).cloned().unwrap_or_default();
            Some(Replace {
                find: f.to_string(),
                with,
                which,
            })
        })
        .collect()
}

fn position_modifier(s: &str) -> (Which, &str) {
    const NAMES: [(&str, Which); 12] = [
        ("first", Which::First),
        ("last", Which::Last),
        ("start", Which::Start),
        ("end", Which::End),
        ("second", Which::Nth(2)),
        ("third", Which::Nth(3)),
        ("fourth", Which::Nth(4)),
        ("fifth", Which::Nth(5)),
        ("sixth", Which::Nth(6)),
        ("seventh", Which::Nth(7)),
        ("eighth", Which::Nth(8)),
        ("ninth", Which::Nth(9)),
    ];
    if let Some(rest) = s.strip_prefix('\\') {
        for (name, which) in NAMES {
            let n = name.len();
            if rest.get(..n).is_some_and(|r| r.eq_ignore_ascii_case(name))
                && rest.as_bytes().get(n) == Some(&b'\\')
            {
                return (which, &rest[n + 1..]);
            }
        }
    }
    (Which::All, s)
}

impl Replace {
    pub fn apply(&self, s: &str, match_case: bool, first_only: bool, clip: &str) -> String {
        let find = self.find.replace("<clip>", clip);
        let with = self.with.replace("<clip>", clip);
        // Longer than the name, it can't be in it (a clipboard may be far
        // longer than a pattern can be).
        if find.is_empty() || char_len(&find) > char_len(s) {
            return s.to_string();
        }
        let re = regex::RegexBuilder::new(&regex::escape(&find))
            .case_insensitive(!match_case)
            .build()
            .expect("an escaped pattern always compiles");
        let matches: Vec<regex::Match> = re.find_iter(s).collect();
        let which = if first_only && self.which == Which::All {
            Which::First
        } else {
            self.which
        };
        let chosen: Vec<&regex::Match> = match which {
            Which::All => matches.iter().collect(),
            Which::First => matches.first().into_iter().collect(),
            Which::Last => matches.last().into_iter().collect(),
            Which::Start => matches.first().filter(|m| m.start() == 0).into_iter().collect(),
            Which::End => matches.last().filter(|m| m.end() == s.len()).into_iter().collect(),
            Which::Nth(n) => matches.get(n - 1).into_iter().collect(),
        };
        let mut out = String::with_capacity(s.len());
        let mut last = 0;
        for m in chosen {
            out.push_str(&s[last..m.start()]);
            out.push_str(&with);
            last = m.end();
        }
        out.push_str(&s[last..]);
        out
    }
}

// ------------------------------------------------- character translations

/// Special's character translations: `FROM=TO` per line, each side values
/// separated by commas, each a character, two hex digits or three decimal
/// digits (else the text as written).
pub fn parse_translations(s: &str) -> Vec<(String, String)> {
    let side = |s: &str| -> Option<String> {
        let mut out = String::new();
        for tok in s.split(',') {
            let n = tok.chars().count();
            let c = if n == 2 && tok.chars().all(|c| c.is_ascii_hexdigit()) {
                char::from_u32(u32::from_str_radix(tok, 16).ok()?)?.to_string()
            } else if n == 3 && tok.chars().all(|c| c.is_ascii_digit()) {
                char::from_u32(tok.parse().ok()?)?.to_string()
            } else {
                tok.to_string()
            };
            out.push_str(&c);
        }
        Some(out)
    };
    s.lines()
        .filter_map(|line| {
            let (from, to) = line.split_once('=')?;
            let from = side(from)?;
            (!from.is_empty()).then_some((from, side(to)?))
        })
        .collect()
}

// ------------------------------------------------------------------ case

const SMALL_WORDS: [&str; 21] = [
    "a", "an", "and", "as", "at", "but", "by", "en", "for", "if", "in", "nor", "of", "on", "or",
    "per", "the", "to", "v", "vs", "via",
];

/// Case (4)'s exceptions, read from their colon-separated text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaseExceptions {
    fixed: Vec<String>,
    small: Vec<String>,
    always_upper: Vec<String>,
    clear: bool,
    ignore_caps: bool,
    roman_upper: bool,
    roman_lower: bool,
}

impl CaseExceptions {
    pub fn parse(s: &str) -> Self {
        let mut e = Self::default();
        for item in s.split(':') {
            match item.trim() {
                "<clear>" => e.clear = true,
                "<ic>" => e.ignore_caps = true,
                "<rnup>" => e.roman_upper = true,
                "<rnlo>" => e.roman_lower = true,
                t if t.len() > 1 && t.starts_with('$') => {
                    let w = &t[1..];
                    if w.chars().any(|c| c.is_alphabetic()) && !w.chars().any(|c| c.is_lowercase()) {
                        e.always_upper.push(w.to_lowercase());
                    } else {
                        e.small.push(w.to_lowercase());
                    }
                }
                _ if item.trim().is_empty() => {}
                _ => e.fixed.push(item.to_string()),
            }
        }
        e
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '’'
}

/// The text split into words and what's between them: (is a word, text).
fn segments(s: &str) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = Vec::new();
    for c in s.chars() {
        let w = is_word_char(c);
        match out.last_mut() {
            Some((lw, t)) if *lw == w => t.push(c),
            _ => out.push((w, c.to_string())),
        }
    }
    out
}

fn capitalise(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    for (i, c) in w.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

pub fn change_case(s: &str, mode: CaseMode, ex: &CaseExceptions) -> String {
    let mut out = match mode {
        CaseMode::Same => s.to_string(),
        CaseMode::Lower => s.to_lowercase(),
        CaseMode::Upper => s.to_uppercase(),
        CaseMode::Invert => s
            .chars()
            .flat_map(|c| {
                if c.is_uppercase() {
                    c.to_lowercase().collect::<Vec<_>>()
                } else {
                    c.to_uppercase().collect::<Vec<_>>()
                }
            })
            .collect(),
        CaseMode::Title => segments(s)
            .into_iter()
            .map(|(w, t)| if w { capitalise(&t) } else { t })
            .collect(),
        CaseMode::TitleEnhanced => {
            let segs = segments(s);
            let words: Vec<usize> = segs
                .iter()
                .enumerate()
                .filter(|(_, (w, _))| *w)
                .map(|(i, _)| i)
                .collect();
            let (first, last) = (words.first().copied(), words.last().copied());
            segs.into_iter()
                .enumerate()
                .map(|(i, (w, t))| {
                    if !w {
                        return t;
                    }
                    let lower = t.to_lowercase();
                    if ex.always_upper.contains(&lower) {
                        return t.to_uppercase();
                    }
                    let caps = t.chars().any(|c| c.is_alphabetic())
                        && !t.chars().any(|c| c.is_lowercase());
                    if ex.ignore_caps && caps {
                        return t;
                    }
                    let small = (!ex.clear && SMALL_WORDS.contains(&lower.as_str()))
                        || ex.small.contains(&lower);
                    if small && Some(i) != first && Some(i) != last {
                        lower
                    } else {
                        capitalise(&t)
                    }
                })
                .collect()
        }
        CaseMode::Sentence => {
            let mut out = String::with_capacity(s.len());
            let mut cap = true;
            for c in s.chars() {
                if cap && c.is_alphabetic() {
                    out.extend(c.to_uppercase());
                    cap = false;
                } else {
                    out.extend(c.to_lowercase());
                    if c == '.' {
                        cap = true;
                    }
                }
            }
            out
        }
    };
    if ex.roman_upper || ex.roman_lower {
        out = segments(&out)
            .into_iter()
            .map(|(w, t)| {
                if w && from_roman(&t).is_some() {
                    if ex.roman_upper {
                        t.to_uppercase()
                    } else {
                        t.to_lowercase()
                    }
                } else {
                    t
                }
            })
            .collect();
    }
    for f in &ex.fixed {
        let re = regex::RegexBuilder::new(&regex::escape(f))
            .case_insensitive(true)
            .build()
            .expect("an escaped pattern always compiles");
        out = re.replace_all(&out, regex::NoExpand(f)).into_owned();
    }
    out
}

// ---------------------------------------------------------------- remove

pub fn strip_accents(s: &str) -> String {
    use unicode_normalization::char::is_combining_mark;
    use unicode_normalization::UnicodeNormalization;
    let mut out: String = s.nfd().filter(|c| !is_combining_mark(*c)).collect();
    // Letters with no decomposition.
    for (from, to) in [
        ("ß", "ss"),
        ("Æ", "AE"),
        ("æ", "ae"),
        ("Ø", "O"),
        ("ø", "o"),
        ("Œ", "OE"),
        ("œ", "oe"),
        ("Ł", "L"),
        ("ł", "l"),
        ("Đ", "D"),
        ("đ", "d"),
        ("Þ", "Th"),
        ("þ", "th"),
        ("ı", "i"),
    ] {
        if out.contains(from) {
            out = out.replace(from, to);
        }
    }
    out.nfc().collect()
}

fn caseless(pattern: &str) -> regex::Regex {
    regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        // Only text far longer than any name is too much for it: that
        // matches nothing.
        .unwrap_or_else(|_| regex::Regex::new(r"\b\B").unwrap())
}

/// Remove (5): the name left, and what was taken from it by position or
/// crop (for `<removed>`).
pub fn remove(s: &str, r: &RemoveRule) -> (String, String) {
    let mut s = s.to_string();
    let mut removed = String::new();
    if r.first > 0 {
        let i = byte_at(&s, r.first as usize);
        removed.push_str(&s[..i]);
        s = s[i..].to_string();
    }
    if r.last > 0 {
        let i = byte_at(&s, char_len(&s).saturating_sub(r.last as usize));
        removed.push_str(&s[i..]);
        s.truncate(i);
    }
    if r.from > 0 {
        let len = char_len(&s);
        let from = (r.from as usize - 1).min(len);
        let to = if r.to == 0 { len } else { (r.to as usize).min(len) };
        if to > from {
            let (a, b) = (byte_at(&s, from), byte_at(&s, to));
            removed.push_str(&s[a..b]);
            s.replace_range(a..b, "");
        }
    }
    if !r.chars.is_empty() {
        s.retain(|c| !r.chars.contains(c));
    }
    for w in r.words.split_whitespace() {
        let re = caseless(&format!(r"(^|[^\p{{L}}\p{{N}}]){}([^\p{{L}}\p{{N}}]|$)", regex::escape(w)));
        // Again, so neighbours sharing a separator go too.
        loop {
            let next = re.replace_all(&s, "$1$2").into_owned();
            if next == s {
                break;
            }
            s = next;
        }
    }
    if !r.crop_text.is_empty() {
        match r.crop {
            Crop::None => {}
            Crop::Before | Crop::After => {
                if let Some(m) = caseless(&regex::escape(&r.crop_text)).find(&s) {
                    let (a, b) = (m.start(), m.end());
                    if r.crop == Crop::Before {
                        removed.push_str(&s[..a]);
                        s = s[a..].to_string();
                    } else {
                        removed.push_str(&s[b..]);
                        s.truncate(b);
                    }
                }
            }
            Crop::Special => {
                let pattern = r
                    .crop_text
                    .split('*')
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join(".*?");
                let re = caseless(&pattern);
                for m in re.find_iter(&s) {
                    removed.push_str(m.as_str());
                }
                s = re.replace_all(&s, "").into_owned();
            }
        }
    }
    if r.digits {
        s.retain(|c| !c.is_ascii_digit());
    }
    if r.letters {
        s.retain(|c| !c.is_alphabetic());
    }
    if r.symbols {
        s.retain(|c| c.is_alphanumeric() || c == ' ');
    }
    if r.accents {
        s = strip_accents(&s);
    }
    if r.high {
        s.retain(|c| !(128..=255).contains(&(c as u32)));
    }
    if r.double_spaces {
        while s.contains("  ") {
            s = s.replace("  ", " ");
        }
    }
    if r.trim {
        s = s.trim().to_string();
    }
    match r.lead_dots {
        LeadDots::None => {}
        LeadDots::One => {
            if let Some(rest) = s.strip_prefix('.') {
                s = rest.to_string();
            }
        }
        LeadDots::Two => {
            if let Some(rest) = s.strip_prefix("..") {
                s = rest.to_string();
            }
        }
        LeadDots::All => s = s.trim_start_matches('.').to_string(),
    }
    (s, removed)
}

// -------------------------------------------------------------- move/copy

pub fn move_copy(s: &str, r: &MoveCopyRule) -> String {
    if r.source == PartSource::None || r.count == 0 || r.target == PartTarget::None {
        return s.to_string();
    }
    let len = char_len(s);
    let n = (r.count as usize).min(len);
    let (part, rest) = match r.source {
        PartSource::CopyFirst | PartSource::MoveFirst => {
            let i = byte_at(s, n);
            (&s[..i], format!("{}", &s[i..]))
        }
        _ => {
            let i = byte_at(s, len - n);
            (&s[i..], s[..i].to_string())
        }
    };
    let base = match r.source {
        PartSource::MoveFirst | PartSource::MoveLast => rest,
        _ => s.to_string(),
    };
    match r.target {
        PartTarget::None => s.to_string(),
        PartTarget::Start => format!("{part}{}{base}", r.sep),
        PartTarget::End => format!("{base}{}{part}", r.sep),
        PartTarget::Position => {
            let i = byte_at(&base, position(char_len(&base), r.pos));
            let (a, b) = base.split_at(i);
            let pre = if a.is_empty() { "" } else { r.sep.as_str() };
            let post = if b.is_empty() { "" } else { r.sep.as_str() };
            format!("{a}{pre}{part}{post}{b}")
        }
    }
}

// ------------------------------------------------------------------- add

pub fn add(s: &str, prefix: &str, insert: &str, at: i32, suffix: &str, word_space: bool) -> String {
    let mut s = s.to_string();
    if !insert.is_empty() {
        s = insert_at(&s, insert, at);
    }
    let mut s = format!("{prefix}{s}{suffix}");
    if word_space {
        let mut out = String::with_capacity(s.len() + 8);
        let mut prev: Option<char> = None;
        for c in s.chars() {
            if c.is_uppercase() && prev.is_some_and(|p| p != ' ') {
                out.push(' ');
            }
            out.push(c);
            prev = Some(c);
        }
        s = out;
    }
    s
}

// --------------------------------------------------------------- numbers

pub fn to_base(mut v: u64, base: u32, upper: bool) -> String {
    if v == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while v > 0 {
        let c = std::char::from_digit((v % base as u64) as u32, base).unwrap();
        out.push(if upper { c.to_ascii_uppercase() } else { c });
        v /= base as u64;
    }
    out.iter().rev().collect()
}

/// 1 → A, 26 → Z, 27 → AA (as spreadsheet columns).
pub fn to_letters(mut v: u64, upper: bool) -> String {
    let a = if upper { b'A' } else { b'a' };
    let mut out = Vec::new();
    while v > 0 {
        v -= 1;
        out.push((a + (v % 26) as u8) as char);
        v /= 26;
    }
    out.iter().rev().collect()
}

const ROMAN: [(u64, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

pub fn to_roman(mut v: u64) -> Option<String> {
    if v == 0 || v > 3999 {
        return None;
    }
    let mut out = String::new();
    for (n, s) in ROMAN {
        while v >= n {
            out.push_str(s);
            v -= n;
        }
    }
    Some(out)
}

/// A roman numeral's value, if the word is one written properly.
pub fn from_roman(s: &str) -> Option<u64> {
    let up = s.to_uppercase();
    if up.is_empty() || !up.chars().all(|c| "IVXLCDM".contains(c)) {
        return None;
    }
    let val = |c| match c {
        'I' => 1,
        'V' => 5,
        'X' => 10,
        'L' => 50,
        'C' => 100,
        'D' => 500,
        _ => 1000,
    };
    let v: Vec<u64> = up.chars().map(val).collect();
    let mut total = 0;
    for i in 0..v.len() {
        if i + 1 < v.len() && v[i] < v[i + 1] {
            total -= v[i] as i64;
        } else {
            total += v[i] as i64;
        }
    }
    let total = u64::try_from(total).ok()?;
    (to_roman(total).as_deref() == Some(up.as_str())).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps<'a>(re: &str, s: &'a str) -> (fancy_regex::Regex, &'a str) {
        (fancy_regex::Regex::new(re).unwrap(), s)
    }

    #[test]
    fn replacement_groups_and_case() {
        let (re, s) = caps(r"(\w+) (?P<b>\w+)", "hello World");
        let c = re.captures(s).unwrap().unwrap();
        assert_eq!(Replacement::parse(r"\2 \1", false).expand(&c), "World hello");
        assert_eq!(Replacement::parse(r"${b}-$1-$&-$$", false).expand(&c), "World-hello-hello World-$");
        assert_eq!(Replacement::parse(r"\U$1\E \l$2", false).expand(&c), "HELLO world");
        assert_eq!(Replacement::parse(r"\u\L$2X", false).expand(&c), "Worldx");
        assert_eq!(Replacement::parse(r"a\\b\.c", false).expand(&c), r"a\b.c");
    }

    #[test]
    fn splitting() {
        assert_eq!(split_unescaped(r"a|b\|c|", "|"), ["a", "b|c", ""]);
        assert_eq!(split_unescaped(r"(S)(?X)(P)", "(?X)"), ["(S)", "(P)"]);
        assert_eq!(split_unescaped(r"(S)\(?X)(P)", "(?X)"), ["(S)(?X)(P)"]);
    }

    #[test]
    fn modifiers() {
        assert_eq!(strip_modifiers("(a)/g"), ("(a)".into(), true, false));
        assert_eq!(strip_modifiers("a/i/g"), ("a".into(), true, true));
        assert_eq!(strip_modifiers("a/gi"), ("a".into(), true, true));
        assert_eq!(strip_modifiers("a"), ("a".into(), false, false));
    }

    #[test]
    fn translations() {
        assert_eq!(parse_translations("A=B"), [("A".into(), "B".into())]);
        assert_eq!(parse_translations("41=066"), [("A".into(), "B".into())]);
        assert_eq!(parse_translations("41,066,C=D,E,070"), [("ABC".into(), "DEF".into())]);
        assert_eq!(parse_translations("3D=equals"), [("=".into(), "equals".into())]);
    }

    #[test]
    fn roman() {
        assert_eq!(from_roman("xiv"), Some(14));
        assert_eq!(from_roman("IIII"), None);
        assert_eq!(from_roman("did"), None);
        assert_eq!(to_roman(1994).unwrap(), "MCMXCIV");
    }

    #[test]
    fn a_backslash_before_letters_of_several_bytes() {
        for find in ["\\日本語", "\\ééééé\\", "\\é", "\\"] {
            let r = parse_replace(find, "x");
            assert_eq!(r[0].which, Which::All, "{find}");
            assert_eq!(r[0].apply(&format!("a{find}b"), false, false, ""), "axb");
        }
    }

    #[test]
    fn a_clipboard_longer_than_any_name() {
        let r = parse_replace("<clip>", "x");
        assert_eq!(r[0].apply("name", false, false, &"long ".repeat(1_000_000)), "name");
    }

    #[test]
    fn a_digit_after_a_group() {
        let re = fancy_regex::Regex::new("(a)(b)").unwrap();
        let caps = re.captures("ab").unwrap().unwrap();
        let put = |s: &str| Replacement::parse(s, false).expand(&caps);
        assert_eq!(put("\\10-$25-\\1"), "a0-b5-a");
        assert_eq!(put("${10}"), "");
        let ten = fancy_regex::Regex::new(&"(.)".repeat(10)).unwrap();
        let caps = ten.captures("abcdefghij").unwrap().unwrap();
        assert_eq!(Replacement::parse("\\10", false).expand(&caps), "j");
    }
}
