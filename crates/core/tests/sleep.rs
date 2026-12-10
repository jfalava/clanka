mod common;

use clanka_core::deps::{LlmRequest, LlmResponse, ToolCall};
use clanka_core::model::{Actor, Level, MemoryType, Section, SessionEnd, Speaker};
use clanka_core::{Companion, Error, MemoryDraft, Mood, Ranking};
use common::{clock, count, fixture, open_fallible, open_full, open_text_only, raw, soul_text};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const HOUR: i64 = 3_600_000;

/// Drift draws for the test RNG's seed 42 (0.7416 through SplitMix64) times the
/// soul's drift of 0.4 and each level's cap, computed outside the code under test.
const FAINT: f64 = 0.296_626;
const NORMAL: f64 = 0.177_976;
const VIVID: f64 = 0.074_156;

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall {
        id: format!("{name}-{}", args),
        name: name.into(),
        arguments: args.to_string(),
    }
}

/// A model that makes `calls` on the first round of each sleep and then stops.
fn sleeper(
    mut nights: Vec<Vec<ToolCall>>,
    prompts: Arc<Mutex<Vec<String>>>,
) -> impl FnMut(&LlmRequest) -> LlmResponse + Send {
    nights.reverse();
    move |r: &LlmRequest| {
        let tool_calls = if r.messages.len() == 1 {
            prompts.lock().unwrap().push(r.messages[0].content.clone());
            nights.pop().unwrap_or_default()
        } else {
            Vec::new()
        };
        LlmResponse {
            text: String::new(),
            tool_calls,
        }
    }
}

fn episode(text: &str) -> ToolCall {
    call(
        "write_episode",
        json!({ "interpretation": text, "valence": 0.6 }),
    )
}

fn write(c: &mut Companion, kind: MemoryType, level: Level, text: &str) -> i64 {
    c.write(Actor::Writer, &MemoryDraft::new(kind, level, text))
        .unwrap()
}

#[test]
fn sleep_writes_the_night_and_drifts_only_what_came_up() {
    let f = fixture();
    let prompts = Arc::default();
    let clk = clock();
    let mut c = open_full(
        &f,
        |_: &LlmRequest| LlmResponse::default(),
        Arc::clone(&clk),
    );
    // An earlier day, where the memories come from.
    let earlier = c.open_session().unwrap();
    let said = c
        .record_turn(earlier, Speaker::User, "My sister Laura called")
        .unwrap();
    c.record_turn(earlier, Speaker::Companion, "How is she?")
        .unwrap();

    let faint = write(
        &mut c,
        MemoryType::Episode,
        Level::Faint,
        "Laura likes jazz, like dad",
    );
    let mut sister = MemoryDraft::new(
        MemoryType::PersonaNote,
        Level::Normal,
        "Laura is Sam's sister",
    );
    sister.facts.insert("sister".into(), json!("Laura"));
    sister.source_turns = vec![said];
    let normal = c.write(Actor::Writer, &sister).unwrap();
    let vivid = write(
        &mut c,
        MemoryType::Relationship,
        Level::Vivid,
        "Laura scares me a little",
    );
    let seared = write(
        &mut c,
        MemoryType::Episode,
        Level::Seared,
        "The day Laura left",
    );
    // What Sam told about themselves is their word: it came up, but never drifts.
    let told = write(
        &mut c,
        MemoryType::UserFact,
        Level::Normal,
        "Sam plays in a concert band",
    );
    let unrecalled = write(
        &mut c,
        MemoryType::PersonaNote,
        Level::Normal,
        "Sam's dad is strict",
    );
    c.end_session(earlier, SessionEnd::Doctor).unwrap();
    clk.fetch_add(HOUR, Ordering::SeqCst);

    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "Laura called again")
        .unwrap();
    c.record_turn(s, Speaker::Companion, "What did she want?")
        .unwrap();
    // Made tonight: it came up tonight only because it was just written, so it doesn't drift.
    let tonight = write(
        &mut c,
        MemoryType::Episode,
        Level::Normal,
        "Laura wants Sam at her concert",
    );
    c.mark_recalled(s, &[faint, normal, vivid, seared, told, tonight])
        .unwrap();
    drop(c);

    let night = vec![
        episode("The concert talk made me laugh"),
        call(
            "settle_mood",
            json!({ "valence": 0.5, "energy": -0.6, "warmth": 0.7, "cause": "A good night" }),
        ),
        call(
            "write_section",
            json!({ "section": "about_user", "content": "Has a sister, Laura, who calls" }),
        ),
        call(
            "drift",
            json!({ "memory_id": faint, "interpretation": "Laura likes some old music" }),
        ),
        call(
            "drift",
            json!({ "memory_id": normal, "interpretation": "Sam's sister took Sam to a concert once" }),
        ),
        call(
            "drift",
            json!({ "memory_id": vivid, "interpretation": "Laura scares me, a bit" }),
        ),
        call(
            "drift",
            json!({ "memory_id": seared, "interpretation": "Nothing happened" }),
        ),
        call(
            "drift",
            json!({ "memory_id": told, "interpretation": "Sam plays the drums" }),
        ),
        // A change to what Sam told about themselves is replaced, not drifted;
        // anything else isn't sleep's to replace.
        call(
            "supersede",
            json!({ "memory_id": told, "interpretation": "Sam left the concert band" }),
        ),
        call(
            "supersede",
            json!({ "memory_id": vivid, "interpretation": "Laura is fine now" }),
        ),
        call(
            "drift",
            json!({ "memory_id": unrecalled, "interpretation": "Dad is fine" }),
        ),
        call(
            "drift",
            json!({ "memory_id": tonight, "interpretation": "The whole evening, retold" }),
        ),
    ];
    let mut c = open_full(&f, sleeper(vec![night], Arc::clone(&prompts)), clk);
    let report = c.sleep(s).unwrap();

    let drifted: Vec<i64> = report.drifted.iter().map(|d| d.0).collect();
    assert_eq!(drifted, [faint, normal, vivid]);
    for (&(_, got), want) in report.drifted.iter().zip([FAINT, NORMAL, VIVID]) {
        assert!(
            (got - want).abs() < 1e-5,
            "magnitude {got}, expected {want}"
        );
    }
    let prompt = &prompts.lock().unwrap()[0];
    assert!(
        prompt.contains(&format!("#{faint} [faint, drift 0.30] Laura likes jazz")),
        "{prompt}"
    );
    assert!(prompt.contains("(user) Laura called again"), "{prompt}");
    assert!(
        prompt.contains(&format!(
            "Kept tonight, already:\n#{tonight} [episode, normal] Laura wants Sam at her concert"
        )),
        "{prompt}"
    );
    assert!(
        !prompt.contains("My sister Laura called"),
        "an earlier night's conversation isn't tonight's:\n{prompt}"
    );
    assert!(
        prompt.contains("Section about_user (current):\n(none)"),
        "sleep is where the sections get rewritten, so it sees them:\n{prompt}"
    );
    assert_eq!(
        c.section(Section::AboutUser).unwrap().as_deref(),
        Some("Has a sister, Laura, who calls")
    );
    let offered = prompt
        .split("Memories that came up tonight:")
        .nth(1)
        .unwrap();
    for absent in [seared, unrecalled, tonight] {
        assert!(
            !offered.contains(&format!("#{absent} [")),
            "{absent} offered:\n{prompt}"
        );
    }
    assert_eq!(
        c.memory(tonight).unwrap().interpretation,
        "Laura wants Sam at her concert"
    );

    let replaced = c.memory(told).unwrap().superseded_by.unwrap();
    let now = c.memory(replaced).unwrap();
    assert_eq!(
        (now.kind, now.interpretation.as_str()),
        (MemoryType::UserFact, "Sam left the concert band")
    );
    assert_eq!(c.memory(vivid).unwrap().superseded_by, None);

    // Facts never drift; the vector follows the new interpretation.
    let m = c.memory(normal).unwrap();
    assert_eq!(
        (m.interpretation.as_str(), m.facts["sister"].as_str()),
        ("Sam's sister took Sam to a concert once", Some("Laura"))
    );
    let found: Vec<i64> = c
        .recall("concert", &Ranking::default())
        .unwrap()
        .iter()
        .map(|r| r.memory.id)
        .collect();
    assert!(found.contains(&normal), "{found:?}");
    assert_eq!(
        c.memory(seared).unwrap().interpretation,
        "The day Laura left"
    );
    assert_eq!(
        c.memory(unrecalled).unwrap().interpretation,
        "Sam's dad is strict"
    );
    let db = raw(c.db_path(), "k");
    assert_eq!(
        count(&db, &format!("SELECT count(*) FROM memory_versions v JOIN drift_events d ON d.id = v.drift_event_id
                             WHERE v.reason = 'drift' AND d.seed = '42' AND d.session_id = {s} AND d.memory_id = {normal}")),
        1
    );

    assert_eq!(c.memory(report.episode).unwrap().kind, MemoryType::Episode);
    assert_eq!(c.mood().unwrap().unwrap().cause, "A good night");
    assert_ne!(c.open_session().unwrap(), s, "the night's session ended");
}

#[test]
fn no_episode_means_no_sleep_and_a_retry_never_drifts_twice() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, |_: &LlmRequest| LlmResponse::default(), time.clone());
    let id = write(
        &mut c,
        MemoryType::Episode,
        Level::Faint,
        "Laura likes jazz",
    );
    time.fetch_add(HOUR, Ordering::SeqCst);
    let s = c.open_session().unwrap();
    c.mark_recalled(s, &[id]).unwrap();
    drop(c);

    let drift = || {
        call(
            "drift",
            json!({ "memory_id": id, "interpretation": "Laura likes some music" }),
        )
    };
    let mut c = open_full(
        &f,
        sleeper(vec![vec![drift()]], Arc::default()),
        time.clone(),
    );
    assert!(matches!(c.sleep(s), Err(Error::Llm(_))));
    // The night is over all the same; it waits for another pass.
    assert!(matches!(
        c.record_turn(s, Speaker::User, "still awake?"),
        Err(Error::SessionClosed(_))
    ));
    assert_eq!(c.unconsolidated().unwrap(), [s]);
    drop(c);

    let mut c = open_full(
        &f,
        sleeper(
            vec![vec![episode("concert night"), drift()]],
            Arc::default(),
        ),
        time,
    );
    let done = c.consolidate().unwrap();
    let [clanka_core::Consolidated::Slept(report)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert!(report.drifted.is_empty(), "already drifted this session");
    assert!(c.unconsolidated().unwrap().is_empty());
    assert_eq!(
        count(&raw(c.db_path(), "k"), "SELECT count(*) FROM drift_events"),
        1
    );
}

#[test]
fn threads_left_open_escalate_with_persistence_up_to_vivid() {
    let f = fixture(); // persistence 0.7: one level per 2 sessions open
    let combos = [
        "laura",
        "concert",
        "dad",
        "laura concert",
        "laura dad",
        "concert dad",
        "laura concert dad",
    ];
    let nights = combos
        .iter()
        .map(|t| vec![episode(&format!("night of {t}"))])
        .collect();
    let mut c = open_full(&f, sleeper(nights, Arc::default()), clock());

    let mut s = c.open_session().unwrap();
    let thread = |c: &mut Companion, text: &str| {
        let mut d = MemoryDraft::new(MemoryType::OpenThread, Level::Faint, text);
        d.urgency = Some(clanka_core::model::Urgency::Simmering);
        c.write(Actor::Writer, &d).unwrap()
    };
    let open = thread(&mut c, "Why did Sam skip dinner with Sam's dad?");
    let closed = thread(&mut c, "Did Laura call Sam at midnight?");
    c.resolve_thread(Actor::Writer, closed).unwrap();

    let mut levels = Vec::new();
    for night in 0..combos.len() {
        if night > 0 {
            s = c.open_session().unwrap();
        }
        c.sleep(s).unwrap();
        levels.push(c.memory(open).unwrap().level);
    }
    use Level::*;
    assert_eq!(levels, [Faint, Faint, Normal, Normal, Vivid, Vivid, Vivid]);
    assert_eq!(
        c.memory(closed).unwrap().level,
        Faint,
        "a resolved thread stays where it was"
    );
}

#[test]
fn hot_threads_left_alone_cool_to_simmering() {
    use clanka_core::model::Urgency::{Hot, Simmering};
    let f = fixture();
    // A soul that forgets and forgives: a hot thread cools after 4 conversations.
    let soul = soul_text(f.id, 0.7, &["Honesty over comfort"]);
    std::fs::write(
        &f.soul,
        soul.replace("persistence = 0.7", "persistence = 0.0"),
    )
    .unwrap();
    let combos = [
        "laura",
        "concert",
        "dad",
        "laura concert",
        "laura dad",
        "concert dad",
    ];
    let nights = combos
        .iter()
        .map(|t| vec![episode(&format!("night of {t}"))])
        .collect();
    let time = clock();
    let mut c = open_full(&f, sleeper(nights, Arc::default()), time.clone());
    let thread = |c: &mut Companion, text: &str, urgency| {
        let mut d = MemoryDraft::new(MemoryType::OpenThread, Level::Normal, text);
        d.urgency = Some(urgency);
        c.write(Actor::Writer, &d).unwrap()
    };

    let mut s = c.open_session().unwrap();
    let old = thread(&mut c, "Why did Sam skip dinner?", Hot);
    let quiet = thread(&mut c, "Who took the concert tickets?", Simmering);
    let mut later = None;
    let mut before_cooling = 0;
    let mut urgencies = Vec::new();
    for night in 0..combos.len() {
        if night > 0 {
            s = c.open_session().unwrap();
        }
        if night == 4 {
            before_cooling = time.load(Ordering::SeqCst);
        }
        if night == 2 {
            later = Some(thread(&mut c, "Whether Sam's dad calls back", Hot));
        }
        c.sleep(s).unwrap();
        urgencies.push(c.memory(old).unwrap().urgency.unwrap());
    }
    // The conversation it was written in doesn't count.
    assert_eq!(urgencies, [Hot, Hot, Hot, Hot, Simmering, Simmering]);
    assert!(
        c.memory(old).unwrap().resolved_at.is_none(),
        "cooled, not closed"
    );
    assert_eq!(c.memory(later.unwrap()).unwrap().urgency, Some(Hot));
    assert_eq!(c.memory(quiet).unwrap().urgency, Some(Simmering));

    // A rollback to before that sleep heats it again, and says so first.
    c.set_frozen(true).unwrap();
    assert_eq!(c.rollback_plan(before_cooling).unwrap().reopened, [old]);
    assert_eq!(c.rollback_to(before_cooling).unwrap().reopened, [old]);
    assert_eq!(c.memory(old).unwrap().urgency, Some(Hot));
    assert_eq!(c.memory(quiet).unwrap().urgency, Some(Simmering));
}

fn parting(f: &common::Fixture, time: &Arc<AtomicI64>, valence: f64, warmth: f64) -> Companion {
    let mut c = open_full(f, |_: &LlmRequest| LlmResponse::default(), time.clone());
    let s = c.open_session().unwrap();
    let mood = Mood {
        valence,
        energy: 0.0,
        warmth,
        cause: "Last night".into(),
    };
    c.set_mood(Actor::Writer, &mood).unwrap();
    c.end_session(s, SessionEnd::Sleep).unwrap();
    c
}

fn warmth(c: &Companion) -> (f64, Option<f64>) {
    let ctx = c.assemble("Hi", 10_000, &Ranking::default()).unwrap();
    (ctx.mood.unwrap().warmth, ctx.time_away.map(|t| t.hours))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn time_away_warms_or_cools_the_companion_and_fades_as_you_talk() {
    let f = fixture(); // time_sense = true
    let time = clock();
    let mut c = parting(&f, &time, 0.5, 0.2);
    assert_eq!(warmth(&c), (0.2, None), "no gap yet");

    time.fetch_add(48 * HOUR, Ordering::SeqCst);
    let (w, hours) = warmth(&c);
    assert!(
        close(w, 0.2 + 0.3 * 48.0 / 72.0) && close(hours.unwrap(), 48.0),
        "{w} {hours:?}"
    );

    let s = c.open_session().unwrap();
    for _ in 0..2 {
        c.record_turn(s, Speaker::User, "hey").unwrap();
    }
    assert!(
        close(warmth(&c).0, 0.2 + 0.1),
        "half faded after 2 of 4 messages"
    );
    for _ in 0..2 {
        c.record_turn(s, Speaker::User, "hey").unwrap();
    }
    assert_eq!(warmth(&c), (0.2, None), "gone after 4");
}

/// Sleep settles the mood after the goodnight has ended the session; that mood
/// is how they parted, and a mood from the conversation since is not.
#[test]
fn the_mood_written_after_goodnight_is_how_they_parted() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, |_: &LlmRequest| LlmResponse::default(), time.clone());
    let s = c.open_session().unwrap();
    c.end_session(s, SessionEnd::Sleep).unwrap();
    time.fetch_add(60_000, Ordering::SeqCst);
    let mood = |valence: f64| Mood {
        valence,
        energy: 0.0,
        warmth: 0.2,
        cause: "Settled".into(),
    };
    c.set_mood(Actor::Sleep, &mood(0.5)).unwrap();

    time.fetch_add(72 * HOUR, Ordering::SeqCst);
    assert!(close(warmth(&c).0, 0.5), "warmer: {:?}", warmth(&c));

    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "hey").unwrap();
    time.fetch_add(60_000, Ordering::SeqCst);
    c.set_mood(Actor::Writer, &mood(-0.5)).unwrap();
    assert!(
        close(warmth(&c).0, 0.2 + 0.3 * 0.75),
        "still the parting's, not tonight's: {:?}",
        warmth(&c)
    );
}

#[test]
fn a_bad_parting_cools_the_companion_but_never_past_the_floor() {
    let f = fixture();
    let time = clock();
    let c = parting(&f, &time, -0.5, -0.2);
    time.fetch_add(100 * HOUR, Ordering::SeqCst);
    assert!(close(warmth(&c).0, -0.3), "{:?}", warmth(&c));

    let g = fixture();
    std::fs::write(
        &g.soul,
        soul_text(g.id, 0.7, &["Honesty"]).replace("time_sense = true", "time_sense = false"),
    )
    .unwrap();
    let time = clock();
    let c = parting(&g, &time, 0.5, 0.2);
    time.fetch_add(100 * HOUR, Ordering::SeqCst);
    assert_eq!(
        warmth(&c),
        (0.2, None),
        "a soul without time sense doesn't notice"
    );
}

/// What the companion knows about the user is the user's. A name from its own
/// life goes in only once the user has said it; until then the write is
/// refused and the night goes on without it.
#[test]
fn about_user_never_borrows_from_the_companions_own_life() {
    let f = fixture();
    std::fs::write(
        &f.soul,
        soul_text(f.id, 0.7, &["Honesty over comfort"]).replace(
            "# Nova\n",
            "# Nova\n\nYou run a shop with your friend Jonas.\n",
        ),
    )
    .unwrap();
    let time = clock();
    let section = |section: &str, content: &str| {
        call(
            "write_section",
            json!({ "section": section, "content": content }),
        )
    };
    let mut c = open_full(
        &f,
        sleeper(
            vec![vec![
                episode("A quiet one about a concert"),
                section("about_user", "Runs a shop with Jonas"),
                section("relationship", "He'd get on with Jonas"),
            ]],
            Arc::default(),
        ),
        time.clone(),
    );

    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "I run a shop too").unwrap();
    c.record_turn(s, Speaker::Companion, "No way.").unwrap();
    let report = c.sleep(s).unwrap();
    assert_eq!(
        report.rounds, 1,
        "a refused section stays as it was and costs no second round"
    );
    assert_eq!(c.section(Section::AboutUser).unwrap(), None);
    assert_eq!(
        c.section(Section::Relationship).unwrap().as_deref(),
        Some("He'd get on with Jonas"),
        "the relationship is the companion's to tell"
    );

    drop(c);
    time.fetch_add(HOUR, Ordering::SeqCst);
    let mut c = open_full(
        &f,
        sleeper(
            vec![vec![
                episode("His dad has a Jonas too"),
                section("about_user", "Has a mate called Jonas"),
            ]],
            Arc::default(),
        ),
        time,
    );
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "my mate jonas says hi")
        .unwrap();
    c.record_turn(s, Speaker::Companion, "Another Jonas!")
        .unwrap();
    let report = c.sleep(s).unwrap();
    assert_eq!(report.rounds, 1);
    assert_eq!(
        c.section(Section::AboutUser).unwrap().as_deref(),
        Some("Has a mate called Jonas")
    );
}

#[test]
fn a_long_episode_is_a_retelling_and_goes_back_to_be_shortened() {
    let f = fixture();
    let long = ["word"; 56].join(" ");
    let mut c = open_full(
        &f,
        move |r: &LlmRequest| LlmResponse {
            text: String::new(),
            tool_calls: if r.messages.len() == 1 {
                vec![episode(&long)]
            } else {
                vec![episode("A good night, and I said so.")]
            },
        },
        clock(),
    );
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "Night").unwrap();
    c.record_turn(s, Speaker::Companion, "Night, Sam").unwrap();

    let report = c.sleep(s).unwrap();
    assert_eq!(report.rounds, 2, "the short episode was taken on the retry");
    assert_eq!(
        c.memory(report.episode).unwrap().interpretation,
        "A good night, and I said so."
    );
}

/// A session can outgrow the model's window; the prompt then carries the
/// latest turns and says how many it left out, and no turn runs on forever.
#[test]
fn a_long_night_is_told_from_its_latest_turns() {
    let f = fixture();
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let night = vec![episode("We talked until the birds started.")];
    let mut c = open_full(&f, sleeper(vec![night], prompts.clone()), clock());
    // Sleep reads as much of the night as the conversation's allowance.
    c.set_session_tokens(24_000).unwrap();
    let session = c.open_session().unwrap();
    let filler = "word ".repeat(600); // 3000 characters, about 1000 tokens
    for i in 0..40 {
        let said = format!("turn {i} {filler}");
        c.record_turn(session, Speaker::User, &said).unwrap();
    }
    let pasted = format!("pasted {}", "x".repeat(50_000));
    c.record_turn(session, Speaker::User, &pasted).unwrap();
    c.record_turn(session, Speaker::Companion, "the last word")
        .unwrap();
    c.sleep(session).unwrap();

    let prompt = prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("turn 39 ") && prompt.contains("the last word"));
    assert!(!prompt.contains("turn 0 "));
    assert!(
        prompt.contains("turns before this are left out"),
        "{prompt}"
    );
    // 42 000 tokens of turns went in; what is left fits the allowance and its framing.
    let tokens = clanka_core::context::estimate_tokens(&prompt);
    assert!(tokens <= 24_000 + 500, "{tokens}");
    assert!(prompt.contains("xxx […]") && !prompt.contains(&"x".repeat(7000)));
}

/// A long night brings up more memories than one reply can drift alongside
/// the episode, the mood and the sections. Sleep offers the ones that would
/// shift most, and a text-only reply past the limit still ends the night: the
/// first actions run and the rest are refused, instead of the whole reply.
#[test]
fn a_long_night_offers_a_few_drifts_and_a_long_reply_still_sleeps() {
    let f = fixture();
    let time = clock();
    let mut c = open_full(&f, |_: &LlmRequest| LlmResponse::default(), time.clone());
    // The test embedder tells texts apart only by their keywords, so ten
    // distinct memories are five keyword sets in two types.
    let sets = ["laura", "concert", "dad", "laura concert", "concert dad"];
    let ids: Vec<i64> = [MemoryType::Episode, MemoryType::PersonaNote]
        .into_iter()
        .flat_map(|kind| sets.map(move |set| (kind, set)))
        .map(|(kind, set)| write(&mut c, kind, Level::Faint, &format!("Old {set} night")))
        .collect();
    time.fetch_add(HOUR, Ordering::SeqCst);
    let s = c.open_session().unwrap();
    c.record_turn(s, Speaker::User, "So many concerts").unwrap();
    c.record_turn(s, Speaker::Companion, "Too many.").unwrap();
    c.mark_recalled(s, &ids).unwrap();
    drop(c);

    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = prompts.clone();
    let mut actions = vec![json!({ "tool": "write_episode",
        "arguments": { "interpretation": "A long night of old songs." } })];
    actions.extend((0..25).map(|_| {
        json!({ "tool": "settle_mood", "arguments":
            { "valence": 0.2, "energy": -0.4, "warmth": 0.5, "cause": "Tired of concerts" } })
    }));
    let reply = json!({ "actions": actions }).to_string();
    let mut c = open_text_only(&f, move |r: &LlmRequest| {
        seen.lock().unwrap().push(r.messages[0].content.clone());
        LlmResponse {
            text: if r.messages.len() == 1 {
                reply.clone()
            } else {
                String::new()
            },
            tool_calls: Vec::new(),
        }
    });
    let report = c.sleep(s).unwrap();
    assert_eq!(report.rounds, 1, "the calls past the limit end the pass");
    assert_eq!(c.memory(report.episode).unwrap().kind, MemoryType::Episode);
    assert_ne!(c.open_session().unwrap(), s, "the night ended");
    let prompt = prompts.lock().unwrap()[0].clone();
    let offered = ids
        .iter()
        .filter(|id| prompt.contains(&format!("#{id} [")))
        .count();
    assert_eq!(offered, clanka_core::sleep::MAX_DRIFTS);
}

/// A night too large for the model fails its call; sleep tries once more
/// with half of it instead of failing every retry.
#[test]
fn a_failed_call_is_tried_once_more_with_half_the_night() {
    let f = fixture();
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = prompts.clone();
    let mut c = open_fallible(&f, move |r: &LlmRequest| {
        let mut seen = seen.lock().unwrap();
        if r.messages.len() > 1 {
            return Ok(LlmResponse::default());
        }
        seen.push(r.messages[0].content.clone());
        if seen.len() == 1 {
            return Err(Error::Llm("context length exceeded".into()));
        }
        Ok(LlmResponse {
            text: String::new(),
            tool_calls: vec![episode("A long talk.")],
        })
    });
    c.set_session_tokens(4_000).unwrap();
    let s = c.open_session().unwrap();
    for i in 0..10 {
        c.record_turn(
            s,
            Speaker::User,
            &format!("turn {i} {}", "word ".repeat(300)),
        )
        .unwrap();
    }
    c.sleep(s).unwrap();
    let prompts = prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    let tokens = |p: &str| clanka_core::context::estimate_tokens(p);
    assert!(
        tokens(&prompts[0]) > 3_000 && tokens(&prompts[1]) < 2_500,
        "{} then {}",
        tokens(&prompts[0]),
        tokens(&prompts[1])
    );
    assert!(prompts[1].contains("turn 9 ") && !prompts[1].contains("turn 5 "));
}
