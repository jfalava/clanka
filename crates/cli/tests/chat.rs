mod common;

use clanka::chat::converse;
use clanka::status::Session;
use clanka_core::Error;
use clanka_core::deps::{LlmRequest, LlmResponse, Role, ToolCall};
use common::{Scripted, TOKEN, open, open_with};
use std::io::Write;
use std::sync::{Arc, Mutex};

/// What the chat model was asked, as the roles and texts of each request.
type Asked = Arc<Mutex<Vec<Vec<(Role, String)>>>>;

/// A chat model that answers with `replies` in order and keeps each request.
fn scripted(replies: Vec<Result<&'static str, &'static str>>) -> (Scripted, Asked) {
    let asked = Asked::default();
    let (seen, mut replies) = (asked.clone(), replies.into_iter());
    let model = Scripted::new(move |r: &LlmRequest| {
        let said = r.messages.iter().map(|m| (m.role, m.content.clone()));
        seen.lock().unwrap().push(said.collect());
        match replies.next().expect("a reply for every request") {
            Ok(text) => Ok(LlmResponse {
                text: text.into(),
                tool_calls: Vec::new(),
            }),
            Err(e) => Err(Error::Llm(e.into())),
        }
    });
    (model, asked)
}

/// The notes stream, kept so a test can read it after the chat ends.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<u8>>>);
impl Notes {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}
impl Write for Notes {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A terminal that went away: every write fails.
struct Closed;
impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
}

/// A message whose reply failed stays on record with no reply after it. The
/// next request carries it joined to the next message, so the model never gets
/// two user messages in a row, and the history after that alternates again. A
/// reply is shown and kept without its em dashes.
#[test]
fn a_message_whose_reply_failed_goes_out_with_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let (model, asked) = scripted(vec![
        Err("503"),
        Ok("\n\n I'm here \u{2014} sit down."),
        Ok("Always."),
    ]);
    let chat = open_with(dir.path(), model);
    let writer = open(dir.path());
    let (mut out, notes, status) = (Vec::new(), Notes::default(), Notes::default());
    converse(
        chat,
        writer,
        4000,
        None,
        "my dad died\n\nare you there?\nthanks\n".as_bytes(),
        &mut out,
        notes.clone(),
        Session::to("clanka", status.clone()),
    )
    .unwrap();

    let user = |text: &str| (Role::User, text.to_owned());
    let nova = |text: &str| (Role::Assistant, text.to_owned());
    assert_eq!(
        *asked.lock().unwrap(),
        [
            vec![user("my dad died")],
            vec![user("my dad died\n\nare you there?")],
            vec![
                user("my dad died\n\nare you there?"),
                nova("I'm here, sit down."),
                user("thanks")
            ],
        ]
    );
    // Only replies reach stdout, without the model's leading whitespace.
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "Nova> I'm here, sit down.\nNova> Always.\n"
    );
    let notes = notes.text();
    assert!(notes.contains("no reply: "), "{notes}");
    assert!(notes.contains("Your message was kept"), "{notes}");

    // The terminal hears each step: at rest, replying, the reply that failed,
    // each one that came, and that the chat was left. The base64 was made with
    // `printf '%s' … | base64`.
    let status = status.text();
    let records: Vec<&str> = status
        .split("\x1b\\")
        .filter_map(|sequence| sequence.strip_prefix("\x1b]7501;"))
        .collect();
    let (reflection, chat): (Vec<&str>, Vec<&str>) =
        records.iter().partition(|r| r.contains(":id=reflect"));
    let states: Vec<&str> = chat.iter().map(|r| r.split(':').next().unwrap()).collect();
    assert_eq!(
        states,
        [
            "state=idle",
            "state=working",
            "state=error",
            "state=working",
            "state=done",
            "state=working",
            "state=done",
            "state=idle"
        ],
        "{chat:?}"
    );
    assert_eq!(
        chat[0],
        "state=idle:app=clanka:title=Y2xhbmthOiBDaGF0dGluZyB3aXRoIE5vdmE=:\
         msg=Q2hhdHRpbmcgd2l0aCBOb3Zh"
    );
    assert_eq!(
        chat[1],
        "state=working:app=clanka:title=Y2xhbmthOiBOb3ZhIGlzIHJlcGx5aW5n:\
         msg=Tm92YSBpcyByZXBseWluZw=="
    );
    assert_eq!(
        chat[4],
        "state=done:app=clanka:title=Y2xhbmthOiBOb3ZhIHJlcGxpZWQ=:msg=Tm92YSByZXBsaWVk"
    );
    // Reflections have their own record, gone once the last one ends, which
    // is before the chat's own last report.
    assert!(reflection[0].starts_with("state=working:id=reflect:app=clanka:"));
    assert_eq!(*reflection.last().unwrap(), "state=clear:id=reflect");
    assert_eq!(*records.last().unwrap(), chat[7]);
}

/// The doctor token ends the chat without reaching the model, and a frozen
/// companion refuses to chat at all.
#[test]
fn the_doctor_token_ends_the_chat_and_frozen_memory_refuses_one() {
    let dir = tempfile::tempdir().unwrap();
    let (model, asked) = scripted(vec![Ok("Hello.")]);
    let chat = open_with(dir.path(), model);
    let notes = Notes::default();
    converse(
        chat,
        open(dir.path()),
        4000,
        None,
        format!("/triage\nhi\n{TOKEN}\nstill there?\n").as_bytes(),
        Vec::new(),
        notes.clone(),
        Session::off(),
    )
    .unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1, "only \"hi\" was answered");
    assert!(notes.text().contains("Memory frozen for the doctor"));
    // `/triage` is answered by clanka, not the model, and is no turn.
    assert!(
        notes.text().contains(
            "triage for Nova\nNow: no conversation open.\n\
             Diagnostics are off"
        ),
        "{}",
        notes.text()
    );

    // With no reply scripted, a request would panic.
    let (model, asked) = scripted(Vec::new());
    let refused = converse(
        open_with(dir.path(), model),
        open(dir.path()),
        4000,
        None,
        "hi\n".as_bytes(),
        Vec::new(),
        Notes::default(),
        Session::off(),
    )
    .unwrap_err();
    assert!(refused.to_string().contains("frozen"), "{refused}");
    assert!(asked.lock().unwrap().is_empty());
}

/// When the terminal is gone the conversation is over: no panic, and no model
/// call for input that is still waiting.
#[test]
fn a_closed_terminal_ends_the_chat_without_a_model_call() {
    let dir = tempfile::tempdir().unwrap();
    let (model, asked) = scripted(Vec::new());
    converse(
        open_with(dir.path(), model),
        open(dir.path()),
        4000,
        None,
        "hi\n".as_bytes(),
        Vec::new(),
        Closed,
        Session::off(),
    )
    .unwrap();
    assert!(asked.lock().unwrap().is_empty());
}

/// A dream starts with `~~`, and its replies may call wake_up, quoting what
/// woke the companion. The call is answered before the reply goes on: words
/// it made up itself, even ones it said earlier in the dream, don't wake it,
/// and it carries on; words the dream told it this turn do, and what it says
/// after the answer is the moment it wakes. The text on both sides of the
/// call is the reply. The wake pass settles a mood, and the chat goes on
/// awake, without wake_up.
#[test]
fn a_dream_wakes_by_the_companions_choice_and_the_chat_goes_on_awake() {
    let dir = tempfile::tempdir().unwrap();
    // Each request's tools and its last message.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (seen, mut replies) = (
        asked.clone(),
        vec![
            ("Her ring is gone from the sill.", None),
            ("I search the drawers.", Some("her ring is gone")),
            ("Steam fills the room.", None),
            ("", Some("“The ring went with her.”")),
            ("I wake, shaking.", None),
            ("Hello.", None),
        ]
        .into_iter(),
    );
    let chat = open_with(
        dir.path(),
        Scripted::new(move |r: &LlmRequest| {
            let last = r.messages.last().unwrap();
            seen.lock().unwrap().push((
                r.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                last.role,
                last.content.clone(),
            ));
            let (text, because) = replies.next().expect("a reply for every request");
            Ok(LlmResponse {
                text: text.into(),
                tool_calls: because
                    .map(|b| ToolCall {
                        id: "w".into(),
                        name: "wake_up".into(),
                        arguments: serde_json::json!({ "because": b }).to_string(),
                    })
                    .into_iter()
                    .collect(),
            })
        }),
    );
    // The writer settles a mood when it wakes, and keeps nothing otherwise.
    let dreamt = Arc::new(Mutex::new(String::new()));
    let kept = dreamt.clone();
    let writer = open_with(
        dir.path(),
        Scripted::new(move |r: &LlmRequest| {
            let waking = r.system.contains("waking up") && r.messages.len() == 1;
            if waking {
                *kept.lock().unwrap() = r.messages[0].content.clone();
            }
            Ok(LlmResponse {
                text: String::new(),
                tool_calls: if waking {
                    vec![ToolCall {
                        id: "m".into(),
                        name: "settle_mood".into(),
                        arguments: r#"{"valence": -0.5, "energy": 0.1, "warmth": 0.3, "cause": "a kitchen I can't place"}"#.into(),
                    }]
                } else {
                    Vec::new()
                },
            })
        }),
    );
    let (mut out, notes) = (Vec::new(), Notes::default());
    converse(
        chat,
        writer,
        4000,
        None,
        "~~ You're in your mother's kitchen.\nThe kettle screams.\n\
         Her voice, from nowhere: the ring went with her to the grave.\nhi\n"
            .as_bytes(),
        &mut out,
        notes.clone(),
        Session::off(),
    )
    .unwrap();

    assert_eq!(
        String::from_utf8(out).unwrap(),
        "Nova> Her ring is gone from the sill.\nNova> I search the drawers.\n\
         Nova> Steam fills the room.\nNova> I wake, shaking.\nNova> Hello.\n"
    );
    let asked = asked.lock().unwrap();
    let tools: Vec<_> = asked.iter().map(|(tools, _, _)| tools.len()).collect();
    assert_eq!(tools, [1, 1, 0, 1, 0, 0]);
    assert_eq!(
        (asked[2].1, asked[2].2.as_str()),
        (Role::Tool, clanka_core::dream::STAY)
    );
    assert_eq!(
        (asked[4].1, asked[4].2.as_str()),
        (Role::Tool, clanka_core::dream::WAKING)
    );
    let dreamt = dreamt.lock().unwrap();
    assert!(
        dreamt.contains("(you) I search the drawers.\n\nSteam fills the room."),
        "{dreamt}"
    );
    let notes = notes.text();
    assert!(notes.contains("Nova wakes: 0 fragments linger"), "{notes}");
    assert!(!notes.contains("nothing of it was kept"), "{notes}");

    let c = open(dir.path());
    assert_eq!(c.dreaming().unwrap(), None);
    assert_eq!(c.mood().unwrap().unwrap().cause, "a kitchen I can't place");
    // "hi" is a waking conversation of its own.
    let awake = c.assemble("x", 4000, &Default::default()).unwrap();
    let said: Vec<&str> = awake.turns.iter().map(|t| t.content.as_str()).collect();
    assert_eq!(said, ["hi", "Hello."]);
}

/// Leaving mid-dream drops it: nothing of it is kept, and the companion is
/// awake again for whatever opens it next.
#[test]
fn leaving_mid_dream_keeps_nothing_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let (model, _) = scripted(vec![Ok("Where am I?")]);
    let notes = Notes::default();
    converse(
        open_with(dir.path(), model),
        open(dir.path()),
        4000,
        None,
        "~~ You're on a pier.\n".as_bytes(),
        Vec::new(),
        notes.clone(),
        Session::off(),
    )
    .unwrap();
    assert!(
        notes.text().contains("nothing of it was kept"),
        "{}",
        notes.text()
    );
    let c = open(dir.path());
    assert_eq!(c.dreaming().unwrap(), None);
    assert_eq!(c.mood().unwrap(), None);
    assert!(c.active_memories().unwrap().is_empty());
}

/// A companion granted lore may open an entry itself with read_lore in any
/// reply: the call is answered with the entry, the entry stays open for the
/// rest of the conversation, and the text around the call is the reply. A
/// companion with no lore is offered no tools, so its replies still stream.
#[test]
fn a_companion_with_lore_reads_it_itself() {
    let dir = tempfile::tempdir().unwrap();
    let soul = dir.path().join("soul.md");
    drop(open(dir.path()));
    let text = std::fs::read_to_string(&soul).unwrap();
    std::fs::write(
        &soul,
        text.replacen("doctor_token", "lore = [\"moonrot\"]\ndoctor_token", 1),
    )
    .unwrap();
    let lore = clanka_core::lore::Lore::new(dir.path().join("lore"));
    lore.write_entry(
        "moonrot",
        "+++\ntitle = \"The moonrot\"\n+++\n\nGrey spots on the palms come first.\n",
    )
    .unwrap();

    // Each request's tools and its last message.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (seen, mut replies) = (
        asked.clone(),
        vec![
            ("Let me think.", Some("moonrot")),
            ("Grey spots, first.", None),
        ]
        .into_iter(),
    );
    let mut chat = open_with(
        dir.path(),
        Scripted::new(move |r: &LlmRequest| {
            let last = r.messages.last().unwrap();
            seen.lock().unwrap().push((
                r.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                last.role,
                last.content.clone(),
            ));
            let (text, entry) = replies.next().expect("a reply for every request");
            Ok(LlmResponse {
                text: text.into(),
                tool_calls: entry
                    .map(|e| ToolCall {
                        id: "l".into(),
                        name: "read_lore".into(),
                        arguments: serde_json::json!({ "entry": e }).to_string(),
                    })
                    .into_iter()
                    .collect(),
            })
        }),
    );
    chat.set_lore(Some(lore.clone()));
    let mut out = Vec::new();
    converse(
        chat,
        open(dir.path()),
        4000,
        None,
        "what does the sickness look like?\n".as_bytes(),
        &mut out,
        Notes::default(),
        Session::off(),
    )
    .unwrap();

    assert_eq!(
        String::from_utf8(out).unwrap(),
        "Nova> Let me think.\nNova> Grey spots, first.\n"
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].0, ["read_lore"]);
    assert_eq!(asked[1].1, Role::Tool);
    assert!(
        asked[1].2.contains("Grey spots on the palms"),
        "{}",
        asked[1].2
    );
    let mut c = open(dir.path());
    c.set_lore(Some(lore));
    let session = c.session_in_progress().unwrap().unwrap();
    let context = c.lore_context(session, "and then?", true).unwrap().unwrap();
    assert!(context.contains("Grey spots on the palms"), "{context}");
    let said: Vec<String> = c
        .assemble("x", 4000, &Default::default())
        .unwrap()
        .turns
        .into_iter()
        .map(|t| t.content)
        .collect();
    assert_eq!(
        said,
        [
            "what does the sickness look like?",
            "Let me think.\n\nGrey spots, first."
        ]
    );

    // Without lore, nothing is offered.
    let dir = tempfile::tempdir().unwrap();
    let tools = Arc::new(Mutex::new(Vec::new()));
    let seen = tools.clone();
    let model = Scripted::new(move |r: &LlmRequest| {
        seen.lock().unwrap().push(r.tools.len());
        Ok(LlmResponse {
            text: "Hi.".into(),
            tool_calls: Vec::new(),
        })
    });
    converse(
        open_with(dir.path(), model),
        open(dir.path()),
        4000,
        None,
        "hi\n".as_bytes(),
        Vec::new(),
        Notes::default(),
        Session::off(),
    )
    .unwrap();
    assert_eq!(*tools.lock().unwrap(), [0]);
}
