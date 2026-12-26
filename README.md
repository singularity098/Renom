# Renom

<img src="assets/renom-logo.svg" alt="Renom" width="420">

A bulk file renamer for Linux, in Rust, with a [Slint](https://slint.dev)
window in the style of its sibling, [Tabby](https://github.com/singularity098/Tabby).
It offers numbered panels that apply in a fixed order, natively on Linux, as
one binary with nothing to install. Every
panel is also an option on the command line, for scripts.

![Renom's window: the folder tree, the file list with a live New Name column, and the fourteen panels below](assets/screenshot.webp)

## The window

`renom` on its own opens the window (`renom ~/Pictures` opens it on that
folder; `renom rules.json` with a preset).

* **The folder tree** on the left (Home, the file system and **Remote**,
  the network places of Dolphin's Places panel), and **the file list** on the right: Name, **New Name** (a live preview), Size,
  Type, Modified (Created and Accessed in the Display menu). Only the
  **selected** entries are renamed, and only theirs show a new name: click,
  Ctrl+click, Shift+click, Ctrl+A. The column heads sort, and the files are
  numbered in the order shown (List menu: move up, down, to the top, swap,
  random order). A new name that can't be used (taken, the same as
  another's, invalid) shows in red, with the reason when hovered.
* **The panels** below, applied in their numbered order, each glowing when
  it changes anything, each with its own reset button:

| # | Panel | |
| --- | --- | --- |
| 1 | RegEx | Match and replace (Perl syntax: look-arounds, back-references). Classic, **v2** (text outside the match kept; `/g`, `/i`; several joined by `(?X)`) or **Simple** (`%1-%2` → `%2-%1`). `\1` or `$1` for groups, `\U` `\L` `\E` `\u` `\l` for case. Inc. ext. |
| 2 | Name | Keep, Remove, Fixed, Reverse |
| 3 | Replace | Several at once (`a\|b` with `1\|2`), positions (`\first\` `\last\` `\start\` `\end\` `\second\`…), Match case, First, `<clip>` |
| 4 | Case | Lower, Upper, Title, Title Enhanced, Sentence, Invert; exceptions `PHP:doc`, `$word`, `$WORD`, `<clear>`, `<ic>`, `<rnup>`, `<rnlo>` |
| 5 | Remove | First n, Last n, From/To, Chars, Words, Crop (before, after, special `[*]`), Digits, Chars (letters), Sym., High, Accents, Trim, D/S, Lead dots |
| 6 | Move/Copy | The first or last n characters copied or moved to the start, end or a position, with a separator |
| 7 | Add | Prefix, Insert at, Suffix, Word space; tags: `%ma` `%mo` `%a` `%e` `%f` `%xb` `%c` (EXIF), `%r` `%l` `%t` `%k` (MP3), `%z`, `<removed>`, `<clip>`, `<(hash:md5)>`, `<(exif:Model)>`, `<($exif:DateTimeOriginal)>`, `<(exif:Make) - >` |
| 8 | Auto Date | Prefix, suffix or insert the created, modified, accessed, current or photo-taken date (original, digitized, modified, recent), in nine layouts or a custom strftime one; Sep., Seg., Cent., offset |
| 9 | Append Folder Name | The folder(s) above, any number of levels (negative: that level alone) |
| 10 | Numbering | Prefix, suffix, both or insert; start, increment, pad, separator (`:` replaced by the number), break, per folder; any base 2–36, letters or roman numerals |
| 11 | Extension | Same, Lower, Upper, Title, Fixed, Extra, Remove |
| 12 | Filters | Mask (`*.jpg *.png !*.tmp`, or a regular expression), files, folders, hidden, subfolders (with a depth), name and path lengths, a JavaScript condition |
| 13 | New Location | Copy or move to another folder under the new names |
| 14 | Special | Read-only, executable and hidden set or cleared; modified and accessed times set (current, fixed, created, taken) with a delta; character translations (`ß=s,s`, `41=066`); **JavaScript renaming** (`newName = name + "_" + counter`) |

* **The menus**: Actions (rename, preview, undo, an undo script, select all,
  none, invert, select from the clipboard, copy the selected, jump to a
  path, rename one by hand with F2, refresh, rename pairs imported from a
  text file, Debug New Name, reset, revert, presets, quit), List (move up,
  down, to the top or bottom, swap two, random order, show only those
  renamed, take entries out of the list, select everything listed),
  Display (tree, picture viewer, bigger list, list only, columns, row
  shading, natural sorting, renamed first, folders among the files, zoom,
  fullscreen, Settings), Options (retain autonumber, prevent duplicates
  with a format such as `%name% (%count%)`, overwrite, `/` makes folders,
  extensions as part of the name, ask before and report after renaming, a
  log file) and Special (editors for the character translations, the
  JavaScript renaming and the filter condition).
* **Settings** (the gear in the title bar, beside fullscreen):
  twelve themes (Laser, Ember, Iris, Abyss, Phosphor, Synthwave, Gold Leaf,
  Aurora, Blood Moon, Glacier, Graphite, Oxide), zoom, *Allow only one
  instance*, asking and reporting, logging and the list's columns. About Renom,
  with the update check, is the button at the bottom.
* **Presets** (saved sets of rules) are JSON files: Ctrl+S,
  Ctrl+O. Every launch starts afresh: the panels and settings last only
  until Renom is closed (save a preset to keep rules). Only the window's
  place, size and maximised state, and *Allow only one instance*, are kept.
* **One window**: starting Renom again (or opening a folder with it from a
  file manager) shows that folder in the window already open, which comes
  to the front. Turn off *Allow only one instance* in Settings for a window
  each time; rules or a preset given on the command line always open one.
* **Undo** (Ctrl+Z) puts back the last renaming, from the window or the
  command line, timestamps and attributes included. Files copied are
  deleted again, except a copy that has changed since, or whose original
  is gone.
* **Network folders**: a share Dolphin opens, Renom opens too, with the
  passwords KDE has kept and nothing to set up. Type or paste its address
  (`smb://nas/photos`, `sftp://me@server/srv`) in the path (Ctrl+J) or
  give it on the command line, pick it from the tree, or open it with
  Renom from Dolphin. This goes through
  [kio-fuse](https://invent.kde.org/system/kio-fuse) (the `kio-fuse`
  package), which shows KDE's network locations as folders. Reading tags,
  EXIF and hashes reads whole files, which is slower over the network, and
  servers may not keep every attribute and time Special (14) sets.

Keys: Ctrl+R (or Ctrl+Enter) rename, Ctrl+P preview, Ctrl+Z undo, Ctrl+B
undo script, Ctrl+A/D/I select all, none, invert, Ctrl+C copy the
selected, F2 rename by hand, F5 refresh, Ctrl+F5 refresh the tree, F9 list
only, Ctrl+F9 bigger list, F11 the tree, Ctrl+F11 fullscreen, Ctrl+T
reset, Ctrl+E revert, Ctrl+J jump to a path, Ctrl+O/S/Shift+S open, save,
save as a preset, Ctrl+L log to a file, Ctrl+Q quit, Backspace the folder
above, Alt+Left/Right back and forward, Alt+Up/Down/Home/End move the
selected in the list (Alt+Up with nothing selected: the folder above),
Ctrl+plus/minus/0 or Ctrl+mouse wheel zoom.

## The command line

With any renaming option, `renom` works on the command line instead: files
given are renamed, folders given are listed (with the filters). It only
**previews** until `--apply` (`-x`) is given:

```bash
renom --case title --ext lower ~/Music/*.MP3
```

```bash
renom --name fixed --fixed-name Holiday --number suffix --number-sep - --number-pad 3 ~/Pictures/trip --mask '*.jpg' --apply
```

```bash
renom --regex '^(\d+) (.*)' --regex-replace '\2 \1' --regex-v2 .
```

```bash
renom --date prefix --date-type taken-original --date-format ymdhms --date-seg '' photos/
```

```bash
renom --preset tidy.json ~/Downloads --apply
```

```bash
renom --undo
```

`renom --help` lists every option, grouped by panel. `--json` prints the
plan or the result for scripts, `--explain` shows each step of each new
name, `--gui` opens the window with the options given. The exit status is 0
when everything can be (or was) renamed, 1 when some can't, 2 for a bad
command line.

The window's place is kept in `~/.config/renom/window.json`, the undo log
in `~/.local/state/renom/undo.json` (`RENOM_HOME` overrides both). On a
Wayland desktop the window opens through XWayland; `RENOM_WAYLAND=1` asks
for native Wayland.

## Downloads

No GitHub account needed:

- [Latest release](https://github.com/singularity098/renom/releases/latest)
- [Development build](https://github.com/singularity098/renom/releases/tag/dev): the newest code, less tested

Once a day Renom looks whether there's a newer build and shows a notice that
opens its release page; turn that off, pick development builds or check at once
with Check Now in About, from Settings (these choices are kept, unlike the settings). It never
downloads or installs anything.

Every push builds `Renom-<version>-linux-x86_64.tar.gz` (on the
repository's Actions tab): the `renom` binary, its icon and desktop entry,
this README and the licence.
It needs glibc 2.35 or newer and fontconfig, which every desktop has; the
window system's libraries are loaded when the window opens. A passing build of
main replaces the `dev` pre-release, and a `v*` tag makes a release.

## Building

```bash
sudo apt install pkg-config libxkbcommon-dev libfontconfig-dev
```

```bash
cargo run --release -- ~/Pictures
```

`cargo test --workspace` runs the tests. Skia draws the window (its prebuilt
library is downloaded while building); `--no-default-features --features js`
builds with femtovg instead.

## Layout

```
crates/
  renom-core/   no user interface: the rules and how they make new names
                (rules.rs, text.rs, tags.rs), the listing and filters
                (files.rs), EXIF, ID3 and hashes (meta.rs, id3v2.rs), JavaScript
                (js.rs, Boa), renaming with undo (rename.rs), presets,
                network folders through kio-fuse (remote.rs)
  renom/        the binary: the command line (cli.rs), the Slint window
                (ui/, app.rs), the panels kept in step with the rules
                (sync.rs), settings (settings.rs), one window at a time
                (single.rs), the desktop entry and window system
                (desktop.rs), the icons (icons.rs)
assets/         the icon, the logo, the screenshot and the Jost font
packaging/      the Linux desktop entry
```

## Licence

[MIT](LICENSE). The Jost font is under the SIL Open Font Licence
(`assets/fonts/OFL.txt`). Slint is used under its Royalty-free licence.

<a href="https://slint.dev"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">
  <img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" width="130">
</picture></a>

<p align="center">
  <sub>Renom is free software by</sub><br><br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/lunar-magma/lunar-magma-dark.svg">
    <img src="assets/lunar-magma/lunar-magma-light.svg" alt="Lunar Magma" width="200">
  </picture>
</p>
