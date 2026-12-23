mod common;

use clanka_core::soul::Soul;
use clanka_core::{Companion, Error, PersonaStatus};
use common::{deps, fixture, open, raw, soul_text};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[test]
fn persona_change_is_detected_until_continued() {
    let f = fixture();
    assert_eq!(open(&f).unwrap().persona_status(), &PersonaStatus::New);
    assert_eq!(
        open(&f).unwrap().persona_status(),
        &PersonaStatus::Unchanged
    );

    let accepted = Soul::load(&f.soul).unwrap().hash;
    // Traits are settings, not the persona: no choice needed.
    std::fs::write(&f.soul, soul_text(f.id, 0.5, &["Honesty over comfort"])).unwrap();
    assert_eq!(
        open(&f).unwrap().persona_status(),
        &PersonaStatus::Unchanged
    );

    std::fs::write(&f.soul, soul_text(f.id, 0.5, &["Kindness over comfort"])).unwrap();
    let mut c = open(&f).unwrap();
    assert_eq!(
        c.persona_status(),
        &PersonaStatus::Changed {
            accepted_hash: accepted
        }
    );

    // Still blocked on the next open until someone chooses.
    assert!(matches!(
        open(&f).unwrap().persona_status(),
        PersonaStatus::Changed { .. }
    ));
    c.continue_with_persona().unwrap();
    assert_eq!(
        open(&f).unwrap().persona_status(),
        &PersonaStatus::Unchanged
    );
}

#[test]
fn a_database_on_the_whole_file_hash_moves_to_the_body_hash_only_for_the_same_file() {
    let f = fixture();
    let db = open(&f).unwrap().db_path().to_owned();
    let text = std::fs::read_to_string(&f.soul).unwrap();
    let whole: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let store_old_hash = || {
        raw(&db)
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'persona_hash'",
                [&whole],
            )
            .unwrap();
    };
    let stored = || -> String {
        raw(&db)
            .query_row(
                "SELECT value FROM meta WHERE key = 'persona_hash'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };

    store_old_hash();
    assert_eq!(
        open(&f).unwrap().persona_status(),
        &PersonaStatus::Unchanged
    );
    assert_eq!(stored(), Soul::load(&f.soul).unwrap().hash);
    assert_ne!(stored(), whole);

    // Any edit since, even to a trait, can't be told apart from a persona edit.
    store_old_hash();
    std::fs::write(&f.soul, soul_text(f.id, 0.5, &["Honesty over comfort"])).unwrap();
    assert_eq!(
        open(&f).unwrap().persona_status(),
        &PersonaStatus::Changed {
            accepted_hash: whole.clone()
        }
    );
    assert_eq!(stored(), whole);
}

/// The file holds the transcript in the clear.
#[cfg(unix)]
#[test]
fn a_new_database_is_its_owners_alone() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let c = open(&f).unwrap();
    let path = c.db_path().display().to_string();
    for file in [path.clone(), format!("{path}-wal"), format!("{path}-shm")] {
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }
}

/// An encrypted database of an earlier version reads as noise, and must stay
/// as it is for that version.
#[test]
fn a_file_that_is_no_plain_database_is_refused_untouched() {
    let f = fixture();
    let path = f.dir.path().join(format!("{}.db", f.id));
    let noise: Vec<u8> = (0..8192u32).map(|i| (i * 167 % 251) as u8).collect();
    std::fs::write(&path, &noise).unwrap();
    assert!(matches!(open(&f), Err(Error::NotADatabase(_))));
    assert_eq!(std::fs::read(&path).unwrap(), noise);
}

/// The write-ahead log a killed process leaves holds writes too, and SQLite
/// would copy it into the file it had just refused.
#[test]
fn a_refused_files_write_ahead_log_is_left_alone() {
    let f = fixture();
    let c = open(&f).unwrap();
    let db = raw(c.db_path());
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    db.execute("INSERT INTO meta (key, value) VALUES ('a', '1')", [])
        .unwrap();
    let other = fixture();
    let files = ["db", "db-wal"].map(|e| other.dir.path().join(format!("{}.{e}", other.id)));
    let mut data = std::fs::read(c.db_path()).unwrap();
    data[..16].fill(0xa7);
    let log = std::fs::read(c.db_path().with_extension("db-wal")).unwrap();
    assert!(!log.is_empty());
    std::fs::write(&files[0], &data).unwrap();
    std::fs::write(&files[1], &log).unwrap();

    assert!(matches!(open(&other), Err(Error::NotADatabase(_))));
    assert!(std::fs::read(&files[0]).unwrap() == data);
    assert!(std::fs::read(&files[1]).is_ok_and(|now| now == log));
}

#[test]
fn freeze_from_one_handle_is_seen_by_another() {
    let f = fixture();
    let a = open(&f).unwrap();
    let b = open(&f).unwrap();
    assert!(!b.is_frozen().unwrap());
    a.set_frozen(true).unwrap();
    assert!(b.is_frozen().unwrap());
    b.set_frozen(false).unwrap();
    assert!(!a.is_frozen().unwrap());
}

#[test]
fn concurrent_first_opens_migrate_once() {
    let f = fixture();
    let (dir, soul) = (f.dir.path().to_owned(), f.soul.clone());
    let threads = 8;
    let start = std::sync::Arc::new(std::sync::Barrier::new(threads));
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let (dir, soul, start) = (dir.clone(), soul.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                Companion::open(&dir, &soul, deps("model-a")).map(|_| ())
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap().unwrap();
    }
}

#[test]
fn changing_the_embedder_requires_a_re_embed() {
    let f = fixture();
    open(&f).unwrap();
    let err = Companion::open(f.dir.path(), &f.soul, deps("model-b"))
        .err()
        .unwrap();
    assert!(
        matches!(err, Error::EmbedderChanged { ref stored, ref current }
        if stored == "model-a" && current == "model-b")
    );
}

#[test]
fn storage_rules_hold_for_any_process() {
    let f = fixture();
    let path = open(&f).unwrap().db_path().to_owned();
    let db = raw(&path);
    db.execute_batch(
        "INSERT INTO sessions (id, started_at) VALUES (1, 0);
         INSERT INTO turns (id, session_id, role, content, created_at)
           VALUES (1, 1, 'user', 'My sister Laura moved to Lisbon', 0);
         INSERT INTO memories (id, type, level, facts, interpretation, persona_hash, created_at, updated_at)
           VALUES (1, 'user_fact', 'normal', '{\"sister\":\"Laura\"}', 'Sam misses Laura more than Sam says', 'h', 0, 0),
                  (2, 'episode', 'seared', '{}', 'The night Sam told me about Sam''s dad', 'h', 0, 0);
         INSERT INTO memory_vectors (memory_id, embedding) VALUES (1, X'0000803F');",
    )
    .unwrap();

    let refused = |sql: &str, reason: &str| {
        let err = db.execute_batch(sql).unwrap_err().to_string();
        assert!(err.contains(reason), "{sql}: {err}");
    };
    refused(
        "UPDATE memories SET facts = '{\"sister\":\"Lara\"}' WHERE id = 1",
        "facts are immutable",
    );
    refused(
        "UPDATE memories SET interpretation = 'blurred' WHERE id = 2",
        "seared memories never change",
    );
    refused(
        "UPDATE memories SET level = 'faint' WHERE id = 2",
        "seared memories never change",
    );
    refused(
        "UPDATE turns SET content = 'edited' WHERE id = 1",
        "turns are immutable",
    );

    // Interpretations of non-seared memories can drift, and search follows them.
    db.execute(
        "UPDATE memories SET interpretation = 'Sam keeps going quiet about Laura' WHERE id = 1",
        [],
    )
    .unwrap();
    let hit = |q: &str| -> Vec<i64> {
        let mut s = db
            .prepare("SELECT rowid FROM memories_fts WHERE memories_fts MATCH ?1")
            .unwrap();
        s.query_map([q], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(hit("quiet"), vec![1]);
    assert!(hit("misses").is_empty());
}

#[test]
fn soul_errors_refuse_to_load() {
    let id = Uuid::now_v7();
    let too_many = ["a", "b", "c", "d", "e", "f"];
    for (text, reason) in [
        (soul_text(id, 0.9, &["a"]), "tired_at"),
        (soul_text(id, 0.7, &too_many), "6 core values"),
        (
            soul_text(
                Uuid::parse_str("67e55044-10b1-426f-9247-bb680e5fe0c8").unwrap(),
                0.7,
                &["a"],
            ),
            "UUIDv7",
        ),
        (
            soul_text(id, 0.7, &["a"]).replace("drift = 0.4", "drift = 1.5"),
            "drift",
        ),
        (
            soul_text(id, 0.7, &["a"]).replace("name = \"Nova\"", "name = \"Nova\"\nmood = 1"),
            "mood",
        ),
        ("# no frontmatter".to_owned(), "frontmatter"),
    ] {
        let err = Soul::parse(&text).unwrap_err().to_string();
        assert!(err.contains(reason), "expected {reason:?} in {err:?}");
    }

    // Saved with Windows line endings, it is the same soul and the same persona.
    let unix = soul_text(id, 0.7, &["Honesty over comfort"]);
    let windows = Soul::parse(&unix.replace('\n', "\r\n")).unwrap();
    assert_eq!(windows.hash, Soul::parse(&unix).unwrap().hash);
    assert_eq!(windows.core_values, ["Honesty over comfort"]);

    let soul = Soul::parse(&soul_text(
        id,
        0.7,
        &["Honesty over comfort", "Never cruel"],
    ))
    .unwrap();
    assert_eq!(soul.core_values, ["Honesty over comfort", "Never cruel"]);
}

#[test]
fn comments_are_notes_to_the_writer_and_never_part_of_the_persona() {
    let id = Uuid::now_v7();
    let plain = soul_text(id, 0.7, &["Honesty over comfort"]);
    let body_of = |text: &str| text.split_once("\n+++\n").unwrap().1.to_owned();
    // The same persona, with guidance where a soul writer would leave it: on
    // its own line, indented, inline, and at the very end without a newline.
    let commented = plain
        .replace(
            "# Nova\n\n",
            "# Nova\n\n<!-- second person: \"You are …\" -->\n  <!-- indented -->  \n",
        )
        .replace(
            "- Honesty over comfort\n",
            "- Honesty over comfort <!-- a value, not a style -->\n",
        )
        .replace("## Voice\n", "<!-- multi\nline --> ## Voice\n")
        + "<!-- end -->";
    assert!(commented.contains("<!--"), "{commented}");

    let (a, b) = (
        Soul::parse(&plain).unwrap(),
        Soul::parse(&commented).unwrap(),
    );
    assert_eq!(b.core_values, ["Honesty over comfort"]);
    assert_eq!(
        b.body,
        body_of(&plain),
        "every comment is gone, with the space around it and a line it had to itself"
    );
    assert_eq!(
        a.hash, b.hash,
        "guidance in the file is not a persona change"
    );
    assert_eq!(
        a.body,
        body_of(&plain),
        "a body without comments is untouched"
    );
    assert_eq!(
        Soul::parse(&plain.replace("Nova\n", "Nova <!-- a --> <!-- b -->\n"))
            .unwrap()
            .body,
        body_of(&plain),
        "two comments on one line"
    );
    assert_eq!(
        Soul::parse(&plain.replace("just style", "just <!-- in --> style"))
            .unwrap()
            .body,
        body_of(&plain),
        "a comment inside a sentence leaves the words one space apart"
    );

    let err = Soul::parse(&plain.replace("## Voice", "<!-- oops\n## Voice"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("never closed"), "{err}");
}

#[test]
fn the_cast_is_the_souls_own_people_and_the_persona_says_to_talk() {
    let plain = soul_text(Uuid::now_v7(), 0.7, &["Honesty over comfort"]);
    // Every capitalised word that is not a name: the companion itself, line
    // and sentence starts, list items, quotes, "I'm", a possessive of a name.
    let teo = plain.replace("name = \"Nova\"", "name = \"Teo\"").replace(
        "# Nova\n",
        "# Teo\n\nYou are Teo, twenty-nine, and you run a bike shop with your friend Jonas in a \
         northern city. You live above it with Ojo, a one-eyed cat. Most evenings you talk with \
         the user, never as an AI.\n\n## How you talk\n- One to three sentences. I'm not fussy: \
         \"Play whatever. But if that's instant coffee we need to talk.\"\n- Jonas's jokes, and \
         what Ojo knocked over today, are yours to bring up.\n",
    );
    let soul = Soul::parse(&teo).unwrap();
    assert_eq!(soul.cast, ["Jonas", "Ojo"]);
    assert!(Soul::parse(&plain).unwrap().cast.is_empty());

    let persona = soul.persona();
    assert!(
        persona.starts_with(soul.body.trim()) && persona.ends_with(clanka_core::soul::TALK_HINT),
        "{persona}"
    );
    assert!(
        !soul.body.contains("interviewing"),
        "the hint is added at chat time, not part of the persona's identity"
    );
}

/// An export is the whole companion in one file under the same key: moved to
/// another directory it opens and recalls as the original does.
#[test]
fn an_export_opens_elsewhere_with_the_same_key() {
    use clanka_core::model::{Actor, Level, MemoryType};
    use clanka_core::{MemoryDraft, Ranking};
    let f = fixture();
    let mut c = open(&f).unwrap();
    let laura = c
        .write(
            Actor::Cli,
            &MemoryDraft::new(MemoryType::Episode, Level::Normal, "Laura came by"),
        )
        .unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join(format!("{}.db", f.id));
    let export = || Companion::export(f.dir.path(), c.soul(), &copy);
    export().unwrap();
    assert!(export().is_err(), "an export never overwrites");
    // Written after the export: not in it.
    c.write(
        Actor::Cli,
        &MemoryDraft::new(MemoryType::Episode, Level::Normal, "the concert"),
    )
    .unwrap();

    let moved = Companion::open(elsewhere.path(), &f.soul, deps("model-a")).unwrap();
    let found: Vec<i64> = moved
        .search("Laura", &Ranking::default())
        .unwrap()
        .iter()
        .map(|r| r.memory.id)
        .collect();
    assert_eq!(found, [laura]);
    assert_eq!(moved.active_memories().unwrap().len(), 1);

    // A copy needs no embedding model, so the configured one having changed
    // since the vectors were built doesn't stop it.
    drop(c);
    assert!(matches!(
        Companion::open(f.dir.path(), &f.soul, deps("model-b")),
        Err(Error::EmbedderChanged { .. })
    ));
    let again = elsewhere.path().join("again.db");
    Companion::export(f.dir.path(), moved.soul(), &again).unwrap();
    assert!(again.exists());
}

/// SQLite keeps writing to a database file that was deleted, where nothing
/// reads it again, so a handle that stays open checks before each piece of
/// work that its file is still the one it opened.
// Unix only: Windows refuses to delete an open database (the test below).
#[cfg(unix)]
#[test]
fn an_open_handle_refuses_to_go_on_once_its_database_is_gone() {
    let f = fixture();
    let mut c = open(&f).unwrap();
    c.refresh().unwrap();
    let db = c.db_path().to_owned();

    for file in [
        db.clone(),
        db.with_extension("db-wal"),
        db.with_extension("db-shm"),
    ] {
        let _ = std::fs::remove_file(file);
    }
    assert!(matches!(c.refresh(), Err(Error::DatabaseGone(path)) if path == db));

    // Another open makes an empty database in its place, and says it is new.
    // The first handle is still on the deleted file, not on this one.
    assert_eq!(open(&f).unwrap().persona_status(), &PersonaStatus::New);
    assert!(matches!(c.refresh(), Err(Error::DatabaseGone(_))));
}

/// Why a handle on Windows needs no file identity to notice a swap: while it
/// has the database open, the file can be neither deleted nor replaced.
#[cfg(windows)]
#[test]
fn an_open_database_can_be_neither_deleted_nor_replaced() {
    let f = fixture();
    let mut c = open(&f).unwrap();
    c.refresh().unwrap();
    let db = c.db_path().to_owned();

    let copy = db.with_extension("copy");
    std::fs::copy(&db, &copy).unwrap();
    assert!(std::fs::rename(&copy, &db).is_err(), "replaced");
    for file in [
        db.clone(),
        db.with_extension("db-wal"),
        db.with_extension("db-shm"),
    ] {
        assert!(
            std::fs::remove_file(&file).is_err(),
            "{} deleted",
            file.display()
        );
    }
    c.refresh().unwrap();
}
