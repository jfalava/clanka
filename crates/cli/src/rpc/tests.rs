use super::common::{self, Scripted};
use super::{Machine, ModelName, Open, Out, Request, TakeOne, serve_on};
use crate::actions::Fetch;
use clanka::setup::Paths;
use clanka_core::deps::{LlmRequest, LlmResponse, ToolCall};
use clanka_core::diagnostics::{Event, Recorder};
use clanka_core::model::{Actor, Level, MemoryType, Speaker, Status};
use clanka_core::{Companion, MemoryDraft, Mood};
use clanka_protocol::{Message, PROTOCOL, Progress, RpcError};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    let mut m = Machine::new(all_in(dir), plain(), no_model(), plain());
    m.snapshot = snapshots_in(dir);
    m
}

/// Snapshots as `serve` takes them, with the tests' key, keeping 3.
fn snapshots_in(dir: &Path) -> TakeOne {
    let data = dir.to_owned();
    Box::new(move |id, reason| {
        let taken = clanka_core::snapshot::take(&data, id, "k", reason, super::now(), 3)?;
        taken.as_ref().map(crate::actions::wire).transpose()
    })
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
    heard(machine, method, params, cancelled).0
}

/// The answer to one request and the progress sent before it.
fn heard(
    machine: &Machine,
    method: &str,
    params: Value,
    cancelled: bool,
) -> (Result<Value, RpcError>, Vec<Progress>) {
    heard_on(machine, method, params, &AtomicBool::new(cancelled))
}

/// [`heard`], cancelled when `flag` is set: by the test's own closures, to
/// cancel partway.
fn heard_on(
    machine: &Machine,
    method: &str,
    params: Value,
    flag: &AtomicBool,
) -> (Result<Value, RpcError>, Vec<Progress>) {
    let lines = Lines::default();
    let out = Out(Mutex::new(Box::new(lines.clone())));
    let request = Request {
        id: json!(1),
        cancelled: flag,
        out: &out,
    };
    let answer = machine
        .answer(method, params, &request)
        .map_err(|e| super::rpc_error(&e));
    let progress = lines
        .messages()
        .into_iter()
        .map(|message| match message {
            Message::Notification { params, .. } => serde_json::from_value(params).unwrap(),
            other => panic!("only progress before the answer: {other:?}"),
        })
        .collect();
    (answer, progress)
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
    assert_eq!(
        planned,
        json!({ "turns": [said], "restored": [], "snapshots": [] })
    );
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&soul, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&soul).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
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
fn a_kept_handle_opens_again_off_the_vectors_or_the_settings_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    seed(&mut c);
    let soul = dir.path().join("soul.md");
    let companion = json!({ "companion": c.id() });
    drop(c);

    // config.toml's `[embedding] model`, as the opener and the server read it.
    let setting = Arc::new(Mutex::new("dummy"));
    let opens = Arc::new(AtomicUsize::new(0));
    let open: Open = {
        let (setting, opens) = (setting.clone(), opens.clone());
        Box::new(move |soul: &Path| {
            opens.fetch_add(1, Ordering::Relaxed);
            let embedder = common::Named(*setting.lock().unwrap());
            Ok(Companion::open(
                beside(soul),
                soul,
                common::deps_on(embedder),
            )?)
        })
    };
    let mut m = Machine::new(all_in(dir.path()), open, no_model(), plain());
    m.embedder = {
        let setting = setting.clone();
        Box::new(move || Some((*setting.lock().unwrap()).to_owned()))
    };
    let set = |model| *setting.lock().unwrap() = model;
    let opens = || opens.load(Ordering::Relaxed);
    ok(&m, "overview", companion.clone());
    ok(&m, "overview", companion.clone());
    assert_eq!(opens(), 1, "the handle is kept");

    // The setting changes, the database is untouched: a rebuild is due.
    set("other");
    assert_eq!(code(&m, "overview", companion.clone()).0, RpcError::REEMBED);
    assert_eq!(opens(), 2);
    set("dummy");
    ok(&m, "overview", companion.clone());
    assert_eq!(opens(), 3);

    // The database is re-embedded behind the kept handle, the setting not yet.
    Companion::reembed(
        dir.path(),
        &soul,
        common::deps_on(common::Named("other")),
        &mut |_, _| true,
    )
    .unwrap();
    assert_eq!(code(&m, "overview", companion.clone()).0, RpcError::REEMBED);
    set("other");
    ok(&m, "overview", companion.clone());
    ok(&m, "overview", companion.clone());
    assert_eq!(opens(), 5);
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
        Path::new(created["path"].as_str().unwrap())
            .ends_with(Path::new("lore").join("ashford").join("manor.md"))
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

/// A fetch that writes each file, with progress, and the URLs it was asked
/// for; or answers `fails` instead.
fn fetching(fails: Option<fn() -> anyhow::Error>) -> (Box<Fetch>, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let urls = asked.clone();
    let fetch: Box<Fetch> = Box::new(move |url, path, _, progress| {
        urls.lock().unwrap().push(url.to_owned());
        if let Some(fails) = fails {
            return Err(fails());
        }
        for done in [0, 3] {
            if !progress(done, 3) {
                return Err(clanka_core::Error::Cancelled.into());
            }
        }
        Ok(std::fs::write(path, "not the model")?)
    });
    (fetch, asked)
}

#[test]
fn the_embedding_model_is_listed_and_fetched() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = machine(dir.path());
    let (fetch, asked) = fetching(None);
    m.fetch = fetch;
    let state = ok(&m, "embedding.state", json!({}));
    assert_eq!(state["setting"], "english");
    assert_eq!(state["model"], "all-MiniLM-L6-v2-q");
    let missing = state["missing"].as_array().unwrap().clone();
    assert_eq!(missing.len(), 5);

    let error = ask_as(&m, "embedding.download", json!({}), true).unwrap_err();
    assert_eq!(error.code, RpcError::CANCELLED);
    assert!(asked.lock().unwrap().is_empty());

    // Cancelled while the first file comes in: its next progress stops it.
    let flag = Arc::new(AtomicBool::new(false));
    m.fetch = {
        let flag = flag.clone();
        Box::new(move |_, path, _, progress| {
            flag.store(true, Ordering::SeqCst);
            if !progress(1, 3) {
                return Err(clanka_core::Error::Cancelled.into());
            }
            Ok(std::fs::write(path, "not the model")?)
        })
    };
    let (answer, progress) = heard_on(&m, "embedding.download", json!({}), &flag);
    assert_eq!(answer.unwrap_err().code, RpcError::CANCELLED);
    assert!(progress.is_empty());
    assert_eq!(
        ok(&m, "embedding.state", json!({}))["missing"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let (fetch, asked) = fetching(None);
    m.fetch = fetch;

    let (answer, progress) = heard(&m, "embedding.download", json!({}), false);
    let answer = answer.unwrap();
    assert_eq!(answer["fetched"], Value::Array(missing));
    assert_eq!(asked.lock().unwrap().len(), 5);
    assert!(asked.lock().unwrap()[0].starts_with("https://huggingface.co/"));
    let first = &progress[0];
    assert_eq!(first.message, "Downloading model.onnx");
    assert_eq!((first.done, first.total), (Some(0), Some(3)));
    assert_eq!(progress.len(), 10, "two per file: 0 and all of it");
    assert_eq!(ok(&m, "embedding.state", json!({}))["missing"], json!([]));

    // Whole is checked against the model's checksums, which these are not.
    asked.lock().unwrap().clear();
    ok(&m, "embedding.download", json!({}));
    assert_eq!(asked.lock().unwrap().len(), 5);
}

#[test]
fn vectors_are_rebuilt_over_rpc_and_kept_handles_follow() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    seed(&mut c);
    let companion = json!({ "companion": c.id() });
    drop(c);

    let setting = Arc::new(Mutex::new("dummy"));
    let opens = Arc::new(AtomicUsize::new(0));
    let open: Open = {
        let (setting, opens) = (setting.clone(), opens.clone());
        Box::new(move |soul: &Path| {
            opens.fetch_add(1, Ordering::Relaxed);
            let embedder = common::Named(*setting.lock().unwrap());
            Ok(Companion::open(
                beside(soul),
                soul,
                common::deps_on(embedder),
            )?)
        })
    };
    let mut m = Machine::new(all_in(dir.path()), open, no_model(), plain());
    m.embedder = {
        let setting = setting.clone();
        Box::new(move || Some((*setting.lock().unwrap()).to_owned()))
    };
    // Set before the rebuild while `stop` is: its first progress stops it.
    let (flag, stop) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(true)),
    );
    m.reembed = {
        let (setting, flag, stop) = (setting.clone(), flag.clone(), stop.clone());
        Box::new(move |soul, progress| {
            flag.store(stop.load(Ordering::SeqCst), Ordering::SeqCst);
            let embedder = common::Named(*setting.lock().unwrap());
            let deps = common::deps_on(embedder);
            Ok(Companion::reembed(beside(soul), soul, deps, progress)?)
        })
    };
    ok(&m, "overview", companion.clone());
    *setting.lock().unwrap() = "other";

    let error = ask_as(&m, "doctor.reembed", companion.clone(), true).unwrap_err();
    assert_eq!(error.code, RpcError::CANCELLED);
    let stored = || common::open(dir.path()).stored_embedder().unwrap();
    assert_eq!(stored().as_deref(), Some("dummy"), "nothing rebuilt");
    let (answer, _) = heard_on(&m, "doctor.reembed", companion.clone(), &flag);
    assert_eq!(answer.unwrap_err().code, RpcError::CANCELLED);
    assert_eq!(
        stored().as_deref(),
        Some("dummy"),
        "stopped before the swap"
    );
    stop.store(false, Ordering::SeqCst);

    let (answer, progress) = heard(&m, "doctor.reembed", companion.clone(), false);
    assert_eq!(
        answer.unwrap(),
        json!({ "model": "other", "memories": 2, "changed": true })
    );
    let last = progress.last().unwrap();
    assert_eq!((last.done, last.total), (Some(2), Some(2)));
    assert_eq!(last.message, "Embedding the memories of Nova");
    // Again on the same model: nothing to restart for.
    let again = ok(&m, "doctor.reembed", companion.clone());
    assert_eq!(again["changed"], false);
    // The handle kept from before the rebuild is on the old model: the next
    // request opens the companion again, on the new one.
    ok(&m, "overview", companion.clone());
    assert_eq!(opens.load(Ordering::Relaxed), 2);

    // A companion never opened is not rebuilt, and gets no database.
    let other = tempfile::tempdir().unwrap();
    std::fs::copy(dir.path().join("soul.md"), other.path().join("soul.md")).unwrap();
    let mut m = machine(other.path());
    m.reembed = Box::new(|_, _| panic!("nothing to rebuild"));
    assert_eq!(code(&m, "doctor.reembed", companion).0, RpcError::NOT_FOUND);
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 1);
}

#[test]
fn a_new_companion_is_made_only_once_its_model_is_here() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[keys]\nstore = \"file\"\n").unwrap();
    let made = || {
        let names = std::fs::read_dir(dir.path()).unwrap();
        let mut names: Vec<_> = names
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".md") || name == "keys")
            .collect();
        names.sort();
        names
    };
    let nova = json!({ "name": "Nova" });

    // Offline: nothing is made.
    let mut m = machine(dir.path());
    let (fetch, asked) = fetching(Some(|| anyhow::anyhow!("offline")));
    m.fetch = fetch;
    let (code_, why) = code(&m, "init", nova.clone());
    assert_eq!(code_, RpcError::INTERNAL);
    assert!(why.contains("offline"), "{why}");
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(made().is_empty());

    // A body that makes no soul.md is refused before anything is fetched.
    asked.lock().unwrap().clear();
    let unclosed = json!({ "name": "Nova", "body": "# Nova\n\n<!-- never closed\n" });
    let (code_, why) = code(&m, "init", unclosed);
    assert_eq!(code_, RpcError::REFUSED);
    assert!(
        why.starts_with("the persona body does not make a valid soul.md: "),
        "{why}"
    );
    assert!(asked.lock().unwrap().is_empty());

    // Cancelled before the fetch, or during it: nothing is made.
    m.fetch = fetching(Some(|| clanka_core::Error::Cancelled.into())).0;
    assert_eq!(code(&m, "init", nova.clone()).0, RpcError::CANCELLED);
    let error = ask_as(&m, "init", nova.clone(), true).unwrap_err();
    assert_eq!(error.code, RpcError::CANCELLED);
    assert!(made().is_empty());

    m.fetch = fetching(None).0;
    let created = ok(&m, "init", nova);
    let id: uuid::Uuid = serde_json::from_value(created["id"].clone()).unwrap();
    let soul = clanka_core::soul::Soul::load(Path::new(created["soul"].as_str().unwrap())).unwrap();
    assert_eq!((soul.traits.id, soul.traits.name.as_str()), (id, "Nova"));
    assert!(dir.path().join(format!("keys/{id}.key")).exists());
    assert_eq!(made(), [format!("{id}.md"), "keys".to_owned()]);
    assert_eq!(ok(&m, "embedding.state", json!({}))["missing"], json!([]));
}

/// A root whose config.toml keeps keys in files, and a machine on it whose
/// opener embeds with `model` and answers its errors.
fn root(model: &'static str) -> (tempfile::TempDir, Machine) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[keys]\nstore = \"file\"\n").unwrap();
    let open: Open = Box::new(move |soul: &Path| {
        let deps = common::deps_on(common::Named(model));
        Ok(Companion::open(beside(soul), soul, deps)?)
    });
    let mut m = Machine::new(all_in(dir.path()), open, no_model(), plain());
    m.snapshot = snapshots_in(dir.path());
    (dir, m)
}

/// Nova in a root of [`root`], with memories, a lore grant and her key in the
/// file store, as `clanka export` reads it.
fn nova_to_export() -> (tempfile::TempDir, Machine, Value) {
    let (dir, m) = root("dummy");
    let mut c = common::open(dir.path());
    seed(&mut c);
    let id = c.id();
    drop(c);
    let soul = dir.path().join("soul.md");
    let text = std::fs::read_to_string(&soul).unwrap();
    std::fs::write(
        &soul,
        text.replacen(
            "name = \"Nova\"\n",
            "name = \"Nova\"\nlore = [\"places\"]\n",
            1,
        ),
    )
    .unwrap();
    let keys = dir.path().join("keys");
    clanka::setup::write_private(&keys, &keys.join(format!("{id}.key")), "k").unwrap();
    (dir, m, json!(id))
}

#[test]
fn a_companion_moves_through_an_export() {
    let (a, from, id) = nova_to_export();
    let out = tempfile::tempdir().unwrap();
    let to = out.path().join("nova");
    let export = |dir: &Path| json!({ "companion": id, "dir": dir });

    assert_eq!(
        code(&from, "export", export(Path::new("nova"))).0,
        RpcError::REFUSED
    );
    let exported = ok(&from, "export", export(&to));
    assert_eq!(
        (&exported["name"], &exported["id"], &exported["lore"]),
        (&json!("Nova"), &id, &json!(["places"]))
    );
    let mut files: Vec<_> = std::fs::read_dir(&to)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, ["companion.db", "key", "soul.md"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&to), mode(&to.join("key"))), (0o700, 0o600));
    }
    let (code_, why) = code(&from, "export", export(&to));
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("already exists"), "{why}");
    // One never opened exports too, and imports whole.
    let (never, fresh) = root("dummy");
    std::fs::copy(a.path().join("soul.md"), never.path().join("soul.md")).unwrap();
    std::fs::copy(
        a.path().join("config.toml"),
        never.path().join("config.toml"),
    )
    .unwrap();
    let keys = never.path().join("keys");
    clanka::setup::write_private(
        &keys,
        &keys.join(format!("{}.key", id.as_str().unwrap())),
        "k",
    )
    .unwrap();
    let blank = out.path().join("never");
    ok(&fresh, "export", json!({ "companion": id, "dir": blank }));
    let (landing_dir, landing) = root("dummy");
    let imported = ok(&landing, "import", json!({ "dir": blank }));
    assert_eq!(imported["check"], json!({ "state": "opened" }));
    // Into the root's key files, as its config.toml says, never the OS keyring.
    let landed = format!("keys/{}.key", id.as_str().unwrap());
    assert!(landing_dir.path().join(landed).is_file());

    let (_b, there) = root("dummy");
    let import = json!({ "dir": to });
    let (answer, progress) = heard(&there, "import", import.clone(), false);
    let imported = answer.unwrap();
    assert_eq!(imported["check"], json!({ "state": "opened" }));
    assert_eq!(
        imported["missing_lore"],
        json!(["lore grants \"places\", which names no entry here"])
    );
    let phases: Vec<_> = progress.iter().map(|p| p.message.as_str()).collect();
    assert_eq!(
        phases,
        [
            "Storing the key",
            "Copying the database",
            "Opening it to check it"
        ]
    );
    let companion = json!({ "companion": id });
    assert_eq!(
        ok(&there, "memories", companion.clone())
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // A second import refuses, and the first stays whole.
    let (code_, why) = code(&there, "import", import.clone());
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("is already here"), "{why}");
    assert_eq!(
        ok(&there, "memories", companion).as_array().unwrap().len(),
        2
    );

    // Vectors from another model: imported, with the rebuild to do.
    let (c, elsewhere) = root("other");
    let imported = ok(&elsewhere, "import", import.clone());
    assert_eq!(
        imported["check"],
        json!({ "state": "reembed", "stored": "dummy" })
    );
    assert!(
        c.path()
            .join(format!("{}.md", id.as_str().unwrap()))
            .exists()
    );

    // A file that is not the import's fails the open: the import stays.
    let (e, _) = root("dummy");
    let open: Open = Box::new(|_| {
        let path = std::path::PathBuf::from("/models/model.onnx");
        let source = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        Err(clanka_core::Error::Io { path, source }.into())
    });
    let unreadable = Machine::new(all_in(e.path()), open, no_model(), plain());
    let imported = ok(&unreadable, "import", import.clone());
    assert_eq!(imported["check"]["state"], "unchecked");
    assert!(
        e.path()
            .join(format!("{}.md", id.as_str().unwrap()))
            .exists()
    );

    // A companion that does not open for a reason of its own goes again.
    let (d, _) = root("dummy");
    let open: Open = Box::new(|_| Err(clanka_core::Error::Key("not this one".into()).into()));
    let refusing = Machine::new(all_in(d.path()), open, no_model(), plain());
    let (_, why) = code(&refusing, "import", import);
    assert!(why.contains("removed again"), "{why}");
    let left: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "config.toml" && name != "keys")
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let keys = d.path().join("keys");
    assert!(!keys.exists() || std::fs::read_dir(keys).unwrap().count() == 0);
}

#[test]
fn a_frozen_companion_arrives_frozen() {
    let (_a, from, id) = nova_to_export();
    let companion = json!({ "companion": id });
    ok(&from, "doctor.freeze", companion.clone());
    let out = tempfile::tempdir().unwrap();
    let dir = out.path().join("nova");
    ok(&from, "export", json!({ "companion": id, "dir": dir }));
    let (_b, there) = root("dummy");
    let imported = ok(&there, "import", json!({ "dir": dir }));
    assert_eq!(imported["check"], json!({ "state": "opened" }));
    assert_eq!(ok(&there, "overview", companion.clone())["frozen"], true);
    ok(&there, "doctor.unfreeze", companion.clone());
    assert_eq!(ok(&there, "overview", companion)["frozen"], false);
}

#[test]
fn an_export_is_deleted_only_as_it_was_written() {
    let (_a, from, id) = nova_to_export();
    let out = tempfile::tempdir().unwrap();
    let export = |name: &str| {
        let dir = out.path().join(name);
        ok(&from, "export", json!({ "companion": id, "dir": dir }));
        json!({ "dir": dir })
    };

    // Nova is set up here and her key opens it: the database is kept.
    let whole = export("whole");
    let removed = ok(&from, "export.remove", whole);
    assert_eq!(removed["left"], json!([]));
    assert_eq!(removed["kept"]["reason"], "export");
    assert!(!out.path().join("whole").exists());
    let snapshots = ok(&from, "doctor.snapshots", json!({ "companion": id }));
    assert_eq!(snapshots, json!([removed["kept"]]));
    let plan = json!({ "companion": id, "snapshot": removed["kept"]["name"] });
    assert_eq!(ok(&from, "doctor.restore_plan", plan)["memories"], 0);

    // Not set up on this machine: nothing to keep it for, and it goes all the same.
    let elsewhere = export("elsewhere");
    let (_b, there) = root("dummy");
    assert_eq!(
        ok(&there, "export.remove", elsewhere),
        json!({ "left": [], "kept": null })
    );
    assert!(!out.path().join("elsewhere").exists());

    let kept = export("kept");
    std::fs::write(out.path().join("kept/notes.txt"), "mine").unwrap();
    let removed = ok(&from, "export.remove", kept);
    assert_eq!(removed["left"], json!(["notes.txt"]));
    assert!(removed["kept"].is_object());
    assert!(out.path().join("kept/notes.txt").exists());

    // Asked not to keep it, as Move does: nothing is kept, and it goes.
    let unkept = export("unkept");
    let unkept = json!({ "dir": unkept["dir"], "keep": false });
    assert_eq!(
        ok(&from, "export.remove", unkept),
        json!({ "left": [], "kept": null })
    );
    assert!(!out.path().join("unkept").exists());
    let snapshots = ok(&from, "doctor.snapshots", json!({ "companion": id }));
    assert_eq!(snapshots.as_array().unwrap().len(), 2, "the two kept above");

    // Set up here, but its database cannot be kept: nothing goes.
    let broken = export("broken");
    std::fs::write(out.path().join("broken/companion.db"), "not a database").unwrap();
    assert_eq!(code(&from, "export.remove", broken).0, RpcError::REFUSED);
    for name in ["soul.md", "companion.db", "key"] {
        assert!(
            out.path().join("broken").join(name).exists(),
            "{name} stays"
        );
    }
    let snapshots = ok(&from, "doctor.snapshots", json!({ "companion": id }));
    assert_eq!(snapshots.as_array().unwrap().len(), 2, "still the two");

    // No key here: not an export, so nothing goes.
    let other = json!({ "dir": out.path().join("kept") });
    assert_eq!(code(&from, "export.remove", other).0, RpcError::REFUSED);
    assert!(out.path().join("kept/notes.txt").exists());
    let relative = json!({ "dir": "kept" });
    assert_eq!(code(&from, "export.remove", relative).0, RpcError::REFUSED);
}

/// A machine on `dir` whose opener and rebuild embed with the model the
/// returned setting names, as config.toml's would; `before_rebuild` runs as
/// each rebuild starts.
fn on_setting(
    dir: &Path,
    before_rebuild: impl Fn() + Send + Sync + 'static,
) -> (Machine, Arc<Mutex<&'static str>>) {
    let setting = Arc::new(Mutex::new("dummy"));
    let open: Open = {
        let setting = setting.clone();
        Box::new(move |soul: &Path| {
            let embedder = common::Named(*setting.lock().unwrap());
            Ok(Companion::open(
                beside(soul),
                soul,
                common::deps_on(embedder),
            )?)
        })
    };
    let mut m = Machine::new(all_in(dir), open, no_model(), plain());
    m.snapshot = snapshots_in(dir);
    m.embedder = {
        let setting = setting.clone();
        Box::new(move || Some((*setting.lock().unwrap()).to_owned()))
    };
    m.reembed = {
        let setting = setting.clone();
        Box::new(move |soul, progress| {
            before_rebuild();
            let deps = common::deps_on(common::Named(*setting.lock().unwrap()));
            Ok(Companion::reembed(beside(soul), soul, deps, progress)?)
        })
    };
    (m, setting)
}

/// A second soul.md beside `dir`'s, named `name`, never opened.
fn another(dir: &Path, name: &str) -> uuid::Uuid {
    let text = std::fs::read_to_string(dir.join("soul.md")).unwrap();
    let old = clanka_core::soul::Soul::parse(&text).unwrap().traits.id;
    let id = uuid::Uuid::now_v7();
    let text = text
        .replace(&old.to_string(), &id.to_string())
        .replace("name = \"Nova\"", &format!("name = \"{name}\""));
    std::fs::write(dir.join(format!("{}.md", name.to_lowercase())), text).unwrap();
    id
}

/// The chores of the section headed `name` (`Lore` for the lore's).
fn chores_of(report: &Value, name: &str) -> Option<Vec<String>> {
    let section =
        report["sections"].as_array().unwrap().iter().find(|s| {
            s["head"]["name"] == name || (name == "Lore" && s["head"]["kind"] == "lore")
        })?;
    let chores = section["chores"].as_array().unwrap();
    Some(
        chores
            .iter()
            .map(|c| c["chore"].as_str().unwrap().to_owned())
            .collect(),
    )
}

#[test]
fn tidy_over_rpc_reports_and_does_only_what_it_is_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    seed(&mut c);
    let nova = c.id();
    c.set_frozen(true).unwrap();
    drop(c);
    edit_persona(
        dir.path(),
        "# Nova\n\nYou are Nova, who keeps a lighthouse.\n",
    );
    let ora = another(dir.path(), "Ora");
    // A lore with a line repeating its writer's own, and a stub.
    let lore = dir.path().join("lore");
    std::fs::create_dir(&lore).unwrap();
    let line = |kind: &str, at: i64, text: &str| {
        format!(
            "{{\"id\":\"{}\",\"kind\":\"{kind}\",\"by\":\"{nova}\",\"name\":\"Nova\",\"at\":{at},\"text\":\"{text}\"}}\n",
            uuid::Uuid::now_v7()
        )
    };
    let harbor = line("deed", 1, "Nova mended the harbour nets before dawn")
        + &line("deed", 2, "Nova mended the harbour nets again before dawn");
    std::fs::write(lore.join("harbor.ledger.jsonl"), harbor).unwrap();
    std::fs::write(
        lore.join("lighthouse.ledger.jsonl"),
        line("stub", 3, "The lighthouse"),
    )
    .unwrap();

    let (m, setting) = on_setting(dir.path(), || {});
    ok(&m, "lore.new", json!({ "entry": "harbor", "title": null }));
    let tidy = |order: Value| ok(&m, "tidy", order);
    let every = |apply: bool, strike: bool| json!({ "companion": null, "apply": apply, "sleep": false, "strike_repeats": strike });
    let report = tidy(every(false, false));
    let nova_chores = chores_of(&report, "Nova").unwrap();
    for chore in ["persona_changed", "frozen", "size"] {
        assert!(nova_chores.contains(&chore.to_owned()), "{nova_chores:?}");
    }
    assert_eq!(
        chores_of(&report, "Ora").unwrap().last().unwrap(),
        "never_opened"
    );
    assert!(!dir.path().join(format!("{ora}.db")).exists());
    let lore_chores = chores_of(&report, "Lore").unwrap();
    assert_eq!(lore_chores, ["repeated", "stub"]);
    let left = report["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["chores"].as_array().unwrap())
        .filter(|c| {
            !["size", "never_opened", "missing_grant"].contains(&c["chore"].as_str().unwrap())
        })
        .count();
    assert_eq!(report["left"], left);
    assert_eq!(report["stopped"], false);

    // Another model in config.toml: reported, and rebuilt only with apply.
    *setting.lock().unwrap() = "other";
    let report = tidy(every(false, false));
    assert!(
        chores_of(&report, "Nova")
            .unwrap()
            .contains(&"stale_vectors".to_owned())
    );
    // Opened on the model its vectors are from, or refused.
    let stored = |model| {
        let deps = common::deps_on(common::Named(model));
        let soul = dir.path().join("soul.md");
        let c = Companion::open(dir.path(), &soul, deps).unwrap();
        c.stored_embedder().unwrap().unwrap()
    };
    assert_eq!(stored("dummy"), "dummy");
    let (answer, progress) = heard(&m, "tidy", every(true, false), false);
    let report = answer.unwrap();
    let section = report["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["head"]["name"] == "Nova")
        .unwrap();
    assert!(
        section["chores"]
            .as_array()
            .unwrap()
            .contains(&json!({ "chore": "rebuilt", "memories": 2 }))
    );
    assert!(
        chores_of(&report, "Nova")
            .unwrap()
            .contains(&"frozen".to_owned()),
        "opened after it"
    );
    assert_eq!(stored("other"), "other");
    let rebuilding = progress
        .iter()
        .find(|p| p.message == "Rebuilding the vectors of Nova" && p.done.is_some());
    assert_eq!(rebuilding.unwrap().total, Some(2));
    // A snapshot first, once, named in the report; Ora was never rebuilt.
    let chores = chores_of(&report, "Nova").unwrap();
    let at = |name: &str| chores.iter().position(|c| c == name).unwrap();
    assert!(at("snapshot") < at("rebuilt"), "{chores:?}");
    assert_eq!(chores.iter().filter(|c| *c == "snapshot").count(), 1);
    let taken = ok(&m, "doctor.snapshots", json!({ "companion": nova }));
    assert_eq!(taken.as_array().unwrap().len(), 1);
    assert_eq!(taken[0]["reason"], "tidy");
    assert!(
        !chores_of(&report, "Ora")
            .unwrap()
            .contains(&"snapshot".to_owned())
    );

    // Repeats are struck when asked, and then gone.
    let report = tidy(every(false, true));
    assert_eq!(
        chores_of(&report, "Lore").unwrap(),
        ["struck_repeats", "stub"]
    );
    assert_eq!(
        chores_of(&tidy(every(false, false)), "Lore").unwrap(),
        ["stub"]
    );

    // One companion named: no other section, and no lore.
    let one = json!({ "companion": nova, "apply": false, "sleep": false, "strike_repeats": false });
    let report = tidy(one);
    assert_eq!(report["sections"].as_array().unwrap().len(), 1);
    assert!(chores_of(&report, "Lore").is_none());
}

#[test]
fn a_cancelled_tidy_answers_what_it_did() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["Nova", "Ora"] {
        let mut c = match name {
            "Nova" => common::open(dir.path()),
            _ => {
                let id = another(dir.path(), name);
                let soul = dir.path().join("ora.md");
                let c = Companion::open(dir.path(), &soul, common::deps_on(common::Dummy)).unwrap();
                assert_eq!(c.id(), id);
                c
            }
        };
        seed(&mut c);
    }
    let apply =
        json!({ "companion": null, "apply": true, "sleep": false, "strike_repeats": false });

    let (m, _) = on_setting(dir.path(), || {});
    assert_eq!(
        code_of(heard(&m, "tidy", apply.clone(), true).0),
        RpcError::CANCELLED
    );

    // Stopped inside the first rebuild: nothing ran, nothing changed.
    let flag = Arc::new(AtomicBool::new(false));
    let (m, setting) = {
        let flag = flag.clone();
        on_setting(dir.path(), move || flag.store(true, Ordering::SeqCst))
    };
    *setting.lock().unwrap() = "other";
    let (answer, _) = heard_on(&m, "tidy", apply.clone(), &flag);
    assert_eq!(code_of(answer), RpcError::CANCELLED);
    assert_eq!(
        common::open(dir.path())
            .stored_embedder()
            .unwrap()
            .as_deref(),
        Some("dummy")
    );

    // Stopped once the first rebuild is done: the report so far.
    let flag = Arc::new(AtomicBool::new(false));
    let rebuilds = Arc::new(AtomicUsize::new(0));
    let (m, setting) = {
        let (flag, rebuilds) = (flag.clone(), rebuilds.clone());
        on_setting(dir.path(), move || {
            // The second rebuild never starts.
            assert_eq!(rebuilds.fetch_add(1, Ordering::SeqCst), 0);
            flag.store(false, Ordering::SeqCst);
        })
    };
    *setting.lock().unwrap() = "other";
    let stop_after = flag.clone();
    let mut m = m;
    let rebuild = std::mem::replace(&mut m.reembed, Box::new(|_, _| unreachable!()));
    m.reembed = Box::new(move |soul, progress| {
        let rebuilt = rebuild(soul, progress);
        stop_after.store(true, Ordering::SeqCst);
        rebuilt
    });
    let (answer, _) = heard_on(&m, "tidy", apply, &flag);
    let report = answer.unwrap();
    assert_eq!(report["stopped"], true);
    assert_eq!(report["sections"].as_array().unwrap().len(), 1);
    let chores = &report["sections"][0]["chores"];
    assert!(
        chores
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["chore"] == "rebuilt"),
        "{chores}"
    );
}

fn code_of(answer: Result<Value, RpcError>) -> i64 {
    answer.unwrap_err().code
}

#[test]
fn tidy_compacts_through_the_handle_it_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    let session = c.open_session().unwrap();
    let long = "the tide came in ".repeat(64 * 1024);
    for _ in 0..3 {
        c.record_turn(session, Speaker::User, &long).unwrap();
    }
    c.set_frozen(true).unwrap();
    c.delete_all_memory().unwrap();
    let companion = json!({ "companion": c.id() });
    drop(c);
    let (m, _) = on_setting(dir.path(), || {});
    ok(&m, "overview", companion);
    let apply =
        json!({ "companion": null, "apply": true, "sleep": false, "strike_repeats": false });
    let report = ok(&m, "tidy", apply);
    assert!(
        chores_of(&report, "Nova")
            .unwrap()
            .contains(&"compacted".to_owned()),
        "{report}"
    );
}

#[test]
fn tics_are_found_in_each_reply_given() {
    let dir = tempfile::tempdir().unwrap();
    let m = machine(dir.path());
    let replies = json!({ "replies": [
        "That isn't courage. That's the current.",
        "I went to the shop and bought bread.",
    ] });
    assert_eq!(
        ok(&m, "tics", replies),
        json!([
            { "tics": [{ "kind": "negation", "quote": "That isn't courage. That's the current." }] },
            { "tics": [] },
        ])
    );
}

#[test]
fn a_snapshot_is_taken_listed_restored_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    seed(&mut c);
    let id = c.id();
    drop(c);
    // On the clock snapshots are named by, as `serve`'s companions are.
    let open: Open = Box::new(|soul| {
        let mut deps = common::deps_on(common::Dummy);
        deps.clock = Box::new(clanka_core::deps::SystemClock);
        Ok(Companion::open(beside(soul), soul, deps)?)
    });
    let mut m = Machine::new(all_in(dir.path()), open, no_model(), plain());
    m.snapshot = snapshots_in(dir.path());
    let later = || std::thread::sleep(std::time::Duration::from_millis(2));
    let companion = json!({ "companion": id });
    let count = |m: &Machine| {
        ok(m, "memories", companion.clone())
            .as_array()
            .unwrap()
            .len()
    };
    // Kept open across everything below, as the app keeps it.
    assert_eq!(count(&m), 2);

    let (taken, progress) = heard(&m, "doctor.snapshot", companion.clone(), false);
    let taken = taken.unwrap();
    assert_eq!(taken["reason"], "manual");
    assert_eq!(progress[0].message, "Taking a snapshot of Nova");
    let of = |snapshot: &Value| json!({ "companion": id, "snapshot": snapshot["name"] });

    // Written after it: the plan counts what a restore takes away.
    later();
    ok(&m, "doctor.delete", json!({ "companion": id, "ids": [1] }));
    let deletion = ok(
        &m,
        "doctor.delete_plan",
        json!({ "companion": id, "ids": [2] }),
    );
    assert_eq!(deletion["snapshots"], json!([taken["name"]]));
    let plan = ok(&m, "doctor.restore_plan", of(&taken));
    assert_eq!(plan["snapshot"], taken);
    assert!(plan["writes"].as_u64().unwrap() >= 1, "{plan}");

    // Refused unfrozen, with nothing changed.
    let (code_, _) = code(&m, "doctor.restore", of(&taken));
    assert_eq!(code_, RpcError::REFUSED);
    assert_eq!(count(&m), 1);

    ok(&m, "doctor.freeze", companion.clone());
    later();
    let restored = ok(&m, "doctor.restore", of(&taken));
    assert_eq!(restored["from"], taken);
    assert_eq!(restored["kept"]["reason"], "restore");
    // The kept handle was let go: the next request opens the restored file.
    assert_eq!(count(&m), 2);
    assert_eq!(ok(&m, "overview", companion.clone())["frozen"], true);

    let listed = ok(&m, "doctor.snapshots", companion.clone());
    assert_eq!(listed, json!([restored["kept"], taken]), "newest first");
    let (code_, _) = code(
        &m,
        "doctor.restore",
        json!({ "companion": id, "snapshot": "x.db" }),
    );
    assert_eq!(code_, RpcError::REFUSED);

    ok(&m, "doctor.snapshot_remove", of(&taken));
    let listed = ok(&m, "doctor.snapshots", companion);
    assert_eq!(listed, json!([restored["kept"]]));
    let (code_, _) = code(&m, "doctor.snapshot_remove", of(&taken));
    assert_eq!(code_, RpcError::REFUSED);
}

#[test]
fn the_gateway_restarts_only_where_the_plugin_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    let restarts = Arc::new(AtomicUsize::new(0));
    let restarting = |m: &mut Machine| {
        let restarts = restarts.clone();
        m.restart = Box::new(move || {
            restarts.fetch_add(1, Ordering::SeqCst);
            Ok(vec!["hermes-gateway.service".into()])
        });
    };

    let mut without = machine(dir.path());
    restarting(&mut without);
    assert_eq!(ok(&without, "hello", json!({}))["hermes"], false);
    let (code_, why) = code(&without, "hermes.restart", json!({}));
    assert_eq!(code_, RpcError::REFUSED);
    assert!(why.contains("not installed"), "{why}");
    assert_eq!(restarts.load(Ordering::SeqCst), 0, "nothing restarted");

    let mut with = machine(dir.path());
    restarting(&mut with);
    with.hermes = Box::new(|| true);
    assert_eq!(ok(&with, "hello", json!({}))["hermes"], true);
    assert_eq!(
        ok(&with, "hermes.restart", json!({})),
        json!({ "restarted": ["hermes-gateway.service"] })
    );
    assert_eq!(restarts.load(Ordering::SeqCst), 1);

    // Hermes's own words when it does not.
    with.restart = Box::new(|| anyhow::bail!("hermes gateway was not restarted: no gateway"));
    let (code_, why) = code(&with, "hermes.restart", json!({}));
    assert_eq!(code_, RpcError::INTERNAL);
    assert!(why.contains("no gateway"), "{why}");
}

#[test]
fn eval_scores_a_cases_file_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = common::open(dir.path());
    seed(&mut c);
    let m = machine(dir.path());
    let id = c.id();
    drop(c);
    let cases = "[[case]]\nquery = \"where is Marisol\"\nexpect = [\"OSLO\", \"Lisbon\"]\n\
                 reject = [\"marisol\"]\n";
    let order = json!({ "companion": id, "cases": cases });
    let (answer, progress) = heard(&m, "eval", order.clone(), false);
    let report = answer.unwrap();
    // Oslo is a fact's value of the memory about Marisol; Lisbon is nowhere.
    let case = &report["cases"][0];
    assert_eq!(case["query"], "where is Marisol");
    assert_eq!(case["expected"][0]["text"], "OSLO");
    assert!(case["expected"][0]["rank"].as_u64().is_some(), "{report}");
    assert_eq!(
        case["expected"][1],
        json!({ "text": "Lisbon", "rank": null })
    );
    assert_eq!(case["unwanted"][0]["text"], "marisol");
    assert_eq!(
        (&report["found"], &report["expected"]),
        (&json!(1), &json!(2))
    );
    assert_eq!(report["unwanted"], 1);
    let p = &progress[progress.len() - 1];
    assert_eq!(
        (p.message.as_str(), p.done, p.total),
        ("Case 1 of 1", Some(0), Some(1))
    );

    // A file that cannot fail is refused, and a cancel answers -32800.
    let pointless = json!({ "companion": id, "cases": "case = []\n" });
    let (code_, why) = code(&m, "eval", pointless);
    assert_eq!((code_, why.as_str()), (RpcError::REFUSED, "no cases"));
    let (answer, _) = heard(&m, "eval", order, true);
    assert_eq!(answer.unwrap_err().code, RpcError::CANCELLED);
}
