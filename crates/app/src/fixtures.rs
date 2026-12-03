//! Made-up data for the scenes (`--scene NAME`) and the tests: this Mac with
//! four companions and Kestrel open, and three other machines, one too old for
//! `clanka rpc`, one that cannot be reached, one on another protocol. Nothing
//! here starts a process.

use crate::actions;
use crate::rpc::Ended;
use crate::state::{
    Adding, App, Asking, CompanionKey, Data, Link, Machine, Open, Repair, Selected, SettingsTab,
    Tab,
};
use crate::update::{Checked, Update};
use clanka_protocol::Greeting;
use clanka_protocol::model::{
    Deletion, Detail, FactIssue, Found, Level, Listed, Memory, MemoryType, MemoryVersion, Mood,
    Overview, Recalled, Rollback, RollbackPlan, Section, SectionHistory, SectionVersion, Session,
    SourceTurn, Speaker, Status, Urgency, WriteEntry,
};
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

pub fn deletion() -> Deletion {
    Deletion {
        turns: vec![30, 31],
        restored: vec![],
    }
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
    open.refilter();
    open
}

/// The machines as a scene shows them: this Mac connected, and three others.
pub fn machines(app: &mut App) {
    let mac = &mut app.machines[0];
    mac.link = Link::Connected(greeting(clanka_protocol::PROTOCOL, "0.6.0"));
    mac.companions = Data::ready(listed());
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
        open(app).repair = Repair::Done {
            summary: "Frozen: nothing writes to this memory until you unfreeze.".into(),
            notes: Vec::new(),
        };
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
        open(app).repair = Repair::Running {
            label: "Re-reading 2 memories".into(),
            id: 9,
            cancellable: true,
        };
    }),
    ("rollback", |app| rollback(app, "")),
    ("rollback-named", |app| rollback(app, "Kestrel")),
    ("rollback-refused", |app| {
        doctor(app, true);
        app.tab = Tab::Log;
        open(app).repair = Repair::Failed(
            "The memory was written to after this rollback was worked out. Look at what it \
             would do now."
                .into(),
        );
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
    ("update-available", |app| {
        update(app, Update::Available("0.7.0".into()));
    }),
    // No Hermes plugin here, so the badge has no tooltip about its gateway.
    ("update-no-hermes", |app| {
        update(app, Update::Available("0.7.0".into()));
        app.hermes = false;
    }),
    ("update-updating", |app| {
        update(app, Update::Updating("0.7.0".into()));
    }),
    ("update-done", |app| {
        update(app, Update::Done("0.7.0".into()));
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
    // The sidebar hidden: its toggle is in the bottom left.
    ("sidebar-closed", |app| {
        base(app);
        app.sidebar.set_open(false);
    }),
    // Settings' Size at 125%.
    ("zoomed", |app| {
        base(app);
        actions::set_zoom(app, 1.25, true);
    }),
    ("update-check-failed", |app| {
        base(app);
        app.checked = Some(Checked::Failed(
            "curl: (6) Could not resolve host: api.github.com".into(),
        ));
    }),
];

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
