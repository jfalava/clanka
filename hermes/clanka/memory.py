"""A companion's memory: a ``clanka host`` child, spoken to in JSON-RPC 2.0.

``cli/host.blood`` is the other end and ``docs/src/content/docs/cli/host.mdx``
describes the messages. Nothing here knows Hermes.
"""

from __future__ import annotations

import itertools
import json
import logging
import os
import shutil
import subprocess
import threading
from collections.abc import Callable
from pathlib import Path
from queue import SimpleQueue

logger = logging.getLogger(__name__)

# The same number as in cli/host.blood; raise both with any change to a method.
PROTOCOL = 2

Model = Callable[[dict], str]


class Refused(Exception):
    """What clanka refused, or why it can't be asked. ``kind`` is one of the
    kinds host.mdx lists, or ``missing``, ``version`` or ``stopped``."""

    def __init__(self, message: str, kind: str = "other") -> None:
        super().__init__(message)
        self.kind = kind


def _clanka() -> str:
    """The ``clanka`` to run. A gateway that a service starts has a short PATH,
    so where the installer puts it is looked at too."""
    bin_dir = os.environ.get("CLANKA_BIN_DIR") or Path.home() / ".local" / "bin"
    found = shutil.which("clanka", path=str(bin_dir)) or shutil.which("clanka")
    if found is None:
        raise Refused(f"no clanka in {bin_dir} or on the PATH", "missing")
    return found


def _timed_out(error: BaseException | None) -> bool:
    """Whether a model call ran out of time. Each provider's client has an
    exception of its own for it, which Hermes passes on or wraps."""
    while error is not None:
        if isinstance(error, TimeoutError) or "Timeout" in type(error).__name__:
            return True
        error = error.__cause__
    return False


class Memory:
    """One companion, once it is ``open``. Any thread may call it: the chat's calls are answered
    while a slow one (``reflect``, ``consolidate``, ``update_persona``) waits
    for its model. One slow call at a time."""

    def __init__(self) -> None:
        # A session of its own: Ctrl-C in a chat stops the reply, not this.
        self._process = subprocess.Popen(
            [_clanka(), "host"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",
            start_new_session=True,
        )
        self._ids = itertools.count(1)
        self._lock = threading.Lock()
        self._waiting: dict[int, SimpleQueue] = {}
        self._remembering: SimpleQueue | None = None
        self.alive = True
        for target in (self._hear, self._log):
            threading.Thread(target=target, name="clanka-host", daemon=True).start()

    def open(self, soul: str, memory_tokens: int | None, session_tokens: int | None) -> None:
        """Loads the embedding model first, so it can take long."""
        try:
            opened = self.call("open", soul=soul, memory_tokens=memory_tokens, session_tokens=session_tokens)
            if opened["protocol"] != PROTOCOL:
                raise Refused(f"clanka speaks protocol {opened['protocol']}, this plugin {PROTOCOL}", "version")
        except BaseException:
            self.close()
            raise

    def call(self, method: str, model: Model | None = None, **params: object) -> object:
        """What ``method`` answers. ``model`` is what a slow one asks for words;
        it runs on this thread, in the caller's context."""
        answers: SimpleQueue = SimpleQueue()
        with self._lock:
            if not self.alive:
                raise Refused("clanka host has stopped", "stopped")
            number = next(self._ids)
            self._waiting[number] = answers
            if model is not None:
                self._remembering = answers
            self._send({"id": number, "method": method, "params": params})
        while (said := answers.get()) is not None:
            if "method" not in said:
                break
            answer = self._answer(model, said)
            with self._lock:
                self._send(answer)
        if said is None:
            raise Refused(f"clanka host stopped during {method}", "stopped")
        if "error" in said:
            error = said["error"]
            raise Refused(error["message"], (error.get("data") or {}).get("kind", "other"))
        return said["result"]

    def note(self, soul: str, event: str, error: str, seconds: float) -> None:
        """Has clanka's diagnostics log say what only Hermes saw. ``event`` is
        ``open`` or ``reply``, and ``error`` one fixed word, never an error's
        text. Works while memory is still opening, and waits for nothing."""
        params = {"soul": soul, "event": event, "error": error, "ms": round(seconds * 1000)}
        with self._lock:
            self._send({"method": "note", "params": params})

    def close(self) -> None:
        """Lets it finish what it was asked and end."""
        with self._lock:
            try:
                self._process.stdin.close()
            except OSError:
                pass

    @staticmethod
    def _answer(model: Model, asked: dict) -> dict:
        try:
            return {"id": asked["id"], "result": model(asked["params"])}
        except Exception as e:
            logger.warning("clanka: the memory model failed: %s", e)
            data = {"kind": "timeout" if _timed_out(e) else "other"}
            return {"id": asked["id"], "error": {"code": -32000, "message": f"{type(e).__name__}: {e}", "data": data}}

    def _send(self, message: dict) -> None:
        # One that has ended is noticed by `_hear`, which lets every caller go.
        try:
            self._process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
            self._process.stdin.flush()
        except (OSError, ValueError):
            logger.debug("clanka: clanka host takes no more", exc_info=True)

    def _hear(self) -> None:
        with self._process.stdout as lines:
            for line in lines:
                said = json.loads(line)
                with self._lock:
                    to = self._remembering if "method" in said else self._waiting.pop(said["id"], None)
                if to is not None:
                    to.put(said)
        with self._lock:
            self.alive = False
            waiting, self._waiting = self._waiting, {}
        for to in waiting.values():
            to.put(None)
        self.close()
        logger.info("clanka: clanka host ended (%s)", self._process.wait())

    def _log(self) -> None:
        with self._process.stderr as lines:
            for line in lines:
                logger.warning("clanka: host: %s", line.rstrip())
