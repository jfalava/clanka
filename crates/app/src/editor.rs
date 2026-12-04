//! Editing a soul.md or a lore entry in the user's own editor. `soul.read`
//! or `lore.show` answers the file, which goes to a private copy (`edits/`
//! beside `machines.json`, 0700, the file 0600: a soul.md holds the doctor
//! token). The editor opens it: the one Settings names, else the login
//! shell's `$VISUAL`, else `$EDITOR` in a Terminal window. While the session
//! is open the app reads the copy on each poll, and every save that changed it
//! goes back with `soul.write` or `lore.set` and the hash of the file it
//! started from. A refusal is shown, and the copy kept to fix; nothing on the
//! machine changes. The session ends on Done, when an editor that waited for
//! the edit exits, or when the file changed on the machine since the edit
//! started, which no save can get past. A copy that holds an edit not written
//! is kept, and a new session never writes over it.
//!
//! Scenes and tests start no editor: without `App::edits_dir` nothing is
//! written, and without `App::live` nothing is launched.

use crate::actions::{self, send};
use crate::machines::shell_quote;
use crate::state::{App, Data, Purpose};
use clanka_protocol::model::{FileText, LoreEntry, LoreWritten, SoulWritten};
use clanka_protocol::{
    Companion, EntryEdit, EntryOf, LoreSet, LoreShow, RpcError, SoulEdit, SoulRead, SoulWrite,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// An editor that exits sooner than this handed the file to an app already
/// running and returned (`code`, `open -t`): the edit goes on until Done. One
/// that ran longer waited for the edit, and its exit ends the session.
const WAITED: Duration = Duration::from_secs(2);

/// How long the login shell gets to say what it sets.
const SHELL_WAIT: Duration = Duration::from_secs(5);

/// What the login shell sets, asked once: the app is not started from one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShellEnv {
    pub visual: Option<String>,
    pub editor: Option<String>,
    pub path: Option<String>,
}

/// Printed before the three values, so what the rc files print is skipped.
const MARK: &str = "--clanka-env--";

impl ShellEnv {
    /// Asks the user's interactive login shell, which reads `.zshrc` as well
    /// as `.zprofile`: most people set `EDITOR` there.
    pub fn ask() -> Self {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        Self::ask_shell(&shell, SHELL_WAIT)
    }

    /// Asks `shell`, waiting at most `wait`. Its output goes to a file, not a
    /// pipe: a job an rc file leaves running would hold a pipe open, and
    /// reading it to the end would wait for that job.
    pub fn ask_shell(shell: &str, wait: Duration) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let out = std::env::temp_dir().join(format!("clanka-app-shell-{}-{n}", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&out);
        let Ok(file) = file else {
            return Self::default();
        };
        let child = Command::new(shell)
            .args([
                "-l",
                "-i",
                "-c",
                // The mark as an argument: a format starting with `-` is an option to printf.
                &format!(r#"printf '%s\0%s\0%s\0%s' '{MARK}' "$VISUAL" "$EDITOR" "$PATH""#),
            ])
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(Stdio::null())
            .spawn();
        let answer = match child {
            Ok(mut child) => {
                // An rc file that waits for something must not hang the app.
                let started = Instant::now();
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break std::fs::read_to_string(&out).ok(),
                        Ok(None) if started.elapsed() < wait => {
                            std::thread::sleep(Duration::from_millis(20))
                        }
                        _ => {
                            let _ = child.kill();
                            let _ = child.wait();
                            break None;
                        }
                    }
                }
            }
            Err(_) => None,
        };
        let _ = std::fs::remove_file(&out);
        answer.map_or_else(Self::default, |text| Self::parse(&text))
    }

    /// The three values after the last mark.
    pub fn parse(out: &str) -> Self {
        let Some((_, values)) = out.rsplit_once(&format!("{MARK}\0")) else {
            return Self::default();
        };
        let mut parts = values
            .split('\0')
            .map(|p| Some(p.trim().to_owned()).filter(|p| !p.is_empty()));
        Self {
            visual: parts.next().flatten(),
            editor: parts.next().flatten(),
            path: parts.next().flatten(),
        }
    }
}

/// What an edit is of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Soul(Uuid),
    /// A lore entry, by its ID.
    Lore(String),
}

impl Target {
    /// What the session box calls the file.
    pub fn file_word(&self) -> &'static str {
        match self {
            Target::Soul(_) => "soul.md",
            Target::Lore(_) => "entry",
        }
    }

    /// The copy's name, without `.md`. A UUID has no dot and an entry ID no
    /// dot either, so a soul's copy and an entry's never share a name.
    fn stem(&self, machine: &str) -> String {
        let machine: String = machine
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        match self {
            Target::Soul(id) => format!("{machine}-{id}"),
            Target::Lore(id) => format!("{machine}-lore.{}", id.replace('/', ".")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditState {
    /// Waiting for `soul.read` or `lore.show`.
    Reading,
    /// In the editor; each changed save is written back.
    Open,
    /// The last save was refused: the file is as it was, and the copy holds
    /// the edit to fix.
    Refused(String),
    /// Ended with an edit not written: the copy stays. `stale` when the file
    /// changed on the machine since the edit started.
    Kept { file: PathBuf, stale: bool },
    /// The edit could not start.
    Failed(String),
}

pub enum Editor {
    Child {
        child: Child,
        started: Instant,
    },
    /// `$EDITOR` in Terminal: the script touches `done` when it returns.
    Terminal {
        done: PathBuf,
    },
}

pub struct Edit {
    pub machine: String,
    pub target: Target,
    /// Whose soul.md, or the entry's ID, as the app says it.
    pub name: String,
    /// The private copy; `None` in scenes.
    pub file: Option<PathBuf>,
    /// The hash a write sends: the file's on the machine as last read or
    /// written. `None` for a lore stub, which has no file yet.
    pub base: Option<String>,
    /// The text last read or sent, so a save is sent once.
    pub last: String,
    /// The write waiting for its answer.
    pub saving: Option<u64>,
    pub saves: usize,
    pub state: EditState,
    /// End once the last save is answered.
    pub closing: bool,
    pub editor: Option<Editor>,
    /// What it opened in, as the session box says.
    pub how: String,
}

impl Edit {
    pub fn new(machine: String, target: Target, name: String, state: EditState) -> Self {
        Self {
            machine,
            target,
            name,
            file: None,
            base: None,
            last: String::new(),
            saving: None,
            saves: 0,
            state,
            closing: false,
            editor: None,
            how: String::new(),
        }
    }

    pub fn is(&self, machine: &str, target: &Target) -> bool {
        self.machine == machine && self.target == *target
    }

    /// Whether saves are being looked for.
    pub fn watching(&self) -> bool {
        matches!(self.state, EditState::Open | EditState::Refused(_)) && self.file.is_some()
    }
}

fn editing_of<'a>(app: &'a mut App, machine: &str, target: &Target) -> Option<&'a mut Edit> {
    app.editing.as_mut().filter(|e| e.is(machine, target))
}

/// Edit soul.md…: reads the open companion's soul.md to edit.
pub fn begin_soul(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    let (machine, companion) = (open.key.machine.clone(), open.key.companion);
    let name = format!("{}'s soul.md", open.name);
    begin(app, machine, Target::Soul(companion), name);
}

/// Edit… on a lore entry: reads the entry open on the Lore page.
pub fn begin_lore(app: &mut App) {
    let Some(page) = &app.lore else {
        return;
    };
    let Some(entry) = page.opened.clone() else {
        return;
    };
    let machine = page.machine.clone();
    begin(app, machine, Target::Lore(entry.clone()), entry);
}

fn begin(app: &mut App, machine: String, target: Target, name: String) {
    if app.editing.is_some() {
        return;
    }
    let purpose = Purpose::EditRead(target.clone());
    let sent = match &target {
        Target::Soul(companion) => send::<SoulRead>(
            app,
            &machine,
            &Companion {
                companion: *companion,
            },
            purpose,
        ),
        Target::Lore(entry) => send::<LoreShow>(
            app,
            &machine,
            &EntryOf {
                entry: entry.clone(),
            },
            purpose,
        ),
    };
    let state = match sent {
        Ok(_) => EditState::Reading,
        Err(why) => EditState::Failed(why),
    };
    app.editing = Some(Edit::new(machine, target, name, state));
}

/// The file to edit and the hash it starts from, out of a read's answer. A
/// stub nobody has written starts from what `lore new` would write, and the
/// hash of no file.
pub fn read_answer(
    target: &Target,
    outcome: Result<Value, RpcError>,
) -> Result<(String, Option<String>), String> {
    match target {
        Target::Soul(_) => actions::parse::<FileText>(outcome).map(|f| (f.text, Some(f.hash))),
        Target::Lore(_) => {
            actions::parse::<LoreEntry>(outcome).map(|e| (e.file.text, Some(e.file.hash)))
        }
    }
}

/// The file came: to a private copy, and into the editor.
pub fn got_read(
    app: &mut App,
    machine: &str,
    target: &Target,
    read: Result<(String, Option<String>), String>,
) {
    let (dir, live) = (app.edits_dir.clone(), app.live);
    let Some(edit) = editing_of(app, machine, target) else {
        return;
    };
    if edit.state != EditState::Reading {
        return;
    }
    let (text, base) = match read {
        Ok(read) => read,
        Err(why) => {
            edit.state = EditState::Failed(why);
            return;
        }
    };
    edit.base = base;
    edit.last = text;
    edit.state = EditState::Open;
    let Some(dir) = dir else {
        return;
    };
    match private_copy(&dir, &edit.target.stem(&edit.machine), &edit.last) {
        Ok(file) => edit.file = Some(file),
        Err(why) => {
            edit.state = EditState::Failed(why);
            return;
        }
    }
    if live {
        launch(app);
    }
}

/// Writes `text` to a new copy in `dir`, which only the user reads. A file
/// already there holds an edit kept from before, so the copy takes the next
/// free name and never writes over it.
fn private_copy(dir: &Path, stem: &str, text: &str) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    let io =
        |e: std::io::Error| format!("Could not write the copy to edit in {}: {e}", dir.display());
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io)?;
    for n in 1.. {
        let file = match n {
            1 => dir.join(format!("{stem}.md")),
            n => dir.join(format!("{stem}-{n}.md")),
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
        {
            Ok(mut f) => {
                f.write_all(text.as_bytes()).map_err(io)?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io(e)),
        }
    }
    unreachable!("some name is free")
}

/// Opens the copy in the editor: Settings' command, the login shell's
/// `$VISUAL`, or `$EDITOR` (else `vi`) in a new Terminal window.
fn launch(app: &mut App) {
    let custom = app.prefs.editor.clone().filter(|e| !e.trim().is_empty());
    if custom.is_none() && app.shell_env.is_none() {
        app.shell_env = Some(ShellEnv::ask());
    }
    let env = app.shell_env.clone().unwrap_or_default();
    let Some(edit) = app.editing.as_mut() else {
        return;
    };
    let Some(file) = edit.file.clone() else {
        return;
    };
    match open_in(&file, custom.or(env.visual), env.editor, env.path) {
        Ok((editor, how)) => {
            if let Some(old) = edit.editor.replace(editor) {
                reap(old);
            }
            edit.how = how;
        }
        Err(why) => edit.state = EditState::Failed(why),
    }
}

/// Open Again, after a refusal: the copy in the editor once more, for an
/// editor that was quit with the save. A GUI editor just shows the file.
pub fn reopen(app: &mut App) {
    let refused = app
        .editing
        .as_ref()
        .is_some_and(|e| matches!(e.state, EditState::Refused(_)) && e.file.is_some());
    if refused && app.live {
        launch(app);
    }
}

fn open_in(
    file: &Path,
    gui: Option<String>,
    terminal: Option<String>,
    path: Option<String>,
) -> Result<(Editor, String), String> {
    if let Some(command) = gui {
        let mut run = Command::new("/bin/sh");
        run.arg("-c")
            .arg(format!("{command} \"$1\""))
            .arg("sh")
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(path) = &path {
            run.env("PATH", path);
        }
        let child = run
            .spawn()
            .map_err(|e| format!("Could not start {command}: {e}"))?;
        return Ok((
            Editor::Child {
                child,
                started: Instant::now(),
            },
            command,
        ));
    }
    use std::os::unix::fs::OpenOptionsExt;
    let editor = terminal.unwrap_or_else(|| "vi".into());
    let done = file.with_extension("done");
    let _ = std::fs::remove_file(&done);
    let script = file.with_extension("command");
    let path_line = path
        .map(|p| format!("export PATH={}\n", shell_quote(&p)))
        .unwrap_or_default();
    let body = format!(
        "#!/bin/sh\n{path_line}{editor} {}\ntouch {}\nexit\n",
        shell_quote(&file.display().to_string()),
        shell_quote(&done.display().to_string())
    );
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o700)
        .open(&script)
        .and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()))
        .map_err(|e| format!("Could not write {}: {e}", script.display()))?;
    let opened = Command::new("/usr/bin/open")
        .arg(&script)
        .status()
        .map_err(|e| format!("Could not open Terminal: {e}"))?;
    if !opened.success() {
        return Err(format!("open {} failed ({opened})", script.display()));
    }
    Ok((Editor::Terminal { done }, format!("{editor} in Terminal")))
}

/// An editor the session no longer watches is waited for elsewhere, so it
/// leaves no zombie when it exits.
fn reap(editor: Editor) {
    if let Editor::Child { mut child, .. } = editor {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Takes in what the editor did: a changed save goes out, and an editor that
/// waited and exited ends the session. True when anything shown changed.
pub fn poll(app: &mut App) -> bool {
    let Some(edit) = app.editing.as_mut().filter(|e| e.watching()) else {
        return false;
    };
    let file = edit.file.clone().expect("watching");
    let mut changed = false;
    let exited = match &mut edit.editor {
        Some(Editor::Child { child, started }) => match child.try_wait() {
            Ok(Some(_)) => Some(started.elapsed() >= WAITED),
            _ => None,
        },
        Some(Editor::Terminal { done }) => done.exists().then_some(true),
        None => None,
    };
    if let Some(waited) = exited {
        edit.editor = None;
        edit.closing |= waited;
        changed = true;
    }
    if edit.saving.is_some() {
        return changed;
    }
    let text = std::fs::read_to_string(&file).unwrap_or_else(|_| edit.last.clone());
    if text != edit.last {
        edit.last = text.clone();
        let (machine, target, base) =
            (edit.machine.clone(), edit.target.clone(), edit.base.clone());
        let purpose = Purpose::EditWrite(target.clone());
        let sent = match &target {
            Target::Soul(companion) => send::<SoulWrite>(
                app,
                &machine,
                &SoulEdit {
                    companion: *companion,
                    text,
                    base: base.unwrap_or_default(),
                },
                purpose,
            ),
            Target::Lore(entry) => send::<LoreSet>(
                app,
                &machine,
                &EntryEdit {
                    entry: entry.clone(),
                    text,
                    base,
                },
                purpose,
            ),
        };
        if let Some(edit) = app.editing.as_mut() {
            match sent {
                Ok(id) => edit.saving = Some(id),
                Err(why) => edit.state = EditState::Refused(why),
            }
        }
        return true;
    }
    if edit.closing {
        end(app);
        return true;
    }
    changed
}

/// How a save went. A refusal leaves the file on the machine as it was; one
/// because that file changed since the edit started ends the session, since
/// no save of this edit can get past it.
pub fn got_write(
    app: &mut App,
    machine: &str,
    target: &Target,
    id: u64,
    outcome: Result<Value, RpcError>,
) {
    let Some(edit) = editing_of(app, machine, target) else {
        return;
    };
    if edit.saving != Some(id) {
        return;
    }
    edit.saving = None;
    let stale = matches!(&outcome, Err(e) if e.code == RpcError::STALE);
    let written = match target {
        Target::Soul(_) => actions::parse::<SoulWritten>(outcome).map(|w| (w.hash, Some(w.lint))),
        Target::Lore(_) => actions::parse::<LoreWritten>(outcome).map(|w| (w.hash, None)),
    };
    match written {
        Ok((hash, lint)) => {
            edit.base = Some(hash);
            edit.saves += 1;
            edit.state = EditState::Open;
            match target {
                Target::Soul(companion) => {
                    if let Some(open) = app
                        .open
                        .as_mut()
                        .filter(|o| o.key.machine == machine && o.key.companion == *companion)
                    {
                        if let Some(lint) = lint {
                            open.lint = Data::ready(lint);
                        }
                        // The persona may have changed: the overview says, and
                        // the persona pane shows it.
                        actions::load_companion(app);
                        actions::load_soul(app);
                    }
                }
                Target::Lore(_) => actions::lore_written(app, machine),
            }
        }
        Err(why) if stale => {
            edit.state = EditState::Refused(why);
            keep(app, true);
            return;
        }
        Err(why) => {
            edit.state = EditState::Refused(why);
            edit.closing = false;
        }
    }
    poll(app);
}

/// Done: the last save goes out first, and then the session ends. A session
/// with nothing to watch (reading, failed, kept, or a scene's) just closes.
pub fn done(app: &mut App) {
    let Some(edit) = app.editing.as_mut() else {
        return;
    };
    if !edit.watching() {
        // A copy written before a launch failed holds nothing new, so it goes.
        abandon(app);
        return;
    }
    edit.closing = true;
    poll(app);
}

/// Ends the session: the copy goes, unless it holds a refused edit.
fn end(app: &mut App) {
    let Some(edit) = app.editing.as_ref() else {
        return;
    };
    if edit.saving.is_some() {
        return;
    }
    if matches!(edit.state, EditState::Refused(_)) {
        keep(app, false);
        return;
    }
    if let Some(edit) = app.editing.take() {
        drop_session(edit, false);
    }
}

/// Ends the session on a refused edit, which stays in its copy, shown.
fn keep(app: &mut App, stale: bool) {
    let Some(edit) = app.editing.as_mut() else {
        return;
    };
    edit.closing = false;
    if let Some(editor) = edit.editor.take() {
        reap(editor);
    }
    let Some(file) = edit.file.clone() else {
        app.editing = None;
        return;
    };
    for leftover in ["command", "done"] {
        let _ = std::fs::remove_file(file.with_extension(leftover));
    }
    edit.state = EditState::Kept { file, stale };
}

/// Ends the session at once, when what it edits has gone: its machine was
/// removed, or a fork gave the soul.md a new ID. A copy with an edit not
/// written is kept in `edits/`; one with nothing new goes.
pub fn abandon(app: &mut App) {
    let Some(edit) = app.editing.take() else {
        return;
    };
    let unsent = edit.saving.is_some()
        || matches!(edit.state, EditState::Refused(_))
        || edit
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .is_some_and(|text| text != edit.last);
    drop_session(edit, unsent);
}

fn drop_session(mut edit: Edit, keep_copy: bool) {
    if let Some(editor) = edit.editor.take() {
        reap(editor);
    }
    let Some(file) = edit.file else {
        return;
    };
    for leftover in ["command", "done"] {
        let _ = std::fs::remove_file(file.with_extension(leftover));
    }
    if !keep_copy && !matches!(edit.state, EditState::Kept { .. }) {
        let _ = std::fs::remove_file(&file);
    }
}
