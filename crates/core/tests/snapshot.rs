mod common;

use clanka_core::model::{Actor, Level, MemoryType, Speaker};
use clanka_core::snapshot::{self, Reason};
use clanka_core::{Companion, Error, MemoryDraft};
use common::{count, fixture, open, raw};

fn remember(c: &mut Companion, text: &str) -> i64 {
    c.write(
        Actor::Writer,
        &MemoryDraft::new(MemoryType::UserFact, Level::Normal, text),
    )
    .unwrap()
}

// Only the Unix-only test of an old connection closing late uses it.
#[cfg(unix)]
fn again_path(f: &common::Fixture) -> std::path::PathBuf {
    f.dir.path().join(format!("{}.db", f.id))
}

fn memories(c: &Companion) -> i64 {
    count(&raw(c.db_path(), "k"), "SELECT count(*) FROM memories")
}

// Unix only: Windows will not swap a database another handle has open, and
// refuses the restore (`a_restore_waits_until_no_other_handle_has_it_open`).
#[cfg(unix)]
#[test]
fn a_handle_held_across_a_restore_is_refused_at_its_next_refresh() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    remember(&mut a, "Sam plays the cello");
    let mut b = open(&f, "k").unwrap();
    a.set_frozen(true).unwrap();
    a.restore(&snap.name, 3).unwrap();

    assert!(matches!(b.refresh(), Err(Error::DatabaseGone(_))));
    assert!(matches!(a.refresh(), Err(Error::DatabaseGone(_))));
    let c = open(&f, "k").unwrap();
    assert_eq!(memories(&c), 1, "the snapshot's memories");
    assert!(c.is_frozen().unwrap(), "frozen until unfrozen");
}

/// A connection open on the old file closes after the new one is in use.
/// SQLite removes `-wal` and `-shm` by name when its last connection closes;
/// the new file's own must survive the old one's close.
// Unix only: Windows refuses a restore while the old connection is open.
#[cfg(unix)]
#[test]
fn an_old_connection_closing_late_leaves_the_restored_file_whole() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    // Another process with the database open, mid-conversation.
    let mut old = open(&f, "k").unwrap();
    let s = old.open_session().unwrap();
    old.record_turn(s, Speaker::User, "before the restore")
        .unwrap();
    a.set_frozen(true).unwrap();
    a.restore(&snap.name, 3).unwrap();
    drop(a);

    let mut new = open(&f, "k").unwrap();
    new.set_frozen(false).unwrap();
    let s = new.open_session().unwrap();
    for i in 0..20 {
        new.record_turn(s, Speaker::User, &format!("after the restore {i}"))
            .unwrap();
    }
    // The old handle goes now: its close must not touch the new file's -wal.
    drop(old);
    for side in ["-wal", "-shm"] {
        let mut p = again_path(&f).into_os_string();
        p.push(side);
        assert!(std::path::Path::new(&p).exists(), "{side} is still there");
    }
    // A third connection, while the new one is still open, sees its turns.
    let third = raw(&again_path(&f), "k");
    assert_eq!(count(&third, "SELECT count(*) FROM turns"), 20);
    drop(third);
    new.record_turn(s, Speaker::User, "after the old one closed")
        .unwrap();
    drop(new);

    let again = open(&f, "k").unwrap();
    let db = raw(again.db_path(), "k");
    assert_eq!(count(&db, "SELECT count(*) FROM turns"), 21);
    assert_eq!(count(&db, "SELECT count(*) FROM memories"), 1);
    let ok: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok, "ok");
}

/// Windows will not replace a database another handle has open: the restore
/// is refused with the database as it was, and goes through once that handle
/// is gone.
#[cfg(windows)]
#[test]
fn a_restore_waits_until_no_other_handle_has_it_open() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    remember(&mut a, "Sam plays the cello");
    let mut b = open(&f, "k").unwrap();
    a.set_frozen(true).unwrap();
    let refused = a.restore(&snap.name, 3);
    assert!(
        matches!(&refused, Err(Error::InUse(path)) if path == a.db_path()),
        "{refused:?}"
    );
    assert!(!f.dir.path().join(format!("{}.db.restoring", f.id)).exists());
    let taken = snapshot::list(f.dir.path(), f.id).unwrap().len();
    assert_eq!(
        taken, 1,
        "only the one restored from: the present is still in place"
    );

    // Both handles go on with the database as it was.
    b.refresh().unwrap();
    assert_eq!(memories(&b), 2);
    a.refresh().unwrap();
    assert!(a.is_frozen().unwrap(), "still frozen");
    assert_eq!(memories(&a), 2);

    drop(b);
    a.restore(&snap.name, 3).unwrap();
    assert_eq!(
        memories(&open(&f, "k").unwrap()),
        1,
        "the snapshot's memories"
    );
}

#[test]
fn a_restore_brings_back_the_transcript_and_keeps_the_present_first() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    let s = a.open_session().unwrap();
    a.record_turn(s, Speaker::User, "first").unwrap();
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    a.record_turn(s, Speaker::User, "second").unwrap();
    remember(&mut a, "Sam plays the cello");
    a.set_frozen(true).unwrap();
    let plan = a.restore_plan(&snap.name).unwrap();
    assert_eq!((plan.memories, plan.turns), (1, 1));
    // The memory written and the freeze, at least: every change since.
    assert!(plan.writes >= 2, "{}", plan.writes);
    let restored = a.restore(&snap.name, 0).unwrap();
    assert_eq!(restored.kept.reason, Reason::Restore);

    let c = open(&f, "k").unwrap();
    let db = raw(c.db_path(), "k");
    assert_eq!(count(&db, "SELECT count(*) FROM turns"), 1);
    assert_eq!(count(&db, "SELECT count(*) FROM memories"), 0);
    // The present, kept even with keep 0, holds what the restore took away.
    let kept = raw(&restored.kept.path, "k");
    assert_eq!(count(&kept, "SELECT count(*) FROM turns"), 2);
    assert_eq!(count(&kept, "SELECT count(*) FROM memories"), 1);
}

#[test]
fn a_restore_needs_the_freeze_and_a_copy_that_opens() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    assert!(matches!(a.restore(&snap.name, 3), Err(Error::NotFrozen)));

    // A copy under another key changes nothing.
    std::fs::write(&snap.path, b"not a database at all, not under this key").unwrap();
    a.set_frozen(true).unwrap();
    remember_frozen_check(&a);
    assert!(a.restore(&snap.name, 3).is_err());
    a.refresh().unwrap();
    assert_eq!(memories(&a), 1);
    assert_eq!(
        snapshot::list(f.dir.path(), f.id).unwrap().len(),
        1,
        "no snapshot of the present for a restore that never began"
    );
    assert!(!f.dir.path().join(format!("{}.db.restoring", f.id)).exists());
}

fn remember_frozen_check(a: &Companion) {
    assert!(a.is_frozen().unwrap());
}

#[test]
fn a_restored_copy_of_another_models_vectors_asks_for_a_rebuild() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    // As if another embedding model had made the snapshot's vectors.
    raw(&snap.path, "k")
        .execute(
            "UPDATE meta SET value = 'model-b' WHERE key = 'embedder_model'",
            [],
        )
        .unwrap();
    a.set_frozen(true).unwrap();
    a.restore(&snap.name, 3).unwrap();
    assert!(matches!(open(&f, "k"), Err(Error::EmbedderChanged { .. })));
}

#[test]
fn automatic_snapshots_keep_the_newest_and_never_prune_one_by_hand() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let hand = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    let tidy: Vec<_> = (0..4)
        .map(|_| a.snapshot(Reason::Tidy, 3).unwrap().unwrap())
        .collect();
    let names: Vec<_> = snapshot::list(f.dir.path(), f.id)
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names.len(), 4);
    assert!(names.contains(&hand.name));
    assert!(
        !names.contains(&tidy[0].name),
        "the oldest automatic one goes"
    );
    assert!(
        a.snapshot(Reason::Tidy, 0).unwrap().is_none(),
        "keep 0 takes none"
    );

    // A snapshot opens with the companion's key and holds its memories.
    let db = raw(&tidy[3].path, "k");
    assert_eq!(count(&db, "SELECT count(*) FROM memories"), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&snapshot::dir(f.dir.path(), f.id)), 0o700);
        assert_eq!(mode(&tidy[3].path), 0o600);
    }
    snapshot::remove(f.dir.path(), f.id, &hand.name).unwrap();
    assert_eq!(snapshot::list(f.dir.path(), f.id).unwrap().len(), 3);
}

#[test]
fn restoring_the_oldest_automatic_snapshot_keeps_it_until_the_swap() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let oldest = a.snapshot(Reason::Tidy, 3).unwrap().unwrap();
    remember(&mut a, "Sam plays the cello at the concert");
    a.snapshot(Reason::Tidy, 3).unwrap();
    a.snapshot(Reason::Tidy, 3).unwrap();
    a.set_frozen(true).unwrap();
    let restored = a.restore(&oldest.name, 3).unwrap();
    let c = open(&f, "k").unwrap();
    assert_eq!(memories(&c), 1, "the oldest one's memory");
    let names: Vec<_> = snapshot::list(f.dir.path(), f.id)
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names.len(), 3, "pruned to keep once the swap was done");
    assert!(names.contains(&restored.kept.name));
    assert!(!names.contains(&oldest.name));
}

#[test]
fn a_snapshot_says_the_time_its_name_says() {
    let f = fixture();
    let a = open(&f, "k").unwrap();
    // Three at the same millisecond: the clock is shared, so take them by hand.
    let key = "k";
    let taken: Vec<_> = (0..3)
        .map(|_| {
            snapshot::take(f.dir.path(), f.id, key, Reason::Manual, 42, 3)
                .unwrap()
                .unwrap()
        })
        .collect();
    drop(a);
    for t in &taken {
        assert_eq!(snapshot::find(f.dir.path(), f.id, &t.name).unwrap(), *t);
    }
    assert_eq!(taken[2].taken_at, 44);
}

#[test]
fn a_snapshot_from_a_newer_clanka_is_refused_with_nothing_changed() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let snap = a.snapshot(Reason::Manual, 3).unwrap().unwrap();
    raw(&snap.path, "k")
        .pragma_update(None, "user_version", 999)
        .unwrap();
    a.set_frozen(true).unwrap();
    assert!(matches!(
        a.restore(&snap.name, 3),
        Err(Error::SchemaTooNew { .. })
    ));
    a.refresh().unwrap();
    assert_eq!(memories(&a), 1);
    assert_eq!(snapshot::list(f.dir.path(), f.id).unwrap().len(), 1);
    assert!(!f.dir.path().join(format!("{}.db.restoring", f.id)).exists());
}

#[test]
fn an_exports_database_is_kept_by_when_it_was_written() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    remember(&mut a, "Laura is Sam's sister");
    let out = tempfile::tempdir().unwrap();
    let export = out.path().join("companion.db");
    Companion::export(f.dir.path(), a.soul(), "k", &export).unwrap();
    let written = std::fs::metadata(&export)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let kept = snapshot::adopt(f.dir.path(), f.id, "k", &export, 3)
        .unwrap()
        .unwrap();
    assert_eq!((kept.reason, kept.taken_at), (Reason::Export, written));
    assert!(!export.exists(), "moved, not copied");
    let left: Vec<_> = std::fs::read_dir(snapshot::dir(f.dir.path(), f.id))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, [kept.name.as_str()], "no .part or its -wal and -shm");
    assert_eq!(
        count(&raw(&kept.path, "k"), "SELECT count(*) FROM memories"),
        1
    );
    // Another key opens nothing, and the export stays where it was.
    Companion::export(f.dir.path(), a.soul(), "k", &export).unwrap();
    assert!(snapshot::adopt(f.dir.path(), f.id, "wrong", &export, 3).is_err());
    assert!(export.exists());
}

#[test]
fn a_delete_names_the_snapshots_that_still_hold_what_it_deletes() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let before = c.snapshot(Reason::Manual, 3).unwrap().unwrap();
    let first = remember(&mut c, "Laura is Sam's sister");
    let holds_first = c.snapshot(Reason::Manual, 3).unwrap().unwrap();
    let second = remember(&mut c, "Sam plays the cello");
    let holds_both = c.snapshot(Reason::Tidy, 3).unwrap().unwrap();

    let names = |ids: &[i64]| c.delete_plan(ids).unwrap().snapshots;
    assert_eq!(names(&[second]), std::slice::from_ref(&holds_both.name));
    assert_eq!(
        names(&[second, first]),
        [holds_both.name.clone(), holds_first.name.clone()],
        "newest first, from the first of them on"
    );
    assert!(!names(&[first]).contains(&before.name));
    assert_eq!(
        c.delete_memories(&[second]).unwrap().snapshots,
        [holds_both.name]
    );
}

/// A memory is written after the turns it cites, as a sleep writes it, and a
/// delete takes the turns only it cites: a snapshot taken in between holds
/// those turns.
#[test]
fn a_snapshot_between_the_turns_and_their_memory_is_named_by_a_delete() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let s = c.open_session().unwrap();
    let said = c
        .record_turn(s, Speaker::User, "My sister Laura moved to Porto")
        .unwrap();
    let between = c.snapshot(Reason::Tidy, 3).unwrap().unwrap();
    let mut draft = MemoryDraft::new(MemoryType::UserFact, Level::Normal, "Laura moved to Porto");
    draft.source_turns = vec![said];
    let laura = c.write(Actor::Writer, &draft).unwrap();

    let plan = c.delete_plan(&[laura]).unwrap();
    assert_eq!(plan.turns, [said]);
    assert_eq!(plan.snapshots, std::slice::from_ref(&between.name));
    assert_eq!(
        c.delete_memories(&[laura]).unwrap().snapshots,
        [between.name]
    );
}
