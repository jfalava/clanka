//! Snapshots: whole copies of one companion's database, to go back to.
//!
//! A snapshot is taken with `VACUUM INTO`, as an export's copy is, so it is
//! consistent while other processes write, and it stays encrypted under the
//! companion's own key, which is never written beside it. They live in
//! `<data dir>/snapshots/<id>/`, one file each, named `<ms>-<reason>.db`.
//! Automatic ones are pruned to the newest `keep`; ones taken by hand stay
//! until deleted.

use crate::{Error, Result, db};
use serde::Serialize;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Why a snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// By hand, from the doctor: kept until deleted.
    Manual,
    /// By tidy, before it rebuilds vectors or sleeps on nights.
    Tidy,
    /// By a restore, of what it replaced.
    Restore,
    /// An export's database, kept when the export was deleted.
    Export,
}

impl Reason {
    pub const ALL: [Reason; 4] = [
        Reason::Manual,
        Reason::Tidy,
        Reason::Restore,
        Reason::Export,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Manual => "manual",
            Reason::Tidy => "tidy",
            Reason::Restore => "restore",
            Reason::Export => "export",
        }
    }

    /// Whether it counts against `keep`: every reason but the hand.
    pub fn automatic(self) -> bool {
        self != Reason::Manual
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    /// The file's name, which says when and why: `<ms>-<reason>.db`.
    pub name: String,
    /// Not sent: a path on the machine that holds it means nothing to the app.
    #[serde(skip)]
    pub path: PathBuf,
    pub taken_at: i64,
    pub reason: Reason,
    pub bytes: u64,
}

/// Where a companion's snapshots are.
pub fn dir(data_dir: &Path, id: Uuid) -> PathBuf {
    data_dir.join("snapshots").join(id.to_string())
}

fn parse(name: &str) -> Option<(i64, Reason)> {
    let (at, reason) = name.strip_suffix(".db")?.split_once('-')?;
    let reason = Reason::ALL.into_iter().find(|r| r.as_str() == reason)?;
    Some((at.parse().ok()?, reason))
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// The directory, made private when it is made.
fn make_dir(data_dir: &Path, id: Uuid) -> Result<PathBuf> {
    let dir = dir(data_dir, id);
    std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [dir.parent().expect("under snapshots/"), dir.as_path()] {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).map_err(io(d))?;
        }
    }
    Ok(dir)
}

/// A free name for one taken at `at`: a later millisecond when that one is
/// used. Answers the time the name says, with the name and the path.
fn free(dir: &Path, mut at: i64, reason: Reason) -> (i64, String, PathBuf) {
    loop {
        let name = format!("{at}-{}.db", reason.as_str());
        let path = dir.join(&name);
        if !path.exists() {
            return (at, name, path);
        }
        at += 1;
    }
}

fn private(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io(path))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The companion's snapshots, newest first.
pub fn list(data_dir: &Path, id: Uuid) -> Result<Vec<Snapshot>> {
    let dir = dir(data_dir, id);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(&dir)(e)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io(&dir))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((taken_at, reason)) = parse(&name) else {
            continue;
        };
        let bytes = entry.metadata().map_err(io(&entry.path()))?.len();
        found.push(Snapshot {
            path: entry.path(),
            name,
            taken_at,
            reason,
            bytes,
        });
    }
    found.sort_by(|a, b| b.taken_at.cmp(&a.taken_at).then(b.name.cmp(&a.name)));
    Ok(found)
}

/// One snapshot by its name.
pub fn find(data_dir: &Path, id: Uuid, name: &str) -> Result<Snapshot> {
    list(data_dir, id)?
        .into_iter()
        .find(|s| s.name == name)
        .ok_or_else(|| Error::Invalid(format!("no snapshot {name}")))
}

/// Takes a snapshot of `<data_dir>/<id>.db` without opening the companion,
/// then prunes the automatic ones to the newest `keep`. An automatic one with
/// `keep` 0 takes none. A companion never opened has no database to copy.
pub fn take(
    data_dir: &Path,
    id: Uuid,
    key: &str,
    reason: Reason,
    now: i64,
    keep: usize,
) -> Result<Option<Snapshot>> {
    if reason.automatic() && keep == 0 {
        return Ok(None);
    }
    let taken = take_unpruned(data_dir, id, key, reason, now)?;
    prune(data_dir, id, keep)?;
    Ok(Some(taken))
}

/// [`take`] without pruning: a restore prunes only once the swap is done, so
/// the snapshot it restores from is never removed before it is in place.
pub(crate) fn take_unpruned(
    data_dir: &Path,
    id: Uuid,
    key: &str,
    reason: Reason,
    now: i64,
) -> Result<Snapshot> {
    let db_path = data_dir.join(format!("{id}.db"));
    if !db_path.is_file() {
        return Err(Error::Invalid(format!(
            "{} has no database to copy yet: it was never opened",
            db_path.display()
        )));
    }
    let dir = make_dir(data_dir, id)?;
    let (taken_at, name, path) = free(&dir, now, reason);
    let target = path
        .to_str()
        .ok_or_else(|| Error::Invalid(format!("{} is not valid UTF-8", path.display())))?;
    let conn = db::open(&db_path, key)?;
    if let Err(e) = conn.execute("VACUUM INTO ?1", [target]) {
        let _ = std::fs::remove_file(&path);
        return Err(e.into());
    }
    drop(conn);
    private(&path)?;
    let bytes = std::fs::metadata(&path).map_err(io(&path))?.len();
    Ok(Snapshot {
        name,
        path,
        taken_at,
        reason,
        bytes,
    })
}

/// Keeps an existing database file, such as an export's, as a snapshot, if
/// it opens with `key` and holds companion `id`. The file is moved, not
/// copied, and named by when it was last written, which is when its content
/// is from. Answers `None` with `keep` 0, leaving the file where it is.
pub fn adopt(
    data_dir: &Path,
    id: Uuid,
    key: &str,
    file: &Path,
    keep: usize,
) -> Result<Option<Snapshot>> {
    if keep == 0 {
        return Ok(None);
    }
    let written = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .map_err(io(file))?;
    let written = written
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let dir = make_dir(data_dir, id)?;
    let (taken_at, name, path) = free(&dir, written, Reason::Export);
    let part = dir.join(format!("{name}.part"));
    std::fs::copy(file, &part).map_err(io(file))?;
    let checked = (|| {
        let conn = db::open(&part, key)?;
        let stored = crate::companion::meta(&conn, "companion_id")?;
        if stored.as_deref() != Some(id.to_string().as_str()) {
            return Err(Error::Invalid(format!(
                "{} holds another companion",
                file.display()
            )));
        }
        Ok(())
    })();
    if let Err(e) = checked {
        remove_with_sidecars(&part);
        return Err(e);
    }
    std::fs::rename(&part, &path).map_err(io(&part))?;
    // What the check's open may have left beside the part.
    remove_with_sidecars(&part);
    private(&path)?;
    std::fs::remove_file(file).map_err(io(file))?;
    let bytes = std::fs::metadata(&path).map_err(io(&path))?.len();
    prune(data_dir, id, keep)?;
    Ok(Some(Snapshot {
        name,
        path,
        taken_at,
        reason: Reason::Export,
        bytes,
    }))
}

/// Deletes one snapshot, by hand.
pub fn remove(data_dir: &Path, id: Uuid, name: &str) -> Result<()> {
    let snapshot = find(data_dir, id, name)?;
    std::fs::remove_file(&snapshot.path).map_err(io(&snapshot.path))
}

/// Removes the automatic snapshots beyond the newest `keep`.
pub fn prune(data_dir: &Path, id: Uuid, keep: usize) -> Result<()> {
    for old in list(data_dir, id)?
        .into_iter()
        .filter(|s| s.reason.automatic())
        .skip(keep)
    {
        std::fs::remove_file(&old.path).map_err(io(&old.path))?;
    }
    Ok(())
}

/// `path` with `suffix` after its whole name: `x.db` and `-wal` make `x.db-wal`.
pub(crate) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut side = path.as_os_str().to_owned();
    side.push(suffix);
    PathBuf::from(side)
}

/// A database file and the `-wal` and `-shm` SQLite may have left beside it.
pub(crate) fn remove_with_sidecars(path: &Path) {
    let _ = std::fs::remove_file(path);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
}
