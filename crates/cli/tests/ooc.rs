mod common;

use clanka::ooc::{Then, run};
use clanka::turn::{self, Begin};
use clanka_core::model::{Actor, Level, MemoryType};
use clanka_core::ooc::Change;
use clanka_core::{MemoryDraft, PersonaStatus};
use common::open;
use std::path::Path;

/// The files next to soul.md that aren't it: backups and proposals.
fn beside(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("soul.") && n != "soul.md")
        .collect();
    names.sort();
    names
}

#[test]
fn a_trait_goes_into_soul_md_only_when_confirmed_with_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    let soul = dir.path().join("soul.md");
    let before = std::fs::read_to_string(&soul).unwrap();

    assert!(
        run(&mut c, "a", "")
            .unwrap()
            .text
            .starts_with("Out of character.")
    );
    assert!(
        run(&mut c, "b", "proposals").is_err(),
        "only the chat out of character"
    );
    let raise = Change::Trait {
        name: "persistence".into(),
        direction: Some("raise".into()),
        value: None,
    };
    let id = c.propose(raise, "it let a promise go").unwrap().id;

    // Without `soul`, a file to look at; soul.md stays as it was.
    run(&mut c, "a", &format!("apply {id}")).unwrap();
    assert_eq!(std::fs::read_to_string(&soul).unwrap(), before);
    let proposed = std::fs::read_to_string(dir.path().join("soul.proposed.md")).unwrap();
    assert!(
        proposed.contains(&format!(
            "persistence = 0.5\n# proposal {id}: raise it. it let a promise go\n"
        )),
        "{proposed}"
    );

    // The user picks the value, in the proposal's direction.
    assert!(
        run(&mut c, "a", &format!("apply {id} soul"))
            .unwrap()
            .text
            .contains("persistence is 0.5")
    );
    assert!(run(&mut c, "a", &format!("apply {id} soul 0.4")).is_err());
    assert!(
        run(&mut c, "a", &format!("apply {id} soul 1.5")).is_err(),
        "out of range"
    );
    assert!(run(&mut c, "a", &format!("apply {id} soul 0.7 confirm update")).is_err());
    let shown = run(&mut c, "a", &format!("apply {id} soul 0.7")).unwrap();
    assert!(
        shown.text.contains("persistence: 0.5 → 0.7"),
        "{}",
        shown.text
    );
    assert_eq!(std::fs::read_to_string(&soul).unwrap(), before);

    let done = run(&mut c, "a", &format!("apply {id} soul 0.7 confirm")).unwrap();
    assert_eq!((done.then, done.persona), (Then::Nothing, None));
    // That one line, and nothing else, changed.
    assert_eq!(
        std::fs::read_to_string(&soul).unwrap(),
        before.replace("persistence = 0.5", "persistence = 0.7")
    );
    assert_eq!(c.soul().traits.persistence, 0.7);
    let backups: Vec<String> = beside(dir.path())
        .into_iter()
        .filter(|n| n != "soul.proposed.md")
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(&backups[0])).unwrap(),
        before
    );
    assert!(c.proposals().unwrap()[0].applied_at.is_some());
    assert!(
        run(&mut c, "a", &format!("apply {id} soul 0.8 confirm")).is_err(),
        "applied once"
    );
}

#[test]
fn a_new_persona_is_linted_strictly_and_settled_as_the_user_says() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    let soul = dir.path().join("soul.md");
    let before = std::fs::read_to_string(&soul).unwrap();
    run(&mut c, "a", "").unwrap();

    // No core values: lint warns, so nothing is written.
    let bare = Change::SoulBody {
        body: "# Nova\n\nYou are blunt.".into(),
    };
    let bare = c.propose(bare, "too soft").unwrap().id;
    assert!(run(&mut c, "a", &format!("apply {bare} soul confirm")).is_err());
    assert_eq!(std::fs::read_to_string(&soul).unwrap(), before);
    assert!(beside(dir.path()).is_empty());

    let body = "# Nova\n\nYou are blunt.\n\n## Core values\n- never lies to the user\n- keeps \
                every promise made";
    let id = c
        .propose(Change::SoulBody { body: body.into() }, "too soft")
        .unwrap()
        .id;
    let shown = run(&mut c, "a", &format!("apply {id} soul")).unwrap().text;
    assert!(
        shown.contains("+ You are blunt.") && shown.contains("no warnings"),
        "{shown}"
    );
    let old = c.soul().persona();

    let done = run(&mut c, "a", &format!("apply {id} soul confirm update")).unwrap();
    assert_eq!(done.then, Then::Update);
    let (was, is) = done.persona.unwrap();
    assert_eq!(was, old);
    assert!(is.contains("never lies to the user"));
    assert!(
        std::fs::read_to_string(&soul)
            .unwrap()
            .ends_with(&format!("+++\n{body}\n"))
    );
    // Settled: memory written from now on takes the new persona.
    assert_eq!(c.persona_status(), &PersonaStatus::Unchanged);
}

#[test]
fn a_persona_edited_by_hand_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    let soul = dir.path().join("soul.md");
    run(&mut c, "a", "").unwrap();
    let off = Change::Trait {
        name: "time_sense".into(),
        direction: None,
        value: Some(true),
    };
    let id = c.propose(off, "it never noticed the week away").unwrap().id;
    let edited = format!("{}You hum.\n", std::fs::read_to_string(&soul).unwrap());
    std::fs::write(&soul, &edited).unwrap();

    assert!(run(&mut c, "a", &format!("apply {id} soul confirm")).is_err());
    assert_eq!(std::fs::read_to_string(&soul).unwrap(), edited);
}

#[test]
fn deleting_a_memory_shows_what_it_takes_and_waits_for_confirm() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    let memory = c
        .write(
            Actor::Cli,
            &MemoryDraft::new(MemoryType::Episode, Level::Normal, "A walk by the river"),
        )
        .unwrap();
    run(&mut c, "a", "").unwrap();
    let id = c
        .propose(Change::DeleteMemory { memory }, "it never happened")
        .unwrap()
        .id;

    let plan = run(&mut c, "a", &format!("apply {id}")).unwrap().text;
    assert!(plan.contains("can't be undone"), "{plan}");
    assert!(c.memory(memory).is_ok());

    run(&mut c, "a", &format!("apply {id} confirm")).unwrap();
    assert!(c.memory(memory).is_err());

    // The model never sees the command, so its next turn is told.
    let context = |c: &mut clanka_core::Companion| match turn::begin(
        c,
        "and now?",
        false,
        Some("a"),
    )
    .unwrap()
    {
        Begin::Ooc { context } => context,
        other => panic!("not out of character: {other:?}"),
    };
    assert!(
        context(&mut c).contains("OUT OF CHARACTER"),
        "the first gets the framing"
    );
    let later = context(&mut c);
    assert!(
        later.contains(&format!("applied your proposals #{id}")),
        "{later}"
    );
}
