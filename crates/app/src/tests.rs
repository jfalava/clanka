//! Headless tests of the app's contracts, through the window where they can
//! be: keys found and pressed, text typed. `clanka rpc` is played by a fake
//! server on in-process pipes, which records what the app asked.

use crate::actions;
use crate::fixtures::{self, KESTREL, WREN};
use crate::machines::THIS_MAC;
use crate::rpc::Client;
use crate::state::{App, Data, Link, Purpose, Tab};
use clanka_protocol::{Message, PROGRESS, PROTOCOL, RpcError};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// A fake `clanka rpc`: `answer` is given each message the app sends and a
/// way to write back. Every message is also passed on to the receiver, so a
/// test sees what was asked and in what order. The server ends when the app
/// drops its client.
fn fake(
    mut answer: impl FnMut(&Message, &mut dyn FnMut(Message)) + Send + 'static,
) -> (Client<Purpose>, Receiver<Message>) {
    let (app_reads, mut server_writes) = std::io::pipe().unwrap();
    let (server_reads, app_writes) = std::io::pipe().unwrap();
    let (seen, asked) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(server_reads).lines() {
            let Ok(line) = line else { break };
            let message = Message::decode(&line).expect("the app sends JSON-RPC");
            let _ = seen.send(message.clone());
            answer(&message, &mut |reply: Message| {
                let _ = writeln!(server_writes, "{}", reply.encode());
            });
        }
    });
    (Client::over(app_reads, app_writes, Arc::new(|| {})), asked)
}

fn reply(id: &Value, result: Value) -> Message {
    Message::Response {
        id: id.clone(),
        outcome: Ok(result),
    }
}

fn hello(id: &Value, protocol: u32) -> Message {
    reply(
        id,
        serde_json::to_value(fixtures::greeting(protocol, "0.6.0")).unwrap(),
    )
}

fn runtime(state: App) -> Runtime<App> {
    let mut rt = crate::app()
        .init(move || state)
        .headless_runtime((1100.0, 720.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}

/// Frames until `done`, giving the reader thread time between them.
fn until(rt: &mut Runtime<App>, what: &str, done: impl Fn(&Runtime<App>) -> bool) {
    for _ in 0..400 {
        rt.frame(1.0 / 60.0);
        if done(rt) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("nothing keyed {key:?} is shown"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn shown(rt: &Runtime<App>, key: &str) -> bool {
    rt.find(key).is_some()
}

fn says(rt: &Runtime<App>, words: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)))
}

fn type_text(rt: &mut Runtime<App>, text: &str) {
    for c in text.chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

fn scene(name: &str) -> App {
    let mut app = App::new();
    let (_, apply) = fixtures::SCENES
        .iter()
        .find(|(n, _)| *n == name)
        .expect("a scene of that name");
    apply(&mut app);
    app
}

fn methods(asked: &Receiver<Message>) -> Vec<String> {
    asked
        .try_iter()
        .filter_map(|m| match m {
            Message::Request { method, .. } | Message::Notification { method, .. } => Some(method),
            Message::Response { .. } => None,
        })
        .collect()
}

#[test]
fn the_doctor_is_off_at_launch_and_on_for_one_companion_at_a_time() {
    assert!(
        App::new().doctor.is_empty(),
        "nothing is repaired at launch"
    );
    let mut app = scene("overview");
    app.tab = Tab::Doctor;
    let mut rt = runtime(app);
    let repair_keys = [
        "freeze",
        "unfreeze",
        "ask-end-session",
        "delete-all-command",
    ];

    // Off: the Doctor tab says so, and no tab offers a repair.
    assert!(shown(&rt, "doctor-off") && shown(&rt, "frozen-line"));
    for key in repair_keys {
        assert!(!shown(&rt, key), "{key} is shown with the doctor off");
    }
    press(&mut rt, "tabs-tab-1");
    assert_eq!(rt.state.tab, Tab::Memories);
    assert!(!shown(&rt, "tick/7") && !shown(&rt, "ticked"));
    press(&mut rt, "tabs-tab-3");
    assert_eq!(rt.state.tab, Tab::Log);
    assert!(!shown(&rt, "rollback/103"));
    // Nor does asking for one by any other way get a question asked.
    rt.update(|s, _| actions::ask_delete(s, vec![7]));
    assert!(rt.state.open.as_ref().unwrap().asking.is_none());

    // On for Kestrel: the controls are there.
    press(&mut rt, "doctor-switch");
    assert!(shown(&rt, "rollback/103"));
    press(&mut rt, "tabs-tab-4");
    assert!(shown(&rt, "freeze") && shown(&rt, "delete-all-command"));
    assert!(!shown(&rt, "doctor-off"));

    // Wren, on the same machine, is still off.
    press(&mut rt, &format!("companion/{THIS_MAC}/{WREN}"));
    rt.update(|s, _| {
        let mut wren = fixtures::overview();
        (wren.id, wren.name) = (WREN, "Wren".into());
        s.open.as_mut().unwrap().overview = Data::ready(wren);
    });
    settle(&mut rt);
    assert!(!rt.state.doctor_on());
    assert!(shown(&rt, "doctor-off"));
    for key in repair_keys {
        assert!(
            !shown(&rt, key),
            "{key} is shown for Wren, whose doctor is off"
        );
    }

    // Back on Kestrel, its switch is as it was left.
    press(&mut rt, &format!("companion/{THIS_MAC}/{KESTREL}"));
    assert!(rt.state.doctor_on());
}

#[test]
fn a_rollback_runs_only_with_the_name_typed_exactly() {
    let (client, asked) = fake(|_, _| {});
    let mut app = scene("rollback");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    let rolled_back = |asked: &Receiver<Message>| {
        std::thread::sleep(Duration::from_millis(50));
        methods(asked).iter().any(|m| m == "doctor.rollback")
    };

    // Nothing typed, then near misses: the button does nothing.
    press(&mut rt, "confirm");
    assert!(!rolled_back(&asked), "rolled back with no name typed");
    press(&mut rt, "typed-name");
    for typed in ["kestrel", "Kestre", "Kestrel!"] {
        rt.update(|s, _| {
            if let Some(crate::state::Asking::Rollback { typed, .. }) =
                s.open.as_mut().unwrap().asking.as_mut()
            {
                *typed = rune::TextEdit::new("");
            }
        });
        settle(&mut rt);
        type_text(&mut rt, typed);
        press(&mut rt, "confirm");
        assert!(!rolled_back(&asked), "rolled back with {typed:?} typed");
        assert!(rt.state.open.as_ref().unwrap().asking.is_some());
    }

    // The name itself: the rollback goes, with the plan's `seen`.
    rt.update(|s, _| {
        if let Some(crate::state::Asking::Rollback { typed, .. }) =
            s.open.as_mut().unwrap().asking.as_mut()
        {
            *typed = rune::TextEdit::new("");
        }
    });
    settle(&mut rt);
    press(&mut rt, "typed-name");
    type_text(&mut rt, "Kestrel");
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    let order = asked
        .try_iter()
        .find_map(|m| match m {
            Message::Request { method, params, .. } if method == "doctor.rollback" => Some(params),
            _ => None,
        })
        .expect("the rollback was sent");
    let entry = fixtures::log().into_iter().find(|e| e.id == 103).unwrap();
    assert_eq!(
        order,
        json!({ "companion": KESTREL, "to": entry.created_at, "seen": 105 })
    );
}

#[test]
fn a_protocol_mismatch_is_reported_and_nothing_else_is_asked() {
    for (theirs, advice) in [
        (PROTOCOL + 1, "Get a newer clanka app"),
        // The command is set as inline code, so the text has no backticks.
        (PROTOCOL - 1, "Run clanka upgrade on This Mac"),
    ] {
        let (client, asked) = fake(move |m, send| {
            if let Message::Request { id, .. } = m {
                send(hello(id, theirs));
            }
        });
        let mut app = App::new();
        actions::attach(&mut app, THIS_MAC, client);
        let mut rt = runtime(app);
        until(&mut rt, "the mismatch", |rt| {
            matches!(rt.state.machines[0].link, Link::Mismatch(_))
        });
        settle(&mut rt);
        // The sidebar's tooltip and Settings › Machines both give the advice.
        let line = crate::view::status_line(&rt.state.machines[0], jfalava_ui_rune::kit(true));
        assert!(line.contains(advice), "{line}");
        assert!(
            rt.state.machines[0].client.is_none(),
            "the connection is closed"
        );
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(methods(&asked), ["hello"]);
        assert!(rt.state.machines[0].companions.value.is_none());
    }
}

#[test]
fn answers_progress_and_errors_come_through_to_the_window() {
    let (release, released) = channel::<()>();
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        let progress = |message: &str| Message::Notification {
            method: PROGRESS.into(),
            params: json!({ "id": id, "message": message }),
        };
        match method.as_str() {
            "hello" => send(hello(id, PROTOCOL)),
            "list" => send(reply(id, serde_json::to_value(fixtures::listed()).unwrap())),
            "overview" => {
                send(progress("Opening Kestrel"));
                // Held until the test has seen the progress.
                let _ = released.recv();
                send(Message::Response {
                    id: id.clone(),
                    outcome: Err(RpcError::new(RpcError::NOT_FOUND, "no companion here")),
                });
            }
            "memories" => send(reply(
                id,
                serde_json::to_value(fixtures::memories()).unwrap(),
            )),
            _ => send(reply(id, json!([]))),
        }
    });
    let mut app = App::new();
    actions::attach(&mut app, THIS_MAC, client);
    let mut rt = runtime(app);
    let kestrel = format!("companion/{THIS_MAC}/{KESTREL}");
    until(&mut rt, "the companions listed", |rt| shown(rt, &kestrel));
    assert!(matches!(&rt.state.machines[0].link, Link::Connected(g) if g.clanka == "0.6.0"));
    assert!(says(&rt, "clanka 0.6.0"));

    press(&mut rt, &kestrel);
    until(&mut rt, "the progress", |rt| says(rt, "Opening Kestrel"));
    assert!(shown(&rt, "progress"));
    release.send(()).unwrap();
    until(&mut rt, "the error", |rt| {
        says(rt, "This companion could not be opened: no companion here")
    });
    assert!(!shown(&rt, "progress"), "progress stays after the answer");
    assert_eq!(
        methods(&asked),
        [
            "hello",
            "list",
            "overview",
            "memories",
            "doctor.check_facts"
        ]
    );
}

#[test]
fn a_recall_replaced_by_a_newer_one_is_cancelled() {
    let (client, asked) = fake(|_, _| {});
    let mut app = scene("recall");
    app.machines[0].client = Some(client);
    app.open.as_mut().unwrap().found = Data::default();
    let mut rt = runtime(app);
    press(&mut rt, "recall");
    press(&mut rt, "recall");
    std::thread::sleep(Duration::from_millis(50));
    let sent: Vec<Message> = asked.try_iter().collect();
    let first = match &sent[0] {
        Message::Request { id, method, .. } if method == "recall" => id.clone(),
        other => panic!("the first message is a recall, not {other:?}"),
    };
    assert!(
        matches!(&sent[1], Message::Notification { method, params }
            if method == "$/cancelRequest" && params["id"] == first),
        "the first recall is cancelled: {sent:?}"
    );
    assert!(matches!(&sent[2], Message::Request { method, .. } if method == "recall"));
    assert_eq!(sent.len(), 3);
}

/// A real child that exits at once, as a released clanka without `rpc` does.
fn ended_by(script: &str) -> String {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", script]);
    let mut app = App::new();
    app.machines
        .push(crate::state::Machine::new("oci-box", true));
    let client = Client::spawn(command, Arc::new(|| {})).unwrap();
    actions::attach(&mut app, "oci-box", client);
    for _ in 0..400 {
        actions::poll(&mut app);
        if let Link::Failed(why) = &app.machines[1].link {
            return why.clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the machine never failed");
}

#[test]
fn a_clanka_without_rpc_is_said_to_be_too_old_or_missing() {
    let why = ended_by("echo \"error: unrecognized subcommand 'rpc'\" >&2; exit 2");
    assert!(
        why.contains("too old for the app or not installed"),
        "{why}"
    );
    assert!(why.contains("`clanka upgrade` there"), "{why}");
    assert!(
        why.contains("unrecognized subcommand 'rpc'"),
        "stderr is kept: {why}"
    );
    let why = ended_by("exit 127");
    assert!(
        why.contains("too old for the app or not installed"),
        "{why}"
    );
    // Something else that ends it early is not blamed on the version.
    let why = ended_by("echo 'out of memory' >&2; exit 1");
    assert!(!why.contains("too old"), "{why}");
    assert!(
        why.contains("exit status 1") && why.contains("out of memory"),
        "{why}"
    );
}

#[test]
fn an_update_is_offered_only_to_a_bundled_app_and_later_puts_it_away() {
    // A test binary, like a development build, is in no bundle: it never asks.
    let mut app = App::new();
    crate::update::check(&mut app);
    assert!(app.update_task.is_none());

    assert!(
        crate::update::newer("0.10.0", "0.9.3"),
        "by number, not text"
    );
    assert!(!crate::update::newer("0.6.1", "0.6.1"));
    assert!(!crate::update::newer("0.6.0", "0.6.1"));

    let mut rt = runtime(scene("update-available"));
    assert!(says(&rt, "clanka 0.7.0 is available"));
    press(&mut rt, "update-close");
    assert!(!shown(&rt, "update"), "× puts the badge away");
}

#[test]
fn the_app_menu_follows_the_update_and_a_check_from_it_answers() {
    let item = |app: &App, bundled| {
        let (title, action) = crate::update::menu_entry(app, bundled);
        (title, action.is_some())
    };
    assert_eq!(item(&App::new(), true), ("Check for Updates…".into(), true));
    assert_eq!(
        item(&App::new(), false),
        ("Check for Updates…".into(), false),
        "a development build checks for nothing"
    );
    for (name, title, enabled) in [
        ("update-available", "Update to clanka 0.7.0", true),
        ("update-updating", "Updating to clanka 0.7.0…", false),
        ("update-done", "Update Ready: Relaunch", true),
        ("update-failed", "Update Failed: Try Again", true),
    ] {
        assert_eq!(item(&scene(name), true), (title.into(), enabled), "{name}");
    }

    let mut rt = runtime(scene("update-latest"));
    assert!(says(&rt, "clanka is up to date"));
    press(&mut rt, "update-checked-close");
    assert!(!shown(&rt, "update-checked-close"));
    assert!(says(
        &runtime(scene("update-check-failed")),
        "Could not resolve host"
    ));
}

fn help(rt: &Runtime<App>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("nothing keyed {key:?} is shown"))
        .help
}

#[test]
fn the_badge_warns_of_the_gateway_only_where_the_hermes_plugin_is() {
    let gateway = Some("This will restart Hermes' gateway".to_owned());
    assert_eq!(help(&runtime(scene("update-available")), "update"), gateway);
    assert_eq!(help(&runtime(scene("update-no-hermes")), "update"), None);

    // The test `clanka upgrade` makes: the plugin's library is a file under
    // Hermes's root, which a profile's HERMES_HOME is inside.
    let root = std::env::temp_dir().join(format!("clanka-app-hermes-{}", std::process::id()));
    let plugin = root.join("plugins/clanka");
    std::fs::create_dir_all(plugin.join("_clanka.abi3.so")).unwrap();
    let profile = root.join("profiles/work");
    assert_eq!(crate::update::hermes_root(profile.clone()), root);
    assert!(
        !crate::update::has_plugin(&root),
        "a directory by that name is not the plugin"
    );
    std::fs::remove_dir(plugin.join("_clanka.abi3.so")).unwrap();
    std::fs::write(plugin.join("_clanka.abi3.so"), b"").unwrap();
    assert!(crate::update::has_plugin(&crate::update::hermes_root(
        profile
    )));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_failed_update_shows_why_in_its_details() {
    let mut rt = runtime(scene("update-failed"));
    assert!(
        !says(&rt, "Permission denied"),
        "the reason waits for Details"
    );
    press(&mut rt, "update-details");
    assert!(shown(&rt, "update-why") && says(&rt, "Permission denied"));
    press(&mut rt, "update-details-close");
    assert!(!shown(&rt, "update-why"));
    assert!(shown(&rt, "update"), "closing Details keeps the badge");
}

/// The app and jfalava-ui-rune each declare Rune, at the same rev. At two revs
/// Cargo builds two copies, and the build fails with a `Kit` that is not a
/// `Kit`; this says why first.
#[test]
fn the_menu_items_have_their_shortcuts() {
    let items = crate::menu::items(&App::new(), true);
    assert_eq!(
        items.len(),
        6,
        "update, Settings…, Toggle Sidebar and the three zooms"
    );
    use crate::menu::{ACTUAL_SIZE, SETTINGS, SIDEBAR, ZOOM_IN, ZOOM_OUT};
    for s in [SETTINGS, SIDEBAR, ACTUAL_SIZE, ZOOM_IN, ZOOM_OUT] {
        assert!(s.parse::<rune::Shortcut>().is_ok(), "{s} parses");
    }
}

#[test]
fn settings_are_kept_and_a_missing_or_broken_file_keeps_the_defaults() {
    use crate::prefs::{self, Prefs, Theme};
    let dir = std::env::temp_dir().join(format!("clanka-prefs-{}", std::process::id()));
    let file = dir.join("app/settings.json");
    assert_eq!(prefs::load(&file), Prefs::default());
    let kept = Prefs {
        theme: Theme::Light,
        zoom: 1.25,
        check_at_launch: false,
    };
    prefs::save(&file, &kept).unwrap();
    assert_eq!(prefs::load(&file), kept);
    std::fs::write(&file, "{ not json").unwrap();
    assert_eq!(prefs::load(&file), Prefs::default());
    // A file from an older app, without a later setting, keeps what it has.
    std::fs::write(&file, r#"{"theme":"dark"}"#).unwrap();
    assert_eq!(prefs::load(&file).theme, Theme::Dark);
    assert!(prefs::load(&file).check_at_launch);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_footer_hides_the_sidebar_and_the_bottom_left_brings_it_back() {
    let mut rt = runtime(scene("overview"));
    assert!(!shown(&rt, "sidebar-toggle"), "no titlebar toggle at all");
    assert!(
        !shown(&rt, "show-sidebar"),
        "nothing to show while it is open"
    );
    let footer = rt.presented("open-settings").expect("Settings").0;
    let toggle = rt.presented("hide-sidebar").expect("the toggle").0;
    assert_eq!(
        footer[3], toggle[3],
        "Settings and the toggle are one height"
    );
    assert_eq!(toggle[2], toggle[3], "the toggle is square");
    press(&mut rt, "hide-sidebar");
    assert!(!rt.state.sidebar.is_open());
    assert!(!shown(&rt, "sidebar-toggle"));
    let (x, y) = rt
        .find("show-sidebar")
        .expect("the toggle in the bottom left");
    assert!(x < 60.0 && y > 720.0 - 60.0, "bottom left: {x}, {y}");
    press(&mut rt, "show-sidebar");
    assert!(rt.state.sidebar.is_open());
}

#[test]
fn zoom_steps_through_the_sizes_and_stops_at_either_end() {
    let mut app = App::new();
    actions::zoom_by(&mut app, 1);
    assert_eq!(app.prefs.zoom, 1.1);
    for _ in 0..10 {
        actions::zoom_by(&mut app, 1);
    }
    assert_eq!(app.prefs.zoom, 1.5, "the largest size holds");
    for _ in 0..10 {
        actions::zoom_by(&mut app, -1);
    }
    assert_eq!(app.prefs.zoom, 0.9, "the smallest size holds");
    // A size edited by hand steps from the nearest one.
    app.prefs.zoom = 1.2;
    actions::zoom_by(&mut app, 1);
    assert_eq!(app.prefs.zoom, 1.4);
}

#[test]
fn a_check_from_settings_answers_there_and_not_over_the_main_window() {
    let rt = runtime(scene("settings-checked"));
    assert!(
        !shown(&rt, "update-checked-close"),
        "no dialog in the main window"
    );
    let mut app = scene("settings-checked");
    app.checked_in_settings = false;
    let rt = runtime(app);
    assert!(
        shown(&rt, "update-checked-close"),
        "a check from the menu still asks there"
    );
}

#[test]
fn zoom_keys_follow_the_character_not_the_us_key() {
    let mut rt = runtime(scene("overview"));
    let cmd = |key: &str, shift: bool| KeyEvent {
        key: Key::Text(key.into()),
        mods: Mods {
            cmd: true,
            logo: true,
            shift,
            ..Mods::default()
        },
    };
    // ⌘+ on a layout with its own + key (Spanish), then ⇧⌘= on a US one, then ⌘= there.
    for (key, shift, zoom) in [("+", false, 1.1), ("+", true, 1.25), ("=", false, 1.4)] {
        rt.key(cmd(key, shift));
        settle(&mut rt);
        assert_eq!(rt.state.prefs.zoom, zoom, "{key} shift {shift}");
    }
    rt.key(cmd("-", false));
    settle(&mut rt);
    assert_eq!(rt.state.prefs.zoom, 1.25);
    rt.key(cmd("0", false));
    settle(&mut rt);
    assert_eq!(rt.state.prefs.zoom, 1.0);
}

#[test]
fn settings_lists_the_packages_the_app_is_built_with() {
    let packages = crate::view::settings::packages();
    let rune = packages.iter().find(|p| p.name == "rune").expect("Rune");
    assert_eq!(rune.license, "MIT");
    assert!(
        packages
            .iter()
            .all(|p| p.license_url.starts_with("https://")),
        "every package links its license"
    );
}

#[test]
fn cargo_lock_has_one_rune() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
        .expect("the workspace's Cargo.lock");
    for name in ["rune", "rune-kit"] {
        let sources: std::collections::BTreeSet<&str> = lock
            .split("[[package]]")
            .filter(|p| p.lines().any(|l| l == format!("name = \"{name}\"")))
            .filter_map(|p| p.lines().find_map(|l| l.strip_prefix("source = ")))
            .collect();
        assert_eq!(
            sources.len(),
            1,
            "Cargo.lock has {name} from {sources:?}: set the Rune rev in crates/app/Cargo.toml \
             to the one jfalava-ui-rune uses (its Cargo.toml)"
        );
    }
}
