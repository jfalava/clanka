mod common;

use clanka_core::deps::{LlmRequest, LlmResponse};
use clanka_core::model::{Actor, Level, MemoryType, Section, SessionEnd, Speaker};
use clanka_core::ooc::{Change, Leaving};
use clanka_core::{Error, MemoryDraft, Mood, Ranking};
use common::{clock, fixture, open_full, raw};
use serde_json::json;
use std::sync::atomic::Ordering;

const HOUR: i64 = 3_600_000;

fn quiet(_: &LlmRequest) -> LlmResponse {
    LlmResponse::default()
}

fn episode(text: &str) -> MemoryDraft {
    MemoryDraft::new(MemoryType::Episode, Level::Normal, text)
}

#[test]
fn leaving_unfreezes_unless_the_doctor_froze_too_and_unfreezing_ends_it() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "hello").unwrap();

    let ooc = c.enter_ooc("chat-a").unwrap();
    assert!(c.is_frozen().unwrap());
    assert_eq!(c.enter_ooc("chat-a").unwrap().id, ooc.id);
    assert!(c.enter_ooc("chat-b").is_err());
    // The companion's own writes stop like under the doctor's freeze.
    assert!(matches!(
        c.write(Actor::Writer, &episode("a walk")),
        Err(Error::Frozen)
    ));

    // The doctor freezes on top: leaving keeps that freeze.
    c.set_frozen(true).unwrap();
    assert!(c.leave_ooc(Leaving::Resume).unwrap());
    assert!(c.is_frozen().unwrap());
    assert!(c.out_of_character().unwrap().is_none());
    assert!(c.ooc_spent("chat-a").unwrap());
    assert!(
        c.enter_ooc("chat-a").is_err(),
        "a spent chat never goes back"
    );
    c.set_frozen(false).unwrap();

    // Unfreezing from outside ends a stretch.
    c.enter_ooc("chat-b").unwrap();
    c.set_frozen(false).unwrap();
    assert!(c.out_of_character().unwrap().is_none());
    assert!(c.ooc_spent("chat-b").unwrap());
    assert!(!c.is_frozen().unwrap());
}

#[test]
fn only_out_of_character_writes_as_ooc() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    assert!(matches!(
        c.write(Actor::Ooc, &episode("a walk")),
        Err(Error::NotOutOfCharacter)
    ));
    let change = Change::Section {
        section: "about_user".into(),
        content: "Likes walks".into(),
    };
    assert!(matches!(
        c.propose(change.clone(), "they said so"),
        Err(Error::NotOutOfCharacter)
    ));
    // Frozen by the doctor alone is not out of character.
    c.set_frozen(true).unwrap();
    assert!(matches!(
        c.write(Actor::Ooc, &episode("a walk")),
        Err(Error::NotOutOfCharacter)
    ));
    c.set_frozen(false).unwrap();

    c.enter_ooc("chat").unwrap();
    let p = c.propose(change, "they said so").unwrap();
    assert_eq!(
        c.section(Section::AboutUser).unwrap(),
        None,
        "a proposal changes nothing"
    );
    c.apply_proposal(p.id).unwrap();
    assert_eq!(
        c.section(Section::AboutUser).unwrap().as_deref(),
        Some("Likes walks")
    );
    assert!(c.apply_proposal(p.id).is_err(), "applied once");
    let log = c.writes_since(0).unwrap();
    let applied = log.iter().find(|w| w.action == "apply").unwrap();
    assert_eq!(applied.actor, "ooc");
    assert_eq!(applied.payload["reason"], "they said so");
    assert!(
        log.iter()
            .any(|w| w.action == "write_section" && w.actor == "ooc")
    );
}

/// The reflection on the exchange before the rewound ones often finishes
/// after the next message was said: a rollback to when that message was said
/// would take its memory too.
#[test]
fn rewind_takes_back_only_what_the_rewound_exchanges_wrote() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, quiet, time.clone());
    let s = c.open_session().unwrap();
    let u1 = c.record_turn(s, Speaker::User, "My sister Laura").unwrap();
    let c1 = c
        .record_turn(s, Speaker::Companion, "Tell me more")
        .unwrap();
    let u2 = c
        .record_turn(s, Speaker::User, "She hates concerts")
        .unwrap();
    // Exchange 1's reflection lands after message 2 was said.
    let laura = c.write(Actor::Writer, &episode("Laura came up")).unwrap();
    let reflected = time.fetch_add(1000, Ordering::SeqCst);
    raw(&f.dir.path().join(format!("{}.db", f.id)), "k")
        .execute(
            "INSERT INTO reflections (companion_turn_id, user_turn_id, state, attempts, updated_at)
             VALUES (?1, ?2, 'done', 1, ?3)",
            [c1, u1, reflected],
        )
        .unwrap();
    let c2 = c
        .record_turn(s, Speaker::Companion, "Your cousin hates them?")
        .unwrap();
    let cousin = c
        .write(Actor::Writer, &episode("The cousin and the concerts"))
        .unwrap();

    c.enter_ooc("chat").unwrap();
    let plan = c.rewind_plan(1).unwrap();
    assert_eq!(plan.exchanges.len(), 1);
    assert_eq!(plan.exchanges[0].turns, vec![u2, c2]);
    assert_eq!(plan.rollback.removed, vec![cousin]);
    c.rewind(1).unwrap();

    assert!(c.memory(laura).is_ok());
    assert!(matches!(c.memory(cousin), Err(Error::NotFound(_))));
    assert_eq!(c.exchanges().unwrap().len(), 1);
    let context = c.assemble("hi", 16_000, &Ranking::default()).unwrap();
    let said: Vec<i64> = context.turns.iter().map(|t| t.id).collect();
    assert_eq!(said, vec![u1, c1], "hidden turns are not said");
    // The transcript keeps them.
    assert_eq!(c.source_turns(laura).unwrap().len(), 0);
    assert!(
        c.ooc_tool_call(r#"{"action":"conversation"}"#)
            .unwrap()
            .contains(&format!(
                "#{u2} (user, hidden by a rewind) She hates concerts"
            ))
    );
}

#[test]
fn rewind_refuses_to_undo_an_edit_applied_after_its_point() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "hi").unwrap();
    c.record_turn(s, Speaker::Companion, "hello").unwrap();
    c.enter_ooc("chat").unwrap();
    let p = c
        .propose(
            Change::AppendMemory {
                kind: "episode".into(),
                level: "normal".into(),
                interpretation: "They said hi".into(),
                facts: Default::default(),
                cites: vec![],
                strength: None,
                urgency: None,
                valence: None,
            },
            "it happened",
        )
        .unwrap();
    c.apply_proposal(p.id).unwrap();
    assert_eq!(c.rewind_plan(1).unwrap().blocking, 1);
    assert!(c.rewind(1).is_err());
    assert_eq!(c.exchanges().unwrap().len(), 1, "nothing was hidden");
}

#[test]
fn an_appended_memory_keeps_only_facts_its_cited_turns_said_hidden_ones_included() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    let s = c.open_session().unwrap();
    let said = c.record_turn(s, Speaker::User, "My sister Laura").unwrap();
    c.record_turn(s, Speaker::Companion, "Laura!").unwrap();
    c.enter_ooc("chat").unwrap();
    c.rewind(1).unwrap();
    let append = |facts: serde_json::Value| Change::AppendMemory {
        kind: "user_fact".into(),
        level: "normal".into(),
        interpretation: "Their sister is Laura".into(),
        facts: facts.as_object().unwrap().clone(),
        cites: vec![said],
        strength: None,
        urgency: None,
        valence: None,
    };
    assert!(
        c.propose(append(json!({ "sister": "Maria" })), "said")
            .is_err()
    );
    let p = c
        .propose(append(json!({ "sister": "Laura" })), "said")
        .unwrap();
    let done = c.apply_proposal(p.id).unwrap();
    let id: i64 = done
        .trim_start_matches("Memory #")
        .trim_end_matches(" written.")
        .parse()
        .unwrap();
    let versions = c.memory_versions(id).unwrap();
    assert_eq!(versions[0].reason, "ooc");
    assert_eq!(c.source_turns(id).unwrap()[0].id, said);
}

#[test]
fn time_out_of_character_is_not_time_away() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, quiet, time.clone());
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "night").unwrap();
    c.set_mood(
        Actor::Writer,
        &Mood {
            valence: 0.5,
            energy: 0.0,
            warmth: 0.0,
            cause: "a good evening".into(),
        },
    )
    .unwrap();
    c.end_session(s, SessionEnd::Sleep).unwrap();
    time.fetch_add(2 * HOUR, Ordering::SeqCst);
    c.enter_ooc("chat").unwrap();
    time.fetch_add(10 * HOUR, Ordering::SeqCst);
    c.leave_ooc(Leaving::Resume).unwrap();
    time.fetch_add(HOUR, Ordering::SeqCst);
    let away = c
        .assemble("morning", 16_000, &Ranking::default())
        .unwrap()
        .time_away
        .unwrap();
    assert!((2.9..3.2).contains(&away.hours), "{} hours", away.hours);
}

#[test]
fn a_resumed_conversation_is_resumed_until_something_is_said() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "hi").unwrap();
    c.enter_ooc("chat").unwrap();
    assert!(!c.resumed_conversation().unwrap());
    c.leave_ooc(Leaving::Resume).unwrap();
    assert!(c.resumed_conversation().unwrap());
    c.record_turn(s, Speaker::User, "back").unwrap();
    assert!(!c.resumed_conversation().unwrap());
}

#[test]
fn discard_ends_the_conversation_with_no_night_and_nothing_it_wrote() {
    let f = fixture();
    let mut c = open_full(&f, quiet, clock());
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "Laura").unwrap();
    c.record_turn(s, Speaker::Companion, "who?").unwrap();
    let laura = c.write(Actor::Writer, &episode("Laura")).unwrap();
    c.enter_ooc("chat").unwrap();
    c.discard().unwrap();
    assert!(matches!(c.memory(laura), Err(Error::NotFound(_))));
    assert!(c.session_in_progress().unwrap().is_none());
    assert!(
        c.unconsolidated().unwrap().is_empty(),
        "no night to sleep on"
    );
    assert!(!c.is_frozen().unwrap());
    assert!(c.out_of_character().unwrap().is_none());
}

/// Memory is written after each reply, so the model out of character must
/// see which turn each write came after, or it blames a reply on a memory
/// that didn't exist yet.
#[test]
fn the_conversation_says_which_turn_each_write_came_after() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, quiet, time.clone());
    let tick = || time.fetch_add(1000, Ordering::SeqCst);
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "My sister is ill").unwrap();
    tick();
    let c1 = c
        .record_turn(s, Speaker::Companion, "Then we go now")
        .unwrap();
    tick();
    let ill = c
        .write(Actor::Writer, &episode("Their sister is ill"))
        .unwrap();
    tick();
    c.record_turn(s, Speaker::User, "Thanks").unwrap();
    tick();
    c.record_turn(s, Speaker::Companion, "Hold on").unwrap();
    tick();

    c.enter_ooc("chat").unwrap();
    let evidence = c.ooc_tool_call(r#"{"action":"conversation"}"#).unwrap();
    let line = evidence
        .lines()
        .find(|l| l.starts_with("- ") && l.contains(&format!("memory #{ill}")))
        .unwrap_or_else(|| panic!("{evidence}"));
    assert!(line.starts_with(&format!("- after #{c1}:")), "{line}");
}
