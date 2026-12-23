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

/// The Settings window alone, as `--window settings` renders it.
fn settings_runtime(state: App) -> Runtime<App> {
    let spec = rune::AppSpec {
        fonts: jfalava_ui_rune::FONTS,
        families: jfalava_ui_rune::FAMILIES,
        ..rune::AppSpec::new(
            "settings",
            (640.0, 700.0),
            App::new,
            crate::view::settings::view,
        )
    };
    let mut rt = rune::App::new(spec)
        .init(move || state)
        .headless_runtime((640.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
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
    press(&mut rt, "tabs-tab-6");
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
    for (theirs, advice, word) in [
        (
            PROTOCOL + 1,
            "newer than this app. Update the app with Check for Updates…",
            "app too old",
        ),
        // The command is set as inline code, so the text has no backticks.
        (
            PROTOCOL - 1,
            "Run clanka upgrade on this Mac",
            "clanka too old",
        ),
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
        let k = jfalava_ui_rune::kit(true);
        let line = crate::view::status_line(&rt.state.machines[0], k);
        assert!(line.contains(advice), "{line}");
        // The word beside its name says which end to update.
        assert_eq!(crate::view::link_word(&rt.state.machines[0], k).0, word);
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
    let head = format!("machine-head/{THIS_MAC}");
    assert!(help(&rt, &head).is_some_and(|h| h.starts_with("clanka 0.6.0")));

    press(&mut rt, &kestrel);
    until(&mut rt, "the progress", |rt| says(rt, "Opening Kestrel"));
    assert!(shown(&rt, "progress"));
    release.send(()).unwrap();
    until(&mut rt, "the error", |rt| {
        says(rt, "This companion could not be opened: no companion here")
    });
    assert!(!shown(&rt, "progress"), "progress stays after the answer");
    // The model's state is asked at connect, for Home, and again when a companion
    // does not open, since the model is the one cause the app can mend.
    let seen = std::cell::RefCell::new(Vec::new());
    until(&mut rt, "the model's state again", |_| {
        let mut seen = seen.borrow_mut();
        seen.extend(methods(&asked));
        seen.iter().filter(|m| *m == "embedding.state").count() == 2
    });
    assert_eq!(
        seen.into_inner(),
        [
            "hello",
            "list",
            "embedding.state",
            "overview",
            "memories",
            "doctor.check_facts",
            "embedding.state"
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
    assert!(why.contains("missing or too old for the app"), "{why}");
    assert!(why.contains("`clanka upgrade` there"), "{why}");
    assert!(
        why.contains("unrecognized subcommand 'rpc'"),
        "stderr is kept: {why}"
    );
    let why = ended_by("exit 127");
    assert!(why.contains("missing or too old for the app"), "{why}");
    // Something else that ends it early is not blamed on the version.
    let why = ended_by("echo 'out of memory' >&2; exit 1");
    assert!(!why.contains("too old"), "{why}");
    assert!(
        why.contains("Exit status 1.") && why.contains("out of memory"),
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
fn an_upgrade_names_its_steps_and_is_done_once_installed_whatever_hermes_says() {
    use crate::update::{Step, upgrade};
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("clanka-app-upgrade-{}", std::process::id()));
    // A bundle whose clanka prints what `clanka upgrade` prints to a pipe when
    // Hermes refuses to restart its gateway without a terminal, and whose
    // --version says `version` afterwards.
    let bundle = |name: &str, version: &str| {
        let bundle = dir.join(name);
        let clanka = bundle.join("Contents/MacOS/clanka");
        std::fs::create_dir_all(clanka.parent().unwrap()).unwrap();
        std::fs::write(
            &clanka,
            format!(
                "#!/bin/sh\n\
                 [ \"$1\" = --version ] && {{ echo 'clanka {version}'; exit 0; }}\n\
                 echo 'clanka 0.6.0 is now 0.7.0: /Users/me/.local/bin/clanka'\n\
                 echo 'Restarting the gateway: hermes gateway restart'\n\
                 echo 'Error: the gateway was not restarted (exit status: 1); it still runs the old build' >&2\n\
                 exit 1\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&clanka, std::fs::Permissions::from_mode(0o755)).unwrap();
        bundle
    };
    let heard = std::cell::RefCell::new(Vec::new());
    let installed = upgrade(&bundle("installed", "0.7.0"), "0.7.0", |step| {
        heard.borrow_mut().push(step)
    });
    assert_eq!(*heard.borrow(), [Step::Refreshing, Step::Restarting]);
    let note = installed
        .expect("installed: done, not failed")
        .expect("with a note");
    assert!(note.contains("gateway was not restarted"), "{note}");

    let not = upgrade(&bundle("not-installed", "0.6.0"), "0.7.0", |_| {});
    assert!(not.is_err_and(|why| why.contains("gateway was not restarted")));
    let _ = std::fs::remove_dir_all(&dir);

    let mut rt = runtime(scene("update-refreshing"));
    assert!(says(&rt, "Refreshing Hermes' profiles…"));
    rt = runtime(scene("update-done-note"));
    assert!(says(&rt, "Relaunch"), "installed: offered as done");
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
        7,
        "update, Settings…, Find Tics…, Toggle Sidebar and the three zooms"
    );
    use crate::menu::{ACTUAL_SIZE, SETTINGS, SIDEBAR, ZOOM_IN, ZOOM_OUT};
    for s in [SETTINGS, SIDEBAR, ACTUAL_SIZE, ZOOM_IN, ZOOM_OUT] {
        assert!(s.parse::<rune::Shortcut>().is_ok(), "{s} parses");
    }
}

#[test]
fn settings_are_kept_and_a_missing_or_broken_file_keeps_the_defaults() {
    use crate::prefs::{self, Appearance, Palette, Prefs};
    let dir = std::env::temp_dir().join(format!("clanka-prefs-{}", std::process::id()));
    let file = dir.join("app/settings.json");
    assert_eq!(prefs::load(&file), Prefs::default());
    let kept = Prefs {
        appearance: Appearance::Dark,
        palette: Palette::Plain,
        zoom: 1.25,
        check_at_launch: false,
        chores_at_launch: true,
        editor: Some("zed --wait".into()),
        collapsed: ["oci-box".to_owned()].into(),
    };
    prefs::save(&file, &kept).unwrap();
    assert_eq!(prefs::load(&file), kept);
    std::fs::write(&file, "{ not json").unwrap();
    assert_eq!(prefs::load(&file), Prefs::default());
    // A file from an older app, without a later setting, keeps what it has.
    std::fs::write(&file, r#"{"theme":"dark"}"#).unwrap();
    assert_eq!(prefs::load(&file).appearance, Appearance::Dark);
    assert_eq!(prefs::load(&file).palette, Palette::Clanka);
    assert!(prefs::load(&file).check_at_launch);
    assert_eq!(prefs::load(&file).editor, None);
    assert!(prefs::load(&file).collapsed.is_empty());
    assert!(
        !prefs::load(&file).chores_at_launch,
        "an older file looks for no chores"
    );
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

/// A directory of its own under the system's temporary one, removed on drop.
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("clanka-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The params of every request for `method` the app sent so far.
fn sent(asked: &Receiver<Message>, method: &str) -> Vec<Value> {
    asked
        .try_iter()
        .filter_map(|m| match m {
            Message::Request {
                method: m, params, ..
            } if m == method => Some(params),
            _ => None,
        })
        .collect()
}

#[test]
fn a_changed_save_goes_back_with_the_hash_it_started_from_and_a_refusal_keeps_the_edit() {
    use crate::editor::EditState;
    use std::os::unix::fs::PermissionsExt;
    let original = "+++\nid = \"x\"\n+++\n# Kestrel\n";
    // The first write is refused, the second written with a new hash.
    let mut writes = 0;
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        match method.as_str() {
            "soul.read" => send(reply(
                id,
                json!({ "path": fixtures::SOUL, "text": original, "hash": "h0" }),
            )),
            "soul.write" => {
                writes += 1;
                send(match writes {
                    1 => Message::Response {
                        id: id.clone(),
                        outcome: Err(RpcError::new(RpcError::REFUSED, "not a valid soul.md: bad")),
                    },
                    _ => reply(
                        id,
                        json!({ "hash": "h1", "lint": serde_json::to_value(fixtures::lint()).unwrap() }),
                    ),
                });
            }
            _ => send(reply(id, json!(null))),
        }
    });
    let scratch = Scratch::new("edit");
    let mut app = scene("soul");
    app.machines[0].client = Some(client);
    app.edits_dir = Some(scratch.0.clone());
    let mut rt = runtime(app);
    press(&mut rt, "edit-soul");
    until(&mut rt, "the soul.md read", |rt| {
        rt.state
            .editing
            .as_ref()
            .is_some_and(|e| e.state == EditState::Open)
    });
    let file = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&scratch.0), mode(&file)), (0o700, 0o600));

    // An unchanged file sends nothing; a save sends the text with the read's hash.
    settle(&mut rt);
    assert!(sent(&asked, "soul.write").is_empty());
    std::fs::write(&file, "broken").unwrap();
    until(&mut rt, "the refusal", |rt| {
        matches!(
            &rt.state.editing.as_ref().unwrap().state,
            EditState::Refused(_)
        )
    });
    let first = sent(&asked, "soul.write");
    assert_eq!(
        first,
        [json!({ "companion": KESTREL, "text": "broken", "base": "h0" })]
    );
    assert!(says(&rt, "That save was not written"));

    // The fix goes with the same base, since nothing was written; then the new hash holds.
    std::fs::write(&file, "fixed").unwrap();
    until(&mut rt, "the write", |rt| {
        rt.state.editing.as_ref().unwrap().base.as_deref() == Some("h1")
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        sent(&asked, "soul.write"),
        [json!({ "companion": KESTREL, "text": "fixed", "base": "h0" })]
    );
    assert_eq!(rt.state.editing.as_ref().unwrap().state, EditState::Open);

    // Done with nothing left to send ends the session and takes the copy away.
    press(&mut rt, "edit-done");
    assert!(rt.state.editing.is_none());
    assert!(!file.exists());
}

#[test]
fn a_refused_edit_is_kept_when_the_session_ends() {
    use crate::editor::EditState;
    let (client, _asked) = fake(|m, send| {
        if let Message::Request { id, method, .. } = m {
            send(match method.as_str() {
                "soul.read" => reply(id, json!({ "path": "p", "text": "a", "hash": "h0" })),
                _ => Message::Response {
                    id: id.clone(),
                    outcome: Err(RpcError::new(RpcError::REFUSED, "changed since")),
                },
            });
        }
    });
    let scratch = Scratch::new("kept");
    let mut app = scene("soul");
    app.machines[0].client = Some(client);
    app.edits_dir = Some(scratch.0.clone());
    let mut rt = runtime(app);
    press(&mut rt, "edit-soul");
    until(&mut rt, "the read", |rt| {
        rt.state.editing.as_ref().is_some_and(|e| e.file.is_some())
    });
    let file = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    std::fs::write(&file, "b").unwrap();
    until(&mut rt, "the refusal", |rt| {
        matches!(
            &rt.state.editing.as_ref().unwrap().state,
            EditState::Refused(_)
        )
    });
    press(&mut rt, "edit-done");
    assert!(matches!(
        &rt.state.editing.as_ref().unwrap().state,
        EditState::Kept { file: kept, stale: false } if *kept == file
    ));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "b");
}

#[test]
fn each_persona_choice_asks_first_and_fork_needs_the_name() {
    let (client, asked) = fake(|_, _| {});
    let mut app = scene("soul-changed");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    assert!(!rt.state.doctor_on(), "no doctor needed");
    for (button, method) in [
        ("ask-continue", "soul.continue"),
        ("ask-update", "soul.update"),
    ] {
        press(&mut rt, button);
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            sent(&asked, method).is_empty(),
            "{method} sent before asking"
        );
        assert!(rt.state.open.as_ref().unwrap().asking.is_some());
        press(&mut rt, "dismiss");
    }
    press(&mut rt, "ask-continue");
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        sent(&asked, "soul.continue"),
        [json!({ "companion": KESTREL })]
    );

    // Fork: nothing with a near miss, then the name itself.
    rt.update(|s, _| s.open.as_mut().unwrap().repair = crate::state::Repair::Idle);
    settle(&mut rt);
    press(&mut rt, "ask-fork");
    press(&mut rt, "typed-name");
    type_text(&mut rt, "kestrel");
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        sent(&asked, "soul.fork").is_empty(),
        "forked with a near miss"
    );
    rt.update(|s, _| {
        if let Some(crate::state::Asking::Fork { typed }) = s.open.as_mut().unwrap().asking.as_mut()
        {
            *typed = rune::TextEdit::new("");
        }
    });
    settle(&mut rt);
    press(&mut rt, "typed-name");
    type_text(&mut rt, "Kestrel");
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(sent(&asked, "soul.fork"), [json!({ "companion": KESTREL })]);
}

#[test]
fn a_never_opened_companion_shows_its_soul_but_offers_nothing_to_settle() {
    let mut app = scene("soul-never-opened");
    // Even with the persona changed, the choices would open a database that is not there.
    app.open.as_mut().unwrap().overview = Data::ready(fixtures::overview());
    app.open
        .as_mut()
        .unwrap()
        .overview
        .value
        .as_mut()
        .unwrap()
        .persona_changed = true;
    let mut rt = runtime(app);
    assert!(shown(&rt, "edit-soul") && shown(&rt, "persona-text"));
    for key in ["ask-continue", "ask-update", "ask-fork"] {
        assert!(
            !shown(&rt, key),
            "{key} is offered for a companion never opened"
        );
    }
    rt.update(|s, _| actions::ask_soul(s, crate::state::Asking::Continue));
    assert!(rt.state.open.as_ref().unwrap().asking.is_none());
}

#[test]
fn update_is_offered_after_a_changed_persona_or_the_apps_own_failed_update_only() {
    // A companion the doctor froze: no Update, which would re-read everything.
    let mut app = scene("soul");
    app.open
        .as_mut()
        .unwrap()
        .overview
        .value
        .as_mut()
        .unwrap()
        .frozen = true;
    let rt = runtime(app);
    assert!(!shown(&rt, "ask-update"));
    assert!(shown(&rt, "ask-fork"), "Fork is always there");
    let rt = runtime(scene("update-stopped"));
    assert!(shown(&rt, "ask-update") && !shown(&rt, "ask-continue"));
}

/// A fake `clanka rpc` that answers `method` with what `answers` gives for
/// its params, and every other request with an error.
fn answering(
    answers: impl Fn(&str, &Value) -> Option<Result<Value, RpcError>> + Send + 'static,
) -> (Client<Purpose>, Receiver<Message>) {
    fake(move |m, send| {
        if let Message::Request { id, method, params } = m {
            let outcome = answers(method, params)
                .unwrap_or_else(|| Err(RpcError::new(RpcError::INTERNAL, "not in this test")));
            send(Message::Response {
                id: id.clone(),
                outcome,
            });
        }
    })
}

fn refused(code: i64, why: &str) -> Option<Result<Value, RpcError>> {
    Some(Err(RpcError::new(code, why)))
}

fn edit_state(rt: &Runtime<App>) -> Option<crate::editor::EditState> {
    rt.state.editing.as_ref().map(|e| e.state.clone())
}

#[test]
fn a_kept_edit_is_not_written_over_by_the_next_edit() {
    use crate::editor::EditState;
    let (client, _asked) = answering(|method, _| match method {
        "soul.read" => Some(Ok(json!({ "path": "p", "text": "a", "hash": "h0" }))),
        "soul.write" => refused(RpcError::REFUSED, "not a valid soul.md: bad"),
        _ => None,
    });
    let scratch = Scratch::new("kept-twice");
    let mut app = scene("soul");
    app.machines[0].client = Some(client);
    app.edits_dir = Some(scratch.0.clone());
    let mut rt = runtime(app);
    press(&mut rt, "edit-soul");
    until(&mut rt, "the read", |rt| {
        rt.state.editing.as_ref().is_some_and(|e| e.file.is_some())
    });
    let first = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    std::fs::write(&first, "refused text").unwrap();
    until(&mut rt, "the refusal", |rt| {
        matches!(edit_state(rt), Some(EditState::Refused(_)))
    });
    // Quit with the save, the editor can be opened on the copy again.
    assert!(shown(&rt, "edit-reopen"));
    assert!(says(&rt, &first.display().to_string()));
    press(&mut rt, "edit-done");
    assert!(matches!(edit_state(&rt), Some(EditState::Kept { .. })));
    press(&mut rt, "edit-done");
    assert!(
        rt.state.editing.is_none(),
        "Dismiss puts the kept edit away"
    );

    press(&mut rt, "edit-soul");
    until(&mut rt, "the second read", |rt| {
        rt.state.editing.as_ref().is_some_and(|e| e.file.is_some())
    });
    let second = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    assert_ne!(second, first);
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "a");
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "refused text");
}

#[test]
fn a_save_over_a_file_changed_since_ends_the_edit_and_keeps_it() {
    use crate::editor::EditState;
    let (client, asked) = answering(|method, _| match method {
        "soul.read" => Some(Ok(json!({ "path": "p", "text": "a", "hash": "h0" }))),
        "soul.write" => refused(
            RpcError::STALE,
            "the soul.md changed since this edit started",
        ),
        _ => None,
    });
    let scratch = Scratch::new("stale");
    let mut app = scene("soul");
    app.machines[0].client = Some(client);
    app.edits_dir = Some(scratch.0.clone());
    let mut rt = runtime(app);
    press(&mut rt, "edit-soul");
    until(&mut rt, "the read", |rt| {
        rt.state.editing.as_ref().is_some_and(|e| e.file.is_some())
    });
    let file = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    std::fs::write(&file, "b").unwrap();
    // No Done: a save cannot get past the change, so the session ends on its own.
    until(&mut rt, "the edit kept", |rt| {
        matches!(edit_state(rt), Some(EditState::Kept { stale: true, .. }))
    });
    assert!(!says(&rt, "save again"));
    std::fs::write(&file, "c").unwrap();
    settle(&mut rt);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        sent(&asked, "soul.write").len(),
        1,
        "nothing is watched any more"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "c");
}

#[test]
fn a_cancelled_update_then_continue_leaves_nothing_to_retry() {
    let unchanged = {
        let mut o = fixtures::overview();
        o.persona_changed = false;
        serde_json::to_value(o).unwrap()
    };
    let mut changed = serde_json::to_value(fixtures::overview()).unwrap();
    changed["persona_changed"] = json!(true);
    let continued = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (client, asked) = answering(move |method, _| {
        use std::sync::atomic::Ordering::SeqCst;
        match method {
            "soul.update" => refused(RpcError::CANCELLED, "cancelled"),
            "soul.continue" => {
                continued.store(true, SeqCst);
                Some(Ok(json!({ "changed": true })))
            }
            "overview" if continued.load(SeqCst) => Some(Ok(unchanged.clone())),
            "overview" => Some(Ok(changed.clone())),
            _ => None,
        }
    });
    let mut app = scene("soul-changed");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "ask-update");
    press(&mut rt, "confirm");
    until(&mut rt, "the update cancelled", |rt| {
        matches!(
            rt.state.open.as_ref().unwrap().repair,
            crate::state::Repair::Failed { .. }
        )
    });
    assert!(says(&rt, "The update did not go through"));
    assert!(!says(&rt, "The repair did not go through"));
    // Not frozen, so nothing stopped partway.
    assert!(!rt.state.open.as_ref().unwrap().update_stopped());
    press(&mut rt, "dismiss-repair");
    press(&mut rt, "ask-continue");
    press(&mut rt, "confirm");
    until(&mut rt, "continued and read again", |rt| {
        let open = rt.state.open.as_ref().unwrap();
        matches!(open.repair, crate::state::Repair::Done { .. })
            && open
                .overview
                .value
                .as_ref()
                .is_some_and(|o| !o.persona_changed)
    });
    let open = rt.state.open.as_ref().unwrap();
    assert!(!open.update_failed);
    assert!(!shown(&rt, "soul-choices") && !says(&rt, "stopped partway"));
    assert_eq!(sent(&asked, "soul.update").len(), 1);
}

#[test]
fn a_fork_opens_the_new_id_and_ends_an_edit_of_the_old_one() {
    use crate::editor::{Edit, EditState, Target};
    let new = uuid::Uuid::now_v7();
    let listed = {
        let mut l = fixtures::listed();
        l[0].id = Some(new);
        serde_json::to_value(l).unwrap()
    };
    let (client, asked) = answering(move |method, _| match method {
        "soul.fork" => Some(Ok(json!({ "archived": KESTREL, "id": new }))),
        "list" => Some(Ok(listed.clone())),
        _ => None,
    });
    let mut app = scene("soul");
    app.machines[0].client = Some(client);
    app.doctor.insert(fixtures::kestrel());
    app.editing = Some(Edit::new(
        THIS_MAC.into(),
        Target::Soul(KESTREL),
        "Kestrel's soul.md".into(),
        EditState::Reading,
    ));
    let mut rt = runtime(app);
    rt.update(|s, _| {
        actions::ask_soul(
            s,
            crate::state::Asking::Fork {
                typed: rune::TextEdit::new("Kestrel"),
            },
        )
    });
    settle(&mut rt);
    press(&mut rt, "confirm");
    until(&mut rt, "the new ID open", |rt| {
        rt.state.open.as_ref().unwrap().key.companion == new
    });
    let s = &rt.state;
    assert_eq!(s.tab, Tab::Soul);
    assert!(s.doctor.is_empty(), "the doctor was on for the archived ID");
    assert!(
        s.editing.is_none(),
        "an edit under the archived ID could only be refused"
    );
    assert!(matches!(
        &s.open.as_ref().unwrap().repair,
        crate::state::Repair::Done { summary, .. } if summary.starts_with("Forked")
    ));
    assert!(
        !sent(&asked, "list").is_empty(),
        "the machine is listed again"
    );
}

#[test]
fn removing_a_machine_ends_its_edit_and_keeps_only_an_unsent_copy() {
    use crate::editor::{Edit, EditState, Target};
    let scratch = Scratch::new("abandon");
    std::fs::create_dir_all(&scratch.0).unwrap();
    for (changed, kept) in [(false, false), (true, true)] {
        let file = scratch.0.join(format!("oci-box-{changed}.md"));
        std::fs::write(&file, if changed { "edited" } else { "as read" }).unwrap();
        std::fs::write(file.with_extension("command"), "#!/bin/sh").unwrap();
        let mut app = App::new();
        app.machines
            .push(crate::state::Machine::new("oci-box", true));
        let mut edit = Edit::new(
            "oci-box".into(),
            Target::Lore("ashford/manor".into()),
            "the entry ashford/manor".into(),
            EditState::Open,
        );
        edit.file = Some(file.clone());
        edit.last = "as read".into();
        app.editing = Some(edit);
        actions::remove_machine(&mut app, "oci-box");
        assert!(app.editing.is_none());
        assert_eq!(file.exists(), kept, "changed: {changed}");
        assert!(!file.with_extension("command").exists());
    }
}

#[test]
fn the_shell_is_read_after_its_mark_only() {
    use crate::editor::ShellEnv;
    let out =
        "Last login: today\nwelcome\0to zsh\n--clanka-env--\0zed --wait\0vim\0/opt/bin:/usr/bin";
    assert_eq!(
        ShellEnv::parse(out),
        ShellEnv {
            visual: Some("zed --wait".into()),
            editor: Some("vim".into()),
            path: Some("/opt/bin:/usr/bin".into()),
        }
    );
    assert_eq!(ShellEnv::parse("no mark\0vim"), ShellEnv::default());
}

#[test]
fn a_strike_asks_first_and_an_entry_is_edited_from_its_hash() {
    use crate::editor::EditState;
    let entry = serde_json::to_value(fixtures::lore_entry()).unwrap();
    let line = fixtures::lore_entry().lines[0].clone();
    let struck = json!({ "line": serde_json::to_value(&line).unwrap() });
    let (client, asked) = answering(move |method, _| match method {
        "lore.show" => Some(Ok(entry.clone())),
        "lore.list" => Some(Ok(serde_json::to_value(fixtures::lore_index()).unwrap())),
        "lore.lint" => Some(Ok(serde_json::to_value(fixtures::lore_lint()).unwrap())),
        "lore.strike" => Some(Ok(struck.clone())),
        "lore.set" => Some(Ok(json!({ "hash": "a1b2" }))),
        _ => None,
    });
    let scratch = Scratch::new("lore-edit");
    let mut app = scene("lore-entry");
    app.machines[0].client = Some(client);
    app.edits_dir = Some(scratch.0.clone());
    let mut rt = runtime(app);
    // The line's Strike… is below the fold of the entry pane.
    assert!(shown(&rt, &format!("strike/{}", line.short)));
    let asking = crate::state::LoreAsking::Strike {
        entry: "ashford/manor".into(),
        line: line.clone(),
    };
    rt.update(move |s, _| actions::ask_lore(s, asking));
    settle(&mut rt);
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        sent(&asked, "lore.strike").is_empty(),
        "struck before asking"
    );
    assert!(shown(&rt, "confirm"));
    press(&mut rt, "confirm");
    until(&mut rt, "the strike", |rt| {
        matches!(
            rt.state.lore.as_ref().unwrap().status,
            crate::state::Repair::Done { .. }
        )
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        sent(&asked, "lore.strike"),
        [json!({ "entry": "ashford/manor", "line": line.id.to_string() })]
    );

    press(&mut rt, "edit-entry");
    until(&mut rt, "the entry read", |rt| {
        rt.state.editing.as_ref().is_some_and(|e| e.file.is_some())
    });
    let file = rt.state.editing.as_ref().unwrap().file.clone().unwrap();
    assert!(
        !file
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains(&KESTREL.to_string()),
        "an entry's copy is not named as a soul's"
    );
    std::fs::write(&file, "+++\ntitle = \"Ashford Manor\"\n+++\n\nTen rooms.\n").unwrap();
    until(&mut rt, "the write", |rt| {
        rt.state.editing.as_ref().unwrap().base.as_deref() == Some("a1b2")
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        sent(&asked, "lore.set"),
        [json!({
            "entry": "ashford/manor",
            "text": "+++\ntitle = \"Ashford Manor\"\n+++\n\nTen rooms.\n",
            "base": "9f2c",
        })]
    );
    assert_eq!(edit_state(&rt), Some(EditState::Open));
}

#[test]
fn a_strike_by_a_companion_is_counted_before_it_runs() {
    let (client, asked) = answering(|method, _| match method {
        "lore.strike_by" => Some(Ok(json!({ "struck": 3 }))),
        _ => None,
    });
    let mut app = scene("lore-notes");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "ask-strike-by");
    until(&mut rt, "the count", |rt| {
        matches!(
            &rt.state.open.as_ref().unwrap().asking,
            Some(crate::state::Asking::StrikeBy { plan, .. }) if plan.value.is_some()
        )
    });
    assert!(says(&rt, "3 lines would be struck"));
    let asked_first = sent(&asked, "lore.strike_by");
    assert_eq!(asked_first.len(), 1);
    assert_eq!(asked_first[0]["dry_run"], json!(true));
    assert_eq!(asked_first[0]["companion"], json!(KESTREL));
    press(&mut rt, "confirm");
    until(&mut rt, "the strike", |rt| {
        matches!(
            rt.state.open.as_ref().unwrap().repair,
            crate::state::Repair::Done { .. }
        )
    });
    std::thread::sleep(Duration::from_millis(50));
    let then = sent(&asked, "lore.strike_by");
    assert_eq!(then.len(), 1);
    assert_eq!(then[0]["dry_run"], json!(false));
    assert_eq!(then[0]["since"], asked_first[0]["since"]);
}

/// launchd's PATH finds Apple's `/usr/bin/ssh`, which may not know the key
/// types `~/.ssh/config` names; the login shell's finds the one a terminal runs.
#[test]
fn ssh_and_scp_are_the_ones_on_the_login_shells_path() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;
    let scratch = Scratch::new("ssh-path");
    std::fs::create_dir_all(&scratch.0).unwrap();
    let ran = scratch.0.join("ran");
    for name in ["ssh", "scp"] {
        let fake = scratch.0.join(name);
        std::fs::write(
            &fake,
            format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", ran.display()),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = scratch.0.to_str().unwrap();
    let status = crate::machines::remote_command("oci-box", Some(path))
        .status()
        .unwrap();
    assert!(status.success());
    actions::scp(
        &["a".into(), "b".into()],
        Some(path),
        &AtomicBool::new(false),
    )
    .unwrap();
    let ran = std::fs::read_to_string(&ran).unwrap();
    assert!(ran.contains("ssh -o BatchMode=yes oci-box"), "{ran}");
    assert!(ran.contains("scp -o BatchMode=yes a b"), "{ran}");
}

#[test]
fn a_job_the_shell_leaves_running_does_not_hold_up_the_answer() {
    use crate::editor::ShellEnv;
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("shell");
    std::fs::create_dir_all(&scratch.0).unwrap();
    // A login shell whose rc file starts a job that outlives it, holding its stdout.
    let shell = scratch.0.join("shell");
    std::fs::write(
        &shell,
        "#!/bin/sh\nsleep 20 &\nexport VISUAL='zed --wait' EDITOR=vim PATH=/opt/bin\n\
         exec /bin/sh -c \"$4\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o700)).unwrap();
    let started = std::time::Instant::now();
    let env = ShellEnv::ask_shell(shell.to_str().unwrap(), Duration::from_secs(5));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        env,
        ShellEnv {
            visual: Some("zed --wait".into()),
            editor: Some("vim".into()),
            path: Some("/opt/bin".into()),
        }
    );
    // One that never answers is given up on.
    std::fs::write(&shell, "#!/bin/sh\nexec sleep 20\n").unwrap();
    let started = std::time::Instant::now();
    let env = ShellEnv::ask_shell(shell.to_str().unwrap(), Duration::from_millis(300));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(env, ShellEnv::default());
}

#[test]
fn short_ids_are_cut_by_character() {
    assert_eq!(crate::text::short_id("0193-abcd-3fa9c2d1"), "3fa9c2d1");
    assert_eq!(crate::text::short_id("ééééééééé"), "éééééééé");
    assert_eq!(crate::text::short_id("ab"), "ab");
}

#[test]
fn a_draft_keeps_its_brief_when_it_fails_and_opens_the_companion_when_done() {
    let new = uuid::Uuid::now_v7();
    let listed = {
        let mut l = fixtures::listed();
        l.push(clanka_protocol::model::Listed {
            soul: "/souls/mara.md".into(),
            id: Some(new),
            name: Some("Mara".into()),
            db_bytes: None,
            error: None,
        });
        serde_json::to_value(l).unwrap()
    };
    let drafts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (client, asked) = answering(move |method, _| match method {
        "soul.draft" if drafts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => {
            refused(RpcError::REFUSED, "no model configured to write the soul")
        }
        "soul.draft" => Some(Ok(json!({
            "soul": "/souls/mara.md",
            "id": new,
            "rounds": 2,
            "lint": serde_json::to_value(fixtures::lint()).unwrap(),
        }))),
        "list" => Some(Ok(listed.clone())),
        _ => None,
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, &format!("add/{THIS_MAC}"));
    press(&mut rt, "add-draft");
    assert!(rt.state.add_menu.is_none(), "choosing closes the menu");
    assert!(shown(&rt, "start-draft"));
    press(&mut rt, "draft-name");
    type_text(&mut rt, "Mara");
    press(&mut rt, "draft-brief");
    type_text(&mut rt, "A radiographer");
    press(&mut rt, "rounds/3");
    press(&mut rt, "start-draft");
    until(&mut rt, "the refusal", |rt| {
        rt.state
            .drafting
            .as_ref()
            .is_some_and(|d| d.error.is_some())
    });
    let d = rt.state.drafting.as_ref().unwrap();
    assert_eq!(
        (d.name.text.as_str(), d.brief.text.as_str()),
        ("Mara", "A radiographer")
    );
    assert_eq!(
        sent(&asked, "soul.draft"),
        [json!({ "name": "Mara", "brief": "A radiographer", "rounds": 3 })]
    );

    press(&mut rt, "start-draft");
    until(&mut rt, "Mara open", |rt| {
        rt.state
            .open
            .as_ref()
            .is_some_and(|o| o.key.companion == new)
    });
    assert!(rt.state.drafting.is_none());
    assert_eq!(rt.state.tab, Tab::Soul);
    assert!(says(&rt, "Drafted Mara in 2 rounds"));
    assert!(
        !sent(&asked, "list").is_empty(),
        "the machine is listed again"
    );
}

#[test]
fn a_new_companion_with_a_pasted_persona_opens_on_its_soul_tab() {
    let new = uuid::Uuid::now_v7();
    let (client, asked) = answering(move |method, _| match method {
        "init" => Some(Ok(json!({ "soul": "/souls/mara.md", "id": new }))),
        "list" => Some(Ok(serde_json::to_value(fixtures::listed()).unwrap())),
        _ => None,
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, &format!("add/{THIS_MAC}"));
    press(&mut rt, "add-new");
    assert!(
        !shown(&rt, "new-body"),
        "the template's persona needs no text"
    );
    press(&mut rt, "new-name");
    type_text(&mut rt, "Mara");
    press(&mut rt, "persona-own");
    assert!(
        rt.state.creating.as_ref().is_some_and(|c| !c.ready()),
        "an empty persona of one's own is not ready"
    );
    press(&mut rt, "new-body");
    type_text(&mut rt, "# Mara");
    press(&mut rt, "create");
    until(&mut rt, "Mara open", |rt| {
        rt.state
            .open
            .as_ref()
            .is_some_and(|o| o.key.companion == new)
    });
    assert_eq!(
        sent(&asked, "init"),
        [json!({ "name": "Mara", "body": "# Mara" })]
    );
    assert!(rt.state.creating.is_none());
    assert_eq!(rt.state.tab, Tab::Soul);
    assert!(says(&rt, "Created Mara"));
}

#[test]
fn an_export_on_another_machine_refuses_a_relative_directory_before_sending() {
    let (client, asked) = answering(|method, _| match method {
        "export" => Some(Ok(json!({
            "dir": "/home/jfa/kestrel-export",
            "name": "Kestrel",
            "id": fixtures::KESTREL,
            "lore": [],
            "lore_dir": "/home/jfa/.local/share/clanka/lore",
        }))),
        _ => None,
    });
    let mut app = scene("export");
    let greeted = app.machines[0].link.clone();
    let pi = app.machines.iter_mut().find(|m| m.name == "pi").unwrap();
    pi.link = greeted;
    pi.client = Some(client);
    if let Some(e) = app.exporting.as_mut() {
        e.key.machine = "pi".into();
        e.dir = rune::TextEdit::new("kestrel-export");
    }
    let mut rt = runtime(app);
    assert!(
        !shown(&rt, "export-choose"),
        "pi's folders are not this Mac's"
    );
    press(&mut rt, "export");
    assert!(shown(&rt, "export-error") && says(&rt, "~/"));
    assert!(rt.state.exporting.as_ref().unwrap().running.is_none());

    rt.update(|s, _| s.exporting.as_mut().unwrap().dir = rune::TextEdit::new("~/kestrel-export"));
    press(&mut rt, "export");
    until(&mut rt, "the export", |rt| rt.state.exporting.is_none());
    assert_eq!(
        sent(&asked, "export"),
        [json!({ "companion": fixtures::KESTREL, "dir": "~/kestrel-export" })],
        "only the whole path was sent"
    );
}

#[test]
fn the_toolbox_opens_from_the_sidebar_and_finds_tics_on_this_mac() {
    let (client, asked) = answering(|method, _| match method {
        "tics" => Some(Ok(
            json!([{ "tics": [{ "kind": "maxim", "quote": "The sea keeps it." }] }]),
        )),
        _ => None,
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "open-toolbox");
    assert_eq!(rt.state.selected, Some(crate::state::Selected::Toolbox));
    press(&mut rt, "tics-reply");
    type_text(&mut rt, "The sea keeps it.");
    press(&mut rt, "find-tics");
    until(&mut rt, "the tics", |rt| says(rt, "Closing maxim"));
    assert_eq!(
        sent(&asked, "tics"),
        [json!({ "replies": ["The sea keeps it."] })]
    );
}

#[test]
fn delete_the_export_asks_first() {
    let (client, asked) = answering(|method, _| match method {
        "export.remove" => Some(Ok(json!({ "left": ["notes.txt"], "kept": null }))),
        _ => None,
    });
    let mut app = scene("imported");
    let greeted = app.machines[0].link.clone();
    let oci = app
        .machines
        .iter_mut()
        .find(|m| m.name == "oci-box")
        .unwrap();
    oci.link = greeted;
    oci.client = Some(client);
    let mut rt = runtime(app);
    assert!(
        !shown(&rt, "ask-remove"),
        "an import that did not open keeps its export"
    );
    rt.update(|s, _| {
        s.importing
            .as_mut()
            .unwrap()
            .imported
            .as_mut()
            .unwrap()
            .check = clanka_protocol::model::Check::Opened
    });
    settle(&mut rt);
    press(&mut rt, "ask-remove");
    assert!(shown(&rt, "remove-ask") && methods(&asked).is_empty());
    press(&mut rt, "keep-export");
    assert!(!shown(&rt, "remove-ask") && methods(&asked).is_empty());
    press(&mut rt, "ask-remove");
    press(&mut rt, "remove-export");
    until(&mut rt, "the removal", |rt| shown(rt, "removed"));
    assert_eq!(
        sent(&asked, "export.remove"),
        [json!({ "dir": "/home/jfa/kestrel-export", "keep": true })]
    );
    assert!(says(&rt, "notes.txt is still in"));
}

#[test]
fn one_draft_runs_at_a_time_and_stop_cancels_it() {
    let (client, asked) = fake(|_, _| {});
    let mut app = scene("draft");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "start-draft");
    assert!(rt.state.drafting.as_ref().unwrap().running.is_some());
    // While it runs: no second draft, and the rewrites hold.
    rt.update(|s, _| {
        actions::draft(s);
        actions::set_rounds(s, 5);
        actions::begin_draft(s, THIS_MAC.into());
    });
    settle(&mut rt);
    assert_eq!(rt.state.drafting.as_ref().unwrap().rounds, 2);
    press(&mut rt, "cancel-draft");
    std::thread::sleep(Duration::from_millis(50));
    let m = methods(&asked);
    assert_eq!(m.iter().filter(|m| *m == "soul.draft").count(), 1);
    assert!(m.iter().any(|m| m == "$/cancelRequest"), "{m:?}");
    assert!(
        rt.state.drafting.is_some(),
        "Stop keeps the dialog until the answer"
    );
}

#[test]
fn dismissing_an_edit_that_could_not_start_takes_its_copy_away() {
    use crate::editor::{Edit, EditState, Target};
    let scratch = Scratch::new("failed");
    std::fs::create_dir_all(&scratch.0).unwrap();
    let file = scratch.0.join("This-Mac-copy.md");
    std::fs::write(&file, "as read").unwrap();
    let mut app = App::new();
    let mut edit = Edit::new(
        THIS_MAC.into(),
        Target::Soul(KESTREL),
        "Kestrel's soul.md".into(),
        EditState::Failed("Could not start zed: not found".into()),
    );
    edit.file = Some(file.clone());
    edit.last = "as read".into();
    app.editing = Some(edit);
    crate::editor::done(&mut app);
    assert!(app.editing.is_none());
    assert!(
        !file.exists(),
        "a copy with nothing new would push later names to -2"
    );
}

#[test]
fn a_machines_name_collapses_its_rows_and_says_its_status_on_hover() {
    let mut rt = runtime(scene("overview"));
    let kestrel = format!("companion/{THIS_MAC}/{KESTREL}");
    let head = format!("machine-head/{THIS_MAC}");
    assert!(shown(&rt, &kestrel) && shown(&rt, &format!("lore/{THIS_MAC}")));
    assert_eq!(
        help(&rt, &head).as_deref(),
        Some("clanka 0.6.0 on macos aarch64 · 4 companions")
    );
    // The + sits in the middle of the header's height, as the name does.
    let (_, middle) = rt.find(&head).unwrap();
    let (_, plus) = rt.find(&format!("add/{THIS_MAC}")).unwrap();
    assert!((middle - plus).abs() < 0.5, "{middle} vs {plus}");
    press(&mut rt, &head);
    assert!(!shown(&rt, &kestrel) && !shown(&rt, &format!("lore/{THIS_MAC}")));
    assert!(
        shown(&rt, &format!("add/{THIS_MAC}")),
        "the + stays on the header"
    );
    // The other machines are not collapsed with it.
    assert!(rt.state.prefs.collapsed.len() == 1);
    // The + is the header's own button, not a toggle.
    press(&mut rt, &format!("add/{THIS_MAC}"));
    assert!(rt.state.add_menu.is_some() && rt.state.prefs.collapsed.len() == 1);
    rt.update(|s, _| s.add_menu = None);
    settle(&mut rt);
    press(&mut rt, &head);
    assert!(shown(&rt, &kestrel));

    // pi is on an old protocol, so it has no rows: nothing folds, but it still says why.
    assert!(
        help(&rt, "machine-head/pi").is_some_and(|h| h.contains("Its clanka (0.5.9) is older"))
    );
    press(&mut rt, "machine-head/pi");
    assert!(rt.state.prefs.collapsed.is_empty(), "nothing to fold");
}

#[test]
fn a_folded_machine_is_kept_and_forgotten_with_the_machine() {
    let dir = std::env::temp_dir().join(format!("clanka-folded-{}", std::process::id()));
    let file = dir.join("settings.json");
    let mut app = App::new();
    app.machines
        .push(crate::state::Machine::new("oci-box", true));
    // Saving is for a live app; the test stands in for one with a file of its own.
    app.live = true;
    app.prefs_file = Some(file.clone());
    actions::toggle_machine(&mut app, "oci-box");
    assert!(crate::prefs::load(&file).collapsed.contains("oci-box"));
    actions::remove_machine(&mut app, "oci-box");
    assert!(crate::prefs::load(&file).collapsed.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Tidy flags from a `tidy` request's params: apply, sleep, strike_repeats.
fn flags(params: &Value) -> [bool; 3] {
    ["apply", "sleep", "strike_repeats"].map(|f| params[f] == json!(true))
}

#[test]
fn tidy_is_read_on_select_and_each_button_asks_before_sending_only_its_flag() {
    let (release, released) = channel::<()>();
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, params } = m else {
            return;
        };
        let value = match method.as_str() {
            "embedding.state" => serde_json::to_value(fixtures::model_state(&[])).unwrap(),
            "tidy" if flags(params) == [false; 3] => {
                serde_json::to_value(fixtures::tidy_report()).unwrap()
            }
            "tidy" => {
                let mut done = fixtures::tidy_report();
                done.sections.clear();
                done.left = 0;
                // The strike runs until the test cancels it, and stops partway.
                if params["strike_repeats"] == json!(true) {
                    let _ = released.recv();
                    done.stopped = true;
                }
                serde_json::to_value(done).unwrap()
            }
            _ => json!([]),
        };
        send(reply(id, value));
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, &format!("tidy/{THIS_MAC}"));
    until(&mut rt, "the report", |rt| {
        rt.state.tidy.as_ref().unwrap().report.value.is_some()
    });
    let read = sent(&asked, "tidy");
    assert_eq!(read.len(), 1);
    assert_eq!(flags(&read[0]), [false; 3], "the page only looks at first");
    assert_eq!(read[0]["companion"], Value::Null);

    for (button, flag) in [("ask-apply", 0), ("ask-sleep", 1), ("ask-strike", 2)] {
        // A report that has something for every button.
        rt.update(|s, _| actions::load_tidy(s));
        until(&mut rt, "the report again", |rt| {
            let page = rt.state.tidy.as_ref().unwrap();
            page.report.loading.is_none() && page.report.value.as_ref().unwrap().left > 0
        });
        let _ = sent(&asked, "tidy");
        press(&mut rt, button);
        assert!(shown(&rt, "tidy-plan"), "{button} asks first");
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            sent(&asked, "tidy").is_empty(),
            "{button} sent before the yes"
        );
        press(&mut rt, "confirm");
        if flag == 2 {
            until(&mut rt, "the strike running", |rt| {
                shown(rt, "cancel-repair")
            });
            press(&mut rt, "cancel-repair");
            // The fake reads the cancel once it answers.
            release.send(()).unwrap();
        }
        until(&mut rt, "the run", |rt| {
            matches!(
                rt.state.tidy.as_ref().unwrap().status,
                crate::state::Repair::Done { .. }
            )
        });
        std::thread::sleep(Duration::from_millis(50));
        let messages: Vec<Message> = asked.try_iter().collect();
        let run: Vec<&Value> = messages
            .iter()
            .filter_map(|m| match m {
                Message::Request { method, params, .. } if method == "tidy" => Some(params),
                _ => None,
            })
            .collect();
        assert_eq!(run.len(), 1, "{button}");
        let cancelled = messages.iter().any(
            |m| matches!(m, Message::Notification { method, .. } if method == "$/cancelRequest"),
        );
        assert_eq!(
            cancelled,
            flag == 2,
            "{button}: only the strike was cancelled"
        );
        let mut only = [false; 3];
        only[flag] = true;
        assert_eq!(flags(run[0]), only, "{button}");
        // The report that came back is shown, and nothing is left for the buttons.
        assert!(
            !rt.state
                .tidy
                .as_ref()
                .unwrap()
                .offers(crate::state::Chores::Apply)
        );
    }
    // A stopped run looked at only part: no all-clear, and Refresh looks again.
    assert!(says(&rt, "Stopped partway"));
    assert!(says(&rt, "Refresh looks at everything again"));
    assert!(!says(&rt, "Nothing is left"));
    assert!(!shown(&rt, "tidy-clean"));
}

#[test]
fn stale_vectors_offer_a_rebuild_behind_the_doctor_that_downloads_the_model_first() {
    let (mut fetched, mut rebuilt, mut states) = (false, false, 0);
    let (release, released) = channel::<()>();
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        let outcome = match method.as_str() {
            "overview" if !rebuilt => Err(RpcError::new(
                RpcError::REEMBED,
                "the memory was embedded with another model",
            )),
            "overview" => Ok(serde_json::to_value(fixtures::overview()).unwrap()),
            "embedding.state" => {
                // The read the question asks for is held until the test says.
                states += 1;
                if states == 2 {
                    let _ = released.recv();
                }
                let missing: &[&str] = if fetched { &[] } else { &["model.onnx"] };
                Ok(serde_json::to_value(fixtures::model_state(missing)).unwrap())
            }
            "embedding.download" => {
                fetched = true;
                Ok(json!({ "model": "all-MiniLM-L6-v2-q", "dir": "/m", "fetched": ["model.onnx"] }))
            }
            "doctor.reembed" => {
                rebuilt = fetched;
                Ok(json!({ "model": "all-MiniLM-L6-v2-q", "memories": 12, "changed": true }))
            }
            "memories" => Ok(serde_json::to_value(fixtures::memories()).unwrap()),
            _ => Ok(json!([])),
        };
        send(Message::Response {
            id: id.clone(),
            outcome,
        });
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    app.machines[0].model = Data::default();
    app.open.as_mut().unwrap().overview = Data::default();
    let mut rt = runtime(app);
    rt.update(|s, _| actions::load_companion(s));
    until(&mut rt, "the rebuild offered", |rt| {
        shown(rt, "notice-rebuild")
    });
    assert!(!says(&rt, "could not be opened"));
    // A repair: with the doctor off nothing can be asked or sent.
    assert!(!rt.state.doctor_on() && says(&rt, "turn on Doctor"));
    press(&mut rt, "notice-rebuild");
    rt.update(|s, _| {
        actions::ask_reembed(s);
        s.open.as_mut().unwrap().asking = Some(crate::state::Asking::Reembed);
    });
    assert!(
        !rt.state.confirmable(),
        "nor answered, however it was asked"
    );
    rt.update(|s, _| {
        actions::confirm(s);
        s.open.as_mut().unwrap().asking = None;
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        !methods(&asked)
            .iter()
            .any(|m| m == "embedding.download" || m == "doctor.reembed"),
        "nothing is sent with the doctor off"
    );
    press(&mut rt, "doctor-switch");
    assert!(rt.state.doctor_on() && !says(&rt, "turn on Doctor"));

    press(&mut rt, "notice-rebuild");
    // Asked before the model's state is in, the yes does nothing: it would
    // rebuild without the model it needs.
    assert!(!rt.state.confirmable());
    press(&mut rt, "confirm");
    rt.update(|s, _| actions::confirm(s));
    assert!(rt.state.open.as_ref().unwrap().asking.is_some());
    release.send(()).unwrap();
    until(&mut rt, "the model's state", |rt| {
        rt.state.machines[0].model.value.is_some() && says(rt, "Download the model and rebuild")
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        !methods(&asked)
            .iter()
            .any(|m| m == "embedding.download" || m == "doctor.reembed"),
        "nothing runs before the yes"
    );
    press(&mut rt, "confirm");
    until(&mut rt, "the rebuild and the companion open", |rt| {
        let open = rt.state.open.as_ref().unwrap();
        matches!(open.repair, crate::state::Repair::Done { .. }) && open.overview.value.is_some()
    });
    let m = methods(&asked);
    let at = |name: &str| m.iter().position(|m| m == name).expect(name);
    assert!(at("embedding.download") < at("doctor.reembed"), "{m:?}");
    assert!(says(&rt, "Rebuilt the vectors of 12 memories"));
    assert!(!shown(&rt, "stale-vectors"));
}

#[test]
fn a_rebuild_waiting_on_the_model_does_not_start_once_doctor_is_off() {
    let (release, released) = channel::<()>();
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        let outcome = match method.as_str() {
            "embedding.download" => {
                let _ = released.recv();
                Ok(json!({ "model": "all-MiniLM-L6-v2-q", "dir": "/m", "fetched": ["model.onnx"] }))
            }
            "embedding.state" => Ok(serde_json::to_value(fixtures::model_state(&[])).unwrap()),
            "doctor.reembed" => {
                Ok(json!({ "model": "all-MiniLM-L6-v2-q", "memories": 12, "changed": true }))
            }
            _ => Ok(json!([])),
        };
        send(Message::Response {
            id: id.clone(),
            outcome,
        });
    });
    let mut app = scene("rebuild-ask");
    app.machines[0].client = Some(client);
    app.machines[0].model = Data::ready(fixtures::model_state(&["model.onnx"]));
    let mut rt = runtime(app);
    press(&mut rt, "confirm");
    // Turned off while the model comes down.
    rt.update(|s, _| actions::toggle_doctor(s));
    release.send(()).unwrap();
    until(&mut rt, "the download's answer", |rt| {
        says(rt, "the rebuild was not started")
    });
    std::thread::sleep(Duration::from_millis(50));
    rt.frame(1.0 / 60.0);
    let m = methods(&asked);
    assert!(m.iter().any(|m| m == "embedding.download"), "{m:?}");
    assert!(!m.iter().any(|m| m == "doctor.reembed"), "{m:?}");
}

#[test]
fn tidy_reads_again_when_come_back_to_and_refresh_elsewhere_does_not_read_it() {
    let mut looks = 0;
    let (client, asked) = fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        let value = match method.as_str() {
            "embedding.state" => serde_json::to_value(fixtures::model_state(&[])).unwrap(),
            "tidy" => {
                // The first look finds chores; by the second they were settled.
                looks += 1;
                let report = if looks == 1 {
                    fixtures::tidy_report()
                } else {
                    fixtures::tidy_clean()
                };
                serde_json::to_value(report).unwrap()
            }
            _ => json!([]),
        };
        send(reply(id, value));
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    let tidy = format!("tidy/{THIS_MAC}");
    press(&mut rt, &tidy);
    until(&mut rt, "the first report", |rt| shown(rt, "ask-apply"));
    until(&mut rt, "the first report", |rt| {
        rt.state.tidy.as_ref().unwrap().report.value.is_some()
    });
    assert_eq!(sent(&asked, "tidy").len(), 1);

    // Off to a companion, where Refresh does not open every companion again.
    press(&mut rt, &format!("companion/{THIS_MAC}/{KESTREL}"));
    press(&mut rt, "refresh");
    std::thread::sleep(Duration::from_millis(50));
    settle(&mut rt);
    assert!(
        sent(&asked, "tidy").is_empty(),
        "Refresh away from Tidy read it"
    );

    // Back on the page, it looks again.
    press(&mut rt, &tidy);
    until(&mut rt, "the second report", |rt| shown(rt, "tidy-clean"));
    assert_eq!(sent(&asked, "tidy").len(), 1);
}

#[test]
fn a_go_button_on_unsaid_facts_shows_only_those_in_memories() {
    let (client, _asked) = answering(|method, _| {
        Some(Ok(match method {
            "overview" => serde_json::to_value(fixtures::overview()).unwrap(),
            "memories" => serde_json::to_value(fixtures::memories()).unwrap(),
            "doctor.check_facts" => serde_json::to_value(fixtures::issues()).unwrap(),
            _ => json!([]),
        }))
    });
    let mut app = scene("tidy");
    app.machines[0].client = Some(client);
    // Wren's section alone, so its rows are on screen.
    let mut report = fixtures::tidy_report();
    report.sections.retain(
        |s| matches!(s.head, clanka_protocol::model::TidyHead::Companion { id, .. } if id == WREN),
    );
    app.tidy.as_mut().unwrap().report = Data::ready(report);
    let mut rt = runtime(app);
    // Wren's third chore: facts never said.
    press(&mut rt, "go/0/2");
    assert_eq!(rt.state.tab, Tab::Memories);
    until(&mut rt, "the memories and the facts", |rt| {
        let open = rt.state.open.as_ref().unwrap();
        open.memories.value.is_some() && open.issues.value.is_some()
    });
    let open = rt.state.open.as_ref().unwrap();
    assert_eq!(open.key.companion, WREN);
    let unsaid = open.unsaid();
    assert!(!open.shown.is_empty());
    let memories = open.memories.value.as_ref().unwrap();
    assert!(
        open.shown.iter().all(|&i| unsaid.contains(&memories[i].id)),
        "only the memories with a fact never said"
    );
    assert!(open.shown.len() < memories.len());
}

#[test]
fn a_download_on_the_tidy_page_reads_the_model_and_the_report_again() {
    let (client, asked) = answering(|method, _| {
        Some(Ok(match method {
            "embedding.download" => {
                json!({ "model": "all-MiniLM-L6-v2-q", "dir": "/m", "fetched": ["model.onnx"] })
            }
            "embedding.state" => serde_json::to_value(fixtures::model_state(&[])).unwrap(),
            "tidy" => serde_json::to_value(fixtures::tidy_clean()).unwrap(),
            _ => json!([]),
        }))
    });
    let mut app = scene("model-missing");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "download");
    until(&mut rt, "the report read again", |rt| {
        shown(rt, "tidy-clean")
    });
    assert!(!rt.state.machines[0].model_missing());
    let m = methods(&asked);
    let at = |name: &str| m.iter().position(|m| m == name).expect(name);
    assert!(at("embedding.download") < at("tidy"), "{m:?}");
    assert!(says(&rt, "Downloaded 1 file of all-MiniLM-L6-v2-q."));
}

#[test]
fn a_restore_needs_the_name_typed_and_the_freeze_then_offers_the_gateway() {
    let restored = json!({
        "from": fixtures::snapshots()[2],
        "kept": fixtures::snapshots()[0],
    });
    let start = |hermes: bool| {
        let restored = restored.clone();
        let (client, asked) = answering(move |method, _| match method {
            "doctor.restore" => Some(Ok(restored.clone())),
            "hermes.restart" => Some(Ok(json!({ "restarted": ["hermes gateway"] }))),
            "doctor.snapshots" => Some(Ok(serde_json::to_value(fixtures::snapshots()).unwrap())),
            "overview" => Some(Ok(serde_json::to_value(fixtures::overview()).unwrap())),
            _ => Some(Ok(json!([]))),
        });
        let mut app = scene("restore-ask");
        app.machines[0].client = Some(client);
        let mut greeting = fixtures::greeting(clanka_protocol::PROTOCOL, "0.6.0");
        greeting.hermes = hermes;
        app.machines[0].link = crate::state::Link::Connected(greeting);
        (runtime(app), asked)
    };
    let typed = |rt: &mut Runtime<App>, text: &str| {
        rt.update(|s, _| {
            if let Some(crate::state::Asking::Restore { typed, .. }) =
                s.open.as_mut().unwrap().asking.as_mut()
            {
                *typed = rune::TextEdit::new(text);
            }
        });
        settle(rt);
    };
    let frozen = |rt: &mut Runtime<App>, frozen: bool| {
        rt.update(|s, _| {
            s.open
                .as_mut()
                .unwrap()
                .overview
                .value
                .as_mut()
                .unwrap()
                .frozen = frozen;
        });
        settle(rt);
    };

    let (mut rt, asked) = start(true);
    // Half the name: nothing goes.
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        sent(&asked, "doctor.restore").is_empty(),
        "restored with Kes"
    );
    // The whole name, unfrozen: nothing goes either.
    typed(&mut rt, "Kestrel");
    frozen(&mut rt, false);
    assert!(says(&rt, "Freeze it first"));
    press(&mut rt, "confirm");
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        sent(&asked, "doctor.restore").is_empty(),
        "restored unfrozen"
    );
    // Frozen: it goes, by the snapshot's name.
    frozen(&mut rt, true);
    press(&mut rt, "confirm");
    until(&mut rt, "the restore's answer", |rt| {
        shown(rt, "ask-gateway")
    });
    let restore = sent(&asked, "doctor.restore");
    assert_eq!(restore.len(), 1);
    assert_eq!(restore[0]["snapshot"], fixtures::snapshots()[2].name);

    // The gateway asks first; nothing is restarted before the yes.
    press(&mut rt, "ask-gateway");
    std::thread::sleep(Duration::from_millis(50));
    assert!(says(
        &rt,
        "Every Hermes conversation on that machine is cut"
    ));
    assert!(sent(&asked, "hermes.restart").is_empty());
    press(&mut rt, "gateway-restart");
    until(&mut rt, "the restart's answer", |rt| {
        says(rt, "Restarted hermes gateway.")
    });
    assert_eq!(sent(&asked, "hermes.restart").len(), 1);

    // Where the plugin is not installed, no restart is offered.
    let (mut rt, _asked) = start(false);
    typed(&mut rt, "Kestrel");
    press(&mut rt, "confirm");
    until(&mut rt, "the restore's answer", |rt| {
        says(rt, "Restored the snapshot")
    });
    assert!(!shown(&rt, "ask-gateway"));
}

#[test]
fn a_rebuild_on_the_same_model_offers_no_gateway_restart() {
    for (changed, offered) in [(true, true), (false, false)] {
        let (client, _asked) = answering(move |method, _| match method {
            "doctor.reembed" => Some(Ok(
                json!({ "model": "all-MiniLM-L6-v2-q", "memories": 12, "changed": changed }),
            )),
            "embedding.state" => {
                Some(Ok(serde_json::to_value(fixtures::model_state(&[])).unwrap()))
            }
            _ => Some(Ok(json!([]))),
        });
        let mut app = scene("rebuild-ask");
        app.machines[0].client = Some(client);
        app.machines[0].model = Data::ready(fixtures::model_state(&[]));
        let mut rt = runtime(app);
        press(&mut rt, "confirm");
        until(&mut rt, "the rebuild's answer", |rt| {
            says(rt, "Rebuilt the vectors")
        });
        assert_eq!(shown(&rt, "ask-gateway"), offered, "changed: {changed}");
    }
}

/// Kestrel's Export… on this Mac with oci-box connected, both answered by
/// fakes that write `machine method dir` into `log` for each step of Move,
/// and the copy played by `copy`. oci-box has `there_has` and, when
/// `missing`, not the embedding model; its import answers `import`.
fn move_to_oci_box(
    log: &'static std::sync::Mutex<Vec<String>>,
    there_has: Vec<clanka_protocol::model::Listed>,
    missing: bool,
    import: Result<Value, RpcError>,
    copy: crate::actions::CopyFn,
) -> Runtime<App> {
    const STEPS: [&str; 6] = [
        "embedding.download",
        "doctor.freeze",
        "doctor.unfreeze",
        "export",
        "import",
        "export.remove",
    ];
    let note = move |machine: &str, method: &str, params: &Value| {
        if STEPS.contains(&method) {
            let dir = params["dir"].as_str().unwrap_or_default();
            log.lock()
                .unwrap()
                .push(format!("{machine} {method} {dir}").trim_end().to_owned());
        }
    };
    let (here, _) = answering(move |method, params| {
        note(THIS_MAC, method, params);
        match method {
            "doctor.freeze" => Some(Ok(json!({ "frozen": true }))),
            "doctor.unfreeze" => Some(Ok(json!({ "frozen": false }))),
            "export" => Some(Ok(json!({
                "dir": params["dir"].as_str().unwrap().replace("~/", "/Users/jfa/"),
                "name": "Kestrel",
                "id": fixtures::KESTREL,
                "lore": [],
                "lore_dir": "/Users/jfa/Library/Application Support/clanka/lore",
            }))),
            "export.remove" => Some(Ok(json!({ "left": [], "kept": null }))),
            _ => None,
        }
    });
    let (there, _) = answering(move |method, params| {
        note("oci-box", method, params);
        match method {
            "list" => Some(Ok(serde_json::to_value(&there_has).unwrap())),
            "embedding.state" => {
                let files: &[&str] = if missing { &["model.onnx"] } else { &[] };
                Some(Ok(
                    serde_json::to_value(fixtures::model_state(files)).unwrap()
                ))
            }
            "embedding.download" => Some(Ok(json!({
                "model": "all-MiniLM-L6-v2-q",
                "dir": "/home/jfa/.local/share/clanka/models/all-MiniLM-L6-v2-q",
                "fetched": ["model.onnx"],
            }))),
            "import" => Some(import.clone()),
            "doctor.unfreeze" => Some(Ok(json!({ "frozen": false }))),
            "export.remove" => Some(Ok(json!({ "left": [], "kept": null }))),
            _ => None,
        }
    });
    let mut app = scene("export");
    app.copy = copy;
    let greeted = app.machines[0].link.clone();
    app.machines[0].client = Some(here);
    let oci = app
        .machines
        .iter_mut()
        .find(|m| m.name == "oci-box")
        .unwrap();
    oci.link = greeted;
    oci.client = Some(there);
    let mut rt = runtime(app);
    rt.update(|s, _| actions::export_to(s, Some("oci-box".into())));
    rt
}

fn imported_json(check: Value) -> Result<Value, RpcError> {
    Ok(json!({
        "soul": "/home/jfa/.local/share/clanka/kestrel.md",
        "name": "Kestrel",
        "id": fixtures::KESTREL,
        "check": check,
        "missing_lore": [],
        "lore_dir": "/home/jfa/.local/share/clanka/lore",
    }))
}

/// The log's lines without their directories, which carry the time.
fn steps_of(log: &std::sync::Mutex<Vec<String>>) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .map(|l| {
            l.split(' ')
                .take_while(|w| !w.contains('/'))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn move_over(rt: &mut Runtime<App>) {
    until(rt, "the move to end", |rt| {
        rt.state.moving.as_ref().is_some_and(|m| m.over())
    });
}

#[test]
fn a_move_runs_its_steps_in_order_and_deletes_both_exports_once_it_opened() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        args: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push(format!("scp {}", args.join(" ")));
        Ok(())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), true, opened, copied);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    assert!(LOG.lock().unwrap().is_empty(), "nothing before Move");
    press(&mut rt, "start-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "oci-box embedding.download",
            "This Mac doctor.freeze",
            "This Mac export",
            "scp -r",
            "oci-box import",
            "oci-box doctor.unfreeze",
            "oci-box export.remove",
            "This Mac export.remove",
        ]
    );
    // The directory: made in the home on this Mac, copied to the home on
    // oci-box, imported and deleted there, then deleted here.
    let log = LOG.lock().unwrap().clone();
    let export = log[2].rsplit(' ').next().unwrap();
    let base = export.strip_prefix("~/").expect("in the home");
    assert!(base.starts_with("kestrel-move-"), "{base}");
    assert_eq!(log[3], format!("scp -r /Users/jfa/{base} oci-box:"));
    assert_eq!(log[4], format!("oci-box import ~/{base}"));
    assert_eq!(log[6], format!("oci-box export.remove ~/{base}"));
    assert_eq!(log[7], format!("This Mac export.remove /Users/jfa/{base}"));
    assert!(
        !says(&rt, "snapshot"),
        "Move keeps no snapshot of its exports"
    );
    let m = rt.state.moving.as_ref().unwrap();
    assert!(m.failed.is_none() && m.froze, "it stays frozen here");
    assert!(shown(&rt, "moved") && shown(&rt, "open-moved"));
    press(&mut rt, "open-moved");
    assert_eq!(rt.state.open.as_ref().unwrap().key.machine, "oci-box");
}

#[test]
fn a_refused_import_unfreezes_the_source_and_deletes_nothing() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let refused = Err(RpcError::new(RpcError::REFUSED, "the copy does not open"));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, refused, copied);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    press(&mut rt, "start-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "This Mac doctor.freeze",
            "This Mac export",
            "scp",
            "oci-box import",
            "This Mac doctor.unfreeze",
        ]
    );
    let m = rt.state.moving.as_ref().unwrap();
    assert_eq!(m.unfroze, Some(Ok(())));
    assert!(shown(&rt, "move-failed") && says(&rt, "the copy does not open"));
    assert!(says(&rt, "Left in place"), "it names what it left");

    // Delete what it left… asks first, naming each directory and machine.
    press(&mut rt, "ask-leftovers");
    assert!(shown(&rt, "leftovers-ask") && says(&rt, "on oci-box"));
    assert!(
        !LOG.lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("export.remove"))
    );
    press(&mut rt, "keep-leftovers");
    assert!(
        !LOG.lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("export.remove"))
    );
    press(&mut rt, "ask-leftovers");
    press(&mut rt, "delete-leftovers");
    until(&mut rt, "both deletions", |rt| {
        rt.state
            .moving
            .as_ref()
            .is_some_and(|m| m.deleting.is_empty() && m.removed.len() == 2)
    });
    let mut removed: Vec<String> = steps_of(&LOG).into_iter().skip(5).collect();
    removed.sort();
    assert_eq!(removed, ["This Mac export.remove", "oci-box export.remove"]);
    assert!(says(&rt, "Deleted the export on oci-box."));
    assert!(!shown(&rt, "ask-leftovers"), "nothing is left");
}

#[test]
fn a_machine_dropped_after_the_import_leaves_the_source_frozen() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, opened.clone(), copied);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    // From here oci-box answers the import, then its connection ends: its
    // unfreeze and its delete cannot go, whichever drain sees the end.
    let (app_reads, mut server_writes) = std::io::pipe().unwrap();
    let (server_reads, app_writes) = std::io::pipe().unwrap();
    let imported = opened.unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(server_reads).lines() {
            let Ok(line) = line else { break };
            if let Ok(Message::Request { id, method, .. }) = Message::decode(&line)
                && method == "import"
            {
                LOG.lock().unwrap().push("oci-box import".into());
                let _ = writeln!(server_writes, "{}", reply(&id, imported).encode());
                return;
            }
        }
    });
    let mut dropping = Some(Client::over(app_reads, app_writes, Arc::new(|| {})));
    rt.update(move |s, _| s.machine_mut("oci-box").unwrap().client = dropping.take());
    press(&mut rt, "start-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "This Mac doctor.freeze",
            "This Mac export",
            "scp",
            "oci-box import",
            "This Mac export.remove",
        ],
        "the source is not unfrozen beside a copy that opened"
    );
    let m = rt.state.moving.as_ref().unwrap();
    assert!(m.failed.is_none() && m.unfroze.is_none(), "{:?}", m.failed);
    assert!(shown(&rt, "moved") && says(&rt, "Moved Kestrel to oci-box"));
    assert!(says(&rt, "The copy is still frozen on oci-box"));
    assert!(says(&rt, "The export on oci-box was not deleted"));
    assert!(says(&rt, "Left in place"), "it names what it left");
    assert!(shown(&rt, "open-moved"));
    // A move that went through still offers to delete what it left.
    assert!(shown(&rt, "ask-leftovers"));
}

#[test]
fn an_unchecked_import_says_the_copy_arrived_frozen() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let unchecked = imported_json(json!({ "state": "unchecked", "why": "no model" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, unchecked, copied);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    press(&mut rt, "start-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "This Mac doctor.freeze",
            "This Mac export",
            "scp",
            "oci-box import",
        ],
        "neither unfrozen there nor its exports deleted"
    );
    assert!(says(&rt, "it was not opened to check it: no model"));
    assert!(says(
        &rt,
        "The copy arrived frozen: once it opens on oci-box"
    ));
    assert!(shown(&rt, "ask-leftovers"));
}

#[test]
fn a_companion_frozen_before_the_move_stays_frozen() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, opened, copied);
    rt.update(|s, _| {
        s.open
            .as_mut()
            .unwrap()
            .overview
            .value
            .as_mut()
            .unwrap()
            .frozen = true
    });
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    assert!(says(&rt, "is frozen on This Mac already"));
    press(&mut rt, "start-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "This Mac export",
            "scp",
            "oci-box import",
            "oci-box export.remove",
            "This Mac export.remove",
        ],
        "neither frozen nor unfrozen by the move, here or there"
    );
    assert!(says(&rt, "the copy arrived frozen on oci-box"));
}

#[test]
fn a_move_to_a_machine_that_has_the_companion_sends_nothing() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let there = fixtures::listed();
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, there, false, opened, copied);
    until(&mut rt, "the refusal", |rt| shown(rt, "move-refused"));
    assert!(says(&rt, "oci-box already has Kestrel"));
    press(&mut rt, "start-move");
    settle(&mut rt);
    assert!(rt.state.moving.is_none());
    assert!(LOG.lock().unwrap().is_empty());
}

#[test]
fn a_move_stopped_during_the_copy_imports_nothing_and_unfreezes() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn held(
        _: &[String],
        _: Option<&str>,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err("Cancelled during the copy.".into())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, opened, held);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    press(&mut rt, "start-move");
    until(&mut rt, "the copy", |rt| {
        rt.state
            .moving
            .as_ref()
            .is_some_and(|m| m.copying.is_some())
    });
    press(&mut rt, "cancel-move");
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        [
            "This Mac doctor.freeze",
            "This Mac export",
            "scp",
            "This Mac doctor.unfreeze",
        ]
    );
    assert!(says(&rt, "Cancelled during the copy."));
}

#[test]
fn a_freeze_answered_after_stop_is_undone() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, opened, copied);
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    // Stopped while the freeze is out; it answers Ok all the same.
    rt.update(|s, _| {
        actions::start_move(s);
        actions::cancel_move(s);
    });
    move_over(&mut rt);
    assert_eq!(
        steps_of(&LOG),
        ["This Mac doctor.freeze", "This Mac doctor.unfreeze"]
    );
    assert_eq!(rt.state.moving.as_ref().unwrap().unfroze, Some(Ok(())));
    assert!(says(&rt, "is unfrozen on This Mac again"));
}

#[test]
fn an_export_answered_after_stop_is_named() {
    static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn copied(
        _: &[String],
        _: Option<&str>,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        LOG.lock().unwrap().push("scp".into());
        Ok(())
    }
    let opened = imported_json(json!({ "state": "opened" }));
    let mut rt = move_to_oci_box(&LOG, Vec::new(), false, opened, copied);
    // Frozen before, so the export is the first step.
    rt.update(|s, _| {
        s.open
            .as_mut()
            .unwrap()
            .overview
            .value
            .as_mut()
            .unwrap()
            .frozen = true
    });
    until(&mut rt, "the plan", |rt| shown(rt, "move-steps"));
    rt.update(|s, _| {
        actions::start_move(s);
        actions::cancel_move(s);
    });
    move_over(&mut rt);
    assert_eq!(steps_of(&LOG), ["This Mac export"]);
    let m = rt.state.moving.as_ref().unwrap();
    let dir = m.from_dir.clone().expect("the export it wrote is recorded");
    assert!(says(&rt, &dir) && says(&rt, "Left in place"));
    assert!(shown(&rt, "ask-leftovers"));
}

/// A directory of its own under the system's temporary one.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("clanka-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_real_scp_copies_a_directory_and_says_why_it_could_not() {
    use std::sync::atomic::AtomicBool;
    let root = scratch("scp");
    let from = root.join("kestrel-export");
    std::fs::create_dir(&from).unwrap();
    std::fs::write(from.join("soul.md"), "k").unwrap();
    let to = root.join("there");
    let args = |a: &std::path::Path, b: &std::path::Path| {
        vec![
            "-r".to_owned(),
            a.display().to_string(),
            b.display().to_string(),
        ]
    };
    actions::scp(&args(&from, &to), None, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read_to_string(to.join("soul.md")).unwrap(), "k");

    let missing = root.join("not-there");
    let why = actions::scp(
        &args(&missing, &root.join("x")),
        None,
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(why.contains("No such file"), "scp's own words: {why}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn check_recall_runs_the_cases_on_the_companions_machine() {
    let (client, asked) = answering(|method, _| match method {
        "eval" => Some(Ok(json!({
            "cases": [{
                "query": "how was the concert",
                "recalled": 3,
                "expected": [
                    { "text": "Laura", "rank": 1 },
                    { "text": "January", "rank": null },
                ],
                "unwanted": [{ "text": "dentist", "rank": 2 }],
            }],
            "found": 1,
            "expected": 2,
            "mean_rank": 0.5,
            "unwanted": 1,
        }))),
        _ => None,
    });
    let mut app = scene("overview");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, "open-toolbox");
    assert!(
        !shown(&rt, "check-recall"),
        "the Toolbox opens on Find tics"
    );
    press(&mut rt, "toolbox-tabs-tab-1");
    // It starts on the companion being looked at.
    let c = rt.state.recall_check.as_ref().unwrap();
    assert_eq!((c.machine.as_str(), c.companion), (THIS_MAC, Some(KESTREL)));
    assert!(says(&rt, "Kestrel"));
    // Lisette was never opened: there is no memory to recall from.
    let names: Vec<_> = actions::recallable(&rt.state, THIS_MAC)
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    assert!(!names.contains(&"Lisette".to_owned()), "{names:?}");

    press(&mut rt, "check-recall");
    assert!(methods(&asked).is_empty(), "nothing is sent without cases");
    let cases = "[[case]]\nquery = \"how was the concert\"\nexpect = [\"Laura\"]\n";
    rt.update(|s, _| s.recall_check.as_mut().unwrap().cases = rune::TextEdit::new(cases));
    settle(&mut rt);
    press(&mut rt, "check-recall");
    until(&mut rt, "the report", |rt| shown(rt, "eval-totals"));
    assert_eq!(
        sent(&asked, "eval"),
        [json!({ "companion": fixtures::KESTREL, "cases": cases.trim() })]
    );
    assert!(says(&rt, "1 of 2 expected memories came up"));
    assert!(says(&rt, "“January”") && says(&rt, "“dentist” at 2"));
}

/// Settings › Machines: More Info opens one machine's details at a time, and Remove,
/// which only they hold, removes that machine and forgets it was open.
#[test]
fn more_info_opens_one_machine_and_its_remove_removes_it() {
    let mut rt = settings_runtime(scene("settings-machines"));
    assert!(!shown(&rt, "machine-details/oci-box"));
    press(&mut rt, "more/oci-box");
    assert!(shown(&rt, "machine-details/oci-box"));
    press(&mut rt, "more/nas");
    assert!(shown(&rt, "machine-details/nas"));
    assert!(!shown(&rt, "machine-details/oci-box"), "one at a time");
    press(&mut rt, "settings-remove/nas");
    assert!(rt.state.machine("nas").is_none());
    assert_eq!(rt.state.machine_open, None);
    assert!(!shown(&rt, "machine-row/nas"));
}

/// An "Official docs" link asks the system to open its page once.
#[test]
fn an_official_docs_link_opens_its_page_once() {
    let mut rt = runtime(scene("log"));
    rt.take_url_requests();
    press(&mut rt, "log-docs");
    assert_eq!(
        rt.take_url_requests(),
        ["https://clanka.jfa.dev/app/companions/#log"]
    );
}

/// A fake This Mac for Home: `hello`, `list` (or its failure), the model, and a
/// tidy look that waits for `release` when one is given.
fn home_machine(
    list_fails: bool,
    release: Option<Receiver<()>>,
) -> (Client<Purpose>, Receiver<Message>) {
    fake(move |m, send| {
        let Message::Request { id, method, .. } = m else {
            return;
        };
        let outcome = match method.as_str() {
            "hello" => return send(hello(id, PROTOCOL)),
            "list" if list_fails => Err(RpcError::new(RpcError::NOT_FOUND, "no clanka home")),
            "list" => Ok(serde_json::to_value(fixtures::listed()).unwrap()),
            "embedding.state" => Ok(serde_json::to_value(fixtures::model_state(&[])).unwrap()),
            "tidy" => {
                if let Some(release) = &release {
                    let _ = release.recv();
                }
                Ok(serde_json::to_value(fixtures::tidy_report()).unwrap())
            }
            _ => Ok(json!([])),
        };
        send(Message::Response {
            id: id.clone(),
            outcome,
        });
    })
}

/// The requests sent so far, method and params.
fn requests(asked: &Receiver<Message>) -> Vec<(String, Value)> {
    asked
        .try_iter()
        .filter_map(|m| match m {
            Message::Request { method, params, .. } => Some((method, params)),
            _ => None,
        })
        .collect()
}

#[test]
fn launch_asks_for_the_list_and_the_model_and_looks_for_chores_only_with_the_switch_on() {
    for on in [false, true] {
        let (client, asked) = home_machine(false, None);
        let mut app = App::new();
        app.prefs.chores_at_launch = on;
        actions::attach(&mut app, THIS_MAC, client);
        let mut rt = runtime(app);
        until(&mut rt, "the list and the model", |rt| {
            let m = &rt.state.machines[0];
            m.companions.value.is_some()
                && m.model.value.is_some()
                && (!on || m.chores.value.is_some())
        });
        std::thread::sleep(Duration::from_millis(50));
        let asked = requests(&asked);
        let names: Vec<&str> = asked.iter().map(|(m, _)| m.as_str()).collect();
        if on {
            assert_eq!(names, ["hello", "list", "embedding.state", "tidy"]);
            let look = &asked[3].1;
            assert_eq!(look["companion"], Value::Null);
            assert_eq!(flags(look), [false; 3], "a look, never a run");
            assert!(says(&rt, "11 chores left:"));
        } else {
            assert_eq!(names, ["hello", "list", "embedding.state"]);
            assert!(says(&rt, "Open Tidy"));
            assert!(!says(&rt, "chores left"));
        }
    }
}

#[test]
fn start_here_shows_only_while_this_mac_answers_with_no_companion() {
    assert!(!shown(&runtime(scene("home")), "home-start"));
    assert!(
        !shown(&runtime(scene("start")), "home-start"),
        "still connecting"
    );
    assert!(!shown(&runtime(scene("home-failed")), "home-start"));
    let mut rt = runtime(scene("home-first"));
    assert!(shown(&rt, "home-start"));
    press(&mut rt, "home-new");
    let creating = rt.state.creating.as_ref().expect("New companion… opened");
    assert_eq!(creating.machine, THIS_MAC);
}

#[test]
fn homes_buttons_go_where_they_say() {
    let mut rt = runtime(scene("home"));
    press(&mut rt, "home-more/nas");
    assert_eq!(rt.state.settings_tab, crate::state::SettingsTab::Machines);
    assert_eq!(rt.state.machine_open.as_deref(), Some("nas"));

    let mut rt = runtime(scene("home"));
    press(&mut rt, "home-add-machine");
    assert_eq!(rt.state.settings_tab, crate::state::SettingsTab::Machines);
    assert!(rt.state.adding.is_some(), "Add a machine is open");

    // The link sits in a head that moves the window, and still opens its page once.
    rt.take_url_requests();
    press(&mut rt, "home-docs");
    assert_eq!(rt.take_url_requests(), ["https://clanka.jfa.dev/app/"]);

    let (client, asked) = home_machine(false, None);
    let mut app = scene("home");
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    press(&mut rt, &format!("home-tidy/{THIS_MAC}"));
    assert_eq!(
        rt.state.selected,
        Some(crate::state::Selected::Tidy(THIS_MAC.into()))
    );
    until(&mut rt, "the Tidy page's report", |rt| {
        rt.state.tidy.as_ref().unwrap().report.value.is_some()
    });
    assert_eq!(sent(&asked, "tidy").len(), 1);
}

#[test]
fn home_names_one_chore_per_companion_first_and_counts_the_rest() {
    let rt = runtime(scene("home-chores"));
    assert!(says(&rt, "11 chores left:"));
    assert!(says(&rt, "Kestrel: Its soul.md's lint warns"));
    assert!(says(
        &rt,
        "Wren: Its vectors are from another embedding model"
    ));
    assert!(says(&rt, "Mira: "));
    assert!(
        !says(&rt, "Kestrel: 2 nights"),
        "a second of Kestrel's first"
    );
    assert!(says(&rt, "and 8 more."));
}

#[test]
fn a_look_still_out_stops_when_a_page_is_chosen_and_the_reports_go() {
    let (release, released) = channel::<()>();
    let (client, asked) = home_machine(false, Some(released));
    let mut app = App::new();
    app.prefs.chores_at_launch = true;
    actions::attach(&mut app, THIS_MAC, client);
    let mut rt = runtime(app);
    until(&mut rt, "the look", |rt| {
        rt.state.machines[0].chores.loading.is_some()
    });
    assert!(says(&rt, "Looking for chores…"));
    press(&mut rt, &format!("companion/{THIS_MAC}/{KESTREL}"));
    assert!(rt.state.machines[0].chores.loading.is_none());
    release.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    settle(&mut rt);
    assert!(
        rt.state.machines[0].chores.value.is_none(),
        "the late answer changed what Home has"
    );
    let cancelled = asked
        .try_iter()
        .any(|m| matches!(m, Message::Notification { method, .. } if method == "$/cancelRequest"));
    assert!(cancelled, "the look was not stopped");

    // A report already in goes too: it would be stale if Home came back.
    let mut rt = runtime(scene("home-chores"));
    rt.update(|s, _| actions::open_toolbox(s));
    assert!(rt.state.machines[0].chores.value.is_none());
}

#[test]
fn a_list_that_fails_leaves_no_spinner_on_home() {
    let (client, asked) = home_machine(true, None);
    let mut app = App::new();
    app.prefs.chores_at_launch = true;
    actions::attach(&mut app, THIS_MAC, client);
    let mut rt = runtime(app);
    until(&mut rt, "the failed list", |rt| {
        rt.state.machines[0].companions.error.is_some()
    });
    settle(&mut rt);
    assert!(!says(&rt, "Looking for chores…"));
    assert!(!says(&rt, "chores left"));
    assert!(sent(&asked, "tidy").is_empty());
}

#[test]
fn home_come_back_to_looks_again_only_on_refresh() {
    let (client, asked) = home_machine(false, None);
    let mut app = scene("home");
    app.prefs.chores_at_launch = true;
    app.machines[0].client = Some(client);
    let mut rt = runtime(app);
    // The page shown is on oci-box, whose rows the sidebar hides while it fails.
    rt.update(|s, _| actions::select_lore(s, "oci-box".into()));
    rt.update(|s, _| actions::remove_machine(s, "oci-box"));
    settle(&mut rt);
    assert_eq!(rt.state.selected, None, "Home is back");
    assert!(shown(&rt, &format!("home-machine/{THIS_MAC}")));
    assert!(!says(&rt, "Looking for chores…"));
    std::thread::sleep(Duration::from_millis(50));
    assert!(sent(&asked, "tidy").is_empty());

    // Chores or a download at work on This Mac's Tidy page: a look beside it would race it.
    rt.update(|s, _| {
        let mut page = crate::state::TidyPage::new(THIS_MAC);
        page.status = crate::state::Repair::running("Doing the chores", 9, true);
        s.tidy = Some(page);
    });
    press(&mut rt, "refresh");
    until(&mut rt, "the list again", |rt| {
        rt.state.machines[0].companions.loading.is_none()
    });
    std::thread::sleep(Duration::from_millis(50));
    settle(&mut rt);
    assert!(sent(&asked, "tidy").is_empty(), "a look beside a run");
    assert!(!says(&rt, "Looking for chores…"));

    // The page idle, Refresh looks.
    rt.update(|s, _| s.tidy.as_mut().unwrap().status = crate::state::Repair::Idle);
    press(&mut rt, "refresh");
    until(&mut rt, "the report", |rt| {
        rt.state.machines[0].chores.value.is_some()
    });
    assert_eq!(sent(&asked, "tidy").len(), 1);
    assert!(says(&rt, "11 chores left:"));
}

#[test]
fn a_failed_this_mac_says_what_to_do_and_try_again_starts_nothing_in_a_test() {
    let mut rt = runtime(scene("home-failed"));
    let advice = crate::view::advice(&rt.state.machines[0])
        .unwrap()
        .to_owned();
    let first = advice.split('`').next().unwrap();
    assert!(says(&rt, first.trim_end()), "{first}");
    assert!(shown(&rt, &format!("home-more/{THIS_MAC}")));
    press(&mut rt, &format!("home-retry/{THIS_MAC}"));
    let mac = &rt.state.machines[0];
    assert!(mac.client.is_none(), "a test's app started clanka rpc");
    assert!(matches!(mac.link, Link::Failed(_)));
}

#[test]
fn the_accent_drifts_out_and_back_a_step_at_a_time() {
    use crate::view::accent::{STEP, step_at};
    let at = |n: usize| step_at(n as f64 * STEP.as_secs_f64() + 0.1);
    let steps: Vec<usize> = (0..=44).map(at).collect();
    assert_eq!(steps[0], 0, "it starts on the brand's own");
    // Never two steps at once, nor the same one twice, even where it turns.
    for pair in steps.windows(2) {
        assert_eq!(pair[0].abs_diff(pair[1]), 1, "{steps:?}");
    }
    assert_eq!(steps.iter().max(), Some(&11));
    assert_eq!(steps[22], 0, "back on the brand's own after one round");
}

#[test]
fn the_plain_theme_swaps_the_fonts_and_back() {
    use crate::prefs::Palette;
    let mut rt = runtime(App::new());
    assert_eq!(rt.font_families().0, jfalava_ui_rune::FAMILIES.0);
    rt.state.prefs.palette = Palette::Plain;
    settle(&mut rt);
    assert_eq!(rt.font_families().0, "System Font");
    assert_eq!(
        rt.font_families().1,
        jfalava_ui_rune::FAMILIES.1,
        "mono stays"
    );
    // A family that is not registered measures as the sans slot does.
    let width = |family| {
        rune::text::measure(
            "Kestrel",
            &[],
            rune::TextStyle::new(34.0, 600.0).family(family),
            None,
        )
        .0
    };
    assert_ne!(
        width(crate::view::parts::serif(&rt.state)),
        width(rune::Family::Sans),
        "names are in New York"
    );
    rt.state.prefs.palette = Palette::Clanka;
    settle(&mut rt);
    assert_eq!(rt.font_families().0, jfalava_ui_rune::FAMILIES.0);
}
