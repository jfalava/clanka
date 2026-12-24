"""The Hermes plugin on the SDK's offline host, over the real `clanka host`.

    hermes --run-module unittest discover -s hermes/tests

from the repository's root, with target/debug/clanka built, and the English
embedding model downloaded (`clanka embedding`). Only the model that writes
memory is a stand-in.
"""

import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

from hermes_sdk import ToolError, model, session, tool, turn
from hermes_sdk.testing import FakeLlm, FakeServices, FakeSession, TestHost

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "hermes"))
sys.dont_write_bytecode = True

import clanka  # noqa: E402
from clanka.memory import Memory  # noqa: E402

BUILT = ROOT / "target/debug"
DATA = Path.home() / ("Library/Application Support/clanka" if sys.platform == "darwin" else ".local/share/clanka")
SOUL = """+++
id = "01a2a373-c7cc-777e-9839-af5727d68623"
name = "Nova"
contrariness = 0.6
persistence = 0.7
time_sense = false
recall_window = 2
drift = 0.4
tired_at = 0.7
sleep_at = 0.9
pushback_window = 20
doctor_token = "5f1c0e2a9b7d4c3e8a6f"
+++
Honest.
"""


def actions(*calls):
    return json.dumps({"actions": [{"tool": name, "arguments": arguments} for name, arguments in calls]})


class Writer:
    """The model as memory's writer: one memory per exchange, one episode per
    night, each about something else, since memory refuses to keep a thing twice."""

    SUBJECTS = "Dad called|a red bicycle|the storm at sea|Laura's exam|burnt toast|an old piano|the broken lift|tax forms"

    def __init__(self):
        self.left = [f"{what}, {when}" for when in ("then", "later") for what in self.SUBJECTS.split("|")]

    def __call__(self, messages, **_):
        system = messages[0]["content"][0]["text"]
        said = {"interpretation": self.left.pop(0), "level": "normal"}
        if "write_episode" in system:
            return actions(("write_episode", {**said, "valence": 0.1}))
        if len(messages) > 2:
            return actions()
        return actions(("remember", {"type": "relationship", **said}))


class Hermes:
    """Hermes with the plugin in one profile, as a person uses it."""

    def __init__(self, home, chat="a", **settings):
        self.session = FakeSession(chat)
        self.llm = FakeLlm(Writer())
        self.services = FakeServices(
            settings={"soul": str(home / "nova.md"), **settings}, session=self.session, llm=self.llm, profile_home=home
        )
        self.host = TestHost(clanka.plugin, services=self.services)
        self.history = {}

    def send(self, words, chat="a"):
        """What Hermes does with the turn: the context it adds, or the notice instead of a reply."""
        history = self.history.setdefault(chat, [])
        first = not history
        history.append({"role": "user", "content": words})
        event = {"user_message": words, "conversation_history": history, "is_first_turn": first, "session_id": chat}
        answer = self.host.fire_hook(turn.before_start, event)[0] or {}
        self.blocked = answer.get("message") if answer.get("action") == "block" else None
        if self.blocked:
            history.append({"role": "assistant", "content": self.blocked})
        return answer.get("context", "")

    def reply(self, words, chat="a"):
        """The model's reply as the chat keeps it, once memory has done its part."""
        history = self.history[chat]
        kept = self.host.fire_hook(model.output, {"response_text": words, "session_id": chat})[0] or words
        history.append({"role": "assistant", "content": kept})
        event = {"user_message": "", "assistant_response": kept, "conversation_history": history, "session_id": chat}
        self.host.fire_hook(turn.reply_ready, event)
        settle()
        return kept

    def request_failed(self, reason, seconds):
        """What Hermes says when the provider fails its request for a reply."""
        times = {"started_at": 0, "ended_at": seconds, "api_duration": seconds}
        error = {"type": "Error", "message": "HTTP 529: Dad called"}
        self.host.fire_hook(model.request.failed, {**times, "provider": "p", "api_call_count": 1, "reason": reason, "error": error})

    def close(self, reason, chat="a", platform="tui"):
        self.host.fire_hook(session.close, {"session_id": chat, "platform": platform, "reason": reason})
        settle()

    def nights(self):
        """How many nights it slept on, by what the chat was told."""
        posts = list(self.session.posts.values())
        assert all(p.startswith("clanka: Nova is asleep") for p in posts), posts
        return len(posts)


def settle():
    """Waits for the plugin's work behind the chat."""
    while busy := [t for t in threading.enumerate() if t.name in WORK and t is not threading.current_thread()]:
        busy[0].join()


WORK = {"clanka-reflect", "clanka-sleep", "clanka-ooc", "clanka-update", "clanka-shut"}


class Plugin(unittest.TestCase):
    def setUp(self):
        made = tempfile.TemporaryDirectory(prefix="clanka-plugin-")
        self.addCleanup(made.cleanup)
        self.home = Path(made.name)
        (self.home / "data").mkdir()
        (self.home / "data/models").symlink_to(DATA / "models")
        (self.home / "nova.md").write_text(SOUL)
        env = mock.patch.dict(os.environ, {"CLANKA_HOME": str(self.home), "CLANKA_BIN_DIR": str(BUILT)})
        env.start()
        self.addCleanup(env.stop)

    def hermes(self, **settings):
        hermes = Hermes(self.home, **settings)
        self.addCleanup(settle)
        self.addCleanup(hermes.host.dispose)
        return hermes

    def test_the_engines_tools_have_the_engines_words(self):
        asked = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools"})
        said = subprocess.run([BUILT / "clanka", "host"], input=asked + "\n", capture_output=True, text=True, check=True)
        ours = {t.name: t.schema for t in clanka.plugin.tools}
        for theirs in json.loads(said.stdout)["result"]:
            mine, wanted = ours[theirs["name"]], json.loads(theirs["parameters"])
            self.assertEqual(mine["description"], theirs["description"])
            self.assertEqual(mine["parameters"]["required"], wanted["required"])
            self.assertEqual(
                {name: p.get("description") for name, p in mine["parameters"]["properties"].items()},
                {name: p.get("description") for name, p in wanted["properties"].items()},
            )
        actions = ours["clanka_ooc"]["parameters"]["properties"]["action"]["enum"]
        self.assertEqual(actions, wanted["properties"]["action"]["enum"])

    def test_an_exchange_is_remembered_with_hermess_model(self):
        hermes = self.hermes()
        hermes.send("Dad called")
        self.assertIsNone(hermes.blocked)
        self.assertEqual(hermes.reply("Oh — when?"), "Oh, when?")
        call = hermes.llm.calls[0]
        self.assertEqual((call["task"], call["purpose"], call["max_tokens"]), ("clanka_memory", "clanka.memory", 8192))
        self.assertIn("cache_control", call["messages"][0]["content"][0])
        self.assertIn("Dad called", json.dumps(call["messages"][1:]))
        found = hermes.host.call_tool("recall_memory", {"query": "his father"})
        self.assertEqual(found, {"memories": ["Dad called, then"], "note": ""})
        self.assertIn("Now: awake, in a conversation", hermes.host.run_command("triage"))

    def test_what_was_said_before_a_tool_call_is_part_of_the_reply(self):
        hermes = self.hermes()
        hermes.send("hi")
        hermes.history["a"].append({"role": "assistant", "content": "One moment.", "tool_calls": [{"id": "x"}]})
        hermes.history["a"].append({"role": "tool", "content": "{}"})
        hermes.reply("Here.")
        self.assertIn("One moment.\\n\\nHere.", json.dumps(hermes.llm.calls[0]["messages"][1:]))

    def test_goodnight_ends_the_night_and_says_so_in_the_chat(self):
        hermes = self.hermes()
        self.assertTrue(hermes.send("zz night").endswith(clanka.GO_TO_SLEEP))
        hermes.reply("Night.")
        self.assertEqual(hermes.nights(), 1)
        # Without the mark, the model's own call does it.
        hermes.send("good night")
        self.assertTrue(hermes.host.call_tool("go_to_sleep")["ok"])
        hermes.reply("Night.")
        self.assertEqual(hermes.nights(), 2)
        self.assertIsNone(hermes.host.run_command("sleep", "see you"))
        self.assertEqual(hermes.session.injected, ["zz see you"])

    def test_a_chat_that_closed_ends_only_when_another_one_speaks(self):
        hermes = self.hermes()
        hermes.send("hi")
        hermes.reply("Hi.")
        for reason in ("tui_close", "ws_orphan_reap", "idle_timeout", "tui_shutdown"):
            hermes.close(reason)
        self.assertEqual(hermes.nights(), 0)
        # The same chat goes on: nothing was slept on.
        hermes.send("still here")
        hermes.reply("Good.")
        hermes.send("other", chat="b")
        hermes.reply("Mm.", chat="b")
        self.assertEqual(hermes.nights(), 0)
        # The chat it talks in is b now, so a's end is not its business.
        hermes.close("cli_close", chat="a")
        hermes.close("cli_close", chat="b")
        self.assertEqual(hermes.nights(), 0)
        hermes.send("new day", chat="c")
        settle()
        self.assertEqual(hermes.nights(), 1)
        hermes.reply("Morning.", chat="c")
        # Settled once.
        hermes.send("and on", chat="c")
        settle()
        self.assertEqual(hermes.nights(), 1)

    def test_an_end_someone_chose_puts_it_to_sleep_at_once(self):
        ends = {
            "new": lambda h: h.host.fire_hook(session.reset, {"session_id": "a", "platform": "x", "reason": "new_session"}),
            "quit": lambda h: h.close("shutdown", platform="cli"),
            "archive": lambda h: h.host.fire_hook(session.deleted, {"session_id": "z", "reason": "archive", "deleted_ids": ["a"]}),
        }
        hermes = self.hermes()
        for slept, end in enumerate(ends.values(), 1):
            hermes.send("hi")
            hermes.reply("Hi.")
            end(hermes)
            settle()
            self.assertEqual(hermes.nights(), slept)
        hermes.send("hi")
        hermes.reply("Hi.")
        hermes.host.fire_hook(session.reset, {"session_id": "a", "platform": "x"})
        hermes.host.fire_hook(session.deleted, {"session_id": "z", "reason": "archive"})
        hermes.close("shutdown", platform="telegram")
        self.assertEqual(hermes.nights(), 3)

    def test_a_script_of_one_shots_can_keep_it_awake(self):
        hermes = self.hermes(sleep_on_leave=False)
        hermes.send("hi")
        hermes.reply("Hi.")
        hermes.close("shutdown", platform="cli")
        hermes.close("cli_close")
        hermes.send("hi", chat="b")
        settle()
        self.assertEqual(hermes.nights(), 0)

    def test_out_of_character_blocks_all_but_the_evidence_until_the_chat_goes(self):
        hermes = self.hermes()
        hermes.send("hi")
        hermes.reply("Hi.")
        self.assertIn("Out of character", hermes.host.run_command("ooc"))
        blocks = lambda name: hermes.host.fire_hook(tool.before_call, {"tool_name": name, "args": {}})[0]  # noqa: E731
        self.assertEqual(blocks("terminal")["action"], "block")
        self.assertIsNone(blocks("clanka_ooc"))
        self.assertIn("OUT OF CHARACTER", hermes.send("why?"))
        self.assertEqual(hermes.reply("Because — this."), "Because — this.")
        self.assertIn("hi", hermes.host.call_tool("clanka_ooc", {"action": "conversation"}))
        refused = hermes.host.call_tool("clanka_ooc", {"action": "memory", "memory": 99})
        self.assertIsInstance(refused, ToolError)
        hermes.send("hi", chat="b")
        self.assertIn("Another chat is out of character", hermes.blocked)
        # Closed, it is left once another chat speaks: that one goes on with the companion.
        hermes.close("tui_close")
        self.assertIsNotNone(blocks("terminal"))
        hermes.send("back", chat="b")
        self.assertIsNone(hermes.blocked)
        self.assertIsNone(blocks("terminal"))
        self.assertEqual(hermes.nights(), 0)
        hermes.send("hi")
        self.assertIn("never comes back to it", hermes.blocked)

    def test_a_new_persona_reaches_hermess_soul_md_unless_it_was_edited(self):
        hermes = self.hermes()
        hermes.send("hi")
        hermes.reply("Hi.")
        persona = clanka._companions[self.home].memory().call("ooc", chat="x", args="help")
        self.assertTrue(persona["text"])
        soul = self.home / "SOUL.md"
        for text, wanted, says in [("Honest.", "Kind.\n", "has the new persona"), ("Mine.", "Mine.", "left")]:
            soul.write_text(text)
            self.assertIn(says, clanka._companions[self.home]._refresh_soul_md("Honest.", "Kind."))
            self.assertEqual(soul.read_text(), wanted)

    def test_memory_that_cannot_take_a_turn_blocks_it_and_says_what_to_do(self):
        hermes = self.hermes()
        (self.home / "config").mkdir()
        config = self.home / "config/config.toml"
        config.write_text("nope")
        hermes.send("hi")
        self.assertIn("config.toml has an error", hermes.blocked)
        self.assertNotIn(str(self.home), hermes.blocked)
        config.unlink()
        # Fixed, the next message goes through, told that the notice was not a reply.
        self.assertTrue(hermes.send("hi").endswith(clanka.NOTICE_HINT))
        hermes.reply("Hi.")
        # Broken while it is open, it is told after the next reply.
        config.write_text("nope")
        hermes.send("zz")
        hermes.reply("Night.")
        hermes.send("hi")
        self.assertIn("clanka: config.toml has an error", hermes.reply("Hi."))
        self.assertIn(clanka.WARNING_HINT, hermes.send("ok"))
        self.assertNotIn("config.toml", json.dumps(hermes.llm.calls))

    def test_a_clanka_that_is_missing_or_another_release_is_said(self):
        hermes = self.hermes()
        with mock.patch.dict(os.environ, {"CLANKA_BIN_DIR": str(self.home), "PATH": "/nowhere"}):
            hermes.send("hi")
        self.assertIn("not installed where Hermes looks", hermes.blocked)
        with mock.patch("clanka.memory.PROTOCOL", 99):
            hermes.send("hi")
        self.assertIn("different releases", hermes.blocked)
        hermes.send("hi")
        self.assertIsNone(hermes.blocked)

    def test_what_ran_out_of_time_or_failed_is_in_clankas_log(self):
        # An embedding model slow to load, as on a machine that is swapping.
        (self.home / "bin").mkdir()
        slow = self.home / "bin/clanka"
        slow.write_text(f'#!/bin/sh\nsleep 2\nexec "{BUILT}/clanka" "$@"\n')
        slow.chmod(0o755)
        hermes = self.hermes()
        with mock.patch.dict(os.environ, {"CLANKA_BIN_DIR": str(self.home / "bin")}), mock.patch("clanka.OPEN_TIMEOUT", 0.5):
            hermes.send("Dad called")
        self.assertIn("Memory has not opened yet", hermes.blocked)
        hermes.send("Dad called")
        self.assertIsNone(hermes.blocked)
        hermes.request_failed("timeout", 91.5)
        hermes.request_failed(None, 1)
        # The writer's model, as a provider's client says it and Hermes passes it on.
        class APITimeoutError(Exception):
            pass

        for error in (APITimeoutError("Dad called"), ValueError("Dad called")):
            hermes.llm._responder = mock.Mock(side_effect=error)
            hermes.reply("Oh.")
            hermes.send("yes")
        text = (self.home / "data/diagnostics.jsonl").read_text()
        said = [(e["event"], e["ms"], e["error"]) for e in map(json.loads, text.splitlines()) if e.get("error")]
        self.assertEqual(said[:3], [("open", 500, "timeout"), ("reply", 91500, "timeout"), ("reply", 1000, "unknown")])
        self.assertEqual([(event, error) for event, _, error in said[3:]][:2], [("memory_pass", "timeout"), ("memory_pass", "llm")])
        self.assertNotIn("Dad", text)

    def test_a_host_that_dies_is_started_again(self):
        hermes = self.hermes()
        hermes.send("hi")
        memory = clanka._companions[self.home].memory()
        os.kill(memory._process.pid, signal.SIGKILL)
        memory._process.wait()
        while memory.alive:
            pass
        # The reply of the turn it died in is lost; the chat is not.
        self.assertEqual(hermes.reply("Hi — you."), "Hi — you.")
        hermes.send("still there?")
        self.assertIsNone(hermes.blocked)
        hermes.reply("Yes.")
        self.assertIn("Yes.", json.dumps(hermes.llm.calls[-1]["messages"]))

    def test_a_turn_is_answered_while_memory_waits_for_the_model(self):
        asked, go = threading.Event(), threading.Event()

        def slow(messages, **_):
            asked.set()
            go.wait(20)
            return actions()

        memory = Memory()
        self.addCleanup(memory.close)
        memory.open(str(self.home / "nova.md"), None, None)
        memory.call("begin_turn", message="hi", first=True, chat="a")
        ended = memory.call("end_turn", reply="Hi.")
        read = []
        behind = threading.Thread(
            target=lambda: read.append(memory.call("reflect", slow_model(slow), user=ended["user"], companion=ended["companion"]))
        )
        behind.start()
        self.assertTrue(asked.wait(20))
        self.assertEqual(memory.call("begin_turn", message="hey", first=False, chat="a")["kind"], "open")
        self.assertEqual(read, [])
        go.set()
        behind.join()
        self.assertEqual(read[0]["refused"], [])

    def test_a_photo_is_kept_as_words(self):
        photo = clanka.PHOTO
        note = "[The user sent an image: a cat.\nimage_url: /tmp/a.png]\n\n"
        for message, last, heard in [
            ("zz night", None, "zz night"),
            (note + "zz look", None, f"zz look {photo}"),
            ("Look\n\n[Image attached at: /tmp/a.png]\n[Image attached at: /tmp/b.png]", None, f"Look {photo} {photo}"),
            ("What do you see in this image?\n\n[Image attached at: /tmp/a.png]", None, photo),
            ("@image:/tmp/a.png\nlook", None, f"look {photo}"),
            ([{"type": "text", "text": "hi"}, {"type": "image_url", "image_url": {}}], None, f"hi {photo}"),
            ("hi", [{"type": "image_url"}], f"hi {photo}"),
        ]:
            history = [{"role": "user", "content": last if last is not None else message}]
            self.assertEqual(clanka._heard(message, history), heard)


def slow_model(respond):
    return lambda asked: respond([{"content": [{"text": asked["system"]}]}])


if __name__ == "__main__":
    unittest.main()
