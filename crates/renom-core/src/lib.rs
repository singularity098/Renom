//! Renom's engine, with no user interface: the renaming rules (the panels of
//! the window and the options of the command line), the files listed and
//! filtered, and renaming them with undo.

pub mod files;
mod id3v2;
#[cfg(feature = "js")]
pub mod js;
pub mod meta;
pub mod preset;
pub mod remote;
pub mod rename;
pub mod rules;
pub mod tags;
pub mod text;

pub use files::FileInfo;
pub use rules::Rules;
