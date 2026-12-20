//! Made-up data for the scenes (`--scene NAME`) and the tests: this Mac with
//! four companions and Kestrel open, and three other machines, one too old for
//! `clanka rpc`, one that cannot be reached, one on another protocol. Nothing
//! here starts a process.

use crate::actions;
use crate::editor::{Edit, EditState, Target};
use crate::rpc::Ended;
use crate::state::{
    Adding, App, Asking, Chores, CompanionKey, Creating, Data, Drafting, Exporting, Importing,
    Link, LoreAsking, LorePage, Machine, MoveStep, Moving, Open, Period, RecallCheck, Removal,
    Repair, Selected, SettingsTab, Tab, Tics, TidyPage, ToolboxTab,
};
use crate::update::{Checked, Step, Update};
use clanka_protocol::model::{
    Anchored, Check, Chore, ChoreState, Deletion, Detail, EvalCase, EvalReport, EvalText,
    ExportRemoved, Exported, FactIssue, FileText, Found, Imported, Level, LineKind, Lint, Listed,
    LoreEntry, LoreIndex, LoreLine, LoreLint, LoreListed, LoreNote, Memory, MemoryType,
    MemoryVersion, ModelState, Mood, Overview, Provenance, Recalled, ReplyTics, RestorePlan,
    Rollback, RollbackPlan, Section, SectionHistory, SectionVersion, Session, Snapshot,
    SnapshotReason, SourceTurn, Speaker, Status, StruckBy, Tic, TicKind, TidyHead, TidyReport,
    TidySection, TidyStep, Urgency, WriteEntry,
};
use clanka_protocol::{Greeting, Progress};
use rune::TextEdit;
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// 2026-12-02T09:00:00 UTC.
pub const NOW: i64 = 1_796_202_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

pub const KESTREL: Uuid = Uuid::from_u128(0x0193_5a1e_7c42_7d10_9b3e_21f4_c8a0_e5d1);
pub const WREN: Uuid = Uuid::from_u128(0x0193_5a1f_02aa_7e33_8c11_5d6f_0b9a_2c74);
const MIRA: Uuid = Uuid::from_u128(0x0193_6b20_11c8_7a05_a4d2_9e8b_7c6d_5e3f);
const LISETTE: Uuid = Uuid::from_u128(0x0193_7c31_9d04_7b61_b0e9_3f2a_1d8c_4b06);
pub const SOUL: &str = "/Users/jfa/Library/Application Support/clanka/kestrel.md";

pub fn greeting(protocol: u32, clanka: &str) -> Greeting {
    Greeting {
        protocol,
        clanka: clanka.into(),
        os: "macos".into(),
        arch: "aarch64".into(),
        hermes: true,
    }
}

pub fn listed() -> Vec<Listed> {
    let soul = |name: &str| format!("/Users/jfa/Library/Application Support/clanka/{name}.md");
    let one = |id, name: &str, bytes| Listed {
        soul: soul(&name.to_lowercase()),
        id: Some(id),
        name: Some(name.into()),
        db_bytes: bytes,
        error: None,
    };
    vec![
        one(KESTREL, "Kestrel", Some(4_718_592)),
        one(WREN, "Wren", Some(1_258_291)),
        one(MIRA, "Mira", Some(802_816)),
        one(LISETTE, "Lisette", None),
    ]
}

pub fn overview() -> Overview {
    let version = |id, content: &str, at| SectionVersion {
        id,
        content: content.into(),
        persona_hash: "9f2c41d0aa".into(),
        created_at: at,
    };
    Overview {
        id: KESTREL,
        name: "Kestrel".into(),
        soul: SOUL.into(),
        frozen: false,
        ooc: false,
        archived: false,
        persona_changed: false,
        session: Session::Conversation,
        nights_waiting: 1,
        mood: Some(Mood {
            valence: 0.4,
            energy: -0.2,
            warmth: 0.7,
            cause: "Glad the concert went well, a little tired after a long talk about the move."
                .into(),
        }),
        note: Some("Ask whether the landlord answered about the deposit.".into()),
        sections: vec![
            SectionHistory {
                name: Section::AboutUser,
                versions: vec![
                    version(
                        1,
                        "Works on databases. Plays the cello badly and happily.",
                        NOW - 40 * DAY,
                    ),
                    version(
                        4,
                        "Works on storage engines and is moving to Lisbon in January. Plays the \
                         cello in a community orchestra and gets nervous before concerts.",
                        NOW - 3 * DAY,
                    ),
                ],
            },
            SectionHistory {
                name: Section::Relationship,
                versions: vec![version(
                    2,
                    "We talk most evenings. They like being teased about their tempo.",
                    NOW - 20 * DAY,
                )],
            },
        ],
        model: Some("claude-sonnet-4-5".into()),
    }
}

fn memory(
    id: i64,
    kind: MemoryType,
    level: Level,
    text: &str,
    facts: Value,
    days_ago: i64,
) -> Memory {
    let facts: Map<String, Value> = facts.as_object().cloned().unwrap_or_default();
    Memory {
        id,
        kind,
        level,
        facts,
        interpretation: text.into(),
        status: Status::Active,
        superseded_by: None,
        occurred_at: None,
        persona_hash: "9f2c41d0aa".into(),
        strength: Some(0.62),
        urgency: None,
        resolved_at: None,
        valence: Some(0.3),
        dreamt: false,
        recall_count: 3,
        last_recalled_session: Some(40),
        source_turns: vec![id * 10, id * 10 + 1],
        created_at: NOW - days_ago * DAY,
        updated_at: NOW - days_ago * DAY,
    }
}

pub fn memories() -> Vec<Memory> {
    use Level::*;
    use MemoryType::*;
    let mut all = vec![
        memory(
            1,
            UserFact,
            Seared,
            "They play the cello in a community orchestra.",
            json!({"instrument": "cello"}),
            60,
        ),
        memory(
            2,
            Preference,
            Normal,
            "They take their coffee black and strong.",
            json!({"coffee": "black"}),
            55,
        ),
        memory(
            3,
            Episode,
            Vivid,
            "The first rehearsal went badly; they laughed about it afterwards.",
            json!({}),
            30,
        ),
        memory(
            4,
            UserFact,
            Normal,
            "They live in Porto.",
            json!({"city": "Porto"}),
            28,
        ),
        memory(
            5,
            Relationship,
            Vivid,
            "We tease each other about tempo; it is our running joke.",
            json!({}),
            20,
        ),
        memory(
            6,
            Promise,
            Normal,
            "I promised to remind them to book the movers.",
            json!({"task": "book movers"}),
            12,
        ),
        memory(
            7,
            Episode,
            Vivid,
            "The concert on Saturday went well: the slow movement held together and their sister came.",
            json!({"day": "Saturday", "guest": "sister", "piece": "Elgar"}),
            3,
        ),
        memory(
            8,
            OpenThread,
            Normal,
            "Whether the landlord returns the deposit.",
            json!({}),
            2,
        ),
        memory(
            9,
            Opinion,
            Faint,
            "They find open-plan offices tiring.",
            json!({}),
            9,
        ),
        memory(
            10,
            UserFact,
            Normal,
            "They are moving to Lisbon in January.",
            json!({"city": "Lisbon", "month": "January"}),
            3,
        ),
        memory(
            11,
            PersonaNote,
            Faint,
            "I should ask fewer questions in a row.",
            json!({}),
            5,
        ),
        memory(
            12,
            OpenThread,
            Vivid,
            "How the new job's first week goes.",
            json!({}),
            1,
        ),
    ];
    all[3].status = Status::Superseded;
    all[3].superseded_by = Some(10);
    all[6].occurred_at = Some(NOW - 4 * DAY);
    all[6].updated_at = NOW - DAY;
    all[6].recall_count = 5;
    all[7].urgency = Some(Urgency::Hot);
    all[11].urgency = Some(Urgency::Simmering);
    all[8].dreamt = true;
    all[10].source_turns.clear();
    all
}

pub fn issues() -> Vec<FactIssue> {
    vec![
        FactIssue {
            memory: 7,
            fact: Some(("piece".into(), "Elgar".into())),
        },
        FactIssue {
            memory: 2,
            fact: None,
        },
    ]
}

pub fn detail() -> Detail {
    let version = |id, text: &str, reason: &str, days_ago, drift| MemoryVersion {
        id,
        interpretation: text.into(),
        level: Level::Vivid,
        persona_hash: "9f2c41d0aa".into(),
        reason: reason.into(),
        drift_magnitude: drift,
        created_at: NOW - days_ago * DAY,
    };
    let turn = |id, speaker, content: &str, hours_ago| SourceTurn {
        id,
        session: 41,
        speaker,
        content: content.into(),
        echo: false,
        created_at: NOW - 3 * DAY - hours_ago * HOUR,
        hidden: false,
    };
    Detail {
        versions: vec![
            version(
                31,
                "The concert on Saturday went well and their sister came.",
                "written",
                3,
                None,
            ),
            version(
                32,
                "The concert on Saturday went well: the slow movement held together and their sister came.",
                "drift",
                1,
                Some(0.18),
            ),
        ],
        turns: vec![
            turn(
                70,
                Speaker::User,
                "The concert was on Saturday! The slow movement actually held together.",
                2,
            ),
            turn(
                71,
                Speaker::Companion,
                "That's the part you were worried about. Who came?",
                2,
            ),
            turn(
                72,
                Speaker::User,
                "My sister came, she sat right at the front.",
                1,
            ),
        ],
    }
}

pub fn found() -> Found {
    let all = memories();
    let pick = |id: i64, relevance, score| Recalled {
        memory: all
            .iter()
            .find(|m| m.id == id)
            .expect("a fixture memory")
            .clone(),
        relevance,
        score,
    };
    Found {
        found: vec![
            pick(7, 0.82, 1.21),
            pick(3, 0.64, 0.88),
            pick(1, 0.51, 0.79),
        ],
        limit: 8,
        min_relevance: 0.35,
        min_score: 0.5,
    }
}

pub fn log() -> Vec<WriteEntry> {
    let entry =
        |id, actor: &str, action: &str, target: &str, target_id, payload, hours_ago| WriteEntry {
            id,
            actor: actor.into(),
            action: action.into(),
            target: target.into(),
            target_id,
            payload,
            created_at: NOW - hours_ago * HOUR,
        };
    vec![
        entry(
            101,
            "turn",
            "write_memory",
            "memory",
            Some(7),
            json!({"kind": "episode"}),
            72,
        ),
        entry(
            102,
            "turn",
            "set_mood",
            "mood",
            None,
            json!({"valence": 0.4}),
            71,
        ),
        entry(
            103,
            "night",
            "drift",
            "memory",
            Some(7),
            json!({"magnitude": 0.18}),
            24,
        ),
        entry(
            104,
            "turn",
            "write_memory",
            "memory",
            Some(12),
            json!({"kind": "open_thread"}),
            20,
        ),
        entry(
            105,
            "turn",
            "write_note",
            "note",
            None,
            json!({"chars": 52}),
            2,
        ),
    ]
}

pub fn rollback_plan() -> RollbackPlan {
    RollbackPlan {
        plan: Rollback {
            removed: vec![12],
            restored: vec![7],
            reopened: vec![],
            kept_seared: vec![],
            state_rows: 1,
        },
        seen: 105,
    }
}

/// Kestrel's snapshots, newest first.
pub fn snapshots() -> Vec<Snapshot> {
    let one = |at: i64, reason, bytes| Snapshot {
        name: format!(
            "{at}-{}.db",
            match reason {
                SnapshotReason::Manual => "manual",
                SnapshotReason::Tidy => "tidy",
                SnapshotReason::Restore => "restore",
                SnapshotReason::Export => "export",
            }
        ),
        taken_at: at,
        reason,
        bytes,
    };
    vec![
        one(1_796_407_371_000, SnapshotReason::Restore, 4_718_592),
        one(1_796_320_800_000, SnapshotReason::Tidy, 4_620_288),
        one(1_796_247_612_000, SnapshotReason::Manual, 4_521_984),
        one(1_795_600_000_000, SnapshotReason::Export, 3_801_088),
    ]
}

pub fn deletion() -> Deletion {
    Deletion {
        turns: vec![30, 31],
        restored: vec![],
        snapshots: vec![],
    }
}

pub fn lint() -> Lint {
    Lint {
        valid: true,
        core_values: 3,
        chat_tokens: 512,
        memory_tokens: 1840,
        warnings: vec!["core value \"Be kind\" may be too vague to defend".into()],
        notes: vec![
            "clipped fragments, once: \"Short. Dry. Warm underneath.\". Fine once; a shape \
             the persona repeats is one its companion copies"
                .into(),
        ],
    }
}

pub fn persona() -> String {
    "# Kestrel\n\nYou are Kestrel, thirty-four, a ferry engineer on the night crossing to the \
     islands. You keep a notebook of engine sounds and you are learning Portuguese badly.\n\n\
     ## How you talk\n\n- Short. Dry. Warm underneath.\n- One question at most, and never the \
     last thing you say.\n\n## Core values\n\n- You tell the truth, even when it stings.\n- \
     You never pretend to be someone you're not.\n- Be kind.\n\n\
     You are talking, not interviewing: your last sentence is a statement, not a question."
        .into()
}

pub fn kestrel() -> CompanionKey {
    CompanionKey {
        machine: crate::machines::THIS_MAC.into(),
        companion: KESTREL,
    }
}

/// Kestrel opened with everything read.
pub fn open_kestrel() -> Open {
    let mut open = Open::new(kestrel(), "Kestrel");
    open.overview = Data::ready(overview());
    open.memories = Data::ready(memories());
    open.issues = Data::ready(issues());
    open.log = Data::ready(log());
    open.lint = Data::ready(lint());
    open.persona = Data::ready(persona());
    open.refilter();
    open
}

/// The machines as a scene shows them: this Mac connected, and three others.
pub fn machines(app: &mut App) {
    let mac = &mut app.machines[0];
    mac.link = Link::Connected(greeting(clanka_protocol::PROTOCOL, "0.6.0"));
    mac.companions = Data::ready(listed());
    mac.model = Data::ready(model_state(&[]));
    let mut pi = Machine::new("pi", true);
    pi.link = Link::Mismatch(actions::mismatch("pi", &greeting(0, "0.5.9")));
    let mut old = Machine::new("oci-box", true);
    let ended = Ended {
        status: Some(2),
        stderr: vec![
            "error: unrecognized subcommand 'rpc'".into(),
            "Usage: clanka <COMMAND>".into(),
            "For more information, try '--help'.".into(),
        ],
    };
    old.link = Link::Failed(actions::failure("oci-box", &ended, false));
    let mut nas = Machine::new("nas", true);
    let ended = Ended {
        status: Some(255),
        stderr: vec!["jfa@nas.local: Permission denied (publickey,password).".into()],
    };
    nas.link = Link::Failed(actions::failure("nas", &ended, false));
    app.machines.extend([old, nas, pi]);
}

fn base(app: &mut App) {
    machines(app);
    app.selected = Some(Selected::Companion(kestrel()));
    app.open = Some(open_kestrel());
}

fn open(app: &mut App) -> &mut Open {
    app.open.as_mut().expect("the scene opened Kestrel")
}

/// Kestrel's Soul tab, its persona edited when `changed`.
fn soul(app: &mut App, changed: bool) {
    base(app);
    app.tab = Tab::Soul;
    if let Some(o) = open(app).overview.value.as_mut() {
        o.persona_changed = changed;
    }
}

/// An edit of Kestrel's soul.md in `state`, as a scene shows it: no file.
fn editing(app: &mut App, state: EditState) {
    soul(app, false);
    let mut edit = Edit::new(
        crate::machines::THIS_MAC.into(),
        Target::Soul(KESTREL),
        "Kestrel's soul.md".into(),
        state,
    );
    edit.how = "zed --wait".into();
    edit.saves = 2;
    app.editing = Some(edit);
}

fn doctor(app: &mut App, frozen: bool) {
    base(app);
    app.doctor.insert(kestrel());
    if let Some(o) = open(app).overview.value.as_mut() {
        o.frozen = frozen;
    }
}

/// A named state for `--scene`, made from the first state.
type Scene = (&'static str, fn(&mut App));

pub const SCENES: &[Scene] = &[
    ("overview", base),
    ("memories", |app| {
        base(app);
        app.tab = Tab::Memories;
        let o = open(app);
        o.opened = Some(7);
        o.detail = Data::ready(detail());
    }),
    ("ooc", |app| {
        base(app);
        app.tab = Tab::Memories;
        let o = open(app);
        if let Some(o) = o.overview.value.as_mut() {
            o.frozen = true;
            o.ooc = true;
        }
        o.opened = Some(7);
        let mut detail = detail();
        if let Some(t) = detail.turns.last_mut() {
            t.hidden = true;
        }
        o.detail = Data::ready(detail);
    }),
    ("recall", |app| {
        base(app);
        app.tab = Tab::Recall;
        let o = open(app);
        o.query = TextEdit::new("how was the concert");
        o.asked = "how was the concert".into();
        o.found = Data::ready(found());
    }),
    ("log", |app| {
        base(app);
        app.tab = Tab::Log;
    }),
    ("doctor-off", |app| {
        base(app);
        app.tab = Tab::Doctor;
    }),
    ("doctor-on", |app| {
        doctor(app, false);
        app.tab = Tab::Doctor;
    }),
    ("doctor-frozen", |app| {
        doctor(app, true);
        app.tab = Tab::Doctor;
        open(app).repair = Repair::done(
            "Frozen: nothing writes to this memory until you unfreeze.",
            Vec::new(),
        );
    }),
    ("snapshots", |app| {
        doctor(app, true);
        app.tab = Tab::Doctor;
        open(app).snapshots = Data::ready(snapshots());
        open(app).repair = Repair::Done {
            summary: "Restored the snapshot of 2026-12-02T21:40:12 UTC. It stays frozen: \
                      unfreeze when you are done."
                .into(),
            notes: vec![
                "What it replaced is kept as the snapshot of 2026-12-04T18:02:51 UTC, to go \
                 back to."
                    .into(),
            ],
            gateway: true,
        };
    }),
    ("restore-ask", |app| {
        doctor(app, true);
        app.tab = Tab::Doctor;
        let snapshot = snapshots()[2].clone();
        open(app).snapshots = Data::ready(snapshots());
        open(app).asking = Some(Asking::Restore {
            plan: Data::ready(RestorePlan {
                snapshot: snapshot.clone(),
                memories: 6,
                turns: 41,
                writes: 19,
            }),
            snapshot,
            typed: TextEdit::new("Kes"),
        });
    }),
    ("gateway-ask", |app| {
        doctor(app, true);
        app.tab = Tab::Doctor;
        open(app).snapshots = Data::ready(snapshots());
        app.gateway = Some(crate::state::Restarting {
            machine: crate::machines::THIS_MAC.into(),
            done: Data::default(),
        });
    }),
    ("ticked", |app| {
        doctor(app, true);
        app.tab = Tab::Memories;
        open(app).ticked.extend([7, 9, 11]);
    }),
    ("delete", |app| {
        doctor(app, false);
        app.tab = Tab::Memories;
        let o = open(app);
        o.ticked.extend([3, 7]);
        o.asking = Some(Asking::Delete {
            ids: vec![3, 7],
            plan: Data::ready(deletion()),
        });
    }),
    ("reread", |app| {
        doctor(app, true);
        app.tab = Tab::Memories;
        let o = open(app);
        o.ticked.extend([7, 9, 1, 11]);
        o.asking = Some(Asking::Reread { ids: vec![7, 9] });
    }),
    ("rereading", |app| {
        doctor(app, true);
        app.tab = Tab::Memories;
        open(app).repair = Repair::running("Re-reading 2 memories", 9, true);
    }),
    ("rollback", |app| rollback(app, "")),
    ("rollback-named", |app| rollback(app, "Kestrel")),
    ("rollback-refused", |app| {
        doctor(app, true);
        app.tab = Tab::Log;
        open(app).repair = Repair::failed(
            "The repair did not go through",
            "The memory was written to after this rollback was worked out. Look at what it \
             would do now.",
        );
    }),
    ("soul", |app| soul(app, false)),
    ("soul-changed", |app| soul(app, true)),
    ("soul-editing", |app| editing(app, EditState::Open)),
    // The file changed on the machine since the edit began: no save can get past it.
    ("soul-kept", |app| {
        editing(
            app,
            EditState::Kept {
                file: format!("{EDITS}/This-Mac-{KESTREL}.md").into(),
                stale: true,
            },
        )
    }),
    ("draft", |app| {
        base(app);
        let mut d = Drafting::new(crate::machines::THIS_MAC);
        d.name = TextEdit::new("Mara");
        d.brief = TextEdit::new(
            "A night-shift radiographer in a coastal town, forty, dry and kind; she keeps \
             bees on the hospital roof.",
        );
        app.drafting = Some(d);
    }),
    ("draft-failed", |app| {
        base(app);
        let mut d = Drafting::new(crate::machines::THIS_MAC);
        d.name = TextEdit::new("Mara");
        d.brief = TextEdit::new("A night-shift radiographer in a coastal town.");
        d.error = Some(
            "no model configured to write the soul; add a [model] section to \
             /Users/jfa/Library/Application Support/clanka/config.toml"
                .into(),
        );
        app.drafting = Some(d);
    }),
    ("add-menu", |app| {
        base(app);
        app.add_menu = Some(crate::machines::THIS_MAC.into());
    }),
    ("new-companion", |app| {
        base(app);
        let mut c = Creating::new(crate::machines::THIS_MAC);
        c.name = TextEdit::new("Mara");
        c.own = true;
        c.body = TextEdit::new(
            "# Mara\n\nA night-shift radiographer in a coastal town, forty, dry and kind. She \
             keeps bees on the hospital roof and talks about them more than about herself.",
        );
        app.creating = Some(c);
    }),
    ("export", |app| {
        base(app);
        app.exporting = Some(Exporting {
            key: kestrel(),
            name: "Kestrel".into(),
            dir: TextEdit::new("~/kestrel-export"),
            running: None,
            error: None,
            to: None,
        });
    }),
    ("exported", |app| {
        base(app);
        let status = actions::exported_status(
            app,
            crate::machines::THIS_MAC,
            &Exported {
                dir: "/Users/jfa/kestrel-export".into(),
                name: "Kestrel".into(),
                id: KESTREL,
                lore: vec!["ashford/manor".into()],
                lore_dir: LORE.into(),
            },
        );
        open(app).repair = status;
    }),
    ("move-ask", |app| {
        base(app);
        oci_box_connected(app);
        app.exporting = Some(Exporting {
            key: kestrel(),
            name: "Kestrel".into(),
            dir: TextEdit::new("~/kestrel-export"),
            running: None,
            error: None,
            to: Some("oci-box".into()),
        });
    }),
    ("moving", |app| {
        base(app);
        oci_box_connected(app);
        let mut m = moving();
        m.at = 3;
        app.moving = Some(m);
    }),
    ("moved", |app| {
        base(app);
        oci_box_connected(app);
        let mut m = moving();
        m.at = m.steps.len();
        m.imported = Some(imported(Check::Opened));
        m.thawed = Some(Ok(()));
        let gone = || {
            Ok(ExportRemoved {
                left: Vec::new(),
                kept: None,
            })
        };
        m.removed = vec![
            ("oci-box".into(), gone()),
            (crate::machines::THIS_MAC.into(), gone()),
        ];
        app.moving = Some(m);
    }),
    ("move-failed", |app| {
        base(app);
        oci_box_connected(app);
        let mut m = moving();
        m.at = 4;
        m.failed =
            Some("It was not imported: oci-box already has a companion with this ID.".into());
        m.unfroze = Some(Ok(()));
        app.moving = Some(m);
    }),
    ("import", |app| {
        base(app);
        app.importing = Some(Importing::new("oci-box", "~/kestrel-export"));
    }),
    ("imported", |app| {
        base(app);
        let mut i = Importing::new("oci-box", "~/kestrel-export");
        i.from = "/home/jfa/kestrel-export".into();
        i.imported = Some(imported(Check::Reembed {
            stored: "bge-small-en-v1.5".into(),
        }));
        app.importing = Some(i);
    }),
    ("import-remove", |app| {
        base(app);
        let mut i = Importing::new("oci-box", "~/kestrel-export");
        i.from = "/home/jfa/kestrel-export".into();
        i.imported = Some(imported(Check::Opened));
        i.removal = Removal::Asking;
        app.importing = Some(i);
    }),
    ("toolbox", |app| {
        base(app);
        app.selected = Some(Selected::Toolbox);
        app.tics = Some(Tics {
            reply: TextEdit::new(
                "That isn't fear. That's the tide coming in. Few words. Hard ones. No \
                 speeches. The sea keeps what it takes.",
            ),
            found: Data::ready(vec![ReplyTics {
                tics: vec![
                    Tic {
                        kind: TicKind::Negation,
                        quote: "That isn't fear. That's the tide coming in.".into(),
                    },
                    Tic {
                        kind: TicKind::Fragments,
                        quote: "Few words. Hard ones. No speeches.".into(),
                    },
                    Tic {
                        kind: TicKind::Maxim,
                        quote: "The sea keeps what it takes.".into(),
                    },
                ],
            }]),
        });
        // As the Toolbox opens on Kestrel: nothing checked yet.
        app.recall_check = Some(RecallCheck {
            machine: crate::machines::THIS_MAC.into(),
            companion: Some(KESTREL),
            cases: TextEdit::new(""),
            report: Data::default(),
            error: None,
        });
    }),
    ("toolbox-eval", |app| {
        base(app);
        app.selected = Some(Selected::Toolbox);
        app.toolbox_tab = ToolboxTab::Recall;
        app.tics = Some(Tics {
            reply: TextEdit::new(""),
            found: Data::default(),
        });
        let hit = |text: &str, rank| EvalText {
            text: text.into(),
            rank,
        };
        app.recall_check = Some(RecallCheck {
            machine: crate::machines::THIS_MAC.into(),
            companion: Some(KESTREL),
            cases: TextEdit::new(
                "[[case]]\nquery = \"how was the concert\"\nexpect = [\"Laura\", \"concert\"]\n\
                 reject = [\"dentist\"]\n\n[[case]]\nquery = \"when is the move\"\n\
                 expect = [\"Lisbon\", \"January\"]\n",
            ),
            report: Data::ready(EvalReport {
                cases: vec![
                    EvalCase {
                        query: "how was the concert".into(),
                        recalled: 6,
                        expected: vec![hit("Laura", Some(1)), hit("concert", Some(2))],
                        unwanted: vec![hit("dentist", Some(5))],
                    },
                    EvalCase {
                        query: "when is the move".into(),
                        recalled: 4,
                        expected: vec![hit("Lisbon", Some(2)), hit("January", None)],
                        unwanted: Vec::new(),
                    },
                ],
                found: 3,
                expected: 4,
                mean_rank: 0.5,
                unwanted: 1,
            }),
            error: None,
        });
    }),
    ("lore", |app| lore_page(app, None)),
    ("lore-entry", |app| lore_page(app, Some("ashford/manor"))),
    ("lore-editing", |app| {
        lore_page(app, Some("ashford/manor"));
        let mut edit = Edit::new(
            crate::machines::THIS_MAC.into(),
            Target::Lore("ashford/manor".into()),
            "the entry ashford/manor".into(),
            EditState::Refused(
                "not a valid entry: TOML parse error at line 2, column 7: expected `=`; the \
                 entry is unchanged"
                    .into(),
            ),
        );
        edit.file = Some(format!("{EDITS}/This-Mac-lore.ashford.manor.md").into());
        app.editing = Some(edit);
    }),
    ("strike", |app| {
        lore_page(app, Some("ashford/manor"));
        let line = lore_entry().lines[0].clone();
        lore(app).asking = Some(LoreAsking::Strike {
            entry: "ashford/manor".into(),
            line,
        });
    }),
    ("lore-new", |app| {
        lore_page(app, None);
        lore(app).asking = Some(LoreAsking::New {
            id: TextEdit::new("ashford/chapel"),
            title: TextEdit::new(""),
        });
    }),
    ("redigest", |app| {
        lore_page(app, Some("ashford/manor"));
        lore(app).asking = Some(LoreAsking::Redigest {
            entry: "ashford/manor".into(),
            companion: Some(KESTREL),
        });
    }),
    ("lore-notes", |app| {
        base(app);
        app.tab = Tab::Lore;
        open(app).notes = Data::ready(notes());
    }),
    ("strike-by", |app| {
        base(app);
        app.tab = Tab::Lore;
        let o = open(app);
        o.notes = Data::ready(notes());
        o.strike_period = Period::Week;
        o.asking = Some(Asking::StrikeBy {
            since: NOW - 7 * DAY,
            period: Period::Week,
            plan: Data::ready(StruckBy { struck: 4 }),
        });
    }),
    ("forget", |app| {
        base(app);
        app.tab = Tab::Lore;
        let o = open(app);
        o.notes = Data::ready(notes());
        o.asking = Some(Asking::Forget {
            note: notes().remove(0),
        });
    }),
    ("soul-refused", |app| {
        editing(
            app,
            EditState::Refused(
                "not a valid soul.md: TOML parse error at line 4, column 8: expected `=`".into(),
            ),
        )
    }),
    // Lisette was never opened: the soul.md reads, and nothing is offered to settle.
    ("soul-never-opened", |app| {
        machines(app);
        let key = CompanionKey {
            machine: crate::machines::THIS_MAC.into(),
            companion: LISETTE,
        };
        app.selected = Some(Selected::Companion(key.clone()));
        let mut o = Open::new(key, "Lisette");
        o.overview.error = Some("Lisette has never been opened, so it has no memory yet".into());
        o.lint = Data::ready(lint());
        o.persona = Data::ready(persona().replace("Kestrel", "Lisette"));
        app.open = Some(o);
        app.tab = Tab::Soul;
    }),
    ("continue", |app| {
        soul(app, true);
        open(app).asking = Some(Asking::Continue);
    }),
    ("fork", |app| {
        soul(app, false);
        open(app).asking = Some(Asking::Fork {
            typed: TextEdit::new("Kes"),
        });
    }),
    ("updating", |app| {
        soul(app, true);
        open(app).repair =
            Repair::running("Re-reading the memories under the new persona", 9, true);
    }),
    ("update-stopped", |app| {
        soul(app, false);
        let o = open(app);
        o.update_failed = true;
        if let Some(o) = o.overview.value.as_mut() {
            o.frozen = true;
        }
        o.repair = Repair::failed(
            "The update did not go through",
            "the model did not answer: timed out after 120 s",
        );
    }),
    ("guide", |app| {
        soul(app, false);
        app.guide = Some(Data::ready(
            "# Writing a clanka soul\n\nA soul.md is who the companion is: the chat model \
             reads it on every turn.\n\n## The brief\n\nThree or four sentences: age, look, \
             situation."
                .into(),
        ));
    }),
    ("add-machine", |app| {
        base(app);
        app.settings_tab = SettingsTab::Machines;
        app.adding = Some(Adding {
            target: TextEdit::new(""),
            suggestions: ["oci-box", "pi", "build-01", "studio.local"]
                .map(String::from)
                .to_vec(),
            error: None,
        });
    }),
    ("failed-machine", |app| {
        machines(app);
        app.settings_tab = SettingsTab::Machines;
    }),
    ("too-old", |app| {
        machines(app);
        app.settings_tab = SettingsTab::Machines;
    }),
    ("mismatch", |app| {
        machines(app);
        app.settings_tab = SettingsTab::Machines;
    }),
    ("start", |app| {
        app.machines[0].link = Link::Connecting;
    }),
    // Home, the page the app opens on: the fixture's four machines, the switch off.
    ("home", machines),
    // Settings' Look for chores at launch on: This Mac's report in.
    ("home-chores", |app| {
        machines(app);
        app.prefs.chores_at_launch = true;
        app.machines[0].chores = Data::ready(tidy_report());
    }),
    ("home-looking", |app| {
        machines(app);
        app.prefs.chores_at_launch = true;
        app.machines[0].chores.loading = Some(9);
    }),
    // This Mac alone, with no companion yet.
    ("home-first", |app| {
        let mac = &mut app.machines[0];
        mac.link = Link::Connected(greeting(clanka_protocol::PROTOCOL, "0.6.0"));
        mac.companions = Data::ready(Vec::new());
        mac.model = Data::ready(model_state(&[]));
    }),
    ("home-model", |app| {
        machines(app);
        app.machines[0].model = Data::ready(model_state(&["model.onnx", "tokenizer.json"]));
    }),
    // This Mac's clanka did not start.
    ("home-failed", |app| {
        let ended = Ended {
            status: Some(127),
            stderr: vec!["env: clanka: No such file or directory".into()],
        };
        app.machines[0].link =
            Link::Failed(actions::failure(crate::machines::THIS_MAC, &ended, false));
    }),
    ("update-available", |app| {
        update(app, Update::Available("0.7.0".into()));
    }),
    // No Hermes plugin here, so the badge has no tooltip about its gateway.
    ("update-no-hermes", |app| {
        update(app, Update::Available("0.7.0".into()));
        app.hermes = false;
    }),
    ("update-updating", |app| {
        update(
            app,
            Update::Updating {
                latest: "0.7.0".into(),
                step: Step::Installing,
            },
        );
    }),
    // Installed; the Hermes profiles take minutes after it.
    ("update-refreshing", |app| {
        update(
            app,
            Update::Updating {
                latest: "0.7.0".into(),
                step: Step::Refreshing,
            },
        );
    }),
    // Installed, but Hermes refused to restart its gateway without a terminal.
    ("update-done-note", |app| {
        update(
            app,
            Update::Done {
                latest: "0.7.0".into(),
                note: Some(
                    "Restarting the gateway: hermes gateway restart\n\
                     Error: the gateway was not restarted (exit status: 1); it still runs the \
                     old build"
                        .into(),
                ),
            },
        );
    }),
    ("update-done", |app| {
        update(
            app,
            Update::Done {
                latest: "0.7.0".into(),
                note: None,
            },
        );
    }),
    ("update-failed", |app| {
        update(app, failed());
    }),
    ("update-details", |app| {
        update(app, failed());
        app.update_details = true;
    }),
    // What the app menu's Check for Updates… says when there is nothing newer.
    ("update-latest", |app| {
        base(app);
        app.checked = Some(Checked::Latest);
    }),
    // The Settings window, with `--window settings`.
    ("settings-general", |app| {
        base(app);
        app.settings_tab = SettingsTab::General;
    }),
    ("settings-machines", |app| {
        base(app);
        app.settings_tab = SettingsTab::Machines;
    }),
    // oci-box's More Info open: what to do, and what it said.
    ("settings-machine-open", |app| {
        base(app);
        app.settings_tab = SettingsTab::Machines;
        app.machine_open = Some("oci-box".into());
    }),
    ("settings-licenses", |app| {
        base(app);
        app.settings_tab = SettingsTab::Licenses;
        app.license_open = Some("rune".into());
    }),
    ("settings-about", |app| {
        base(app);
        app.settings_tab = SettingsTab::About;
    }),
    // Check for Updates… from Settings' About: the answer stays in Settings.
    ("settings-checked", |app| {
        base(app);
        app.settings_tab = SettingsTab::About;
        app.checked = Some(Checked::Latest);
        app.checked_in_settings = true;
    }),
    // oci-box and nas collapsed in the sidebar.
    ("collapsed", |app| {
        base(app);
        app.prefs.collapsed.extend(["oci-box".into(), "nas".into()]);
    }),
    // The sidebar hidden: its toggle is in the bottom left.
    ("sidebar-closed", |app| {
        base(app);
        app.sidebar.set_open(false);
    }),
    // Settings' Size at 125%.
    ("zoomed", |app| {
        base(app);
        actions::set_zoom(app, 1.25);
    }),
    // The Plain theme: black and white, in the system font.
    ("plain", |app| {
        base(app);
        app.prefs.palette = crate::prefs::Palette::Plain;
    }),
    ("settings-plain", |app| {
        base(app);
        app.settings_tab = SettingsTab::General;
        app.prefs.palette = crate::prefs::Palette::Plain;
    }),
    // Settings' Theme menu, open.
    ("settings-theme", |app| {
        base(app);
        app.settings_tab = SettingsTab::General;
        app.theme_menu = true;
    }),
    ("progress", |app| {
        no_model(app);
        open(app).repair = running(
            "Downloading the embedding model",
            ("Downloading model.onnx", Some((9_437_184, 23_068_672))),
        );
    }),
    ("tidy", |app| tidy_page(app, tidy_report())),
    ("tidy-clean", |app| tidy_page(app, tidy_clean())),
    ("model-missing", |app| {
        tidy_page(app, tidy_unopened());
        app.machines[0].model = Data::ready(model_state(&["model.onnx", "tokenizer.json"]));
    }),
    ("downloading", |app| {
        tidy_page(app, tidy_unopened());
        app.machines[0].model = Data::ready(model_state(&["model.onnx", "tokenizer.json"]));
        tidy(app).status = running(
            "Downloading the embedding model",
            ("Downloading model.onnx", Some((14_680_064, 23_068_672))),
        );
    }),
    ("tidy-ask", |app| {
        tidy_page(app, tidy_report());
        tidy(app).asking = Some(Chores::Apply);
    }),
    ("tidying", |app| {
        tidy_page(app, tidy_report());
        tidy(app).status = running(
            "Doing the chores",
            ("Rebuilding the vectors of Wren", Some((212, 540))),
        );
    }),
    ("tidy-failed", |app| {
        let report = tidy_failed();
        tidy_page(app, report.clone());
        tidy(app).status = actions::ran(&report);
    }),
    ("tidy-stopped", |app| {
        let report = tidy_stopped();
        tidy_page(app, report.clone());
        tidy(app).status = actions::ran(&report);
    }),
    ("rebuild", stale),
    ("rebuild-doctor", |app| {
        stale(app);
        app.doctor.insert(kestrel());
    }),
    ("rebuild-ask", |app| {
        stale(app);
        app.doctor.insert(kestrel());
        open(app).asking = Some(Asking::Reembed);
    }),
    ("rebuilding", |app| {
        stale(app);
        app.doctor.insert(kestrel());
        open(app).repair = running(
            "Rebuilding the vectors",
            ("Embedding the memories of Kestrel", Some((128, 300))),
        );
    }),
    ("no-model", no_model),
    ("update-check-failed", |app| {
        base(app);
        app.checked = Some(Checked::Failed(
            "curl: (6) Could not resolve host: api.github.com".into(),
        ));
    }),
];

/// oci-box answering, with no companion and without the embedding model.
fn oci_box_connected(app: &mut App) {
    let greeted = app.machines[0].link.clone();
    if let Some(oci) = app.machines.iter_mut().find(|m| m.name == "oci-box") {
        oci.link = greeted;
        oci.companions = Data::ready(Vec::new());
        oci.model = Data::ready(model_state(&["model.onnx", "tokenizer.json"]));
    }
}

/// Kestrel moved from this Mac to oci-box, after its export.
fn moving() -> Moving {
    Moving {
        key: kestrel(),
        name: "Kestrel".into(),
        to: "oci-box".into(),
        steps: vec![
            MoveStep::Download,
            MoveStep::Freeze,
            MoveStep::Export,
            MoveStep::Copy,
            MoveStep::Import,
            MoveStep::Unfreeze,
            MoveStep::Remove,
        ],
        at: 0,
        running: None,
        copying: None,
        cancelled: false,
        froze: true,
        frozen_before: false,
        from_dir: Some("/Users/jfa/kestrel-move-20261205101112".into()),
        to_dir: Some("~/kestrel-move-20261205101112".into()),
        imported: None,
        removed: Vec::new(),
        failed: None,
        unfreezing: None,
        unfroze: None,
        thawed: None,
        asking_leftovers: false,
        deleting: Vec::new(),
    }
}

fn imported(check: Check) -> Imported {
    Imported {
        soul: "/home/jfa/.local/share/clanka/kestrel.md".into(),
        name: "Kestrel".into(),
        id: KESTREL,
        check,
        missing_lore: vec!["It is granted ashford/manor, which is not in the lore here.".into()],
        lore_dir: "/home/jfa/.local/share/clanka/lore".into(),
    }
}

const EDITS: &str = "/Users/jfa/Library/Application Support/clanka/app/edits";
const LORE: &str = "/Users/jfa/Library/Application Support/clanka/lore";

fn lore_line(n: u128, kind: LineKind, by: (Uuid, &str), at: i64, text: &str) -> LoreLine {
    let id = Uuid::from_u128(0x0193_8000_0000_7000_8000_0000_3fa9_c2d0 + n);
    let short = id.to_string();
    LoreLine {
        id,
        short: short[short.len() - 8..].into(),
        kind,
        by: by.0.to_string(),
        name: by.1.into(),
        provenance: match kind {
            LineKind::Digest => None,
            _ => Some(Provenance::ALL[n as usize % Provenance::ALL.len()]),
        },
        at,
        text: text.into(),
    }
}

pub fn lore_index() -> LoreIndex {
    let one = |id: &str, title: Option<&str>, standing, stub, sealed| LoreListed {
        id: id.into(),
        title: title.map(Into::into),
        standing,
        stub,
        sealed,
        error: None,
    };
    LoreIndex {
        dir: LORE.into(),
        entries: vec![
            one("ashford/manor", Some("Ashford Manor"), 3, false, false),
            one("ashford/village", Some("Ashford village"), 0, false, false),
            LoreListed {
                error: Some("TOML parse error at line 2, column 7: expected `=`".into()),
                ..one("ashford/chapel", None, 0, false, false)
            },
            one("moonrot", Some("Moonrot"), 1, true, false),
            one("old-roads", Some("The old roads"), 0, false, true),
        ],
        unread: vec!["Notes.txt".into()],
    }
}

pub fn lore_lint() -> LoreLint {
    LoreLint {
        errors: vec!["ashford/chapel: TOML parse error at line 2, column 7: expected `=`".into()],
        warnings: vec![
            "/Users/jfa/Library/Application Support/clanka/wren.md: grants \"harbour/\", which \
             names no entry"
                .to_string(),
        ],
        entries: 5,
    }
}

pub fn lore_entry() -> LoreEntry {
    let kestrel = (KESTREL, "Kestrel");
    let wren = (WREN, "Wren");
    let text = "The manor stands above the ferry landing, nine rooms around a courtyard. The \
                east wing is never locked.\n\nThe Ashfords sold it in the spring; nobody in \
                the village knows to whom.";
    let locked = lore_line(
        4,
        LineKind::Deed,
        kestrel,
        NOW - 2 * HOUR,
        "Kestrel locked the east wing behind her after the storm.",
    );
    LoreEntry {
        id: "ashford/manor".into(),
        title: "Ashford Manor".into(),
        text: text.into(),
        stub: false,
        sealed: false,
        digest: Some(lore_line(
            0,
            LineKind::Digest,
            (Uuid::nil(), "the keeper"),
            NOW - 9 * DAY,
            "Kestrel and Wren have both been inside; the courtyard well is dry.",
        )),
        anchored: vec![Anchored {
            line: locked.clone(),
            quote: "The east wing is never locked.".into(),
        }],
        lines: vec![
            locked,
            lore_line(
                2,
                LineKind::Note,
                wren,
                NOW - DAY,
                "The new owner signs letters only with an initial, R.",
            ),
            lore_line(
                3,
                LineKind::Note,
                kestrel,
                NOW - 3 * DAY,
                "There are ten rooms, not nine: one behind the library is bricked up.",
            ),
        ],
        struck: 1,
        unreadable: 0,
        file: FileText {
            path: format!("{LORE}/ashford/manor.md"),
            text: format!("+++\ntitle = \"Ashford Manor\"\naliases = []\n+++\n\n{text}\n"),
            hash: "9f2c".into(),
        },
    }
}

pub fn notes() -> Vec<LoreNote> {
    vec![
        LoreNote {
            id: 12,
            entry: "ashford/manor".into(),
            text: "There are ten rooms, not nine: one behind the library is bricked up.".into(),
            provenance: Provenance::WorkedOut,
            released: Some(lore_entry().lines[2].id.to_string()),
            created_at: NOW - 3 * DAY,
        },
        LoreNote {
            id: 9,
            entry: "moonrot".into(),
            text: "The ferry crew won't say the word aloud.".into(),
            provenance: Provenance::Told,
            released: None,
            created_at: NOW - 12 * DAY,
        },
    ]
}

/// This Mac's lore, `entry` open beside the table.
fn lore_page(app: &mut App, entry: Option<&str>) {
    machines(app);
    app.selected = Some(Selected::Lore(crate::machines::THIS_MAC.into()));
    let mut page = LorePage::new(crate::machines::THIS_MAC);
    page.index = Data::ready(lore_index());
    page.lint = Data::ready(lore_lint());
    if let Some(entry) = entry {
        page.opened = Some(entry.into());
        page.entry = Data::ready(lore_entry());
    }
    app.lore = Some(page);
}

fn lore(app: &mut App) -> &mut LorePage {
    app.lore.as_mut().expect("the scene opened the lore")
}

/// Kestrel open, an update in `state`, and the Hermes plugin installed.
fn update(app: &mut App, state: Update) {
    base(app);
    app.hermes = true;
    app.update = Some(state);
}

fn failed() -> Update {
    Update::Failed {
        latest: "0.7.0".into(),
        why: "Error: replacing /Users/jfa/.local/bin/clanka\n\nCaused by:\n    \
              Permission denied (os error 13)"
            .into(),
    }
}

fn rollback(app: &mut App, typed: &str) {
    doctor(app, true);
    app.tab = Tab::Log;
    let entry = log()
        .into_iter()
        .find(|e| e.id == 103)
        .expect("a fixture entry");
    open(app).asking = Some(Asking::Rollback {
        entry,
        plan: Data::ready(rollback_plan()),
        typed: TextEdit::new(typed),
    });
}

/// This Mac's embedding model, with `missing` of its files not there.
pub fn model_state(missing: &[&str]) -> ModelState {
    ModelState {
        setting: "english".into(),
        model: "all-MiniLM-L6-v2-q".into(),
        dir: "/Users/jfa/Library/Application Support/clanka/models/all-MiniLM-L6-v2-q".into(),
        missing: missing.iter().map(|&f| f.into()).collect(),
    }
}

fn section(id: Uuid, name: &str, chores: Vec<Chore>) -> TidySection {
    TidySection {
        head: TidyHead::Companion {
            id,
            name: name.into(),
            soul: format!(
                "/Users/jfa/Library/Application Support/clanka/{}.md",
                name.to_lowercase()
            ),
        },
        chores,
    }
}

/// A report with `sections`, its chores left counted.
fn report(sections: Vec<TidySection>) -> TidyReport {
    let left = sections
        .iter()
        .flat_map(|s| &s.chores)
        .filter(|c| c.state() == ChoreState::Left)
        .count();
    TidyReport {
        sections,
        left,
        stopped: false,
    }
}

/// What tidy finds on this Mac: something for each of the page's buttons,
/// and chores settled elsewhere.
pub fn tidy_report() -> TidyReport {
    report(vec![
        section(
            KESTREL,
            "Kestrel",
            vec![
                Chore::SoulLint {
                    warning: "The persona says nothing about how it speaks.".into(),
                },
                Chore::Unslept { nights: 2 },
                Chore::FreeSpace { bytes: 1_258_291 },
                Chore::Size { bytes: 4_718_592 },
            ],
        ),
        section(
            WREN,
            "Wren",
            vec![
                Chore::StaleVectors,
                Chore::Frozen,
                Chore::UnsaidFacts { facts: 3 },
                Chore::QueuedLore { lines: 4 },
                Chore::Size { bytes: 1_258_291 },
            ],
        ),
        section(
            MIRA,
            "Mira",
            vec![
                Chore::OpenConversation { days: 3 },
                Chore::Size { bytes: 802_816 },
            ],
        ),
        section(LISETTE, "Lisette", vec![Chore::NeverOpened]),
        TidySection {
            head: TidyHead::Lore { dir: LORE.into() },
            chores: vec![
                Chore::Repeated {
                    entry: "ashford/manor".into(),
                    name: "Kestrel".into(),
                    line: "3f9a1c".into(),
                    earlier: "b27e04".into(),
                },
                Chore::Stub {
                    entry: "ashford/cellar".into(),
                },
                Chore::DigestDue {
                    entry: "ashford/village".into(),
                    lines: 14,
                },
            ],
        },
    ])
}

/// Nothing left: only what tidy notes.
pub fn tidy_clean() -> TidyReport {
    report(vec![
        section(KESTREL, "Kestrel", vec![Chore::Size { bytes: 4_718_592 }]),
        section(WREN, "Wren", vec![Chore::Size { bytes: 1_258_291 }]),
        section(MIRA, "Mira", vec![Chore::Size { bytes: 802_816 }]),
        section(LISETTE, "Lisette", vec![Chore::NeverOpened]),
        TidySection {
            head: TidyHead::Lore { dir: LORE.into() },
            chores: Vec::new(),
        },
    ])
}

/// A run whose chores partly failed: each failure is offered again.
fn tidy_failed() -> TidyReport {
    report(vec![
        section(
            KESTREL,
            "Kestrel",
            vec![
                Chore::Compacted {
                    before: 5_976_883,
                    after: 4_718_592,
                },
                Chore::SleepFailed {
                    error: "the model answered 529: overloaded".into(),
                },
            ],
        ),
        section(
            WREN,
            "Wren",
            vec![
                Chore::Skipped {
                    step: TidyStep::Rebuilding,
                    error: None,
                },
                Chore::FlushFailed {
                    lines: 4,
                    error: "ashford/manor does not parse".into(),
                },
            ],
        ),
        TidySection {
            head: TidyHead::Lore { dir: LORE.into() },
            chores: vec![Chore::StruckRepeats { lines: 1 }],
        },
    ])
}

/// A run cancelled after Kestrel's chores: the rest was never looked at.
pub fn tidy_stopped() -> TidyReport {
    let mut stopped = report(vec![section(
        KESTREL,
        "Kestrel",
        vec![
            Chore::Compacted {
                before: 5_976_883,
                after: 4_718_592,
            },
            Chore::Size { bytes: 4_718_592 },
        ],
    )]);
    stopped.stopped = true;
    stopped
}

/// Every companion that was opened fails to open without the model.
fn tidy_unopened() -> TidyReport {
    let error = || Chore::DoesNotOpen {
        error: "embedding model file model.onnx is missing; run `clanka embedding`".into(),
    };
    report(vec![
        section(KESTREL, "Kestrel", vec![error()]),
        section(WREN, "Wren", vec![error()]),
        section(MIRA, "Mira", vec![error()]),
        section(LISETTE, "Lisette", vec![Chore::NeverOpened]),
    ])
}

/// This Mac's Tidy page showing `report`.
fn tidy_page(app: &mut App, report: TidyReport) {
    machines(app);
    app.selected = Some(Selected::Tidy(crate::machines::THIS_MAC.into()));
    let mut page = TidyPage::new(crate::machines::THIS_MAC);
    page.report = Data::ready(report);
    app.tidy = Some(page);
}

fn tidy(app: &mut App) -> &mut TidyPage {
    app.tidy.as_mut().expect("the scene opened Tidy")
}

/// A repair at work, with the progress last sent about it.
fn running(label: &str, (message, count): (&str, Option<(u64, u64)>)) -> Repair {
    let mut repair = Repair::running(label, 9, true);
    if let Repair::Running { progress, .. } = &mut repair {
        *progress = Some(Progress {
            id: 9.into(),
            message: message.into(),
            done: count.map(|c| c.0),
            total: count.map(|c| c.1),
        });
    }
    repair
}

/// Kestrel, whose overview was refused: its vectors are from another model.
fn stale(app: &mut App) {
    base(app);
    let o = open(app);
    o.overview = Data {
        value: None,
        loading: None,
        error: Some(
            "the memory was embedded with paraphrase-multilingual-MiniLM-L12-v2-q, but \
             config.toml names all-MiniLM-L6-v2-q"
                .into(),
        ),
    };
    o.stale_vectors = true;
}

/// Kestrel, which does not open: the embedding model is not on this Mac.
fn no_model(app: &mut App) {
    base(app);
    app.machines[0].model = Data::ready(model_state(&["model.onnx", "tokenizer.json"]));
    open(app).overview = Data {
        value: None,
        loading: None,
        error: Some("embedding model file model.onnx is missing; run `clanka embedding`".into()),
    };
}
