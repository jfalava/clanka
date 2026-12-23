mod common;

use clanka_core::model::Section;
use clanka_core::model::{Actor, Level, MemoryType, SessionEnd, Speaker, Status, Urgency};
use clanka_core::{Companion, Deleted, Deletion, Error, MemoryDraft, Mood};
use common::{count, fixture, open, raw};
use rusqlite::Connection;
use serde_json::json;

fn draft(kind: MemoryType, text: &str) -> MemoryDraft {
    MemoryDraft::new(kind, Level::Normal, text)
}

fn fact(key: &str, value: &str, text: &str, turn: i64) -> MemoryDraft {
    let mut d = draft(MemoryType::UserFact, text);
    d.facts.insert(key.into(), json!(value));
    d.source_turns = vec![turn];
    d
}

fn with_turn(c: &mut Companion, text: &str) -> i64 {
    let session = c.open_session().unwrap();
    c.record_turn(session, Speaker::User, text).unwrap()
}

/// Rows in every table a memory write touches.
fn footprint(db: &Connection) -> Vec<i64> {
    [
        "SELECT count(*) FROM sessions",
        "SELECT count(*) FROM turns",
        "SELECT count(*) FROM memories",
        "SELECT count(*) FROM memory_versions",
        "SELECT count(*) FROM memory_sources",
        "SELECT count(*) FROM memory_vectors",
        "SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'laura'",
        "SELECT count(*) FROM write_log WHERE action NOT IN ('freeze', 'unfreeze')",
    ]
    .iter()
    .map(|sql| count(db, sql))
    .collect()
}

#[test]
fn supersede_keeps_the_past_word_for_word() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let t1 = with_turn(&mut c, "I live in Madrid");
    let t2 = with_turn(&mut c, "I moved to Lisbon");
    let old = c
        .write(
            Actor::Writer,
            &fact("city", "Madrid", "Sam loves Madrid", t1),
        )
        .unwrap();
    let new = c
        .supersede(
            Actor::Writer,
            old,
            &fact("city", "Lisbon", "Sam left for Lisbon, maybe for Laura", t2),
        )
        .unwrap();

    let o = c.memory(old).unwrap();
    assert_eq!((o.status, o.superseded_by), (Status::Superseded, Some(new)));
    assert_eq!(o.interpretation, "Sam loves Madrid");
    assert_eq!(o.facts["city"], "Madrid");
    assert_eq!(o.source_turns, [t1]);
    let n = c.memory(new).unwrap();
    assert_eq!(
        (n.status, n.facts["city"].as_str()),
        (Status::Active, Some("Lisbon"))
    );
    assert_eq!(n.source_turns, [t2]);

    // The past can't be superseded twice, and a type can't change through it.
    let again = c.supersede(Actor::Writer, old, &fact("city", "Porto", "Porto now", t2));
    assert!(matches!(again, Err(Error::Invalid(_))), "{again:?}");
    let retyped = c.supersede(
        Actor::Writer,
        new,
        &draft(MemoryType::Episode, "Lisbon trip"),
    );
    assert!(matches!(retyped, Err(Error::Invalid(_))), "{retyped:?}");

    // A seared memory never becomes the past, awake or asleep, whatever the new level.
    let mut night = draft(MemoryType::Episode, "The night Sam told me about Sam's dad");
    night.level = Level::Seared;
    let seared = c.write(Actor::Writer, &night).unwrap();
    for (actor, level) in [(Actor::Writer, Level::Faint), (Actor::Sleep, Level::Seared)] {
        let mut later = draft(MemoryType::Episode, "We finally talked it through");
        later.level = level;
        let r = c.supersede(actor, seared, &later);
        assert!(matches!(r, Err(Error::Seared(id)) if id == seared), "{r:?}");
    }
    let s = c.memory(seared).unwrap();
    assert_eq!((s.status, s.level), (Status::Active, Level::Seared));
    assert_eq!(s.interpretation, "The night Sam told me about Sam's dad");
}

#[test]
fn freeze_from_another_handle_blocks_every_write_and_leaves_no_trace() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let turn = with_turn(&mut c, "My sister Laura called");
    let id = c
        .write(
            Actor::Writer,
            &fact("sister", "Laura", "Laura matters to Sam", turn),
        )
        .unwrap();
    let session = c.open_session().unwrap();
    let db = raw(c.db_path(), "k");
    let before = footprint(&db);

    open(&f, "k").unwrap().set_frozen(true).unwrap();
    let frozen = |r: clanka_core::Result<()>| assert!(matches!(r, Err(Error::Frozen)), "{r:?}");
    frozen(c.open_session().map(drop));
    frozen(c.record_turn(session, Speaker::User, "hello?").map(drop));
    frozen(
        c.write(
            Actor::Writer,
            &draft(MemoryType::Episode, "A concert night"),
        )
        .map(drop),
    );
    frozen(
        c.supersede(Actor::Writer, id, &fact("sister", "Lara", "Lara", turn))
            .map(drop),
    );
    frozen(c.set_level(Actor::Cli, id, Level::Vivid));
    let mood = Mood {
        valence: 0.2,
        energy: 0.1,
        warmth: 0.5,
        cause: "Laura called".into(),
    };
    frozen(c.set_mood(Actor::Writer, &mood));
    frozen(c.write_turn_note(Actor::Writer, turn, "Ask about Laura"));
    frozen(c.write_section(Actor::Writer, Section::AboutUser, "Has a sister, Laura"));
    assert_eq!(footprint(&db), before);
    let state = "SELECT (SELECT count(*) FROM mood_states) + (SELECT count(*) FROM turn_notes)
                        + (SELECT count(*) FROM soul_section_versions)";
    assert_eq!(count(&db, state), 0);

    // The doctor can still close the session while frozen.
    c.end_session(session, SessionEnd::Doctor).unwrap();
    c.set_frozen(false).unwrap();
    c.write(
        Actor::Writer,
        &draft(MemoryType::Episode, "A concert night"),
    )
    .unwrap();
}

#[test]
fn a_failed_write_leaves_nothing_behind() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let turn = with_turn(&mut c, "Laura is visiting");
    let db = raw(c.db_path(), "k");
    let before = footprint(&db);
    // The log entry is the last step of a write; failing it must undo the rest.
    db.execute_batch(
        "CREATE TRIGGER fail_log BEFORE INSERT ON write_log BEGIN SELECT RAISE(ABORT, 'boom'); END;",
    )
    .unwrap();

    let err = c
        .write(
            Actor::Writer,
            &fact("sister", "Laura", "Laura is coming", turn),
        )
        .unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
    assert_eq!(footprint(&db), before);
}

#[test]
fn only_the_cli_can_lower_a_level_and_nobody_touches_seared() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let id = c
        .write(
            Actor::Writer,
            &draft(MemoryType::Episode, "We argued about the concert"),
        )
        .unwrap();

    let down = c.set_level(Actor::Writer, id, Level::Faint);
    assert!(
        matches!(
            down,
            Err(Error::LevelDown {
                current: Level::Normal,
                requested: Level::Faint
            })
        ),
        "{down:?}"
    );
    c.set_level(Actor::Writer, id, Level::Vivid).unwrap();
    c.set_level(Actor::Cli, id, Level::Faint).unwrap();
    assert_eq!(c.memory(id).unwrap().level, Level::Faint);
    let db = raw(c.db_path(), "k");
    let levels: Vec<String> = db
        .prepare(
            "SELECT level || ':' || reason FROM memory_versions WHERE memory_id = ?1 ORDER BY id",
        )
        .unwrap()
        .query_map([id], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(levels, ["normal:written", "vivid:escalated", "faint:cli"]);

    c.set_level(Actor::Writer, id, Level::Seared).unwrap();
    for actor in [Actor::Writer, Actor::Cli] {
        let r = c.set_level(actor, id, Level::Vivid);
        assert!(matches!(r, Err(Error::Seared(m)) if m == id), "{r:?}");
    }
}

#[test]
fn near_duplicates_are_refused_but_similar_memories_are_not() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let first = c
        .write(
            Actor::Writer,
            &draft(MemoryType::UserFact, "Sam misses Laura"),
        )
        .unwrap();

    let copy = c.write(
        Actor::Writer,
        &draft(MemoryType::UserFact, "Laura is always on Sam's mind"),
    );
    assert!(
        matches!(copy, Err(Error::Duplicate { existing, similarity }) if existing == first && similarity > 0.99),
        "{copy:?}"
    );
    // Same words under another type, or a related memory, are fine.
    c.write(
        Actor::Writer,
        &draft(MemoryType::Episode, "Sam misses Laura"),
    )
    .unwrap();
    c.write(
        Actor::Writer,
        &draft(MemoryType::UserFact, "Laura took Sam to a concert"),
    )
    .unwrap();
    // Superseding with near-identical text is the intended path.
    let new = c
        .supersede(
            Actor::Writer,
            first,
            &draft(MemoryType::UserFact, "Sam misses Laura a lot"),
        )
        .unwrap();
    // The superseded memory no longer blocks anything; the new one does.
    let again = c.write(Actor::Writer, &draft(MemoryType::UserFact, "Laura, again"));
    assert!(
        matches!(again, Err(Error::Duplicate { existing, .. }) if existing == new),
        "{again:?}"
    );
}

#[test]
fn writes_must_be_well_formed_and_cite_real_turns() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let turn = with_turn(&mut c, "I'm 34");

    let mut uncited = fact("age", "34", "Sam's 34", turn);
    uncited.source_turns.clear();
    let mut missing = fact("age", "34", "Sam's 34", turn);
    missing.source_turns = vec![turn, 999];
    let mut thread = draft(MemoryType::OpenThread, "Sam never answered about Sam's dad");
    let opinion = draft(MemoryType::Opinion, "Concerts are overrated");

    for bad in [&uncited, &missing, &thread, &opinion] {
        let r = c.write(Actor::Writer, bad);
        assert!(matches!(r, Err(Error::Invalid(_))), "{bad:?}: {r:?}");
    }
    thread.urgency = Some(Urgency::Hot);
    let id = c.write(Actor::Writer, &thread).unwrap();
    assert_eq!(c.memory(id).unwrap().urgency, Some(Urgency::Hot));
    assert_eq!(
        count(&raw(c.db_path(), "k"), "SELECT count(*) FROM memories"),
        1
    );
}

#[test]
fn sessions_are_shared_until_they_end() {
    let f = fixture();
    let mut a = open(&f, "k").unwrap();
    let mut b = open(&f, "k").unwrap();
    let s = a.open_session().unwrap();
    assert_eq!(b.open_session().unwrap(), s);

    b.end_session(s, SessionEnd::Sleep).unwrap();
    let r = a.record_turn(s, Speaker::Companion, "Goodnight");
    assert!(
        matches!(r, Err(Error::SessionClosed(id)) if id == s),
        "{r:?}"
    );
    assert!(matches!(
        a.end_session(s, SessionEnd::Sleep),
        Err(Error::SessionClosed(_))
    ));
    assert_ne!(a.open_session().unwrap(), s);
}

#[test]
fn delete_removes_everything_but_shared_turns_and_restores_the_past() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let t_madrid = with_turn(&mut c, "I live in Madrid");
    let t_shared = with_turn(&mut c, "Laura and my dad came to the concert");
    let t_own = with_turn(&mut c, "I moved to Lisbon for Laura");
    let t_free = with_turn(&mut c, "Anyway");

    let madrid = c
        .write(
            Actor::Writer,
            &fact("city", "Madrid", "Sam loves Madrid", t_madrid),
        )
        .unwrap();
    let mut lisbon = fact("city", "Lisbon", "Sam moved for Laura", t_own);
    lisbon.source_turns.push(t_shared);
    lisbon.level = Level::Seared;
    let lisbon = c.supersede(Actor::Writer, madrid, &lisbon).unwrap();
    let dad = c
        .write(
            Actor::Writer,
            &fact("dad", "came", "Sam's dad came to the concert", t_shared),
        )
        .unwrap();

    // Deleting is yours alone: it works on seared memories and during a freeze.
    c.set_frozen(true).unwrap();
    let deleted = c.delete_memory(lisbon).unwrap();
    assert_eq!(
        deleted,
        Deleted {
            turns: vec![t_own],
            restored: Some(madrid)
        }
    );
    assert!(matches!(c.memory(lisbon), Err(Error::NotFound(_))));
    assert!(matches!(c.delete_memory(lisbon), Err(Error::NotFound(_))));

    let m = c.memory(madrid).unwrap();
    assert_eq!((m.status, m.superseded_by), (Status::Active, None));
    assert_eq!(c.memory(dad).unwrap().source_turns, [t_shared]);

    let db = raw(c.db_path(), "k");
    let turns: Vec<i64> = db
        .prepare("SELECT id FROM turns ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(turns, [t_madrid, t_shared, t_free]);
    let gone = |sql: &str| {
        assert_eq!(
            count(&db, &sql.replace("?", &lisbon.to_string())),
            0,
            "{sql}"
        )
    };
    gone("SELECT count(*) FROM memory_versions WHERE memory_id = ?");
    gone("SELECT count(*) FROM memory_sources WHERE memory_id = ?");
    gone("SELECT count(*) FROM memory_vectors WHERE memory_id = ?");
    gone("SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'laura OR lisbon'");
    gone("SELECT count(*) FROM write_log WHERE payload LIKE '%Laura%' OR payload LIKE '%Lisbon%'");
    let nearest: i64 = count(
        &db,
        "SELECT memory_id FROM memory_vectors WHERE embedding MATCH '[1, 0, 0, 0.1]' AND k = 1",
    );
    assert_ne!(nearest, lisbon);
}

/// The plan a front end shows before a delete is the delete's own report:
/// together, memories take the turns only they cite, and what one of them
/// brought back on its way out is not back once it is deleted too.
#[test]
fn a_delete_plan_is_what_the_delete_then_removes() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let t_madrid = with_turn(&mut c, "I live in Madrid");
    let t_lisbon = with_turn(&mut c, "I moved to Lisbon");
    let t_porto = with_turn(&mut c, "Porto now");
    let t_pair = with_turn(&mut c, "Laura helped me move");
    let t_kept = with_turn(&mut c, "My dad stayed behind");

    let old = c
        .write(
            Actor::Writer,
            &fact("city", "Madrid", "Sam lives in Madrid", t_madrid),
        )
        .unwrap();
    let mid = c
        .supersede(
            Actor::Writer,
            old,
            &fact("city", "Lisbon", "Sam lives in Lisbon", t_lisbon),
        )
        .unwrap();
    let mut porto = fact("city", "Porto", "Sam lives in Porto", t_porto);
    porto.source_turns.extend([t_pair, t_kept]);
    let new = c.supersede(Actor::Writer, mid, &porto).unwrap();
    let mut helped = draft(MemoryType::Episode, "Laura helped with the move");
    helped.source_turns = vec![t_pair];
    let helped = c.write(Actor::Writer, &helped).unwrap();
    let mut stayed = draft(MemoryType::Relationship, "Sam's dad stayed behind");
    stayed.source_turns = vec![t_kept];
    let stayed = c.write(Actor::Writer, &stayed).unwrap();

    // Alone, the newest takes only its own turn and brings back the one before it.
    assert_eq!(
        c.delete_plan(&[new]).unwrap(),
        Deletion {
            turns: vec![t_porto],
            restored: vec![mid],
            snapshots: vec![]
        }
    );
    assert!(matches!(
        c.delete_plan(&[new, 4040]),
        Err(Error::NotFound(4040))
    ));

    let set = [mid, helped, new];
    let before = (c.memories().unwrap(), c.write_log_head().unwrap());
    let plan = c.delete_plan(&set).unwrap();
    assert_eq!(
        before,
        (c.memories().unwrap(), c.write_log_head().unwrap()),
        "a plan writes nothing"
    );
    assert_eq!(
        plan,
        Deletion {
            turns: vec![t_lisbon, t_porto, t_pair],
            restored: vec![old],
            snapshots: vec![]
        }
    );
    assert_eq!(c.delete_memories(&set).unwrap(), plan);

    let left: Vec<_> = c
        .memories()
        .unwrap()
        .into_iter()
        .map(|m| (m.id, m.status, m.superseded_by))
        .collect();
    assert_eq!(
        left,
        [(old, Status::Active, None), (stayed, Status::Active, None)]
    );
    let db = raw(c.db_path(), "k");
    let turns: Vec<i64> = db
        .prepare("SELECT id FROM turns ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(turns, [t_madrid, t_kept]);
}

/// The nearest few of all vectors can all be memories the check must ignore
/// (old versions, another type); the copy behind them is still found.
#[test]
fn a_copy_is_refused_however_many_other_vectors_sit_as_near() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let fact = c
        .write(
            Actor::Writer,
            &draft(MemoryType::UserFact, "Laura lives in Lisbon"),
        )
        .unwrap();
    let kind = MemoryType::Preference;
    let mut other = c
        .write(Actor::Writer, &draft(kind, "Laura likes fado"))
        .unwrap();
    for i in 0..40 {
        let text = format!("Laura likes fado, take {i}");
        other = c
            .supersede(Actor::Writer, other, &draft(kind, &text))
            .unwrap();
    }
    assert!(matches!(
        c.write(Actor::Writer, &draft(MemoryType::UserFact, "Laura again")),
        Err(Error::Duplicate { existing, .. }) if existing == fact
    ));
}

/// Looking through the whole memory: every memory with its own turns, the
/// past included, then one memory's history and what was said for it.
#[test]
fn the_whole_memory_reads_back_with_its_past_and_what_was_said() {
    let f = fixture();
    let mut c = open(&f, "k").unwrap();
    let session = c.open_session().unwrap();
    let asked = c
        .record_turn(
            session,
            Speaker::User,
            "I live in Madrid ||she's in Lisbon||",
        )
        .unwrap();
    let answered = c
        .record_turn(session, Speaker::Companion, "Madrid suits you")
        .unwrap();
    let moved = with_turn(&mut c, "I moved to Lisbon");

    let mut madrid = fact("city", "Madrid", "Sam loves Madrid", asked);
    madrid.source_turns = vec![asked, answered];
    let old = c.write(Actor::Writer, &madrid).unwrap();
    // One that cites nothing sits between two that do.
    let plain = c
        .write(
            Actor::Writer,
            &draft(MemoryType::Episode, "Dad calls on Sundays"),
        )
        .unwrap();
    let new = c
        .supersede(
            Actor::Writer,
            old,
            &fact(
                "city",
                "Lisbon",
                "Sam left for Lisbon, maybe for Laura",
                moved,
            ),
        )
        .unwrap();
    c.set_level(Actor::Writer, new, Level::Vivid).unwrap();

    let all = c.memories().unwrap();
    assert_eq!(
        all.iter().map(|m| m.id).collect::<Vec<_>>(),
        [old, plain, new]
    );
    for m in &all {
        assert_eq!(*m, c.memory(m.id).unwrap(), "memory {}", m.id);
    }
    assert_eq!(all[0].source_turns, [asked, answered]);
    assert!(all[1].source_turns.is_empty());
    assert_eq!(all[2].source_turns, [moved]);

    let history = c.memory_versions(new).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|v| (v.reason.as_str(), v.level))
            .collect::<Vec<_>>(),
        [("written", Level::Normal), ("escalated", Level::Vivid)]
    );
    assert!(history.iter().all(|v| v.drift_magnitude.is_none()));
    assert!(c.memory_versions(plain + 100).unwrap().is_empty());

    // What was said, whole: out of earshot too.
    let said = c.source_turns(old).unwrap();
    assert_eq!(
        said.iter()
            .map(|t| (t.id, t.speaker, t.content.as_str(), t.session))
            .collect::<Vec<_>>(),
        [
            (
                asked,
                Speaker::User,
                "I live in Madrid ||she's in Lisbon||",
                session
            ),
            (answered, Speaker::Companion, "Madrid suits you", session),
        ]
    );
    assert!(c.source_turns(plain).unwrap().is_empty());
}
