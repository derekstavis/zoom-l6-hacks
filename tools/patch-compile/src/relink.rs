//! Compile a payload once and link it at every base it is placed at.
//!
//! A firmware payload is compiled with `relocation-model=static` and gets
//! its base only from the linker (`--defsym=PAYLOAD_BASE`), so `rustc`'s
//! objects do not depend on where the payload goes. The first compile of a
//! set of inputs keeps its objects (`-C save-temps`) and the linker command
//! `rustc` ran (`--print link-args`); a compile of the same inputs at
//! another base replays only that link. The inputs are every argument and
//! environment variable with the base and the output directory left out,
//! and the contents of the generated files and the crate root.
//!
//! The objects are kept in a directory of this process under the system's
//! temporary directory, since a caller may rename or remove the directory it
//! built in; directories older than a day, left by earlier processes, are
//! removed. A recipe is used only after replaying it at the compile's own
//! base gives the same ELF `rustc` wrote. A replay that fails falls back to
//! a full compile.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock},
};

type Error = Box<dyn std::error::Error>;

/// How `rustc` linked one compile, with the base and output left to fill.
struct Recipe {
    linker: PathBuf,
    envs: Vec<(OsString, OsString)>,
    args: Vec<OsString>,
}

/// The prefix of the linker argument that sets the base.
const BASE: &str = "--defsym=PAYLOAD_BASE=";

/// Recipes by the digest of their inputs; `None` when a compile's link
/// could not be replayed exactly.
type Recipes = Mutex<BTreeMap<String, Arc<OnceLock<Option<Arc<Recipe>>>>>>;

/// Run `command`, a `rustc` invocation that writes `elf` linked at `base`,
/// or link `elf` from an earlier compile of the same inputs. `inputs` are
/// files the compile reads whose paths lie under `elf`'s directory.
pub(crate) fn compile(
    command: &mut Command,
    elf: &Path,
    base: u32,
    inputs: &[&Path],
) -> Result<(), Error> {
    static RECIPES: OnceLock<Recipes> = OnceLock::new();
    let Some(key) = key(command, elf, base, inputs)? else {
        return run(command).map(drop);
    };
    let entry = RECIPES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry(key.clone())
        .or_default()
        .clone();
    let mut compiled = None;
    let recipe = entry.get_or_init(|| {
        let result = record(command, elf, base, &key);
        let recipe = result.as_ref().ok().cloned().flatten();
        compiled = Some(result.map(drop));
        recipe
    });
    if let Some(result) = compiled {
        return result;
    }
    match recipe {
        Some(recipe) if link(recipe, elf, base).is_ok() => Ok(()),
        _ => run(command).map(drop),
    }
}

/// The digest of a compile's inputs, without its base and output
/// directory; `None` when the command does not name the base as expected.
fn key(
    command: &Command,
    elf: &Path,
    base: u32,
    inputs: &[&Path],
) -> Result<Option<String>, Error> {
    let directory = elf.parent().ok_or("payload ELF has no directory")?;
    let directory = directory.to_string_lossy().into_owned();
    let base_arg = format!("link-arg={BASE}{base:#x}");
    let normalized = |value: &OsStr| value.to_string_lossy().replace(&directory, "<output>");
    let mut hash = Sha256::new();
    hash.update(format!("{:?}\0", command.get_program()));
    hash.update(format!(
        "{:?}\0",
        command.get_current_dir().map(Path::to_path_buf)
    ));
    for (name, value) in command.get_envs() {
        hash.update(format!(
            "{}={}\0",
            normalized(name),
            value.map(normalized).unwrap_or_default()
        ));
    }
    let mut named_base = false;
    for arg in command.get_args() {
        if arg == base_arg.as_str() {
            named_base = true;
            hash.update(b"<base>\0");
        } else {
            hash.update(normalized(arg).as_bytes());
            hash.update([0]);
        }
    }
    if !named_base {
        return Ok(None);
    }
    let mut files = Vec::new();
    for input in inputs {
        if input.is_dir() {
            for entry in fs::read_dir(input)? {
                let path = entry?.path();
                if path.is_file() {
                    files.push(path);
                }
            }
        } else {
            files.push(input.to_path_buf());
        }
    }
    files.sort();
    for file in files {
        hash.update(normalized(file.as_os_str()).as_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(fs::read(&file)?));
    }
    Ok(Some(format!("{:x}", hash.finalize())))
}

/// Compile with `rustc`, keeping its objects and link command, and check
/// that replaying the link reproduces its ELF. The compile's own result is
/// returned either way; the recipe only when it replays exactly.
fn record(
    command: &mut Command,
    elf: &Path,
    base: u32,
    key: &str,
) -> Result<Option<Arc<Recipe>>, Error> {
    command.args(["-C", "save-temps", "--print", "link-args"]);
    let printed = run(command)?;
    let directory = elf.parent().ok_or("payload ELF has no directory")?;
    let Some(mut recipe) = parse(&printed) else {
        remove_intermediates(directory);
        return Ok(None);
    };
    keep_inputs(&mut recipe, directory, &kept_directory()?.join(&key[..32]))?;
    let recipe = Arc::new(recipe);
    let check = directory.join(format!(
        "{}.relink",
        elf.file_name().unwrap_or_default().to_string_lossy()
    ));
    let exact =
        link(&recipe, &check, base).is_ok() && fs::read(&check).ok() == Some(fs::read(elf)?);
    let _ = fs::remove_file(&check);
    Ok(exact.then_some(recipe))
}

/// This process's directory of kept linker inputs. The first call removes
/// such directories older than a day.
fn kept_directory() -> Result<PathBuf, Error> {
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let temporary = std::env::temp_dir();
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        for entry in fs::read_dir(&temporary).into_iter().flatten().flatten() {
            let path = entry.path();
            let old = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > day));
            if old
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("l6-relink-"))
            {
                let _ = fs::remove_dir_all(path);
            }
        }
        temporary.join(format!("l6-relink-{}", std::process::id()))
    });
    fs::create_dir_all(directory)?;
    Ok(directory.clone())
}

/// Copy the linker inputs that `rustc` wrote for this compile, beside its
/// output or in its own temporary directory, into `kept`, and remove the
/// originals with the other intermediate files `-C save-temps` left.
fn keep_inputs(recipe: &mut Recipe, directory: &Path, kept: &Path) -> Result<(), Error> {
    let mut temporary = std::collections::BTreeSet::new();
    for (index, arg) in recipe.args.iter_mut().enumerate() {
        let path = PathBuf::from(&*arg);
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let in_temporary = parent.starts_with(std::env::temp_dir())
            && parent
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("rustc"));
        let beside_output = parent == directory
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains(".rcgu."));
        if (in_temporary || beside_output) && path.is_file() {
            fs::create_dir_all(kept)?;
            let moved = kept.join(format!(
                "{index}-{}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
            fs::copy(&path, &moved)?;
            if in_temporary {
                temporary.insert(parent);
            }
            *arg = moved.into_os_string();
        }
    }
    for dir in temporary {
        let _ = fs::remove_dir_all(dir);
    }
    remove_intermediates(directory);
    Ok(())
}

/// Remove what `-C save-temps` left beside the output.
fn remove_intermediates(directory: &Path) {
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(".rcgu."))
        {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Link `elf` at `base` from a recipe, in the environment `rustc` gave the
/// linker.
fn link(recipe: &Recipe, elf: &Path, base: u32) -> Result<(), Error> {
    let mut args = Vec::with_capacity(recipe.args.len());
    let mut output_next = false;
    for arg in &recipe.args {
        if output_next {
            args.push(elf.as_os_str().to_owned());
            output_next = false;
        } else if arg.to_string_lossy().starts_with(BASE) {
            args.push(OsString::from(format!("{BASE}{base:#x}")));
        } else {
            output_next = arg == "-o";
            args.push(arg.clone());
        }
    }
    let mut command = Command::new(&recipe.linker);
    command.envs(recipe.envs.iter().cloned()).args(args);
    run(&mut command).map(drop)
}

/// Parse the command `--print link-args` printed: `NAME="value"`
/// assignments, then the linker and its arguments, each quoted as a Rust
/// string. `None` when it is not in that form.
fn parse(printed: &str) -> Option<Recipe> {
    let line = printed.lines().rev().find(|line| !line.trim().is_empty())?;
    let mut chars = line.trim().chars().peekable();
    let mut envs = Vec::new();
    let mut words = Vec::new();
    loop {
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        let Some(&first) = chars.peek() else {
            break;
        };
        let mut name = String::new();
        if first != '"' {
            while let Some(&c) = chars.peek() {
                if c == '=' {
                    break;
                }
                name.push(c);
                chars.next();
            }
            if chars.next() != Some('=') {
                return None;
            }
        }
        let value = quoted(&mut chars)?;
        if name.is_empty() {
            words.push(OsString::from(value));
        } else {
            envs.push((OsString::from(name), OsString::from(value)));
        }
    }
    let mut words = words.into_iter();
    let linker = PathBuf::from(words.next()?);
    let args = words.collect::<Vec<_>>();
    if !args
        .iter()
        .any(|arg| arg.to_string_lossy().starts_with(BASE))
        || !args.iter().any(|arg| arg == "-o")
    {
        return None;
    }
    Some(Recipe { linker, envs, args })
}

/// One Rust-escaped string literal.
fn quoted(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<String> {
    if chars.next() != Some('"') {
        return None;
    }
    let mut value = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                'r' => value.push('\r'),
                '0' => value.push('\0'),
                '\\' => value.push('\\'),
                '"' => value.push('"'),
                '\'' => value.push('\''),
                'u' => {
                    if chars.next()? != '{' {
                        return None;
                    }
                    let mut hex = String::new();
                    loop {
                        match chars.next()? {
                            '}' => break,
                            c => hex.push(c),
                        }
                    }
                    value.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => value.push(c),
        }
    }
}

fn run(command: &mut Command) -> Result<String, Error> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_link_command_parses() {
        let recipe = parse(
            "LC_ALL=\"C\" PATH=\"/a b:/c\" \"/bin/rust-lld\" \"-flavor\" \"gnu\" \
             \"/tmp/rustcX/symbols.o\" \"--defsym=PAYLOAD_BASE=0x80108000\" \
             \"-o\" \"/out/p.payload.elf\" \"q\\\"x\\u{e9}\"\n",
        )
        .unwrap();
        assert_eq!(recipe.linker, PathBuf::from("/bin/rust-lld"));
        assert_eq!(recipe.envs[1].1, OsString::from("/a b:/c"));
        assert_eq!(recipe.args.last().unwrap(), &OsString::from("q\"x\u{e9}"));
        assert!(parse("rust-lld -o x").is_none());
        assert!(parse("\"/bin/rust-lld\" \"-o\" \"x\"").is_none());
    }
}
