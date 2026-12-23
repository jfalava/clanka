//! Opening a companion database: WAL for several processes, sqlite-vec's
//! functions, and schema migrations tracked in `PRAGMA user_version`.

use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, ffi};
use std::io::Read;
use std::path::Path;
use std::sync::Once;
use std::time::Duration;

const MIGRATIONS: &[&str] = &[include_str!("migrations/0001_init.sql")];

/// How long a write waits for another process holding the lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub fn open(path: &Path) -> Result<Connection> {
    register_sqlite_vec();
    make_private(path)?;
    if !has_sqlite_header(path)? {
        return Err(Error::NotADatabase(path.to_owned()));
    }
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    // Every transaction takes the write lock at BEGIN, waiting for it like any
    // write. A DEFERRED one that reads first fails its write with
    // SQLITE_BUSY_SNAPSHOT, without waiting, when another process wrote since.
    conn.set_transaction_behavior(TransactionBehavior::Immediate);
    // Before the first read: other processes may hold the lock already.
    conn.busy_timeout(BUSY_TIMEOUT)?;
    let mode = enable_wal(&conn)?;
    if mode != "wal" {
        return Err(Error::NoWal {
            path: path.to_owned(),
            mode,
        });
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    migrate(&conn, path)?;
    Ok(conn)
}

/// Makes a new database's file one only its owner can read, since it holds a
/// transcript in the clear. SQLite gives the `-wal` and `-shm` the same mode.
fn make_private(path: &Path) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Err(source) if source.kind() != std::io::ErrorKind::AlreadyExists => Err(Error::Io {
            path: path.to_owned(),
            source,
        }),
        _ => Ok(()),
    }
}

/// Whether the file is SQLite's, or still empty. Asked before SQLite opens it:
/// SQLite finds a file that is not its own only on the first read, and on
/// closing it copies any `-wal` beside the file into it, then deletes the log.
fn has_sqlite_header(path: &Path) -> Result<bool> {
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(16).read_to_end(&mut start))
        .map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
    Ok(start.is_empty() || start == b"SQLite format 3\0")
}

/// Switching a new file to WAL needs an exclusive lock, and SQLite returns BUSY
/// at once instead of calling the busy handler when two first opens race. WAL
/// is persistent, so only the very first opens of a file ever retry here.
fn enable_wal(conn: &Connection) -> Result<String> {
    let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0)) {
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return Ok(result?),
        }
    }
}

fn migrate(conn: &Connection, path: &Path) -> Result<()> {
    let supported = MIGRATIONS.len() as i64;
    let found: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if found > supported {
        return Err(Error::SchemaTooNew {
            path: path.to_owned(),
            found,
            supported,
        });
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let target = index as i64 + 1;
        // IMMEDIATE takes the write lock first; re-reading the version inside it
        // means a second process opening a fresh file skips what the first applied.
        conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if current < target {
                conn.execute_batch(sql)?;
                conn.pragma_update(None, "user_version", target)?;
            }
            conn.execute_batch("COMMIT")
        })();
        if let Err(e) = result {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e.into());
        }
    }
    Ok(())
}

fn register_sqlite_vec() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        // sqlite-vec exposes the standard extension entry point; auto-extension
        // registration makes it available on every connection opened afterwards.
        #[allow(clippy::missing_transmute_annotations)]
        ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two processes on one companion: a transaction that reads before it
    /// writes, while the other commits a write. A DEFERRED transaction's read
    /// takes a snapshot, and its write then fails at once with
    /// SQLITE_BUSY_SNAPSHOT, which no busy timeout waits out.
    #[test]
    fn a_transaction_that_reads_then_writes_waits_for_another_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("companion.db");
        let a = open(&path).unwrap();
        let b = open(&path).unwrap();
        let tx = a.unchecked_transaction().unwrap();
        let _: i64 = tx
            .query_row("SELECT count(*) FROM meta", [], |r| r.get(0))
            .unwrap();
        let other = std::thread::spawn(move || {
            b.execute("INSERT INTO meta (key, value) VALUES ('b', '1')", [])
        });
        std::thread::sleep(Duration::from_millis(200));
        tx.execute("INSERT INTO meta (key, value) VALUES ('a', '1')", [])
            .unwrap();
        tx.commit().unwrap();
        other.join().unwrap().unwrap();
    }
}
