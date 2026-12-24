//! JavaScript renaming (Special (14)) and filter conditions (Filters (12)),
//! run by Boa, a JavaScript engine written in Rust (so nothing more to
//! install).
//!
//! The script sees: `name`, `ext` (after the
//! other panels), `origName`, `origExt`, `location`, `subDir`, `counter`;
//! it may set `newName`, `newExt` and `newLocation`. Functions:
//! `object("folder" | "autonumber" | "autodate" | "isdir" | "size" |
//! "modified" | "created" | "accessed")`, `exif("taken" | "%d" | "%a" |
//! "%c" | "%e" | "%f" | "%xb" | "%ma" | "%mo")`, `fileProperty(name)`
//! (`exif:Model`, `hash:md5`, `id3:artist`…), `filePropertyNum`,
//! `filePropertyDate`, `regEx(text, match, replace)`, `getEnv`, `setEnv`,
//! `include(file)`, `require(file)`, `clipboard()` and `alert(text)` (to
//! the log).

use boa_engine::{
    js_string, property::Attribute, Context, JsArgs, JsError, JsNativeError, JsResult, JsValue,
    NativeFunction, Script as JsScript, Source,
};
use std::cell::{Cell, RefCell};

use crate::files::FileInfo;

/// What a renaming script is given for one file.
pub struct Input<'a> {
    pub file: &'a FileInfo,
    pub name: &'a str,
    pub ext: &'a str,
    pub orig_name: &'a str,
    pub orig_ext: &'a str,
    pub location: &'a str,
    pub counter: u64,
    pub autonumber: &'a str,
    pub autodate: &'a str,
    pub clipboard: &'a str,
}

pub struct Output {
    pub name: String,
    pub ext: String,
    /// Set when the script changed `newLocation`.
    pub location: Option<String>,
}

thread_local! {
    // The file the script is running for (its natives look here).
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
}

struct Current {
    file: FileInfo,
    autonumber: String,
    autodate: String,
    clipboard: String,
}

const PRELUDE: &str = r#"
function filePropertyNum(k) {
  var v = fileProperty(k);
  if (v === null || v === undefined) return null;
  var n = parseFloat(String(v).replace(/[^0-9.\-]/g, ''));
  return isNaN(n) ? null : n;
}
function filePropertyDate(k) {
  var v = fileProperty(k);
  if (v === null || v === undefined) return null;
  var m = String(v).match(/^(\d{4})[:\-](\d{2})[:\-](\d{2})[ T](\d{2}):(\d{2}):(\d{2})/);
  return m ? new Date(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6]) : null;
}
var getenv = function (k) { return getEnv(k); };
var setenv = function (k, v) { return setEnv(k, v); };
"#;

/// A script compiled once, run for each file.
pub struct Script {
    ctx: RefCell<Context>,
    script: JsScript,
    /// Set once it went round and round without end: it isn't tried again
    /// for the other files, which would each take as long.
    endless: Cell<bool>,
}

/// Turns of a loop, for one file, taken for an endless one (a second or so).
const LOOP_LIMIT: u64 = 5_000_000;
const ENDLESS: &str = "a loop in the script doesn't end";

fn err(e: JsError) -> String {
    e.to_string()
}

fn text(v: &JsValue, ctx: &mut Context) -> String {
    if v.is_null_or_undefined() {
        return String::new();
    }
    v.to_string(ctx)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default()
}

fn arg(args: &[JsValue], i: usize, ctx: &mut Context) -> String {
    text(args.get_or_undefined(i), ctx)
}

fn date(t: Option<chrono::NaiveDateTime>, ctx: &mut Context) -> JsResult<JsValue> {
    use chrono::TimeZone;
    match t {
        None => Ok(JsValue::null()),
        Some(t) => {
            let ms = chrono::Local
                .from_local_datetime(&t)
                .earliest()
                .map(|d| d.timestamp_millis())
                .unwrap_or_else(|| t.and_utc().timestamp_millis());
            ctx.eval(Source::from_bytes(&format!("new Date({ms})")))
        }
    }
}

fn with_current<T>(f: impl FnOnce(&Current) -> T) -> Option<T> {
    CURRENT.with(|c| c.borrow().as_ref().map(f))
}

fn object(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let key = arg(args, 0, ctx);
    let got = with_current(|c| {
        let f = &c.file;
        match key.as_str() {
            "folder" => Ok(JsValue::from(js_string!(f
                .path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()))),
            "autonumber" => Ok(JsValue::from(js_string!(c.autonumber.clone()))),
            "autodate" => Ok(JsValue::from(js_string!(c.autodate.clone()))),
            "isdir" => Ok(JsValue::from(f.is_dir)),
            "size" => Ok(JsValue::from(f.size as f64)),
            "modified" => Err(f.modified),
            "created" => Err(f.created),
            "accessed" => Err(f.accessed),
            _ => Ok(JsValue::undefined()),
        }
    });
    match got {
        Some(Ok(v)) => Ok(v),
        Some(Err(t)) => date(t, ctx),
        None => Ok(JsValue::undefined()),
    }
}

fn exif(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let key = arg(args, 0, ctx);
    if key == "%d" || key == "taken" {
        let t = with_current(|c| c.file.taken()).flatten();
        // No date: the epoch, so getTime() is 0.
        return match t {
            Some(_) => date(t, ctx),
            None => ctx.eval(Source::from_bytes("new Date(0)")),
        };
    }
    let tag = match key.as_str() {
        "%a" => "FNumber",
        "%c" => "UserComment",
        "%e" => "ExposureTime",
        "%f" => "FocalLength",
        "%xb" => "ExposureBiasValue",
        "%ma" => "Make",
        "%mo" => "Model",
        other => other,
    };
    let v = with_current(|c| c.file.meta().exif(tag).unwrap_or("").to_string()).unwrap_or_default();
    Ok(JsValue::from(js_string!(v)))
}

fn file_property(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let key = arg(args, 0, ctx);
    let v = with_current(|c| {
        crate::tags::tag_value(&key, &c.file, &crate::rules::AutoDateRule::default())
    })
    .unwrap_or_default();
    Ok(if v.is_empty() {
        JsValue::null()
    } else {
        JsValue::from(js_string!(v))
    })
}

fn regex_fn(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (s, m, r) = (arg(args, 0, ctx), arg(args, 1, ctx), arg(args, 2, ctx));
    let re = fancy_regex::Regex::new(&m)
        .map_err(|e| JsNativeError::syntax().with_message(e.to_string()))?;
    let rep = crate::text::Replacement::parse(&r, false);
    let out = match re.captures(&s) {
        Ok(Some(c)) => {
            let m0 = c.get(0).unwrap();
            format!("{}{}{}", &s[..m0.start()], rep.expand(&c), &s[m0.end()..])
        }
        _ => s,
    };
    Ok(JsValue::from(js_string!(out)))
}

fn get_env(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    Ok(match std::env::var(arg(args, 0, ctx)) {
        Ok(v) => JsValue::from(js_string!(v)),
        Err(_) => JsValue::null(),
    })
}

fn set_env(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (k, v) = (arg(args, 0, ctx), arg(args, 1, ctx));
    if !k.is_empty() && !k.contains('=') && !k.contains('\0') && !v.contains('\0') {
        // SAFETY: Renom's scripts run on one thread, and nothing else reads
        // the environment while they run.
        unsafe { std::env::set_var(k, v) };
    }
    Ok(JsValue::undefined())
}

fn include_impl(args: &[JsValue], ctx: &mut Context, required: bool) -> JsResult<JsValue> {
    let path = arg(args, 0, ctx);
    match std::fs::read(&path) {
        Ok(code) => ctx.eval(Source::from_bytes(&code)),
        Err(e) if required => Err(JsNativeError::error()
            .with_message(format!("{path}: {e}"))
            .into()),
        Err(_) => Ok(JsValue::undefined()),
    }
}

fn include(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    include_impl(args, ctx, false)
}

fn require(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    include_impl(args, ctx, true)
}

fn clipboard(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let v = with_current(|c| c.clipboard.clone()).unwrap_or_default();
    Ok(JsValue::from(js_string!(v)))
}

fn alert(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    log::info!("script: {}", arg(args, 0, ctx));
    Ok(JsValue::undefined())
}

impl Script {
    pub fn new(code: &str) -> Result<Self, String> {
        let mut ctx = Context::default();
        ctx.runtime_limits_mut().set_loop_iteration_limit(LOOP_LIMIT);
        let natives: [(&str, usize, fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>); 11] = [
            ("object", 1, object),
            ("exif", 1, exif),
            ("fileProperty", 1, file_property),
            ("regEx", 3, regex_fn),
            ("getEnv", 1, get_env),
            ("setEnv", 2, set_env),
            ("include", 1, include),
            ("require", 1, require),
            ("clipboard", 0, clipboard),
            ("alert", 1, alert),
            ("print", 1, alert),
        ];
        for (name, n, f) in natives {
            ctx.register_global_callable(js_string!(name), n, NativeFunction::from_fn_ptr(f))
                .map_err(err)?;
        }
        ctx.eval(Source::from_bytes(PRELUDE)).map_err(err)?;
        let script = JsScript::parse(Source::from_bytes(code), None, &mut ctx).map_err(err)?;
        Ok(Self {
            ctx: RefCell::new(ctx),
            script,
            endless: Cell::new(false),
        })
    }

    fn evaluate(&self, ctx: &mut Context) -> Result<JsValue, String> {
        if self.endless.get() {
            return Err(ENDLESS.into());
        }
        self.script.evaluate(ctx).map_err(|e| {
            let e = err(e);
            if e.contains("loop iteration limit") {
                self.endless.set(true);
                return ENDLESS.into();
            }
            e
        })
    }

    fn set_globals(&self, ctx: &mut Context, vars: &[(&str, JsValue)]) -> Result<(), String> {
        let global = ctx.global_object();
        for (k, v) in vars {
            global
                .set(js_string!(*k), v.clone(), false, ctx)
                .map_err(err)?;
        }
        let _ = Attribute::all();
        Ok(())
    }

    /// Runs the renaming script for one file.
    pub fn run(&self, input: &Input) -> Result<Output, String> {
        CURRENT.with(|c| {
            *c.borrow_mut() = Some(Current {
                file: input.file.clone(),
                autonumber: input.autonumber.to_string(),
                autodate: input.autodate.to_string(),
                clipboard: input.clipboard.to_string(),
            })
        });
        let mut ctx = self.ctx.borrow_mut();
        let s = |v: &str| JsValue::from(js_string!(v));
        self.set_globals(
            &mut ctx,
            &[
                ("name", s(input.name)),
                ("newName", s(input.name)),
                ("ext", s(input.ext)),
                ("newExt", s(input.ext)),
                ("origName", s(input.orig_name)),
                ("origExt", s(input.orig_ext)),
                ("location", s(input.location)),
                ("newLocation", s(input.location)),
                ("subDir", s(&input.file.subdir)),
                ("counter", JsValue::from(input.counter as f64)),
            ],
        )?;
        let result = self.evaluate(&mut ctx);
        let global = ctx.global_object();
        let mut get = |k: &str| -> String {
            let v = global.get(js_string!(k), &mut ctx).unwrap_or_default();
            text(&v, &mut ctx)
        };
        let out = result.map(|_| {
            let location = get("newLocation");
            Output {
                name: get("newName"),
                ext: get("newExt"),
                location: (location != input.location).then_some(location),
            }
        });
        CURRENT.with(|c| *c.borrow_mut() = None);
        out
    }

    /// Runs a filter condition for one file: whether to list it.
    pub fn test(&self, file: &FileInfo) -> Result<bool, String> {
        CURRENT.with(|c| {
            *c.borrow_mut() = Some(Current {
                file: file.clone(),
                autonumber: String::new(),
                autodate: String::new(),
                clipboard: String::new(),
            })
        });
        let (stem, ext) = if file.is_dir {
            (file.name.clone(), String::new())
        } else {
            crate::rules::split_name(&file.name)
        };
        let mut ctx = self.ctx.borrow_mut();
        let s = |v: &str| JsValue::from(js_string!(v));
        self.set_globals(
            &mut ctx,
            &[
                ("name", s(&stem)),
                ("newName", s(&stem)),
                ("ext", s(&ext)),
                ("newExt", s(&ext)),
                ("origName", s(&stem)),
                ("origExt", s(&ext)),
                ("location", s("")),
                ("newLocation", s("")),
                ("subDir", s(&file.subdir)),
                ("counter", JsValue::from(0)),
            ],
        )?;
        let r = self.evaluate(&mut ctx).map(|v| v.to_boolean());
        CURRENT.with(|c| *c.borrow_mut() = None);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn input<'a>(file: &'a FileInfo, name: &'a str) -> Input<'a> {
        Input {
            file,
            name,
            ext: "txt",
            orig_name: name,
            orig_ext: "txt",
            location: "",
            counter: 3,
            autonumber: "7",
            autodate: "",
            clipboard: "clip",
        }
    }

    #[test]
    fn renaming_script() {
        let f = FileInfo::virtual_file(PathBuf::from("/x/abc.txt"), false);
        let s = Script::new(
            r#"function padLeft(n, w) { n = String(n); while (n.length < w) n = "0" + n; return n; }
               newName = name + "_" + padLeft(counter, 5) + "_" + object("autonumber") + clipboard();
               newExt = ext.toUpperCase();"#,
        )
        .unwrap();
        let o = s.run(&input(&f, "abc")).unwrap();
        assert_eq!(o.name, "abc_00003_7clip");
        assert_eq!(o.ext, "TXT");
        assert_eq!(o.location, None);
        let s = Script::new(r#"newName = regEx(name, "(.)(.)", "\\2\\1"); newLocation = "/tmp";"#).unwrap();
        let o = s.run(&input(&f, "abc")).unwrap();
        assert_eq!(o.name, "bac");
        assert_eq!(o.location.as_deref(), Some("/tmp"));
        assert!(Script::new("this is not javascript(").is_err());
    }

    #[test]
    fn an_endless_loop_ends() {
        let f = FileInfo::virtual_file(PathBuf::from("/x/abc.txt"), false);
        let s = Script::new("while (true) {}").unwrap();
        assert!(s.run(&input(&f, "abc")).is_err_and(|e| e.contains("end")));
        assert!(s.test(&f).is_err());
    }

    #[test]
    fn conditions() {
        let s = Script::new("name.startsWith('a') && ext == 'txt' && object('size') == 0").unwrap();
        let a = FileInfo::virtual_file(PathBuf::from("/x/abc.txt"), false);
        let b = FileInfo::virtual_file(PathBuf::from("/x/bcd.txt"), false);
        assert!(s.test(&a).unwrap());
        assert!(!s.test(&b).unwrap());
    }
}
