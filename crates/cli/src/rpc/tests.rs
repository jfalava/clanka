use super::common::{self, Scripted};
use super::{Machine, ModelName, Open, Out, Request, serve_on};
use clanka::setup::Paths;
use clanka_core::deps::{LlmRequest, LlmResponse, ToolCall};
use clanka_core::diagnostics::{Event, Recorder};
use clanka_core::model::{Actor, Level, MemoryType, Speaker, Status};
use clanka_core::{Companion, MemoryDraft, Mood};
use clanka_protocol::{Message, PROTOCOL, RpcError};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn all_in(dir: &Path) -> Paths {
    Paths {
        config: dir.to_owned(),
        souls: dir.to_owned(),
        data: dir.to_owned(),
        models: dir.to_owned(),
    }
}

fn beside(soul: &Path) -> &Path {
    soul.parent().expect("a soul.md in a directory")
}

fn no_model() -> ModelName {
    Box::new(|_| None)
}

fn plain() -> Open {
    Box::new(|soul| Ok(common::open(beside(soul))))
}

/// The machine of the one companion `common::open` keeps in `dir`, with no model.
fn machine(dir: &Path) -> Machine {
    Machine::new(all_in(dir), plain(), no_model(), plain())
}

/// A shared buffer the server writes its lines to.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);
impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Lines {
    fn messages(&self) -> Vec<Message> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|line| Message::decode(line).unwrap())
            .collect()
    }
}

/// The answer to one request, as the app would get it.
fn ask(machine: &Machine, method: &str, params: Value) -> Result<Value, RpcError> {
    ask_as(machine, method, params, false)
}

fn ask_as(
    machine: &Machine,
    method: &str,
    params: Value,
    cancelled: bool,
) -> Result<Value, RpcError> {
    let out = Out(Mutex::new(Box::new(std::io::sink())));
    let flag = AtomicBool::new(cancelled);
    let request = Request {
        id: json!(1),
        cancelled: &flag,
        out: &out,
    };
    machine
        .answer(method, params, &request)
        .map_err(|e| super::rpc_error(&e))
}

fn ok(machine: &Machine, method: &str, params: Value) -> Value {
    ask(machine, method, params).unwrap_or_else(|e| panic!("{method}: {e:?}"))
}

fn code(machine: &Machine, method: &str, params: Value) -> (i64, String) {
    let error = ask(machine, method, params).expect_err(method);
    (error.code, error.message)
}

/// An evening's worth: a fact with one value that was said and one that was
/// not, raised a level by hand, and an episode that cites nothing.
fn seed(c: &mut Companion) -> (i64, i64, i64) {
    let session = c.open_session().unwrap();
    let said = c
        .record_turn(session, Speaker::User, "My sister Marisol moved away")
        .unwrap();
    let mut fact = MemoryDraft::new(
        MemoryType::UserFact,
        Level::Normal,
        "Their sister Marisol moved to Oslo",
    );
    fact.facts.insert("sister".into(), json!("Marisol"));
    fact.facts.insert("city".into(), json!("Oslo"));
    fact.source_turns = vec![said];
    let fact = c.write(Actor::Writer, &fact).unwrap();
    let episode = c
        .write(
            Actor::Writer,
            &MemoryDraft::new(
                MemoryType::Episode,
                Level::Faint,
                "We talked about the move",
            ),
        )
        .unwrap();
    c.set_level(Actor::Cli, fact, Level::Vivid).unwrap();
    (said, fact, episode)
}

#[test]
fn a_companion_reads_back_as_its_memory_holds_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    let (said, fact, episode) = seed(&mut c);
    let m = machine(dir.path());
    let id = c.id();
    let companion = json!({ "companion": id });

    let listed = ok(&m, "list", json!({}));
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], json!(id));
    assert_eq!(listed[0]["name"], "Nova");
    assert!(listed[0]["db_bytes"].as_u64().unwrap() > 0);

    let overview = ok(&m, "overview", companion.clone());
    assert_eq!(overview["name"], "Nova");
    assert_eq!(overview["session"], "conversation");
    assert_eq!(
        (&overview["frozen"], &overview["mood"], &overview["model"]),
        (&json!(false), &Value::Null, &Value::Null)
    );
    assert_eq!(overview["sections"][0]["name"], "about_user");

    // What another process does shows on the next request, not at a restart.
    c.set_mood(
        Actor::Writer,
        &Mood {
            valence: -0.5,
            energy: 0.25,
            warmth: 0.75,
            cause: "Marisol left".into(),
        },
    )
    .unwrap();
    c.set_frozen(true).unwrap();
    let overview = ok(&m, "overview", companion.clone());
    assert_eq!(overview["frozen"], true);
    assert_eq!(
        overview["mood"],
        json!({ "valence": -0.5, "energy": 0.25, "warmth": 0.75, "cause": "Marisol left" })
    );
    c.set_frozen(false).unwrap();

    let memories = ok(&m, "memories", companion.clone());
    let memories = memories.as_array().unwrap();
    assert_eq!(memories.len(), 2);
    assert_eq!(
        (
            &memories[0]["id"],
            &memories[0]["kind"],
            &memories[0]["level"]
        ),
        (&json!(fact), &json!("user_fact"), &json!("vivid"))
    );
    assert_eq!(
        memories[0]["facts"],
        json!({ "sister": "Marisol", "city": "Oslo" })
    );
    assert_eq!(memories[0]["source_turns"], json!([said]));
    assert_eq!(memories[1]["id"], json!(episode));

    let detail = ok(&m, "memory", json!({ "companion": id, "memory": fact }));
    let reasons: Vec<_> = detail["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["reason"].as_str().unwrap(), v["level"].as_str().unwrap()))
        .collect();
    assert_eq!(reasons, [("written", "normal"), ("cli", "vivid")]);
    assert_eq!(
        detail["turns"][0]["content"],
        "My sister Marisol moved away"
    );

    // Oslo was never said; Marisol was.
    assert_eq!(
        ok(&m, "doctor.check_facts", companion.clone()),
        json!([{ "memory": fact, "fact": ["city", "Oslo"] }])
    );

    let found = ok(
        &m,
        "recall",
        json!({ "companion": id, "query": "where is Marisol" }),
    );
    let ids: Vec<_> = found["found"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["memory"]["id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&fact), "{found}");
    // Looking is not recalling.
    assert_eq!(c.memory(fact).unwrap().recall_count, 0);

    // The log from a point in time on: a write at that very millisecond is in.
    let log = c.writes_since(i64::MIN).unwrap();
    let all = ok(&m, "doctor.log", json!({ "companion": id, "since": null }));
    assert_eq!(all.as_array().unwrap().len(), log.len());
    let at = log[2].created_at;
    let from = |since: i64| {
        ok(&m, "doctor.log", json!({ "companion": id, "since": since }))
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert!(from(at).contains(&log[2].id));
    assert!(!from(at + 1).contains(&log[2].id));
}

#[test]
fn what_is_not_there_is_not_found_and_looking_makes_no_database() {
    let dir = tempfile::tempdir().unwrap();
    let c = common::open(dir.path());
    let id = c.id();
    let m = machine(dir.path());
    let nobody = json!({ "companion": uuid::Uuid::nil() });
    assert_eq!(code(&m, "overview", nobody).0, RpcError::NOT_FOUND);
    assert_eq!(
        code(&m, "memory", json!({ "companion": id, "memory": 4040 })).0,
        RpcError::NOT_FOUND
    );
    assert_eq!(code(&m, "no.such", json!({})).0, RpcError::NO_METHOD);
    assert_eq!(
        code(&m, "overview", json!({ "who": "Nova" })).0,
        RpcError::INVALID_PARAMS
    );

    // A soul.md that was never opened is listed and not opened.
    let other = tempfile::tempdir().unwrap();
    std::fs::copy(dir.path().join("soul.md"), other.path().join("soul.md")).unwrap();
    let m = machine(other.path());
    assert_eq!(ok(&m, "list", json!({}))[0]["db_bytes"], Value::Null);
    let (code, why) = code(&m, "overview", json!({ "companion": id }));
    assert_eq!(code, RpcError::NOT_FOUND);
    assert!(why.contains("never been opened"), "{why}");
    assert!(!other.path().join(format!("{id}.db")).exists());
}

/// A command as diagnostics note it: its name, how it went and why not.
type Noted = (&'static str, &'static str, Option<&'static str>);

/// Diagnostics that keep each command noted.
#[derive(Clone, Default)]
struct Commands(Arc<Mutex<Vec<Noted>>>);
impl Recorder for Commands {
    fn record(&self, _: Option<uuid::Uuid>, event: &Event) {
        if let Event::Command {
            name,
            outcome,
            error,
            ..
        } = event
        {
            self.0.lock().unwrap().push((name, outcome, *error));
        }
    }
}

#[test]
fn it_repairs_as_the_doctor_commands_do() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    let (said, fact, episode) = seed(&mut c);
    let commands = Commands::default();
    let noting = commands.clone();
    let open: Open = Box::new(move |soul| {
        Ok(common::open_noting(
            beside(soul),
            common::Dummy,
            noting.clone(),
        ))
    });
    let m = Machine::new(all_in(dir.path()), open, no_model(), plain());
    let id = c.id();
    let companion = json!({ "companion": id });

    assert_eq!(
        ok(&m, "doctor.freeze", companion.clone()),
        json!({ "frozen": true })
    );
    assert!(c.is_frozen().unwrap());
    assert_eq!(
        ok(&m, "doctor.unfreeze", companion.clone()),
        json!({ "frozen": false })
    );
    let last = c.writes_since(i64::MIN).unwrap().pop().unwrap();
    assert_eq!(
        (last.actor.as_str(), last.action.as_str()),
        ("doctor", "unfreeze")
    );

    // A rollback is refused until the freeze is on, in the core's own words.
    let log = c.writes_since(i64::MIN).unwrap();
    let raised = log.iter().find(|e| e.action == "set_level").unwrap();
    let to = json!({ "companion": id, "to": raised.created_at });
    let planned = ok(&m, "doctor.rollback_plan", to.clone());
    assert_eq!(planned["seen"], c.write_log_head().unwrap());
    let order = |seen: &Value| json!({ "companion": id, "to": raised.created_at, "seen": seen });
    let (code_, why) = code(&m, "doctor.rollback", order(&planned["seen"]));
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("freeze first"), "{why}");

    // Frozen, a plan the memory has moved on from is refused too.
    ok(&m, "doctor.freeze", companion.clone());
    let (code_, why) = code(&m, "doctor.rollback", order(&planned["seen"]));
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("written to after"), "{why}");
    assert_eq!(c.memory(fact).unwrap().level, Level::Vivid);

    // The plan is what the rollback then answers and does.
    let planned = ok(&m, "doctor.rollback_plan", to);
    assert_eq!(
        planned["plan"],
        json!({
            "removed": [], "restored": [fact], "reopened": [], "kept_seared": [],
            "state_rows": 0
        })
    );
    assert_eq!(
        ok(&m, "doctor.rollback", order(&planned["seen"])),
        planned["plan"]
    );
    assert_eq!(c.memory(fact).unwrap().level, Level::Normal);
    ok(&m, "doctor.unfreeze", companion.clone());

    // Ending the conversation: once, and then there is none to end.
    assert_eq!(
        ok(&m, "doctor.end_session", companion.clone()),
        json!({ "ended": "conversation" })
    );
    assert_eq!(c.session_in_progress().unwrap(), None);
    assert_eq!(
        ok(&m, "doctor.end_session", companion.clone()),
        json!({ "ended": "none" })
    );

    // A delete with a memory that is not there deletes nothing.
    let ids = |ids: Value| json!({ "companion": id, "ids": ids });
    assert_eq!(
        code(&m, "doctor.delete", ids(json!([episode, fact, 4040]))).0,
        RpcError::NOT_FOUND
    );
    assert_eq!(c.memories().unwrap().len(), 2);

    // Its plan is what it then answers and does.
    let planned = ok(&m, "doctor.delete_plan", ids(json!([fact, episode])));
    assert_eq!(planned, json!({ "turns": [said], "restored": [] }));
    assert_eq!(c.memories().unwrap().len(), 2, "a plan deletes nothing");
    assert_eq!(
        ok(&m, "doctor.delete", ids(json!([fact, episode]))),
        planned
    );
    assert!(c.memories().unwrap().is_empty());

    let noted = commands.0.lock().unwrap().clone();
    for expected in [
        ("doctor freeze", "ok", None),
        ("doctor unfreeze", "ok", None),
        ("doctor rollback", "error", Some("not_frozen")),
        ("doctor rollback", "ok", None),
        ("doctor end-session", "ok", None),
        ("doctor delete", "error", Some("not_found")),
        ("doctor delete", "ok", None),
    ] {
        assert!(
            noted.contains(&expected),
            "{expected:?} is not in {noted:?}"
        );
    }
}

#[test]
fn a_cancelled_repair_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let c = common::open(dir.path());
    let m = machine(dir.path());
    let error = ask_as(&m, "doctor.freeze", json!({ "companion": c.id() }), true).unwrap_err();
    assert_eq!(error.code, RpcError::CANCELLED);
    assert!(!c.is_frozen().unwrap());
}

/// A `[model]` that re-reads every memory in `rewrites` in its first reply.
fn rereader(rewrites: Vec<(i64, &'static str)>) -> Open {
    Box::new(move |soul: &Path| {
        let rewrites = rewrites.clone();
        Ok(common::open_with(
            beside(soul),
            Scripted::new(move |request: &LlmRequest| {
                let tool_calls = if request.messages.len() == 1 {
                    rewrites
                        .iter()
                        .map(|(id, text)| ToolCall {
                            id: format!("re{id}"),
                            name: "reinterpret".into(),
                            arguments: json!({ "memory_id": id, "interpretation": text })
                                .to_string(),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                Ok(LlmResponse {
                    text: String::new(),
                    tool_calls,
                })
            }),
        ))
    })
}

#[test]
fn memories_are_reread_on_the_model_a_batch_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    let (_, fact, episode) = seed(&mut c);
    let id = c.id();
    let ids = |ids: Value| json!({ "companion": id, "ids": ids });

    // Without a [model], the refusal says where to put one.
    let (code_, why) = code(
        &machine(dir.path()),
        "doctor.reinterpret",
        ids(json!([fact])),
    );
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("[model]"), "{why}");

    let m = Machine::new(
        all_in(dir.path()),
        plain(),
        Box::new(|_| Some("a-model".into())),
        rereader(vec![(fact, "Marisol moved away, and they miss her")]),
    );
    assert_eq!(
        ok(&m, "overview", json!({ "companion": id }))["model"],
        "a-model"
    );
    let (code_, why) = code(&m, "doctor.reinterpret", ids(json!([fact])));
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("freeze first"), "{why}");
    c.set_frozen(true).unwrap();
    assert_eq!(
        code(&m, "doctor.reinterpret", ids(json!([episode]))).0,
        RpcError::REFUSED
    );
    let many: Vec<i64> = (1..=21).collect();
    assert_eq!(
        code(&m, "doctor.reinterpret", ids(json!(many))).0,
        RpcError::REFUSED
    );

    assert_eq!(
        ok(&m, "doctor.reinterpret", ids(json!([fact]))),
        json!({ "rewritten": 1, "model_calls": 1, "refused": [] })
    );
    let memory = c.memory(fact).unwrap();
    assert_eq!(
        (memory.interpretation.as_str(), memory.status),
        ("Marisol moved away, and they miss her", Status::Active)
    );
    // The reads' own handle, which has no model, sees it at once.
    let detail = ok(&m, "memory", json!({ "companion": id, "memory": fact }));
    assert_eq!(
        detail["versions"].as_array().unwrap().last().unwrap()["reason"],
        "reinterpreted"
    );
}

#[test]
fn over_the_wire_each_request_is_answered_once_after_its_progress() {
    let dir = tempfile::tempdir().unwrap();
    let c = common::open(dir.path());
    let id = c.id();
    let input = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "hello", "params": {} }).to_string(),
        "not json".into(),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "overview", "params": { "companion": id } })
            .to_string(),
        json!({ "jsonrpc": "2.0", "method": "$/cancelRequest", "params": { "id": 99 } })
            .to_string(),
    ]
    .join("\n");
    let lines = Lines::default();
    serve_on(
        Arc::new(machine(dir.path())),
        std::io::Cursor::new(input),
        lines.clone(),
    )
    .unwrap();
    let messages = lines.messages();
    let answer = |id: Value| {
        messages
            .iter()
            .position(|m| matches!(m, Message::Response { id: answered, .. } if *answered == id))
    };
    let Some(Message::Response {
        outcome: Ok(hello), ..
    }) = answer(json!(1)).map(|at| &messages[at])
    else {
        panic!("no hello in {messages:?}");
    };
    assert_eq!(hello["protocol"], PROTOCOL);
    assert_eq!(hello["clanka"], env!("CARGO_PKG_VERSION"));
    assert!(messages.iter().any(|m| matches!(
        m,
        Message::Response { id: Value::Null, outcome: Err(e) } if e.code == RpcError::PARSE
    )));
    let opening = messages
        .iter()
        .position(|m| {
            matches!(m, Message::Notification { method, params }
                if method == "$/progress" && params["id"] == 2
                    && params["message"] == "Opening Nova")
        })
        .expect("progress about the overview");
    let overview = answer(json!(2)).expect("an answer to the overview");
    assert!(opening < overview);
    assert_eq!(
        messages
            .iter()
            .filter(|m| matches!(m, Message::Response { .. }))
            .count(),
        3
    );
}

#[test]
fn a_soul_is_read_linted_and_written_without_opening_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let id = uuid::Uuid::now_v7();
    let soul = dir.path().join("soul.md");
    let text = format!(
        "+++\nid = \"{id}\"\nname = \"Nova\"\ncontrariness = 0.5\npersistence = 0.5\n\
         time_sense = false\nrecall_window = 2\ndrift = 0.3\ntired_at = 0.7\nsleep_at = 0.9\n\
         pushback_window = 20\ndoctor_token = \"{}\"\n+++\n# Nova\n\nYou are Nova.\n",
        common::TOKEN
    );
    std::fs::write(&soul, &text).unwrap();
    std::fs::set_permissions(&soul, std::fs::Permissions::from_mode(0o600)).unwrap();
    let m = machine(dir.path());
    let companion = json!({ "companion": id });

    let lint = ok(&m, "soul.lint", companion.clone());
    assert_eq!(
        (&lint["valid"], &lint["core_values"]),
        (&json!(true), &json!(0))
    );
    assert!(
        lint["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("no core values")
    );
    assert!(
        ok(&m, "soul.persona", companion.clone())
            .as_str()
            .unwrap()
            .contains("You are Nova."),
    );
    assert!(
        !ok(&m, "soul.persona", companion.clone())
            .as_str()
            .unwrap()
            .contains(common::TOKEN)
    );
    assert!(
        ok(&m, "soul.guide", json!({}))
            .as_str()
            .unwrap()
            .starts_with("# Writing")
    );

    let read = ok(&m, "soul.read", companion.clone());
    assert_eq!(read["text"], text);
    let base = read["hash"].as_str().unwrap().to_owned();
    let write = |text: &str, base: &str| {
        ask(
            &m,
            "soul.write",
            json!({ "companion": id, "text": text, "base": base }),
        )
    };
    // No soul.md, another companion's, or a file changed since the edit began.
    let other = text.replace(&id.to_string(), &uuid::Uuid::now_v7().to_string());
    // A stale base has a code of its own: saving again cannot help.
    for (edit, base, why, code) in [
        (
            "# Nova, no frontmatter",
            base.as_str(),
            "not a valid soul.md",
            RpcError::REFUSED,
        ),
        (
            other.as_str(),
            base.as_str(),
            "not this companion's",
            RpcError::REFUSED,
        ),
        (text.as_str(), "0000", "changed since", RpcError::STALE),
    ] {
        let error = write(edit, base).expect_err(why);
        assert_eq!(error.code, code, "{why}");
        assert!(error.message.contains(why), "{}", error.message);
        assert_eq!(std::fs::read_to_string(&soul).unwrap(), text, "{why}");
    }

    // A change to the frontmatter alone is written, the file keeps its mode,
    // and the new hash is the one the next write starts from.
    let drifting = text.replace("drift = 0.3\n", "drift = 0.4\n");
    let written = write(&drifting, &base).unwrap();
    assert_eq!(std::fs::read_to_string(&soul).unwrap(), drifting);
    assert_eq!(
        std::fs::metadata(&soul).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        written["hash"],
        ok(&m, "soul.read", companion.clone())["hash"]
    );
    assert_eq!(written["lint"], lint);
    assert_eq!(write(&text, &base).unwrap_err().code, RpcError::STALE);
    assert!(write(&text, written["hash"].as_str().unwrap()).is_ok());

    assert!(
        !dir.path().join(format!("{id}.db")).exists(),
        "nothing opened it"
    );

    let (code_, why) = code(
        &m,
        "soul.draft",
        json!({ "name": "Mara", "brief": "dry, kind", "rounds": 1 }),
    );
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("[model]"), "{why}");
}

/// Writes the persona `body` under the soul.md's frontmatter, as an editor would.
fn edit_persona(dir: &Path, body: &str) {
    let soul = dir.join("soul.md");
    let text = std::fs::read_to_string(&soul).unwrap();
    let end = text[4..].find("\n+++\n").unwrap() + 9;
    std::fs::write(&soul, format!("{}{body}", &text[..end])).unwrap();
}

#[test]
fn a_persona_edit_reaches_a_kept_handle_and_is_settled() {
    let dir = tempfile::tempdir().unwrap();
    let c = common::open(dir.path());
    let m = machine(dir.path());
    let companion = json!({ "companion": c.id() });
    let changed = || ok(&m, "overview", companion.clone())["persona_changed"].clone();
    assert_eq!(changed(), false);
    assert_eq!(
        ok(&m, "soul.continue", companion.clone()),
        json!({ "changed": false })
    );

    edit_persona(
        dir.path(),
        "# Nova\n\nYou are Nova, who keeps a lighthouse.\n",
    );
    assert_eq!(changed(), true, "the kept handle sees the edit");
    assert_eq!(
        ok(&m, "soul.continue", companion.clone()),
        json!({ "changed": true })
    );
    assert_eq!(changed(), false);
    assert_eq!(
        ok(&m, "soul.continue", companion.clone()),
        json!({ "changed": false })
    );
    assert!(!c.is_frozen().unwrap());
}

#[test]
fn an_update_rereads_the_memories_under_the_new_persona() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    let (_, fact, _) = seed(&mut c);
    let id = c.id();
    let companion = json!({ "companion": id });
    assert_eq!(
        code(&machine(dir.path()), "soul.update", companion.clone()).0,
        RpcError::REFUSED,
        "no [model]"
    );
    let m = Machine::new(
        all_in(dir.path()),
        plain(),
        Box::new(|_| Some("a-model".into())),
        rereader(vec![(fact, "Marisol moved away, and Nova misses her too")]),
    );
    assert_eq!(
        ok(&m, "soul.update", companion.clone()),
        json!({ "changed": false, "rewritten": 0, "model_calls": 0, "frozen": false })
    );
    let changed = || ok(&m, "overview", companion.clone())["persona_changed"].clone();
    assert_eq!(changed(), false);
    edit_persona(
        dir.path(),
        "# Nova\n\nYou are Nova, who keeps a lighthouse.\n",
    );
    // The reads' handle opens on the edit; the update settles it on another.
    assert_eq!(changed(), true);
    let updated = ok(&m, "soul.update", companion.clone());
    assert_eq!(
        (
            &updated["changed"],
            &updated["rewritten"],
            &updated["frozen"]
        ),
        (&json!(true), &json!(1), &json!(false))
    );
    assert_eq!(
        c.memory(fact).unwrap().interpretation,
        "Marisol moved away, and Nova misses her too"
    );
    assert_eq!(changed(), false);
}

#[test]
fn a_fork_archives_the_companion_and_starts_another() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[keys]\nstore = \"file\"\n").unwrap();
    let c = common::open(dir.path());
    let old = c.id();
    let m = machine(dir.path());
    ok(&m, "overview", json!({ "companion": old }));
    let forked = ok(&m, "soul.fork", json!({ "companion": old }));
    assert_eq!(forked["archived"], json!(old));
    let new: uuid::Uuid = serde_json::from_value(forked["id"].clone()).unwrap();
    assert_ne!(new, old);
    assert!(c.is_archived().unwrap());
    let soul = clanka_core::soul::Soul::load(&dir.path().join("soul.md")).unwrap();
    assert_eq!(soul.traits.id, new);
    assert!(dir.path().join("keys").join(format!("{new}.key")).exists());
    assert_eq!(
        code(&m, "overview", json!({ "companion": old })).0,
        RpcError::NOT_FOUND,
        "no soul.md names it now"
    );
    assert_eq!(ok(&m, "list", json!({}))[0]["id"], json!(new));
}

#[test]
fn the_lore_is_listed_shown_edited_and_struck() {
    use clanka_core::lore::{Kind, Line, Provenance};
    let dir = tempfile::tempdir().unwrap();
    let c = common::open(dir.path());
    let nova = c.id().to_string();
    let m = machine(dir.path());
    let lore = clanka_core::Lore::new(dir.path().join("lore"));
    assert_eq!(ok(&m, "lore.list", json!({}))["entries"], json!([]));

    let created = ok(
        &m,
        "lore.new",
        json!({ "entry": "ashford/manor", "title": null }),
    );
    assert!(
        created["path"]
            .as_str()
            .unwrap()
            .ends_with("lore/ashford/manor.md")
    );
    assert_eq!(
        code(
            &m,
            "lore.new",
            json!({ "entry": "ashford/manor", "title": null })
        )
        .0,
        RpcError::REFUSED
    );
    assert_eq!(
        code(
            &m,
            "lore.new",
            json!({ "entry": "Not An ID", "title": null })
        )
        .0,
        RpcError::REFUSED
    );
    let shown = ok(&m, "lore.show", json!({ "entry": "ashford/manor" }));
    assert_eq!(shown["title"], "manor");
    let base = shown["file"]["hash"].as_str().unwrap().to_owned();
    let set = |text: &str, base: Option<&str>| {
        ask(
            &m,
            "lore.set",
            json!({ "entry": "ashford/manor", "text": text, "base": base }),
        )
    };
    let text = "+++\ntitle = \"Ashford Manor\"\naliases = []\n+++\n\nThe house has nine rooms.\n";
    assert_eq!(
        set("no frontmatter", Some(&base)).unwrap_err().code,
        RpcError::REFUSED
    );
    assert_eq!(set(text, Some("0000")).unwrap_err().code, RpcError::STALE);
    let written = set(text, Some(&base)).unwrap();
    assert_eq!(
        set(text, Some(&base)).unwrap_err().code,
        RpcError::STALE,
        "stale base"
    );
    assert!(set(text, written["hash"].as_str()).is_ok());

    // A stub starts from what `lore new` writes, and its hash is an empty
    // file's: a save after someone created the entry is stale.
    let mut stub = Line::new(Kind::Stub, &nova, "Nova", 500);
    stub.text = "The tower".into();
    lore.append("ashford/tower", &[stub], None).unwrap();
    let shown = ok(&m, "lore.show", json!({ "entry": "ashford/tower" }));
    assert_eq!(shown["stub"], true);
    let from_stub = shown["file"]["text"].as_str().unwrap().to_owned();
    assert!(from_stub.starts_with("+++\ntitle = \"The tower\"\n"));
    let stub_base = shown["file"]["hash"].as_str().unwrap().to_owned();
    ok(
        &m,
        "lore.new",
        json!({ "entry": "ashford/tower", "title": "Someone else's" }),
    );
    let late = ask(
        &m,
        "lore.set",
        json!({ "entry": "ashford/tower", "text": from_stub, "base": stub_base }),
    );
    assert_eq!(late.unwrap_err().code, RpcError::STALE);

    // Two lines Nova added, an hour apart.
    let mut early = Line::new(Kind::Deed, &nova, "Nova", 1_000);
    early.text = "Nova locked the east wing".into();
    early.provenance = Some(Provenance::Claimed);
    let mut late = Line::new(Kind::Note, &nova, "Nova", 3_600_000);
    late.text = "The cellar floods in spring".into();
    late.provenance = Some(Provenance::WorkedOut);
    lore.append("ashford/manor", &[early.clone(), late.clone()], None)
        .unwrap();

    let listed = ok(&m, "lore.list", json!({}));
    assert_eq!(listed["entries"][0]["id"], "ashford/manor");
    assert_eq!(listed["entries"][0]["title"], "Ashford Manor");
    assert_eq!(listed["entries"][0]["standing"], 2);
    let shown = ok(&m, "lore.show", json!({ "entry": "ashford/manor" }));
    assert_eq!(shown["text"], "The house has nine rooms.");
    assert_eq!(
        shown["lines"][0]["kind"], "deed",
        "claimed is stronger than worked out"
    );
    assert_eq!(shown["lines"][1]["provenance"], "worked_out");

    let struck = ok(
        &m,
        "lore.strike",
        json!({ "entry": "ashford/manor", "line": early.short() }),
    );
    assert_eq!(struck["line"]["text"], "Nova locked the east wing");
    assert_eq!(
        code(
            &m,
            "lore.strike",
            json!({ "entry": "ashford/manor", "line": "zzzz" })
        )
        .0,
        RpcError::REFUSED
    );
    // Only what Nova added at or after an hour in: the note.
    let by = json!({ "companion": c.id(), "since": 3_600_000 });
    let dry = json!({ "companion": c.id(), "since": 3_600_000, "dry_run": true });
    // A dry run counts what would go and strikes nothing, twice over.
    assert_eq!(
        ok(&m, "lore.strike_by", dry.clone()),
        json!({ "struck": 1 })
    );
    assert_eq!(
        ok(&m, "lore.strike_by", dry.clone()),
        json!({ "struck": 1 })
    );
    assert_eq!(ok(&m, "lore.strike_by", by.clone()), json!({ "struck": 1 }));
    assert_eq!(ok(&m, "lore.strike_by", dry), json!({ "struck": 0 }));
    assert_eq!(ok(&m, "lore.strike_by", by), json!({ "struck": 0 }));
    // A missing `since` is no request to strike everything.
    for since in [
        json!({ "companion": c.id() }),
        json!({ "companion": c.id(), "since": null }),
    ] {
        assert_eq!(
            code(&m, "lore.strike_by", since).0,
            RpcError::INVALID_PARAMS
        );
    }
    let shown = ok(&m, "lore.show", json!({ "entry": "ashford/manor" }));
    assert_eq!((&shown["lines"], &shown["struck"]), (&json!([]), &json!(2)));

    let lint = ok(&m, "lore.lint", json!({}));
    // ashford/manor, and ashford/tower from the stub.
    assert_eq!((&lint["errors"], &lint["entries"]), (&json!([]), &json!(2)));
    assert_eq!(
        ok(
            &m,
            "lore.notes",
            json!({ "companion": c.id(), "entry": null })
        ),
        json!([])
    );
    assert_eq!(
        code(&m, "lore.show", json!({ "entry": "moonrot" })).0,
        RpcError::NOT_FOUND
    );
}
