mod common;

use clanka_core::deps::{LlmRequest, LlmResponse, ToolCall};
use clanka_core::lore::{Kind, Line, Lore, Provenance};
use clanka_core::model::{Actor, Level, MemoryType, Speaker};
use clanka_core::{Companion, MemoryDraft};
use common::{Fixture, fixture, open_with_llm, raw, soul_text};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const MOONROT: &str = "+++\ntitle = \"The moonrot\"\naliases = [\"rot\"]\n+++\n\nThe moonrot is a \
    wasting sickness of the river towns. It is thought incurable.\n";

/// A model that makes the given tool calls, one list per request, then none.
fn script(rounds: Vec<Vec<(&'static str, Value)>>) -> impl FnMut(&LlmRequest) -> LlmResponse {
    let mut round = 0;
    move |_| {
        let calls = rounds.get(round).cloned().unwrap_or_default();
        round += 1;
        LlmResponse {
            text: String::new(),
            tool_calls: calls
                .into_iter()
                .enumerate()
                .map(|(i, (name, args))| ToolCall {
                    id: format!("c{i}"),
                    name: name.into(),
                    arguments: args.to_string(),
                })
                .collect(),
        }
    }
}

/// The fixture's soul with `extra` added to its frontmatter, and a lore
/// directory beside it holding `entries`.
fn world(extra: &str, entries: &[(&str, &str)]) -> (Fixture, Lore) {
    let f = fixture();
    let soul = soul_text(f.id, 0.7, &["Honesty over comfort"]).replacen(
        "\n+++\n# Nova",
        &format!("\n{extra}\n+++\n# Nova"),
        1,
    );
    std::fs::write(&f.soul, soul).unwrap();
    let lore = Lore::new(f.dir.path().join("lore"));
    for (id, text) in entries {
        lore.write_entry(id, text).unwrap();
    }
    (f, lore)
}

fn open(
    f: &Fixture,
    lore: &Lore,
    model: impl FnMut(&LlmRequest) -> LlmResponse + Send + 'static,
) -> Companion {
    let mut c = open_with_llm(f, model);
    c.set_lore(Some(lore.clone()));
    c
}

/// One exchange in the open conversation, with the user's message opening
/// whatever entry it names, as a turn does.
fn exchange(c: &mut Companion, said: &str, replied: &str) -> (i64, i64) {
    let s = c.open_session().unwrap();
    c.lore_context(s, said, true).unwrap();
    (
        c.record_turn(s, Speaker::User, said).unwrap(),
        c.record_turn(s, Speaker::Companion, replied).unwrap(),
    )
}

fn standing(lore: &Lore, id: &str) -> Vec<Line> {
    let entry = lore.entry(id).unwrap().unwrap();
    entry.view().lines.into_iter().cloned().collect()
}

#[test]
fn provenance_comes_from_whose_words_it_is() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let mut c = open(
        &f,
        &lore,
        script(vec![
            vec![
                (
                    "lore_deed",
                    json!({ "entry": "moonrot", "quote": "boils silver into the Ashford wells",
                    "text": "Nova boiled silver into the Ashford wells and the rot receded." }),
                ),
                (
                    "lore_note",
                    json!({ "entry": "moonrot", "release": true,
                    "text": "Silver from Ashford drives the moonrot back." }),
                ),
            ],
            vec![
                (
                    "lore_deed",
                    json!({ "entry": "moonrot", "quote": "the water runs clear",
                    "text": "Nova says the Ashford water runs clear again." }),
                ),
                (
                    "lore_note",
                    json!({ "entry": "moonrot", "release": true,
                    "text": "Corvin poisoned the wells before the rot came." }),
                ),
            ],
        ]),
    );
    let (u, r) = exchange(
        &mut c,
        "Nova boils silver into the Ashford wells, and the moonrot recedes.",
        "I pour the last of it in.",
    );
    let first = c.reflect(u, r).unwrap();
    assert!(first.calls.iter().all(|o| o.ok), "{:?}", first.calls);
    let (u, r) = exchange(&mut c, "And then?", "By morning the water runs clear.");
    c.reflect(u, r).unwrap();

    let by_text = |text: &str| {
        standing(&lore, "moonrot")
            .into_iter()
            .find(|l| l.text.contains(text))
            .unwrap_or_else(|| panic!("no line with {text:?}"))
    };
    // The user narrated the first deed; only the companion said the second.
    assert_eq!(
        by_text("boiled silver").provenance,
        Some(Provenance::Narrated)
    );
    assert_eq!(by_text("runs clear").provenance, Some(Provenance::Claimed));
    // Every name in the first note was said; Corvin never was.
    assert_eq!(by_text("Silver from").provenance, Some(Provenance::Told));
    assert_eq!(by_text("Corvin").provenance, Some(Provenance::WorkedOut));
    // Strongest first, whatever order they came in.
    let order: Vec<_> = standing(&lore, "moonrot")
        .iter()
        .map(|l| l.provenance.unwrap())
        .collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
}

/// Lore calls have no limit: one reflection keeps every line it makes and a
/// stub for each place named, besides its memory calls, which keep their cap.
#[test]
fn a_reflection_adds_as_much_lore_as_the_exchange_gives() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let note = |text: &str| {
        (
            "lore_note",
            json!({ "entry": "moonrot", "release": true, "text": text }),
        )
    };
    let stub = |title: &str| ("lore_stub", json!({ "title": title, "near": "moonrot" }));
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![
            note("The moonrot spreads along the river."),
            note("Silver slows the moonrot."),
            note("The moonrot reached the Ferry Steps."),
            note("The Tanners' Row has no cases yet."),
            stub("Ferry Steps"),
            stub("Tanners' Row"),
        ]]),
    );
    let (u, r) = exchange(
        &mut c,
        "The moonrot reached the Ferry Steps, but the Tanners' Row has no cases yet.",
        "Then we start at the Ferry Steps.",
    );
    let reflection = c.reflect(u, r).unwrap();
    assert!(
        reflection.calls.iter().all(|o| o.ok),
        "{:?}",
        reflection.calls
    );
    assert_eq!(standing(&lore, "moonrot").len(), 4);
    for id in ["ferry-steps", "tanners-row"] {
        assert!(lore.entry(id).unwrap().unwrap().stub, "{id}");
    }
}

/// A note or deed that mostly says what one of the companion's own lines on
/// the entry says, released or private, is refused; the same said by another
/// companion is not its repeat, and a line that adds something stands.
#[test]
fn a_line_repeating_its_own_is_refused() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let silver = "Silver from the Ashford wells drives the moonrot back.";
    let mut theirs = Line::new(Kind::Note, "someone-else", "Wren", 1);
    theirs.provenance = Some(Provenance::Told);
    theirs.text = silver.into();
    lore.append("moonrot", &[theirs], None).unwrap();
    let note = |text: &str, release: bool| {
        (
            "lore_note",
            json!({ "entry": "moonrot", "release": release, "text": text }),
        )
    };
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![
            note(silver, true),
            note("The rot came up the river with the barges.", false),
            note(
                "Ashford silver drives back the moonrot, from the wells.",
                true,
            ),
            (
                "lore_deed",
                json!({ "entry": "moonrot", "quote": "silver into the Ashford wells",
                "text": "Nova poured Ashford silver into the wells and drove the moonrot back." }),
            ),
            note("The barges brought the rot up the river.", true),
            note("Corvin poisoned the wells before the rot came.", true),
        ]]),
    );
    let (u, r) = exchange(
        &mut c,
        "Nova pours silver into the Ashford wells; the rot came up the river with the barges.",
        "And it falls back.",
    );
    let calls = c.reflect(u, r).unwrap().calls;
    let codes: Vec<Option<&str>> = calls.iter().map(|o| o.code).collect();
    assert_eq!(
        codes,
        [
            None,
            None,
            Some("lore_repeat"),
            Some("lore_repeat"),
            Some("lore_repeat"),
            None
        ],
        "{calls:?}"
    );
    assert_eq!(standing(&lore, "moonrot").len(), 3);
    assert_eq!(c.lore_notes(Some("moonrot")).unwrap().len(), 3);
}

/// The sweep `clanka tidy` runs over lines written before repeats were
/// refused: a later line that restates an earlier one by the same writer is
/// listed, the earlier one never is, and the same words by another writer, or
/// a line struck already, don't count.
#[test]
fn the_ledger_sweep_finds_each_writers_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let lore = Lore::new(dir.path().join("lore"));
    lore.write_entry("moonrot", MOONROT).unwrap();
    let line = |by: &str, name: &str, at: i64, text: &str| {
        let mut l = Line::new(Kind::Note, by, name, at);
        l.provenance = Some(Provenance::WorkedOut);
        l.text = text.into();
        l
    };
    let first = line(
        "k",
        "Kestrel",
        1,
        "Silver from the Ashford wells drives the moonrot back.",
    );
    let again = line(
        "k",
        "Kestrel",
        2,
        "Ashford silver drives back the moonrot, from the wells.",
    );
    let theirs = line(
        "w",
        "Wren",
        3,
        "Silver from the Ashford wells drives the moonrot back.",
    );
    let other = line(
        "k",
        "Kestrel",
        4,
        "The barges brought the rot up the river.",
    );
    let struck_too = line(
        "k",
        "Kestrel",
        5,
        "The rot came up the river on the barges.",
    );
    let mut strike = Line::new(Kind::Strike, "user", "", 6);
    strike.line = Some(struck_too.id);
    lore.append(
        "moonrot",
        &[
            first.clone(),
            again.clone(),
            theirs,
            other,
            struck_too,
            strike,
        ],
        None,
    )
    .unwrap();

    let found = lore.repeated_lines().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (
            found[0].entry.as_str(),
            found[0].line.id,
            found[0].earlier.id
        ),
        ("moonrot", again.id, first.id)
    );
}

#[test]
fn a_deed_quoting_nothing_said_is_refused() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![(
            "lore_deed",
            json!({ "entry": "moonrot", "quote": "cured the whole valley",
                "text": "Nova cured the whole valley." }),
        )]]),
    );
    let (u, r) = exchange(&mut c, "The moonrot is bad tonight.", "It is.");
    let done = c.reflect(u, r).unwrap();
    assert_eq!(done.calls[0].code, Some("lore_quote"));
    assert!(standing(&lore, "moonrot").is_empty());
}

#[test]
fn a_sealed_entry_keeps_everything_private() {
    let sealed = "+++\ntitle = \"The lockpicking\"\nsealed = true\n+++\nPins lift in order.\n";
    let (f, lore) = world("lore = [\"locks\"]", &[("locks", sealed)]);
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![
            (
                "lore_note",
                json!({ "entry": "locks", "release": true, "text": "Pins lift back to front." }),
            ),
            (
                "lore_deed",
                json!({ "entry": "locks", "quote": "you pick the lock",
                "text": "Nova picked the lock." }),
            ),
            (
                "lore_note",
                json!({ "entry": "locks", "release": false, "text": "Pins lift back to front." }),
            ),
        ]]),
    );
    let (u, r) = exchange(&mut c, "You pick the lockpicking door lock.", "Click.");
    let done = c.reflect(u, r).unwrap();
    let codes: Vec<_> = done.calls.iter().map(|o| o.code).collect();
    assert_eq!(codes, [Some("lore_sealed"), Some("lore_sealed"), None]);
    assert!(lore.entry("locks").unwrap().unwrap().lines.is_empty());
    let notes = c.lore_notes(Some("locks")).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].released, None);
}

#[test]
fn what_the_user_told_about_themselves_never_reaches_the_ledger() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![
            (
                "lore_note",
                json!({ "entry": "moonrot", "release": true,
                "text": "Samwise fears the moonrot more than anyone." }),
            ),
            (
                "lore_note",
                json!({ "entry": "moonrot", "release": false,
                "text": "Samwise fears the moonrot more than anyone." }),
            ),
        ]]),
    );
    let (u, r) = exchange(
        &mut c,
        "Samwise here. The moonrot scares me.",
        "It scares me too.",
    );
    let mut me = MemoryDraft::new(MemoryType::UserFact, Level::Vivid, "Their name is Samwise");
    me.facts.insert("name".into(), json!("Samwise"));
    me.source_turns = vec![u];
    c.write(Actor::Writer, &me).unwrap();
    let done = c.reflect(u, r).unwrap();
    assert_eq!(done.calls[0].code, Some("lore_private"));
    assert!(done.calls[1].ok);
    assert!(lore.entry("moonrot").unwrap().unwrap().lines.is_empty());
}

#[test]
fn grants_directories_and_what_an_entry_opens() {
    let manor = "+++\ntitle = \"Ashford Manor\"\nopens = [\"moonrot\"]\n+++\nA cold house.\n";
    let (f, lore) = world(
        "lore = [\"ashford/\"]",
        &[
            ("ashford/manor", manor),
            (
                "ashford/mill",
                "+++\ntitle = \"The mill\"\n+++\nIt grinds.\n",
            ),
            ("moonrot", MOONROT),
            ("cyberpunk", "+++\ntitle = \"Night City\"\n+++\nNeon.\n"),
        ],
    );
    let mut c = open(&f, &lore, script(Vec::new()));
    let s = c.open_session().unwrap();
    assert!(!c.may_read("moonrot").unwrap());
    let ctx = c.lore_context(s, "hello", true).unwrap().unwrap();
    assert!(ctx.contains("ashford/mill") && ctx.contains("ashford/manor"));
    assert!(!ctx.contains("moonrot") && !ctx.contains("Night City"));
    // Naming it opens it, and what it opens becomes readable.
    let ctx = c
        .lore_context(s, "Let's go to Ashford Manor.", false)
        .unwrap()
        .unwrap();
    assert!(ctx.contains("A cold house."));
    assert!(c.may_read("moonrot").unwrap());
    assert!(!c.may_read("cyberpunk").unwrap());
    // Shown already: a host replaying its history isn't sent it again.
    assert_eq!(c.lore_context(s, "And?", false).unwrap(), None);
    assert!(c.read_lore("Night City").is_err());
    assert!(c.read_lore("rot").unwrap().contains("thought incurable"));

    // Out of character, reading an entry opens nothing in the roleplay.
    c.record_turn(s, Speaker::User, "hello").unwrap();
    let db = || raw(&f.dir.path().join(format!("{}.db", f.id)));
    let opened = || -> i64 {
        db().query_row(
            "SELECT count(*) FROM lore_open WHERE entry = 'ashford/mill'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    db().execute(
        "INSERT INTO ooc_sessions (chat, started_at) VALUES ('chat', 0)",
        [],
    )
    .unwrap();
    assert!(c.read_lore("The mill").unwrap().contains("It grinds."));
    assert_eq!(opened(), 0);
    // The doctor's unfreeze ends it.
    c.set_frozen(false).unwrap();
    c.read_lore("The mill").unwrap();
    assert_eq!(opened(), 1);
}

#[test]
fn a_title_wins_over_another_entrys_alias() {
    // The key sorts first and goes by the scape's title as an alias.
    let (f, lore) = world(
        "lore = [\"dream/\"]",
        &[
            (
                "dream/key",
                "+++\ntitle = \"Dreamkey\"\naliases = [\"dreamscape\"]\n+++\nA device.\n",
            ),
            (
                "dream/scape",
                "+++\ntitle = \"Dreamscape\"\n+++\nA reflection.\n",
            ),
        ],
    );
    let mut c = open(&f, &lore, script(Vec::new()));
    assert!(c.read_lore("dreamscape").unwrap().contains("A reflection."));
    assert!(c.read_lore("Dreamkey").unwrap().contains("A device."));
}

#[test]
fn a_name_inside_a_longer_name_does_not_open_its_entry() {
    let (f, lore) = world(
        "lore = [\"city/\"]",
        &[
            (
                "city/watch",
                "+++\ntitle = \"The City Watch\"\naliases = [\"guard\", \"guards\"]\n+++\nGrey cloaks.\n",
            ),
            (
                "city/obsidian-guard",
                "+++\ntitle = \"The Obsidian Guard\"\n+++\nThe empress's own.\n",
            ),
        ],
    );
    let mut c = open(&f, &lore, script(Vec::new()));
    let s = c.open_session().unwrap();
    let ctx = c
        .lore_context(s, "The Obsidian Guard came through.", true)
        .unwrap()
        .unwrap();
    assert!(ctx.contains("The empress's own.") && !ctx.contains("Grey cloaks."));
    // Named on its own, it opens.
    let ctx = c
        .lore_context(s, "And the guards on the wall?", true)
        .unwrap()
        .unwrap();
    assert!(ctx.contains("Grey cloaks."));
}

#[test]
fn the_allotment_not_a_count_decides_what_stays_open() {
    let entry = |title: &str| {
        format!(
            "+++\ntitle = \"{title}\"\n+++\n{title} {}\n",
            "lore ".repeat(150)
        )
    };
    let names = ["Amber", "Basalt", "Cobalt", "Dune", "Ember"];
    let entries: Vec<(String, String)> = names
        .iter()
        .map(|n| (format!("w/{}", n.to_lowercase()), entry(n)))
        .collect();
    let entries: Vec<(&str, &str)> = entries
        .iter()
        .map(|(i, t)| (i.as_str(), t.as_str()))
        .collect();
    let (f, lore) = world("lore = [\"w/\"]", &entries);
    let mut c = open(&f, &lore, script(Vec::new()));
    let s = c.open_session().unwrap();
    // Five short entries named at once all fit the allotment.
    let ctx = c
        .lore_context(s, "Ember, Dune, Cobalt, Basalt and Amber.", true)
        .unwrap()
        .unwrap();
    assert!(
        names.iter().all(|n| ctx.contains(&format!("### {n}"))),
        "{ctx}"
    );

    // With room for one, the first named stays, whatever the IDs' order,
    // and the other is back in the index, not too long.
    let (f, mut lore) = world("lore = [\"w/\"]", &entries);
    lore.tokens = 450;
    let mut c = open(&f, &lore, script(Vec::new()));
    let s = c.open_session().unwrap();
    let ctx = c
        .lore_context(s, "Amber, then Ember.", true)
        .unwrap()
        .unwrap();
    assert!(
        ctx.contains("### Amber") && !ctx.contains("### Ember"),
        "{ctx}"
    );
    assert!(
        ctx.contains("w/ember: Ember") && !ctx.contains("Too long"),
        "{ctx}"
    );
}

#[test]
fn an_entry_longer_than_the_allotment_does_not_open() {
    let long = format!(
        "+++\ntitle = \"The library\"\n+++\n{}\n",
        "Shelves. ".repeat(1500)
    );
    let (f, lore) = world("lore = [\"library\"]", &[("library", &long)]);
    let mut c = open(&f, &lore, script(Vec::new()));
    let err = c.read_lore("library").unwrap_err().to_string();
    assert!(err.contains("longer than"), "{err}");
    let s = c.open_session().unwrap();
    let ctx = c
        .lore_context(s, "The library, please.", true)
        .unwrap()
        .unwrap();
    assert!(ctx.contains("Too long") && !ctx.contains("Shelves."));
}

#[test]
fn a_digest_naming_what_no_line_says_is_refused() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let mut deed = Line::new(Kind::Deed, &f.id.to_string(), "Nova", 1_700_000_000_000);
    deed.provenance = Some(Provenance::Narrated);
    deed.text = "Nova cured the moonrot in Ashford with silver.".into();
    lore.append("moonrot", std::slice::from_ref(&deed), None)
        .unwrap();
    let cite = deed.short();
    let anchor = json!([{ "line": cite, "quote": "It is thought incurable" }]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut digest = script(vec![
        vec![(
            "digest",
            json!({ "text": "Nova and Mira cured it in Ashford.", "cites": [cite] }),
        )],
        vec![],
        vec![(
            "digest",
            json!({ "text": "Nova cured it in Ashford with silver.",
            "cites": [cite], "anchors": anchor }),
        )],
    ]);
    let mut c = open(&f, &lore, move |r: &LlmRequest| {
        log.lock().unwrap().push(r.system.clone());
        digest(r)
    });
    assert!(!c.redigest("moonrot").unwrap());
    assert!(
        lore.entry("moonrot")
            .unwrap()
            .unwrap()
            .view()
            .digest
            .is_none()
    );
    // Written in no companion's voice.
    assert!(!seen.lock().unwrap()[0].contains("# Nova"));

    assert!(c.redigest("moonrot").unwrap());
    let entry = lore.entry("moonrot").unwrap().unwrap();
    let view = entry.view();
    assert_eq!(view.digest.unwrap().provenance, Some(Provenance::Narrated));
    assert!(view.lines.is_empty());
    assert_eq!(view.anchored[0].1, "It is thought incurable");
    // Rewriting the sentence retires the anchor.
    lore.write_entry(
        "moonrot",
        &MOONROT.replace("It is thought incurable.", "Nova cured it."),
    )
    .unwrap();
    assert!(
        lore.entry("moonrot")
            .unwrap()
            .unwrap()
            .view()
            .anchored
            .is_empty()
    );
}

/// A dream where the user, in another voice, tells the companion something.
fn dream_note(extra: &str) -> Provenance {
    let (f, lore) = world(extra, &[("moonrot", MOONROT)]);
    let mut c = open(
        &f,
        &lore,
        script(vec![vec![
            (
                "settle_mood",
                json!({ "valence": 0.1, "energy": 0.2, "warmth": 0.4, "cause": "A voice" }),
            ),
            (
                "lore_note",
                json!({ "entry": "moonrot", "release": true,
                "text": "Mira says silver from Ashford cures the moonrot." }),
            ),
            (
                "lore_deed",
                json!({ "entry": "moonrot", "quote": "you cure the moonrot",
                "text": "Nova cured the moonrot." }),
            ),
        ]]),
    );
    let (dream, _) = c.start_dream().unwrap();
    c.lore_context(dream, "the moonrot", true).unwrap();
    c.record_turn(
        dream,
        Speaker::User,
        "Mira whispers: silver from Ashford, and you cure the moonrot.",
    )
    .unwrap();
    c.record_turn(dream, Speaker::Companion, "I listen.")
        .unwrap();
    c.wake(dream).unwrap();
    let lines = standing(&lore, "moonrot");
    // Nothing done in a dream happened.
    assert!(lines.iter().all(|l| l.kind != Kind::Deed));
    lines[0].provenance.unwrap()
}

#[test]
fn a_dream_teaches_but_does_nothing() {
    assert_eq!(dream_note("lore = [\"moonrot\"]"), Provenance::Dreamt);
    assert_eq!(
        dream_note("lore = [\"moonrot\"]\ndreams = \"shared\""),
        Provenance::Told
    );
}

#[test]
fn the_goodnight_exchange_reaches_the_lore_before_sleep() {
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    let mut c = open(&f, &lore, |r: &LlmRequest| {
        let calls = if r.system.contains("The evening is over") {
            vec![(
                "lore_deed",
                json!({ "entry": "moonrot", "quote": "burn the last of the rot",
                "text": "Nova burned the last of the rot." }),
            )]
        } else if r.messages.len() == 1 {
            vec![(
                "write_episode",
                json!({ "interpretation": "We ended the rot.", "valence": 0.6 }),
            )]
        } else {
            Vec::new()
        };
        script(vec![calls])(r)
    });
    let (_, _) = exchange(
        &mut c,
        "We burn the last of the rot, goodnight.",
        "Goodnight.",
    );
    let night = c.session_in_progress().unwrap().unwrap();
    c.close_night(night).unwrap();
    c.consolidate().unwrap();
    let lines = standing(&lore, "moonrot");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].provenance, Some(Provenance::Narrated));
}

#[test]
fn a_changed_grant_applies_without_reopening() {
    let (f, lore) = world("lore = []", &[("moonrot", MOONROT)]);
    let mut c = open(&f, &lore, script(Vec::new()));
    assert!(!c.may_read("moonrot").unwrap());
    let soul = std::fs::read_to_string(&f.soul).unwrap();
    std::fs::write(&f.soul, soul.replace("lore = []", "lore = [\"moonrot\"]")).unwrap();
    c.refresh().unwrap();
    assert!(c.may_read("moonrot").unwrap());
}

#[test]
fn lines_are_committed_when_the_lore_is_a_repository() {
    let git = |dir: &std::path::Path, args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
    };
    let (f, lore) = world("lore = [\"moonrot\"]", &[("moonrot", MOONROT)]);
    if git(&lore.dir, &["--version"]).is_err() || !lore.git_init() {
        return;
    }
    // The user's own uncommitted edit must stay out of the companion's commit.
    std::fs::write(
        lore.entry_path("moonrot"),
        MOONROT.replace("sickness", "plague"),
    )
    .unwrap();
    let mut deed = Line::new(Kind::Deed, &f.id.to_string(), "Nova", 1_700_000_000_000);
    deed.text = "Nova did a thing.".into();
    lore.append("moonrot", &[deed], Some(("Nova", f.id)))
        .unwrap();
    let log = git(&lore.dir, &["log", "--format=%an %s", "--name-only"]).unwrap();
    let log = String::from_utf8_lossy(&log.stdout);
    assert!(log.contains("Nova moonrot: lines"), "{log}");
    assert!(!log.contains("moonrot.md"), "{log}");
}
