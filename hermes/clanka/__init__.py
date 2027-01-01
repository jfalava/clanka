"""clanka for Hermes Agent: long-term memory for one companion.

A plugin on Hermes's Python SDK (``hermes_sdk``). The memory itself is a
``clanka host`` child (``memory.py``), one per profile.

- ``turn.before_start``: checks for the doctor token (the turn is blocked and
  memory frozen), blocks every turn while memory is frozen or cannot be opened,
  then records the user's message and adds the turn's memory, mood and notes as
  context. A photo is recorded as ``*shows you a photo*``, not as the notes and
  paths Hermes writes about it for the model.
- ``model.output``: takes the em dashes out of the reply before Hermes keeps
  it, so the model's own history stops teaching it the next one. The reply is
  not held back for this: on a surface that streams, the user sees it as
  written and then as kept. Text written before a tool call never reaches this
  hook; clanka records it without them all the same.
- ``llm_request`` middleware: removes Hermes's project context block
  (``AGENTS.md``, ``CLAUDE.md``, ``.cursorrules``, ``.hermes.md``) from the
  system prompt on every surface, so only the companion's ``SOUL.md`` and
  clanka's lore reach the model.
- ``turn.reply_ready``: records the reply, text written before a tool call
  included, then reflects on the exchange on a background thread. Reflection
  runs on ``services.llm``, the user's active model, so the companion's memory
  is written by the same model it chats with. The calls go through the
  ``clanka_memory`` auxiliary task, which names no model of its own: Hermes
  gives a plugin's call no reasoning effort otherwise, and a task has one
  (``auxiliary.clanka_memory.reasoning_effort``, which ``clanka hermes
  profile --effort`` sets with the profile's, and which ``clanka hermes
  refresh`` copies from the profile's when the task has none).
- Tools ``recall_memory``, ``go_to_sleep`` and, in a dream, ``wake_up``. The
  night (or the dream) ends as the reply is recorded, so the next message
  starts a new conversation at once; sleep or waking consolidates it behind,
  on a background thread, and posts one line to the chat saying it happened,
  in counts only (``session.post``: not kept in Hermes's transcript, never
  shown to the model).
- ``~~`` mid-conversation ends the conversation and starts the dream; the
  conversation is slept on behind it.
- ``zz`` at the start of a message says goodnight for sure: the companion
  answers what follows it as the conversation's last beat and sleeps after it,
  tool call or not (in a dream, it wakes). The model is asked to call
  ``go_to_sleep`` all the same, in a dream too, so the chat shows it.
  ``/sleep [words]`` sends that message for the user, which
  needs ``plugins.entries.clanka.allow_gateway_injection`` (``clanka hermes
  profile`` sets it).
- ``/triage`` answers with what the companion is at and its last diagnostics
  events, counts and fixed words only; no turn, no model call.
- ``/lore`` lists the lore entries the companion may read, ``/lore <id>``
  shows one as the companion reads it (and opens it for the conversation),
  and ``/lore strike <id> <line>`` hides a companion's line from every
  reader. The ``read_lore`` tool lets the model open an entry itself; one
  the user names opens on its own.
- ``/ooc`` stops the roleplay in its chat and freezes memory: the model
  answers as itself, reads the evidence with its ``clanka_ooc`` tool and only
  files proposals, which the user applies with ``/ooc apply``. Meanwhile
  ``tool.before_call`` blocks every tool but clanka's evidence tools and
  ``skill_view`` of ``clanka-soul-writer``; other chats' turns are blocked,
  and the chat never goes back to the roleplay. Outside it, Hermes's skill
  tools are blocked too. Deleting, archiving or leaving it counts as
  ``/ooc resume``; ``/ooc help`` lists the rest.
- ``session.reset`` (``/new``, ``/reset``, a session-reset policy plugin):
  the companion sleeps on whatever was said since it last slept, so a
  conversation the user walked away from still becomes a memory. Nothing
  happens when nothing was said. The resets the TUI gateway fires with no
  reason whenever it opens, resumes or rebuilds a chat leave it awake.
- ``session.close``: the same when a CLI of its own quits. For a chat a
  gateway serves, the SDK says ``closed`` when someone left it and when their
  connection dropped alike, and sleep can't be taken back: so the chat is only
  noted as left, and the next message settles it. From the same chat, the
  conversation goes on; from another, the companion sleeps on it first. Other
  chats ending leave it awake. ``plugins.entries.clanka.settings.sleep_on_leave:
  false`` makes leaving mean nothing, for a script that sends each message as
  a one-shot (``hermes/bench.sh``); ``/new`` still puts it to sleep.
- ``session.deleted``: archiving the chat the companion is talking in ends
  the conversation as ``/sleep`` does (a dream wakes), deleting it as ``/new``
  does (a dream is dropped). The iOS and Desktop apps have no other end a
  plugin can tell apart. Other chats, and Hermes's own prunes, leave it awake.
- A group chat (Hermes's Discussion) hands every member one prompt with
  everyone's lines in it, and says nowhere else who spoke. So the plugin reads
  the room's own log from the gateway, keeps each line as its speaker's, and
  uses the prompt only to see which lines the model was shown. Whatever goes
  wrong there, the companion lets the turn pass and nothing is kept: a notice
  would be published for the other members to read. Of the markers only ``zz``
  works, at the start of the user's own line. A room another machine hosts is
  out of reach, and passed.
- A config.toml with an error blocks every turn while memory cannot open.
  One that an edit broke while memory was open is found before each sleep
  and told once, as a line after the next reply: memory carries on with the
  settings it opened with until Hermes restarts.
- ``plugins.entries.clanka.settings.session_tokens`` sets how much
  conversation this companion holds before it tires, in estimated tokens;
  it wins over ``[session] tokens`` in clanka's config.toml.
- ``plugins.entries.clanka.settings.memory_tokens`` sets how much memory one
  turn may carry, in estimated tokens; it wins over ``[memory] tokens`` in
  clanka's config.toml.

The companion is the soul.md named by ``plugins.entries.clanka.settings.soul``
in the profile's config.yaml (``$CLANKA_SOUL`` as a fallback). Put its persona in
Hermes's SOUL.md with ``clanka soul persona <soul.md>``; never copy the whole
file, whose frontmatter holds the doctor token.
"""

from __future__ import annotations

import concurrent.futures
import contextvars
import json
import logging
import os
import re
import socket
import threading
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, Literal

from pydantic import Field

from hermes_sdk import (
    CommandContext,
    HookContext,
    ModelOutput,
    Plugin,
    SessionService,
    Services,
    SetupContext,
    ToolCall,
    ToolError,
    model,
    session,
    tool,
    turn,
)
from hermes_sdk.hooks import (
    AddContext,
    ApiFailed,
    BlockTurn,
    SessionClosing,
    SessionReset,
    SessionsDeleted,
    ToolBlock,
    ToolProposed,
    TurnInput,
    TurnReply,
)
from hermes_sdk.middleware import MiddlewareContext, ModelRequest, ReplaceRequest, llm_request

from .memory import Memory, Refused

logger = logging.getLogger(__name__)

# Most one memory-writing reply may run to, the model's thinking included. As
# MAX_TOKENS in cli/llm.blood.
MAX_TOKENS = 8192
# The auxiliary task memory is written through: its config block holds the
# effort the model writes memory at. `clanka hermes profile` writes that key,
# so cli/profiles.blood names this task too.
MEMORY_TASK = "clanka_memory"
# Longest one memory-writing request may take, in seconds: the limit clanka's
# own client gives a request (cli/llm.blood). A model thinking at a high
# effort over a whole night needs more than Hermes's 30.
MEMORY_TIMEOUT = 180
# Added after the context of a turn whose reply ends the night or the dream
# (``zz``, or a dream that filled its session), last, so the chat shows a tool
# call for it. Sleep or waking comes after the reply whether it calls it or
# not. A dream asks for go_to_sleep too: wake_up wants three words quoted from
# the dream, and models skip it when the message is a bare ``zz``.
GO_TO_SLEEP = "Call go_to_sleep first, then write that last reply."

# How long a command waits for memory to open: it answers at once or not at
# all, and an open loads the embedding model first.
COMMAND_TIMEOUT = 5

# Longest /ooc waits for the reflection on the last exchange, in seconds, so
# the model out of character can see what it wrote. On claude-haiku-5-5 one
# took 3 to 7s in one model call (12 timed, 2026-12-20); it may make up to
# four. The same lock covers sleep, which takes longer. Work still running
# after this is cut off by the freeze, without counting against its tries,
# and runs again after the stretch.
OOC_WAIT = 20

# The tools that work out of character: clanka's evidence. Everything else,
# go_to_sleep and wake_up included, is blocked: the files, the shell and git
# are the user's, on purpose.
OOC_TOOLS = frozenset({"clanka_ooc", "recall_memory", "read_lore"})
# Hermes's skill tools. Only the soul-writer skill may be read, and only out of
# character; skill_manage never runs.
SKILL_TOOLS = frozenset({"skills_list", "skill_view", "skill_manage"})
SOUL_SKILL = "clanka-soul-writer"

# Hermes puts the working directory's project context (AGENTS.md, CLAUDE.md,
# .cursorrules, .hermes.md) in the system prompt under this header. A companion
# has only its soul and clanka's lore, never project instructions.
_PROJECT_CONTEXT_HEADER = (
    "# Project Context\n\nThe following project context files have been loaded and should be followed:\n\n"
)
_PROJECT_CONTEXT_END = re.compile(
    r"\n\n(?=## Skills\n|Active Hermes profile:|Conversation started:|# Runtime Environment|## Memory|## User)"
)


def _without_project_context(text: str) -> str:
    at = text.find(_PROJECT_CONTEXT_HEADER)
    if at < 0:
        return text
    rest = text[at + len(_PROJECT_CONTEXT_HEADER) :]
    end = _PROJECT_CONTEXT_END.search(rest)
    before = text[:at].rstrip("\n")
    after = rest[end.start() :].lstrip("\n") if end else ""
    if before and after:
        return before + "\n\n" + after
    return before or after


def _without_project_context_content(content: object) -> object:
    if isinstance(content, str):
        return _without_project_context(content)
    if isinstance(content, list):
        return [_without_project_context_content(part) for part in content]
    if isinstance(content, dict):
        out = dict(content)
        for key in ("text", "content"):
            if key in out:
                out[key] = _without_project_context_content(out[key])
        return out
    return content


def _without_project_context_messages(messages: object) -> object:
    if not isinstance(messages, list):
        return messages
    out = []
    for item in messages:
        if isinstance(item, dict) and str(item.get("role") or "").lower() in ("system", "developer"):
            item = dict(item)
            if "content" in item:
                item["content"] = _without_project_context_content(item["content"])
            if "text" in item:
                item["text"] = _without_project_context_content(item["text"])
        out.append(item)
    return out

# Longest a turn waits for memory to open, in seconds. Hermes gives a hook
# callback 30s, then drops it and lets the model answer with no memory, so the
# turn has to be blocked before that.
OPEN_TIMEOUT = 20

# The key in `services.state` that holds the chat the companion's conversation
# is in, for every Hermes process of the profile: the iOS and Desktop apps talk
# through `hermes serve`, but their archive and delete reach the gateway's copy
# of this plugin.
LIVE_CHAT = "live_chat"

PHOTO = "*shows you a photo*"
FILE = "*shares a file*"
# The desktop app's line for an attached image in the message it keeps.
_IMAGE_LINE = re.compile(r"^@image:.*$\n?", re.MULTILINE)
# What Hermes adds about an image for the model, as agent/image_routing.py
# writes and strips it: a description before the words, or a line per image
# after them, with a caption of its own when there were no words.
_IMAGE_NOTE = re.compile(r"\[The user (?:sent|attached) an image[\s\S]*?image_url: [^\n]+?(?: ~)?\](?:\n\n|$)")
_IMAGE_HINTS = re.compile(r"\n\n((?:\[(?:Image|Audio|Video) attached(?: at)?: [^\n]+\]\n?)+)$")
_CAPTIONS = ("What do you see in this image?", "What's in this attachment?")


def _images(content: object) -> int:
    """How many image parts a message's content holds."""
    if not isinstance(content, list):
        return 0
    return sum(isinstance(p, dict) and "image" in str(p.get("type")) for p in content)


def _without_notes(text: str) -> tuple[str, int]:
    """A message without Hermes's notes on its images, and how many had one."""
    noted = 0
    while note := _IMAGE_NOTE.match(text):
        noted, text = noted + 1, text[note.end() :]
    if not noted and (hints := _IMAGE_HINTS.search(text)):
        noted = hints[1].count("[Image attached")
        text = text[: hints.start()]
        if text.strip() in _CAPTIONS:
            text = ""
    return text, noted


def _heard(message: object, history: list) -> str:
    """What the user said in a turn's message, as memory keeps it. Hermes hands
    over a photo as content parts, as notes about it for the model (a
    description, a path to look at, ``@image:`` lines, a caption it made up when
    there was none), or not at all (the CLI passes the typed text, and the photo
    is only in the turn's own message, the last in ``history``); each photo
    becomes ``PHOTO`` after the words, which keeps the markers a message starts
    with (``zz``, ``~~``) at its start."""
    last = history[-1] if history else None
    photos = _images(last.get("content")) if isinstance(last, dict) and last.get("role") == "user" else 0
    if isinstance(message, list):
        photos = max(photos, _images(message))
        message = "\n".join(
            p.get("text") or "" for p in message if isinstance(p, dict) and "text" in str(p.get("type"))
        )
    text, noted = _without_notes(str(message or ""))
    photos = max(photos, noted, len(_IMAGE_LINE.findall(text)))
    text = _IMAGE_LINE.sub("", text).strip()
    return " ".join([text] * bool(text) + [PHOTO] * photos)


# What a notice starts with: a line the plugin shows in place of a reply, when
# it blocks a turn. Hermes keeps that line in the conversation as the
# assistant's, so the model reads it back as something it said.
NOTICE = "clanka: "

# Told to the reply model on the turn after a notice.
NOTICE_HINT = (
    "Lines above that start with `clanka:` are notices from your memory, shown in place of a "
    "reply: the message before each one never reached you. You did not say them, so never "
    "mention, explain or apologise for them."
)

# What the user is told when memory cannot take a turn, by the kind of error.
# Never the error's own text: it names files on the machine Hermes runs on,
# and a notice goes into the chat.
_WHY = {
    "persona_unresolved": "The soul.md changed since these memories were written, so nothing "
    "was sent. Run `clanka soul continue`, `update` or `fork` on it, then say that again.",
    "lore_invalid": "The lore this companion reads has errors, so nothing was sent. Run "
    "`clanka lore lint`, fix what it lists, then say that again.",
    "database_gone": "The memory's database was replaced or deleted while it was open, so "
    "nothing was sent. If it was restored from a snapshot, restart the Hermes gateway "
    "(`clanka hermes restart`), then say that again. If it was deleted, put it back; a "
    "restart starts an empty memory.",
    "embedder_changed": "The memory's vectors are not from the embedding model this gateway "
    "has, so nothing was sent. If they were just rebuilt, restart the Hermes gateway "
    "(`clanka hermes restart`); if config.toml names a new model, `clanka doctor reembed` "
    "rebuilds them. Then say that again.",
    "no_key": "The memory is encrypted and its key is not where config.toml's `[keys]` says "
    "keys are kept, so nothing was sent. `clanka tidy` names the companion; put its key back, "
    "then say that again.",
    "key": "The key to the memory could not be read, so nothing was sent. On a Mac, unlock the "
    "login keychain. `clanka tidy` says more.",
    "config_invalid": "config.toml has an error, so nothing was sent. `clanka tidy` shows it; "
    "fix it, then say that again.",
    "missing": "clanka itself is not installed where Hermes looks for it, `~/.local/bin` and "
    "the PATH, so nothing was sent. Install it, then say that again.",
    "version": "clanka and its Hermes plugin are from different releases, so nothing was sent. "
    "`clanka upgrade` brings both up to date.",
}

# Told after the next reply when the check before a sleep finds config.toml
# broken since memory opened. A post doesn't reach every chat (the Desktop app
# has no gateway), and a reply does.
CONFIG_WARNING = (
    "config.toml has an error. Memory keeps the settings it opened with until Hermes "
    "restarts, and then cannot open. `clanka tidy` shows the error."
)
# Added to the context of the turn after that warning, which Hermes replays
# from then on as part of the reply before it.
WARNING_HINT = (
    "The line at the end of your last reply that starts with `clanka:` was added by your "
    "memory for the user. You did not write it, so never mention, explain or apologise for it."
)


def _block(message: str) -> BlockTurn:
    return BlockTurn(NOTICE + message)


def _kind(error: Exception) -> str:
    return error.kind if isinstance(error, Refused) else "other"


def _why(error: Exception) -> str:
    return _WHY.get(_kind(error)) or (
        f"Memory is not working, so nothing was sent ({_kind(error)}). Hermes's log has the whole error."
    )


def _not_open(error: Exception) -> str:
    """Why a command can't answer. The kind only, as in _why."""
    if isinstance(error, concurrent.futures.TimeoutError):
        return NOTICE + "memory has not opened yet; try again in a moment."
    logger.error("clanka: memory did not open for a command", exc_info=error)
    return NOTICE + f"memory is not working ({_kind(error)}). Hermes's log has the whole error."


def _text(content: object) -> str:
    """A message's text, whether Hermes holds it as a string or as parts."""
    if isinstance(content, list):
        return "\n".join(str(p.get("text", "")) for p in content if isinstance(p, dict))
    return str(content or "")


def _notices(history: list) -> list[bool]:
    """For each reply before this turn, oldest first, whether it was a notice.
    ``history`` ends with this turn's own message."""
    return [
        _text(m.get("content")).startswith(NOTICE)
        for m in history[:-1]
        if isinstance(m, dict) and m.get("role") == "assistant"
    ]


def _last_reply(history: list) -> str:
    """The reply before this turn, if there is one."""
    replies = (m for m in reversed(history) if isinstance(m, dict) and m.get("role") == "assistant")
    return _text(next(replies, {}).get("content"))


def _said(history: list, final: str) -> str:
    """The whole reply, as the user saw it. Hermes passes ``turn.reply_ready``
    only the text after the last tool call; what the model wrote before a call
    (a dream's last moment before ``wake_up``) is on this turn's assistant
    messages that made the calls, which the gateway shows too."""
    before = []
    for m in reversed(history):
        role = m.get("role") if isinstance(m, dict) else None
        if role == "user":
            break
        if role == "assistant" and m.get("tool_calls"):
            before.append(_text(m.get("content")).strip())
    parts = [*reversed(before), final.strip()]
    return "\n\n".join(p for p in parts if p)


# What Hermes calls a turn in a group chat, the title it gives a member's
# session there before the room's ID, and the reply that says nothing.
ROOM = "bot_room"
ROOM_TITLE = "Group: "
PASS = "(pass)"
_PASSED = re.compile(r"\s*(\(?\s*pass\s*\)?\.?\s*)?", re.IGNORECASE)
# What follows the last line in a member's prompt, and what ends the prompt of a
# lead that only picks who answers: that reply is never published.
_AFTER_LINES = "\n\nRules for this Discussion:"
_ROUTING_END = '{"assign": ["handle"]}.'
# What Hermes puts in a member's line that reads like one of its own notes.
_QUOTED = "[member-quoted "
# Longest a turn waits for the room's log, in seconds. With OPEN_TIMEOUT it
# stays under the 30 Hermes gives a hook.
ROOM_TIMEOUT = 6


class _Gateway:
    """The gateway's own API, as its apps use it: a ticket from the control
    socket in the Hermes home, then JSON-RPC over a WebSocket."""

    def __init__(self, root: Path, home: Path, deadline: float) -> None:
        # Hermes's own dependency, and only a group chat needs it.
        from websockets.sync.client import connect

        self._deadline = deadline
        self._ids = 0
        at = self._control(root, "resolve-profile", {"home": str(home)})["endpoint"]
        asked = {"profile_id": at["profile_id"], "instance_id": at["instance_id"], "purpose": "interactive"}
        ticket = self._control(root, "session-ticket", asked)["ticket"]
        protocols = [at["ws_protocol"], at["ticket_protocol_prefix"] + ticket]
        self._socket = connect(
            at["ws_url"], subprotocols=protocols, origin=None, open_timeout=self._left(), close_timeout=1, max_size=None
        )

    def __enter__(self) -> _Gateway:
        return self

    def __exit__(self, *_: object) -> None:
        self._socket.close()

    def _left(self) -> float:
        left = self._deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("the gateway took too long to show the group chat")
        return left

    def _control(self, root: Path, verb: str, params: dict) -> dict:
        path = root / "gateway.sock"
        if not path.exists():
            # In a home whose path is too long for a socket, this names it.
            path = Path((root / "gateway.sock.path").read_text().strip())
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(self._left())
            s.connect(str(path))
            s.sendall(json.dumps({"protocol": 1, "id": 1, "verb": verb, "params": params}).encode() + b"\n")
            with s.makefile("rb") as lines:
                said = json.loads(lines.readline())
        # Never the answer itself: it may hold a ticket.
        if not isinstance(answer := said.get("result", said), dict) or "error" in said:
            raise RuntimeError(f"the gateway refused {verb}")
        return answer

    def call(self, method: str, **params: object) -> dict:
        self._ids += 1
        self._socket.send(json.dumps({"jsonrpc": "2.0", "id": self._ids, "method": method, "params": params}))
        while True:
            said = json.loads(self._socket.recv(timeout=self._left()))
            if said.get("id") == self._ids:
                break
        if "error" in said:
            raise LookupError(f"{method}: {said['error'].get('message')}")
        return said["result"]


def _read_room(home: Path, room: str) -> tuple[dict, list[dict]]:
    """A room's state and its whole log. A room lives in the profile it was made
    in, and the others are refused it, so each is asked."""
    deadline = time.monotonic() + ROOM_TIMEOUT
    root = home.parent.parent if home.parent.name == "profiles" else home
    refused: Exception = LookupError("no profile has the group chat")
    for one in dict.fromkeys([home, root, *sorted((root / "profiles").glob("[!.]*"))]):
        try:
            with _Gateway(root, one, deadline) as gateway:
                state = gateway.call("groups.state", room_id=room)
                events, page = [], {"has_more": True, "cursor": 0}
                while page["has_more"]:
                    page = gateway.call("groups.log", room_id=room, since_seq=page["cursor"], limit=500)
                    events += page["events"]
                return state, events
        except (LookupError, RuntimeError) as e:
            refused = e
    raise refused


def _room_lines(state: dict, events: list[dict], profile: str, prompt: str) -> list[dict] | None:
    """What the prompt of a member's turn shows it for the first time, a line
    each with who said it (nobody for the user), or ``None`` when the turn only
    picks who answers. Who spoke is the log's word: a member can write a line
    that looks like the user's, and the prompt holds it as it is."""
    members = {m["member_id"]: m for m in state["room"]["members"]}
    local = lambda m: (m.get("target") or {}).get("kind", "local") == "local"  # noqa: E731
    me = next((i for i, m in members.items() if m["profile"] == profile and local(m)), None)
    if me is None:
        raise LookupError(f"{profile} is no member of the group chat")
    if (state.get("context") or {}).get("lead_member_id") == me and prompt.endswith(_ROUTING_END):
        return None
    prompt = prompt.replace(_QUOTED, "[")
    seen: dict[str, int] = {}
    for e in events:
        # One that was put off is asked again with the same lines.
        if e["kind"] in ("turn.settled", "turn.failed", "turn.cancelled") and e["payload"]["member_id"] == me:
            thread = e["payload"]["thread_id"]
            seen[thread] = max(seen.get(thread, 0), e["payload"]["seen_through_seq"])
    threads: dict[str, list[dict]] = {}
    for e in events:
        if e["kind"] not in ("message.user", "message.member"):
            continue
        said, actor = e["payload"], e["actor"]["id"]
        if e["seq"] <= seen.get(said["thread_id"], 0) or said.get("member_id") == me:
            continue
        if e["kind"] == "message.member":
            if said["member_id"] not in members:
                continue
            by = "@" + members[said["member_id"]]["handle"]
            start = f"  {by}: "
        elif actor.startswith(("cron:", "cron-notice:")):
            by, start = f"@{actor}", "(automated post, not the user): "
        else:
            by, start = None, "  User (user): "
        shown = start + said["text"].replace(_QUOTED, "[")
        files = [PHOTO if f.get("kind") == "image" else FILE for f in said.get("attachments") or ()]
        words = " ".join([said["text"].strip()] * bool(said["text"].strip()) + files)
        threads.setdefault(said["thread_id"], []).append({"by": by, "words": words, "shown": shown})
    # The thread this turn is in: one of its lines is the prompt's last.
    here = [lines for lines in threads.values() if any(line["shown"] + _AFTER_LINES in prompt for line in lines)]
    shown = [[line for line in lines if line["shown"] + "\n" in prompt and line["words"]] for lines in here]
    if not (lines := max(shown, key=len, default=[])):
        raise LookupError("the group chat's log doesn't have the lines of this turn")
    return [{"by": line["by"], "words": line["words"]} for line in lines]


@dataclass
class _Turn:
    """One the companion is answering. Several can be at once, one a chat: a
    group chat goes on by itself."""

    # The chat's name to memory, from when the turn began: Hermes can give the
    # chat a new session ID halfway, when it compresses it.
    chat: str
    # What its tool calls name it by.
    task: str
    # Out of character the reply is the model's own, kept as written.
    ooc: bool = False
    # A lead in a group chat that only picks who answers.
    routing: bool = False
    # The model called go_to_sleep.
    sleep: bool = False
    # The line added to the reply, which memory doesn't keep as the companion's
    # words.
    warned: str = ""


def _off_thread(target: Callable, *args: object, name: str) -> None:
    # A copied context keeps Hermes's live model selection for services.llm,
    # and the chat for session.post.
    run = contextvars.copy_context().run
    threading.Thread(target=run, args=(target, *args), name=name).start()


class Companion:
    """What one profile's plugin holds: its memory, and where the conversation is."""

    def __init__(self, services: Services) -> None:
        self._services = services
        self._opening: concurrent.futures.Future | None = None
        self._open_lock = threading.Lock()
        # The last memory started, open yet or not: it takes notes either way.
        self._started: Memory | None = None
        # Reflections and sleep run one at a time, in order, off the turn thread.
        self._work_lock = threading.Lock()
        # The turns that began and wait for their reply, by Hermes's turn ID.
        self._turns: dict[str, _Turn] = {}
        # A warning for the next reply.
        self._warning: str | None = None
        # The group chats whose model was given the whole context.
        self._rooms: set[str] = set()

    # Memory opens on first use, so a slow model load never counts against
    # Hermes's plugin load timeout. It opens on a thread of its own: a caller
    # can stop waiting while the open carries on, and the next caller waits on
    # the same attempt. One that failed, or stopped since, is tried again.
    def memory(self, timeout: float | None = None) -> Memory:
        with self._open_lock:
            opening = self._opening
            if opening is None or (opening.done() and self._open_memory() is None):
                soul = self._soul()
                if not soul:
                    raise RuntimeError("set plugins.entries.clanka.settings.soul to the companion's soul.md")
                opening = self._opening = concurrent.futures.Future()
                threading.Thread(target=self._open, args=(opening, soul), name="clanka-open", daemon=True).start()
        try:
            return opening.result(timeout)
        except concurrent.futures.TimeoutError:
            if not opening.done():
                self.note("open", "timeout", timeout)
            raise

    def note(self, event: str, error: str, seconds: float) -> None:
        """Notes in clanka's diagnostics log what clanka can't see itself. What
        ran out of time or failed is never worse for it."""
        try:
            if self._started is not None:
                self._started.note(self._soul(), event, error, seconds)
        except Exception:
            logger.debug("clanka: %s %s was not noted", event, error, exc_info=True)

    def _open_memory(self) -> Memory | None:
        """The memory, if it is open already."""
        opening = self._opening
        if opening is None or not opening.done() or opening.exception() is not None:
            return None
        memory = opening.result()
        return memory if memory.alive else None

    def _open(self, opening: concurrent.futures.Future, soul: str) -> None:
        try:
            memory = self._started = Memory()
            memory.open(soul, self._tokens("memory_tokens"), self._tokens("session_tokens"))
            opening.set_result(memory)
        except BaseException as e:
            opening.set_exception(e)

    def shut(self) -> None:
        # After a sleep that is still running: it needs the memory.
        with self._work_lock:
            if (memory := self._open_memory()) is not None:
                memory.close()

    def _soul(self) -> str | None:
        # Profile config first: under Hermes's multiplexed gateway a profile's
        # .env doesn't reach a plugin's os.environ.
        return self._services.settings.get("soul") or os.environ.get("CLANKA_SOUL")

    def _tokens(self, key: str) -> int | None:
        """This profile's ``session_tokens`` (the conversation allowance) or
        ``memory_tokens`` (the memory budget), which win over ``[session]`` and
        ``[memory] tokens`` in clanka's config.toml; ``None`` when the profile
        sets none."""
        tokens = self._services.settings.get(key)
        if tokens in (None, ""):
            return None
        try:
            return int(tokens)
        except (TypeError, ValueError):
            logger.warning("clanka: %s %r is not a number; ignored", key, tokens)
            return None

    def _model(self, asked: dict) -> str:
        """The host's active model, for memory writing."""
        # The system prompt (persona, instructions, tools) is the same on every
        # turn and everything about this exchange is in the messages, so it is
        # marked for the provider's prompt cache. Hermes leaves a one-shot call
        # uncached unless the caller marks it, and drops the marker on a
        # provider without such a cache.
        system, messages = asked["system"], asked["messages"]
        prefix = {
            "role": "system",
            "content": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        }
        began = time.monotonic()
        text = self._services.llm.complete(
            [prefix, *messages],
            temperature=asked["temperature"],
            max_tokens=MAX_TOKENS,
            purpose="clanka.memory",
            task=MEMORY_TASK,
        )
        logger.info(
            "clanka: memory model call: %d chars in %d messages; %d chars back in %.1fs",
            len(system) + sum(len(m["content"]) for m in messages),
            len(messages),
            len(text),
            time.monotonic() - began,
        )
        logger.debug("clanka: memory model reply: %s", text)
        return text

    # Where the conversation is.

    def _live(self) -> dict:
        """The chat the companion's last turn came from, and whether it was left
        since. Tagged with the soul, so another companion on the profile never
        matches it."""
        try:
            live = self._services.state.get(LIVE_CHAT)
        except Exception:
            logger.exception("clanka: which chat the conversation is in is not readable")
            return {}
        return live if isinstance(live, dict) and live.get("soul") == self._soul() else {}

    def _set_live(self, chat: str | None, left: bool = False) -> None:
        try:
            self._services.state.set(LIVE_CHAT, {"soul": self._soul(), "chat": chat, "left": left})
        except Exception:
            logger.exception("clanka: the chat the conversation is in could not be noted")

    def _settle_left(self, memory: Memory, here: SessionService, chat: str) -> None:
        """Ends the conversation of a chat that was left, now that another one
        speaks. The chat that was left goes on when it is the one speaking, and
        so does a conversation that is a group chat's as well."""
        live = self._live()
        if not live.get("left"):
            return
        if live["chat"] == chat:
            self._set_live(chat)
            return
        logger.info("clanka: chat %s was left and another one speaks", live["chat"])
        self._set_live(None)
        if memory.call("ooc_chat") == live["chat"]:
            self._resume(live["chat"], "its chat was left")
        elif self._end_conversation(memory, drop_dream=True, chats=None, left=True):
            _off_thread(self._after_turn, here, None, True, name="clanka-sleep")

    # A turn.

    def begin(self, here: SessionService, event: TurnInput) -> BlockTurn | AddContext | None:
        # Hermes replays injected context on every later turn, so after the
        # first one only what the model hasn't seen is injected, and nothing
        # at all when nothing is new.
        #
        # Hermes runs the turn anyway when this hook raises or outlasts its
        # time limit, and the reply would be one the companion never
        # remembers. So a memory that cannot take the turn blocks it instead.
        #
        # A conversation whose every turn so far was blocked has shown the
        # model nothing, though Hermes no longer calls this its first turn.
        chat = event.session_id or ""
        notices = _notices(event.conversation_history)
        first = event.is_first_turn or (bool(notices) and all(notices))
        try:
            memory = self.memory(OPEN_TIMEOUT)
            self._settle_left(memory, here, chat)
            heard = _heard(event.user_message, event.conversation_history)
            began = memory.call("begin_turn", message=heard, first=first, chat=chat)
        except concurrent.futures.TimeoutError:
            logger.warning("clanka: memory did not open in %ds; the turn is blocked", OPEN_TIMEOUT)
            return _block("Memory has not opened yet, so nothing was sent. Say that again in a moment.")
        except Exception as e:
            logger.exception("clanka: memory cannot take the turn; the turn is blocked")
            return _block(_why(e))
        kind, context = began["kind"], began["context"]
        if kind == "doctor":
            return _block("Memory frozen.")
        if kind == "frozen":
            return _block("Memory is frozen by the doctor. `clanka doctor unfreeze` lets us talk again.")
        if kind == "ooc_elsewhere":
            return _block(
                "Another chat is out of character, and memory is frozen meanwhile. `/ooc resume` "
                "there brings the companion back."
            )
        if kind == "spent":
            return _block(
                "This chat was out of character, so the companion never comes back to it. Start "
                "a new chat to go on."
            )
        if kind == "ooc":
            # Nothing is recorded, and the reply is the model's, as itself.
            self._opened(event, ooc=True)
            return AddContext(context) if context else None
        self._opened(event)
        self._set_live(chat)
        parts = [context] if context else []
        # Once, on the turn after a notice: Hermes replays it from then on.
        if notices and notices[-1]:
            parts.append(NOTICE_HINT)
        if _last_reply(event.conversation_history).endswith(NOTICE + CONFIG_WARNING):
            parts.append(WARNING_HINT)
        if kind in ("goodnight", "waking"):
            parts.append(GO_TO_SLEEP)
        return AddContext("\n\n".join(parts)) if parts else None

    def _opened(self, event: TurnInput, **more: bool) -> None:
        # One of the same chat that never ended (the model failed) never will.
        chat = event.session_id or ""
        for key, one in list(self._turns.items()):
            if one.chat == chat:
                self._turns.pop(key, None)
        self._turns[event.turn_id] = _Turn(chat, event.task_id, **more)

    def _calling(self, ctx: ToolCall) -> _Turn | None:
        """The turn a tool was called in."""
        return next((one for one in list(self._turns.values()) if one.task == ctx.task_id), None)

    def begin_in_room(self, here: SessionService, event: TurnInput) -> BlockTurn | AddContext | None:
        chat = event.session_id or ""
        try:
            title = (self._services.sessions.get(chat).title or "").removeprefix(ROOM_TITLE)
            state, events = _read_room(self._services.profile_home, title)
            lines = _room_lines(state, events, self._services.profiles.active, _text(event.user_message))
            if lines is None:
                self._opened(event, routing=True)
                return None
            memory = self.memory(OPEN_TIMEOUT)
            # Only the user's words move the conversation here from a chat they left.
            by_user = any(line["by"] is None for line in lines)
            if by_user:
                self._settle_left(memory, here, chat)
            # A turn that was let pass here showed the model nothing, and Hermes
            # doesn't tell it from one where the model itself passed.
            first = event.is_first_turn or chat not in self._rooms
            began = memory.call("begin_group_turn", lines=lines, first=first, chat=chat)
        except Exception:
            logger.exception("clanka: the group chat's turn is passed, and nothing of it is kept")
            return BlockTurn(PASS)
        if began["kind"] not in ("open", "goodnight"):
            logger.info("clanka: the group chat's turn is passed: memory is %s", began["kind"])
            return BlockTurn(PASS)
        self._opened(event)
        self._rooms.add(chat)
        if by_user:
            self._set_live(chat)
        return AddContext(began["context"]) if began["context"] else None

    def rewrite(self, event: ModelOutput) -> str | None:
        """The reply as the chat keeps it, or ``None`` when that is as it is."""
        text = reply = event.response_text
        this = self._turns.get(event.turn_id)
        # What blocked a turn is no reply.
        if this is None or this.routing:
            return None
        # Dashes are a companion's tic to unlearn; out of character the model
        # writes as itself.
        if not this.ooc and (memory := self._open_memory()) is not None:
            try:
                reply = memory.call("without_dashes", reply=text)
            except Refused:
                logger.exception("clanka: the reply keeps its dashes")
        # The other members would read it.
        if event.platform == ROOM:
            return reply if reply != text else None
        warning, self._warning = self._warning, None
        if warning:
            this.warned = "\n\n" + NOTICE + warning
            reply += this.warned
        return reply if reply != text else None

    def end(self, here: SessionService, event: TurnReply) -> None:
        # Hermes calls this for a blocked turn too, which has nothing to record.
        this = self._turns.pop(event.turn_id, None)
        memory = self._open_memory()
        if this is None or this.routing or this.ooc or memory is None:
            return
        # Hermes hands over the reply as `rewrite` left it.
        reply = event.assistant_response.removesuffix(this.warned)
        if event.platform == ROOM:
            # Only the last text is published, and a pass is no reply.
            said = None if _PASSED.fullmatch(reply) else reply
        else:
            said = _said(event.conversation_history, reply)
        ended = memory.call("end_turn", reply=said, chat=this.chat)
        consolidate = ended is not None and ended["consolidates"]
        # The model called go_to_sleep without a `zz`: the night ends here,
        # at once, so the next message starts a new conversation. In a dream
        # this wakes the companion.
        if this.sleep and not consolidate:
            try:
                consolidate = memory.call("close", wake_dream=False)
            except Refused:
                logger.exception("clanka: ending the night failed")
        if ended is None and not consolidate:
            return
        name = "clanka-sleep" if consolidate else "clanka-reflect"
        _off_thread(self._after_turn, here, ended, consolidate, name=name)

    def _after_turn(self, here: SessionService, ended: dict | None, consolidate: bool) -> None:
        with self._work_lock:
            try:
                memory = self.memory()
            except Exception:
                logger.exception("clanka: memory did not open; what is due waits")
                return
            # When the night ended, sleep sees the whole conversation, this
            # exchange included, and writes the night from it: a separate
            # reflection on the goodbye would only retell it. A dream's turns
            # are never reflected on.
            if ended is not None and ended["companion"] is not None and not consolidate:
                self._reflect(memory, (ended["user"], ended["companion"]))
            if consolidate:
                self._check_config(memory)
                # Every night and dream that ended and waits, this one last.
                try:
                    for line in memory.call("consolidate", self._model):
                        logger.info("clanka: %s", line)
                        self._post(here, line)
                except Exception:
                    logger.exception("clanka: sleep failed")
                    self._post(here, "Sleep failed; it is tried again after the next night.")

    def _reflect(self, memory: Memory, turns: tuple[int, int]) -> None:
        try:
            read = memory.call("reflect", self._model, user=turns[0], companion=turns[1])
        except Exception:
            logger.exception("clanka: reflection on %s failed", turns)
            return
        if read["caught_up"]:
            logger.info("clanka: caught up on %d earlier exchange(s) before %s", read["caught_up"], turns)
        # What the model got wrong, so the protocol can be fixed where it fails.
        if refused := read["refused"]:
            logger.warning(
                "clanka: reflected on %s: %d ok, %d refused: %s", turns, read["ok"], len(refused), " | ".join(refused)
            )
        else:
            logger.info("clanka: reflected on %s: %d ok", turns, read["ok"])
        if read["left_out"]:
            logger.warning("clanka: facts left out: %s", " | ".join(read["left_out"]))

    def _check_config(self, memory: Memory) -> None:
        # The open companion keeps the settings it opened with, so an edit
        # that broke config.toml shows nowhere until Hermes restarts and
        # memory no longer opens.
        try:
            memory.call("check_config")
            self._warning = None
        except Refused as e:
            logger.warning("clanka: %s", e)
            self._warning = CONFIG_WARNING

    def _post(self, here: SessionService, line: str) -> None:
        # Into the chat this turn or reset is for, through its adapter: Hermes
        # keeps it out of the transcript, so the reply model never reads it.
        # The line holds counts and fixed words only, never anything said or
        # remembered: it shows in group chats, and a platform keeps it.
        # With no chat to post to, the line stays in the log, and so does one
        # for a group chat, where the other members are.
        if here.surface == ROOM:
            return
        try:
            posted = here.post(NOTICE + line)
            if not posted.ok:
                logger.info("clanka: report not posted: %s", posted.error)
        except Exception:
            logger.exception("clanka: posting the report failed")

    # The ends of a conversation.

    def reset(self, here: SessionService, event: SessionReset) -> None:
        # Every /new says new_session: the gateway's, the CLI's, a viewer's,
        # and the session-reset policy plugin's, which goes through the
        # gateway's. The TUI gateway, which the TUI and the Desktop app talk
        # to, also fires this hook with no reason each time it builds an agent
        # for a chat: opening, resuming or rebuilding one, or a client
        # reconnecting. Nobody ended anything then, and ending the
        # conversation would drop an open dream, so it stays awake.
        if event.reason != "new_session":
            logger.info("clanka: session reset (%s): not a /new; awake", event.reason or "no reason")
            return
        self._over(here, event.reason)

    def deleted(self, here: SessionService, event: SessionsDeleted) -> None:
        # The iOS and Desktop apps never say /new to a plugin (their /new is a
        # reset with no reason, like opening a chat), so archiving or deleting
        # the chat the companion is talking in is how they end a conversation.
        # Archive ends it as /sleep does: the night is slept on and a dream
        # wakes and keeps what it keeps. Delete ends it as /new does: a dream
        # is dropped. Neither forgets a waking conversation, whose exchanges
        # were reflected on as they came. Only the companion's own chat
        # counts: archiving last week's chat must not end tonight's. A
        # compacted chat comes with its whole lineage in deleted_ids.
        if event.reason not in ("archive", "delete"):
            return
        chats = {event.session_id, *(event.deleted_ids or ())}
        # The chat out of character going away counts as `/ooc resume`.
        ooc = self.ooc_chat()
        if ooc is not None and ooc in chats:
            _off_thread(self._resume, ooc, f"chat {event.reason}", name="clanka-ooc")
            return
        if self._live().get("chat") not in chats:
            logger.info("clanka: chat %s %s: not the conversation's chat; awake", event.session_id, event.reason)
            return
        self._set_live(None)
        self._over(here, f"chat {event.reason}", drop_dream=event.reason == "delete", chats=chats)

    def closed(self, here: SessionService, event: SessionClosing) -> None:
        # One gateway serves every chat of the profile and the companion has
        # one conversation, so only the end of the chat it is in counts.
        chat, reason = event.session_id, event.reason
        ooc = self.ooc_chat()
        if chat is None or chat not in (ooc, self._live().get("chat")):
            logger.info("clanka: chat %s closed (%s): not the conversation's chat", chat, reason or "no reason")
            return
        # A scripted run (hermes/bench.sh) talks through one one-shot per
        # message, so leaving must not end its conversation, nor its stretch
        # out of character; /new still does.
        stays = self._services.settings.get("sleep_on_leave", True) in (False, "false")
        if reason == "new_session" or (reason == "shutdown" and event.platform == "cli" and not stays):
            # A /new, or a CLI of its own quitting. The reset that follows a
            # /new finds nothing said and does nothing.
            self._set_live(None)
            if chat == ooc:
                _off_thread(self._resume, chat, f"chat closed: {reason}", name="clanka-ooc")
            else:
                self._over(here, f"chat closed: {reason}", left=reason == "shutdown")
        elif reason == "closed" and not stays:
            # Someone left it, or its connection dropped: the SDK doesn't say
            # which, and sleep can't be taken back. The next message settles it.
            logger.info("clanka: chat %s was left; the next message says whether it goes on", chat)
            self._set_live(chat, left=True)
        else:
            # The gateway stopping or restarting, or an idle session it
            # reclaimed: Hermes made it, and the chat is resumable.
            logger.info("clanka: chat %s closed (%s): not its end; awake", chat, reason or "no reason")

    def _over(
        self, here: SessionService, why: str, drop_dream: bool = True, chats: set | None = None, left: bool = False
    ) -> None:
        # Off the hook thread: Hermes gives a hook callback 30s, and sleep is
        # a model call plus a pass over memory. The work lock keeps it after
        # the reflection on the last exchange.
        logger.info("clanka: %s: ending the conversation", why)
        _off_thread(self._sleep, here, drop_dream, chats, left, name="clanka-sleep")

    def _sleep(self, here: SessionService, drop_dream: bool, chats: set | None, left: bool) -> None:
        try:
            closed = self._end_conversation(self.memory(), drop_dream, chats, left)
        except Exception:
            logger.exception("clanka: ending the conversation failed")
            return
        if closed:
            self._after_turn(here, None, True)

    def _end_conversation(self, memory: Memory, drop_dream: bool, chats: set | None, left: bool = False) -> bool:
        """Whether a night or a dream ended that is now to be slept on. A dream
        the conversation ended before the companion woke from is dropped:
        nothing of it is kept, unless the end asks it to wake. A night with
        nothing said since the companion last slept is no night; the host's
        boundary costs nothing."""
        # Out of character nothing ends but the stretch, when its own chat
        # is the one that went (a /new reaches here with no chat). A
        # conversation resumed from it goes on in the next chat, so the
        # /new on the way there leaves it open.
        ooc = memory.call("ooc_chat")
        if ooc is not None:
            if chats and ooc in chats:
                self._resume(ooc, "its chat ended")
            else:
                logger.info("clanka: a chat is out of character; nothing ends")
            return False
        if memory.call("resumed"):
            logger.info("clanka: the conversation was resumed from out of character; awake")
            return False
        # Someone only left a chat, and the evening is a group chat's too.
        if left and memory.call("in_group_chat"):
            logger.info("clanka: the user is in a group chat in this conversation; awake")
            return False
        if drop_dream and memory.call("drop_dream"):
            logger.info("clanka: the conversation ended mid-dream: the dream is dropped")
            return False
        # A dream that isn't dropped wakes, even one another process of
        # this profile started (the archive reached this one).
        return memory.call("close", wake_dream=not drop_dream)

    # The tools.

    def ask(self, method: str, **params: object) -> object | ToolError:
        """A tool's answer from memory, or why there is none, for the model."""
        try:
            return self.memory().call(method, **params)
        except Exception as e:
            logger.warning("clanka: %s: %s", method, e)
            return ToolError(str(e) or type(e).__name__)

    def ask_in_turn(self, ctx: ToolCall, method: str, **params: object) -> object | ToolError:
        """`ask`, for what memory keeps with the turn the tool was called in."""
        this = self._calling(ctx)
        return self.ask(method, chat=this.chat if this else ctx.session_id, **params)

    def go_to_sleep(self, ctx: ToolCall) -> None:
        if (this := self._calling(ctx)) is not None:
            this.sleep = True

    # The commands. Hermes shows what one returns as its answer: no turn is
    # admitted and the model never reads it.

    def command(self, method: str, **params: object) -> str:
        try:
            memory = self.memory(COMMAND_TIMEOUT)
        except Exception as e:
            return _not_open(e)
        try:
            return memory.call(method, **params)
        except Refused as e:
            logger.warning("clanka: /%s: %s", method, e)
            return NOTICE + str(e)

    def ooc(self, here: SessionService, chat: str, args: str) -> str:
        # Everything that changes memory or the soul is here, typed by the
        # user; the model only proposes.
        if not chat:
            return NOTICE + "Hermes didn't say which chat this is, so /ooc can't work here."
        try:
            memory = self.memory(COMMAND_TIMEOUT)
            inside = memory.call("ooc_chat") == chat
        except Exception as e:
            return _not_open(e)
        # Stopping waits for the reflection on the last exchange, so the
        # model out of character sees what it wrote. The lock is held while
        # memory freezes, so none starts in between.
        entering = not args and not inside
        waited = self._work_lock.acquire(timeout=OOC_WAIT) if entering else False
        try:
            said = memory.call("ooc", chat=chat, args=args)
        except Refused as e:
            logger.warning("clanka: /ooc %s: %s", args, e)
            return NOTICE + f"ooc: {e}"
        finally:
            if waited:
                self._work_lock.release()
        text = said["text"]
        if entering and not waited:
            text += (
                "\n\nMemory was still working on the last exchange or night: the freeze cut it "
                "off, and it runs again after you leave."
            )
        if inside and self.ooc_chat() is None and self._live().get("chat") == chat:
            # Left: this chat never goes back to the roleplay, so ending it
            # ends nothing.
            self._set_live(None)
        if said["persona"] is not None:
            text += self._refresh_soul_md(*said["persona"])
        if said["then"] == "sleep":
            self._over(here, "ooc sleep", drop_dream=False)
        elif said["then"] == "update":
            _off_thread(self._update_persona, here, name="clanka-update")
        return text

    def ooc_chat(self) -> str | None:
        """The chat out of character, if memory is open in this process and one
        is. Never opens memory: a process that never had a turn or a command
        has no stretch of its own to end."""
        memory = self._open_memory()
        if memory is None:
            return None
        try:
            return memory.call("ooc_chat")
        except Refused:
            logger.exception("clanka: whether a chat is out of character is not readable")
            return None

    def _resume(self, chat: str, why: str) -> None:
        # The chat out of character ended without `/ooc resume`: it counts as
        # one. The conversation goes on in the next chat.
        try:
            self.memory().call("ooc", chat=chat, args="resume")
        except Exception:
            logger.exception("clanka: leaving out of character (%s) failed", why)
            return
        logger.info("clanka: out of character ended (%s): resumed", why)
        if self._live().get("chat") == chat:
            self._set_live(None)

    def _refresh_soul_md(self, old: str, new: str) -> str:
        """Puts the new persona in the profile's SOUL.md, which Hermes reads at
        the start of each chat, while that file still holds the old one: one
        edited by hand is left alone."""
        try:
            path: Path = self._services.profile_home / "SOUL.md"
            if path.read_text().strip() != old.strip():
                return (
                    "\nHermes's SOUL.md holds something else than the old persona, so it is left "
                    "as it is; `clanka hermes profile` refreshes it."
                )
            tmp = path.with_suffix(f".{os.getpid()}.tmp")
            tmp.write_text(new.strip() + "\n")
            os.replace(tmp, path)
            return "\nHermes's SOUL.md has the new persona, from the next chat on."
        except Exception:
            logger.exception("clanka: SOUL.md was not refreshed")
            return "\nHermes's SOUL.md was not refreshed; `clanka hermes profile` does it."

    def _update_persona(self, here: SessionService) -> None:
        # After the reflection that may be running, like sleep.
        with self._work_lock:
            try:
                refused = self.memory().call("update_persona", self._model)
            except Exception:
                logger.exception("clanka: re-reading memory under the new persona failed")
                self._post(here, "Re-reading memory under the new persona failed; Hermes's log has why.")
                return
            logger.info("clanka: memory re-read under the new persona, %d re-reads refused", refused)
            self._post(here, "Memory re-read under the new persona.")


plugin = Plugin()
# No provider or model: the task follows the chat's, as memory always has.
plugin.auxiliary_task(
    MEMORY_TASK,
    display_name="clanka memory",
    description="Writes the companion's memory. It follows the chat model; set its "
    "reasoning effort with `clanka hermes profile --effort`.",
    defaults={"timeout": MEMORY_TIMEOUT},
)

# One gateway may serve several profiles from this module, each a companion.
_companions: dict[Path, Companion] = {}


def _of(ctx: HookContext | ToolCall | CommandContext) -> Companion:
    return _companions[ctx.services.profile_home]


@plugin.setup
def setup(ctx: SetupContext) -> Callable[[], None]:
    home = ctx.services.profile_home
    companion = _companions[home] = Companion(ctx.services)

    def cleanup() -> None:
        if _companions.get(home) is companion:
            del _companions[home]
        _off_thread(companion.shut, name="clanka-shut")

    return cleanup


@plugin.on(turn.before_start)
def before_start(ctx: HookContext, event: TurnInput) -> BlockTurn | AddContext | None:
    companion = _of(ctx)
    return (companion.begin_in_room if event.platform == ROOM else companion.begin)(ctx.session, event)


@plugin.on(model.output)
def output(ctx: HookContext, event: ModelOutput) -> str | None:
    return _of(ctx).rewrite(event)


@plugin.on(model.request.failed)
def request_failed(ctx: HookContext, event: ApiFailed) -> None:
    # Hermes may try again, so one reply can fail several times. The reason is
    # one of Hermes's own words, such as `timeout` or `rate_limit`, and the time
    # runs from the first try.
    _of(ctx).note("reply", event.reason or "unknown", event.api_duration)


@plugin.on(turn.reply_ready)
def reply_ready(ctx: HookContext, event: TurnReply) -> None:
    _of(ctx).end(ctx.session, event)


@plugin.on(session.reset)
def reset(ctx: HookContext, event: SessionReset) -> None:
    _of(ctx).reset(ctx.session, event)


@plugin.on(session.close)
def close(ctx: HookContext, event: SessionClosing) -> None:
    _of(ctx).closed(ctx.session, event)


@plugin.on(session.deleted)
def deleted(ctx: HookContext, event: SessionsDeleted) -> None:
    _of(ctx).deleted(ctx.session, event)


@plugin.middleware(llm_request)
def without_project_context(ctx: MiddlewareContext, event: ModelRequest) -> ReplaceRequest | None:
    """Drop Hermes's project context block from the system prompt, on every
    surface: a companion reads only its SOUL.md and clanka's lore, never the
    working directory's AGENTS.md, CLAUDE.md or .cursorrules."""
    request = dict(event.request)
    changed = False
    for key in ("messages", "input"):
        if key not in request:
            continue
        value = request[key]
        if isinstance(value, list):
            updated = _without_project_context_messages(value)
        elif isinstance(value, str):
            updated = _without_project_context(value)
        else:
            updated = value
        if updated != value:
            request[key] = updated
            changed = True
    for key in ("system", "instructions"):
        if key in request and isinstance(request[key], (str, list, dict)):
            updated = _without_project_context_content(request[key])
            if updated != request[key]:
                request[key] = updated
                changed = True
    return ReplaceRequest(request=request) if changed else None


@plugin.on(tool.before_call)
def before_call(ctx: HookContext, event: ToolProposed) -> ToolBlock | None:
    # Out of character the model only reads clanka's evidence and files
    # proposals; only the user changes anything, with their own commands.
    # The roleplay's own tools do nothing then either. Blocked for every
    # chat: the others' turns are blocked anyway.
    ooc = _of(ctx).ooc_chat() is not None
    if event.tool_name in SKILL_TOOLS:
        if event.tool_name == "skill_view" and ooc:
            args = event.args if isinstance(event.args, Mapping) else {}
            wanted = str(args.get("name") or "").strip()
            if wanted == SOUL_SKILL or wanted.startswith(SOUL_SKILL + "/"):
                return None
            return ToolBlock(f"Out of character only the {SOUL_SKILL} skill can be read.")
        if ooc:
            return ToolBlock(f"Out of character only the {SOUL_SKILL} skill can be read.")
        return ToolBlock(f"Skills can only be read out of character (/ooc), and only the {SOUL_SKILL} skill.")
    if event.tool_name in OOC_TOOLS or not ooc:
        return None
    return ToolBlock(
        f"Out of character only {', '.join(sorted(OOC_TOOLS))} work. Files, the shell and git "
        "are the user's: ask them."
    )


def _tool(description: str) -> Callable:
    """Declares a tool with its words for the model, which are what a docstring
    would otherwise be."""

    def declare(fn: Callable) -> Callable:
        fn.__doc__ = description
        return plugin.tool(toolset="clanka")(fn)

    return declare


@_tool(
    "Optional. Search your long-term memory when you deliberately try to remember something. "
    "What is relevant to this turn is already in your context."
)
def recall_memory(
    ctx: ToolCall, query: Annotated[str, Field(description="What you are trying to remember, in a few words.")]
) -> object:
    found = _of(ctx).ask_in_turn(ctx, "recall", query=query)
    if isinstance(found, ToolError):
        return found
    return {"memories": found, "note": "" if found else "Nothing comes to mind."}


@_tool(
    "Call this before you reply whenever the user says goodnight in any spelling or language "
    "(goodnight, good night, gn, night night, nighty night, sleep well), says they are going to "
    "bed or done for the night, or asks you to sleep. You fall asleep after this reply and the "
    "conversation becomes a memory."
)
def go_to_sleep(ctx: ToolCall) -> object:
    _of(ctx).go_to_sleep(ctx)
    # Nothing a model could narrate back as its goodnight ("Sleeping now."):
    # the result names no action, only whose words the reply is.
    return {"ok": True, "note": "Your reply is the last of this conversation, in your own words."}


# The next three are the memory engine's own tools, in its words, so every
# front end tells the model the same: what `clanka host` answers to `tools`,
# which hermes/tests/test_plugin.py compares these with. All are always there,
# since a chat's tools are fixed when it starts; each refuses out of its time.


@_tool(
    "Wake up: only when what happens turns against something burned into you or a core value, or "
    "you realize something you cannot bear; never because it is strange or impossible, and never "
    "over anything you imagine yourself. Call it before your reply, quoting the words of what "
    "happened that wake you. Its answer says whether you wake; if you do, your reply is the "
    "moment you wake."
)
def wake_up(
    ctx: ToolCall,
    because: Annotated[
        str,
        Field(
            description="The words of what happened that wake you, copied exactly from what you were told: three or more."
        ),
    ],
) -> object:
    # Only what the dream told the companion wakes it, never what it made up;
    # when it wakes, end_turn says so and the reply is the moment.
    woke = _of(ctx).ask_in_turn(ctx, "wake_up", because=because)
    return woke if isinstance(woke, ToolError) else {"ok": woke["wakes"], "note": woke["note"]}


@_tool(
    "Open an entry of the world's lore you know of, by its ID, title or alias, and read it. It "
    "stays open for the rest of the conversation."
)
def read_lore(ctx: ToolCall, entry: str) -> object:
    return _of(ctx).ask_in_turn(ctx, "read_lore", entry=entry)


@_tool(
    "Only for out-of-character mode, which the user starts by typing /ooc. Never call it "
    "otherwise: it refuses, and does nothing."
)
def clanka_ooc(
    ctx: ToolCall,
    action: Literal["conversation", "memory", "recall", "soul", "lore", "dreams", "proposals", "propose"],
    memory: Annotated[int | None, Field(description="memory: its number")] = None,
    query: Annotated[str | None, Field(description="recall: what to search for")] = None,
    entry: Annotated[str | None, Field(description="lore: an entry's ID")] = None,
    dream: Annotated[int | None, Field(description="dreams: one dream's number")] = None,
    change: Annotated[dict[str, object] | None, Field(description="propose: the change")] = None,
    reason: Annotated[str | None, Field(description="propose: why, in a line")] = None,
) -> object:
    given = {"memory": memory, "query": query, "entry": entry, "dream": dream, "change": change, "reason": reason}
    arguments = {"action": action, **{key: value for key, value in given.items() if value is not None}}
    return _of(ctx).ask("ooc_tool", arguments=json.dumps(arguments))


@plugin.command(
    "sleep",
    "Say goodnight: the companion answers, then falls asleep (in a dream, it wakes)",
    args_hint="[your goodnight]",
)
def sleep_command(ctx: CommandContext, raw_args: str) -> str | None:
    # A slash command never reaches the model, so the goodnight goes in as
    # the user's next message, marked: the turn then runs like a typed `zz`.
    if _of(ctx).ooc_chat() is not None:
        return (
            NOTICE + "out of character, nobody is there to say goodnight to. `/ooc sleep` "
            "goes back and the companion sleeps on the conversation."
        )
    if ctx.session.inject(f"zz {raw_args.strip()}".strip()):
        return None
    return (
        "Couldn't say goodnight for you here. Send zz, with your goodnight after it if "
        "you like, and the companion falls asleep after its reply."
    )


@plugin.command("triage", "What the companion is at and did lately. No chat text")
def triage_command(ctx: CommandContext, raw_args: str) -> str:
    return _of(ctx).command("triage")


@plugin.command(
    "lore",
    "The world's lore: list entries, read one, or strike a companion's line",
    args_hint="[<id> | strike <id> <line>]",
)
def lore_command(ctx: CommandContext, raw_args: str) -> str:
    return _of(ctx).command("lore", args=raw_args)


@plugin.command(
    "ooc",
    "Out of character: stop the roleplay and talk with the model about it; /ooc help lists the rest",
    args_hint="[help | proposals | apply <n> | rewind [<n>] | resume | sleep | discard]",
)
def ooc_command(ctx: CommandContext, raw_args: str) -> str:
    return _of(ctx).ooc(ctx.session, ctx.session_id, raw_args.strip())
