//! The renaming panels and the rules kept in step: the panels' fields read
//! into `Rules`, and `Rules` (a preset, a reset) written back to them.

use renom_core::rules::*;
use slint::{ComponentHandle, SharedString};

use crate::{MainWindow, R};

const NAME: [NameMode; 4] = [NameMode::Keep, NameMode::Remove, NameMode::Fixed, NameMode::Reverse];
const CASE: [CaseMode; 7] = [
    CaseMode::Same,
    CaseMode::Lower,
    CaseMode::Upper,
    CaseMode::Title,
    CaseMode::TitleEnhanced,
    CaseMode::Sentence,
    CaseMode::Invert,
];
const CROP: [Crop; 4] = [Crop::None, Crop::Before, Crop::After, Crop::Special];
const DOTS: [LeadDots; 4] = [LeadDots::None, LeadDots::One, LeadDots::Two, LeadDots::All];
const SOURCE: [PartSource; 5] = [
    PartSource::None,
    PartSource::CopyFirst,
    PartSource::CopyLast,
    PartSource::MoveFirst,
    PartSource::MoveLast,
];
const TARGET: [PartTarget; 4] = [PartTarget::None, PartTarget::Start, PartTarget::End, PartTarget::Position];
const PLACE: [Placement; 5] = [
    Placement::None,
    Placement::Prefix,
    Placement::Suffix,
    Placement::Both,
    Placement::Insert,
];
const DATE: [DateSource; 10] = [
    DateSource::Created,
    DateSource::CreatedNew,
    DateSource::Modified,
    DateSource::ModifiedNew,
    DateSource::Accessed,
    DateSource::Current,
    DateSource::TakenOriginal,
    DateSource::TakenDigitized,
    DateSource::TakenModified,
    DateSource::TakenRecent,
];
const FORMAT: [DateFormat; 10] = [
    DateFormat::Dmy,
    DateFormat::Dmyhm,
    DateFormat::Dmyhms,
    DateFormat::Mdy,
    DateFormat::Mdyhm,
    DateFormat::Mdyhms,
    DateFormat::Ymd,
    DateFormat::Ymdhm,
    DateFormat::Ymdhms,
    DateFormat::Custom,
];
const STYLE: [NumberStyle; 3] = [NumberStyle::Base, NumberStyle::Letters, NumberStyle::Roman];
const NCASE: [NumberCase; 3] = [NumberCase::Default, NumberCase::Upper, NumberCase::Lower];
const EXT: [ExtMode; 7] = [
    ExtMode::Same,
    ExtMode::Lower,
    ExtMode::Upper,
    ExtMode::Title,
    ExtMode::Fixed,
    ExtMode::Extra,
    ExtMode::Remove,
];
const LOC: [LocationMode; 3] = [LocationMode::None, LocationMode::Copy, LocationMode::Move];
const TRI: [Tri; 3] = [Tri::Keep, Tri::Set, Tri::Clear];
const STAMP: [StampMode; 5] = [
    StampMode::Keep,
    StampMode::Current,
    StampMode::Fixed,
    StampMode::Created,
    StampMode::Taken,
];

fn idx<T: PartialEq>(all: &[T], v: &T) -> i32 {
    all.iter().position(|x| x == v).unwrap_or(0) as i32
}

fn pick<T: Copy>(all: &[T], i: i32) -> T {
    all[(i.max(0) as usize).min(all.len() - 1)]
}

fn s(v: &str) -> SharedString {
    v.into()
}

fn u(v: i32) -> u32 {
    v.max(0) as u32
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// The rules as the panels show them. Rename pairs and the options (which
/// the panels don't show) are taken from `base`.
pub fn read(ui: &MainWindow, base: &Rules) -> Rules {
    let r = ui.global::<R>();
    let mut out = base.clone();
    out.regex = RegexRule {
        pattern: r.get_regex_pattern().into(),
        replace: r.get_regex_replace().into(),
        include_ext: r.get_regex_ext(),
        simple: r.get_regex_simple(),
        v2: r.get_regex_v2(),
    };
    out.name = NameRule {
        mode: pick(&NAME, r.get_name_mode()),
        fixed: r.get_name_fixed().into(),
    };
    out.replace = ReplaceRule {
        find: r.get_rep_find().into(),
        with: r.get_rep_with().into(),
        match_case: r.get_rep_case(),
        first: r.get_rep_first(),
    };
    out.case = CaseRule {
        mode: pick(&CASE, r.get_case_mode()),
        except: r.get_case_except().into(),
    };
    out.remove = RemoveRule {
        first: u(r.get_rm_first()),
        last: u(r.get_rm_last()),
        from: u(r.get_rm_from()),
        to: u(r.get_rm_to()),
        chars: r.get_rm_chars().into(),
        words: r.get_rm_words().into(),
        crop: pick(&CROP, r.get_rm_crop()),
        crop_text: r.get_rm_crop_text().into(),
        digits: r.get_rm_digits(),
        letters: r.get_rm_letters(),
        symbols: r.get_rm_symbols(),
        high: r.get_rm_high(),
        accents: r.get_rm_accents(),
        trim: r.get_rm_trim(),
        double_spaces: r.get_rm_ds(),
        lead_dots: pick(&DOTS, r.get_rm_dots()),
    };
    out.move_copy = MoveCopyRule {
        source: pick(&SOURCE, r.get_mc_source()),
        count: u(r.get_mc_count()),
        target: pick(&TARGET, r.get_mc_target()),
        pos: r.get_mc_pos(),
        sep: r.get_mc_sep().into(),
    };
    out.add = AddRule {
        prefix: r.get_add_prefix().into(),
        insert: r.get_add_insert().into(),
        at: r.get_add_at(),
        suffix: r.get_add_suffix().into(),
        word_space: r.get_add_word_space(),
    };
    out.auto_date = AutoDateRule {
        mode: pick(&PLACE, r.get_date_mode()),
        at: r.get_date_at(),
        source: pick(&DATE, r.get_date_source()),
        format: pick(&FORMAT, r.get_date_format()),
        sep: r.get_date_sep().into(),
        seg: r.get_date_seg().into(),
        custom: r.get_date_custom().into(),
        century: r.get_date_century(),
        offset: r.get_date_offset(),
    };
    out.folder = FolderRule {
        mode: pick(&PLACE[..4], r.get_folder_mode()),
        sep: r.get_folder_sep().into(),
        levels: r.get_folder_levels(),
    };
    out.numbering = NumberingRule {
        mode: pick(&PLACE, r.get_num_mode()),
        at: r.get_num_at(),
        start: r.get_num_start() as i64,
        incr: r.get_num_incr() as i64,
        pad: u(r.get_num_pad()),
        sep: r.get_num_sep().into(),
        brk: u(r.get_num_break()),
        folder: r.get_num_folder(),
        style: pick(&STYLE, r.get_num_style()),
        base: u(r.get_num_base()).clamp(2, 36),
        case: pick(&NCASE, r.get_num_case()),
    };
    out.extension = ExtensionRule {
        mode: pick(&EXT, r.get_ext_mode()),
        text: r.get_ext_text().into(),
    };
    out.filters = Filters {
        mask: r.get_f_mask().into(),
        mask_is_regex: r.get_f_regex(),
        match_case: r.get_f_case(),
        files: r.get_f_files(),
        folders: r.get_f_folders(),
        hidden: r.get_f_hidden(),
        subfolders: r.get_f_sub(),
        levels: u(r.get_f_levels()),
        name_min: u(r.get_f_name_min()),
        name_max: u(r.get_f_name_max()),
        path_min: u(r.get_f_path_min()),
        path_max: u(r.get_f_path_max()),
        condition: r.get_f_condition().into(),
    };
    out.location = Location {
        mode: pick(&LOC, r.get_loc_mode()),
        path: r.get_loc_path().into(),
    };
    out.special = Special {
        read_only: pick(&TRI, r.get_sp_ro()),
        executable: pick(&TRI, r.get_sp_exec()),
        hidden: pick(&TRI, r.get_sp_hidden()),
        modified: Stamp {
            mode: pick(&STAMP, r.get_sp_mod_mode()),
            value: r.get_sp_mod_value().into(),
            delta: r.get_sp_mod_delta().into(),
        },
        accessed: Stamp {
            mode: pick(&STAMP, r.get_sp_acc_mode()),
            value: r.get_sp_acc_value().into(),
            delta: r.get_sp_acc_delta().into(),
        },
        translations: r.get_sp_translations().into(),
        javascript: r.get_sp_js().into(),
    };
    out
}

/// Shows `rules` in the panels.
pub fn write(ui: &MainWindow, x: &Rules) {
    let r = ui.global::<R>();
    r.set_regex_pattern(s(&x.regex.pattern));
    r.set_regex_replace(s(&x.regex.replace));
    r.set_regex_ext(x.regex.include_ext);
    r.set_regex_simple(x.regex.simple);
    r.set_regex_v2(x.regex.v2);
    r.set_name_mode(idx(&NAME, &x.name.mode));
    r.set_name_fixed(s(&x.name.fixed));
    r.set_rep_find(s(&x.replace.find));
    r.set_rep_with(s(&x.replace.with));
    r.set_rep_case(x.replace.match_case);
    r.set_rep_first(x.replace.first);
    r.set_case_mode(idx(&CASE, &x.case.mode));
    r.set_case_except(s(&x.case.except));
    let m = &x.remove;
    r.set_rm_first(m.first as i32);
    r.set_rm_last(m.last as i32);
    r.set_rm_from(m.from as i32);
    r.set_rm_to(m.to as i32);
    r.set_rm_chars(s(&m.chars));
    r.set_rm_words(s(&m.words));
    r.set_rm_crop(idx(&CROP, &m.crop));
    r.set_rm_crop_text(s(&m.crop_text));
    r.set_rm_digits(m.digits);
    r.set_rm_letters(m.letters);
    r.set_rm_symbols(m.symbols);
    r.set_rm_high(m.high);
    r.set_rm_accents(m.accents);
    r.set_rm_trim(m.trim);
    r.set_rm_ds(m.double_spaces);
    r.set_rm_dots(idx(&DOTS, &m.lead_dots));
    r.set_mc_source(idx(&SOURCE, &x.move_copy.source));
    r.set_mc_count(x.move_copy.count as i32);
    r.set_mc_target(idx(&TARGET, &x.move_copy.target));
    r.set_mc_pos(x.move_copy.pos);
    r.set_mc_sep(s(&x.move_copy.sep));
    r.set_add_prefix(s(&x.add.prefix));
    r.set_add_insert(s(&x.add.insert));
    r.set_add_at(x.add.at);
    r.set_add_suffix(s(&x.add.suffix));
    r.set_add_word_space(x.add.word_space);
    let d = &x.auto_date;
    r.set_date_mode(idx(&PLACE, &d.mode));
    r.set_date_at(d.at);
    r.set_date_source(idx(&DATE, &d.source));
    r.set_date_format(idx(&FORMAT, &d.format));
    r.set_date_sep(s(&d.sep));
    r.set_date_seg(s(&d.seg));
    r.set_date_custom(s(&d.custom));
    r.set_date_century(d.century);
    r.set_date_offset(d.offset);
    r.set_folder_mode(idx(&PLACE[..4], &x.folder.mode));
    r.set_folder_sep(s(&x.folder.sep));
    r.set_folder_levels(x.folder.levels);
    let n = &x.numbering;
    r.set_num_mode(idx(&PLACE, &n.mode));
    r.set_num_at(n.at);
    r.set_num_start(clamp_i32(n.start));
    r.set_num_incr(clamp_i32(n.incr));
    r.set_num_pad(n.pad as i32);
    r.set_num_sep(s(&n.sep));
    r.set_num_break(n.brk as i32);
    r.set_num_folder(n.folder);
    r.set_num_style(idx(&STYLE, &n.style));
    r.set_num_base(n.base as i32);
    r.set_num_case(idx(&NCASE, &n.case));
    r.set_ext_mode(idx(&EXT, &x.extension.mode));
    r.set_ext_text(s(&x.extension.text));
    let f = &x.filters;
    r.set_f_mask(s(&f.mask));
    r.set_f_regex(f.mask_is_regex);
    r.set_f_case(f.match_case);
    r.set_f_files(f.files);
    r.set_f_folders(f.folders);
    r.set_f_hidden(f.hidden);
    r.set_f_sub(f.subfolders);
    r.set_f_levels(f.levels as i32);
    r.set_f_name_min(f.name_min as i32);
    r.set_f_name_max(f.name_max as i32);
    r.set_f_path_min(f.path_min as i32);
    r.set_f_path_max(f.path_max as i32);
    r.set_f_condition(s(&f.condition));
    r.set_loc_mode(idx(&LOC, &x.location.mode));
    r.set_loc_path(s(&x.location.path));
    let sp = &x.special;
    r.set_sp_ro(idx(&TRI, &sp.read_only));
    r.set_sp_exec(idx(&TRI, &sp.executable));
    r.set_sp_hidden(idx(&TRI, &sp.hidden));
    r.set_sp_mod_mode(idx(&STAMP, &sp.modified.mode));
    r.set_sp_mod_value(s(&sp.modified.value));
    r.set_sp_mod_delta(s(&sp.modified.delta));
    r.set_sp_acc_mode(idx(&STAMP, &sp.accessed.mode));
    r.set_sp_acc_value(s(&sp.accessed.value));
    r.set_sp_acc_delta(s(&sp.accessed.delta));
    r.set_sp_translations(s(&sp.translations));
    r.set_sp_js(s(&sp.javascript));
    r.set_pairs(x.pairs.len() as i32);
}

/// Which panels (by number) change anything.
pub fn active(x: &Rules) -> Vec<bool> {
    let d = Rules::default();
    let s = &x.special;
    vec![
        false,
        !x.regex.pattern.is_empty(),
        x.name != d.name,
        !x.replace.find.is_empty(),
        x.case.mode != CaseMode::Same || !x.case.except.trim().is_empty(),
        x.remove != d.remove,
        x.move_copy.source != PartSource::None && x.move_copy.count > 0 && x.move_copy.target != PartTarget::None,
        x.add != d.add,
        x.auto_date.mode != Placement::None,
        x.folder.mode != Placement::None,
        x.numbering.mode != Placement::None,
        x.extension.mode != ExtMode::Same,
        x.filters != d.filters,
        x.location.mode != LocationMode::None,
        s.read_only != Tri::Keep
            || s.executable != Tri::Keep
            || s.hidden != Tri::Keep
            || s.modified != Stamp::default()
            || s.accessed != Stamp::default()
            || !s.translations.trim().is_empty()
            || !s.javascript.trim().is_empty(),
    ]
}

/// One panel (by number) back to how it starts.
pub fn reset_panel(x: &mut Rules, panel: i32) {
    let d = Rules::default();
    match panel {
        1 => x.regex = d.regex,
        2 => x.name = d.name,
        3 => x.replace = d.replace,
        4 => x.case = d.case,
        5 => x.remove = d.remove,
        6 => x.move_copy = d.move_copy,
        7 => x.add = d.add,
        8 => x.auto_date = d.auto_date,
        9 => x.folder = d.folder,
        10 => x.numbering = d.numbering,
        11 => x.extension = d.extension,
        12 => x.filters = d.filters,
        13 => x.location = d.location,
        14 => x.special = d.special,
        _ => {}
    }
}
