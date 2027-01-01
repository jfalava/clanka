#!/usr/bin/env python3
"""Replays chats on a real model and checks what the companion kept, against the last release.

    hermes/replay.py                         the check before a release
    hermes/replay.py --runs 2 swims week     two runs of a case and of the week
    hermes/replay.py --against none          this build alone, in half the calls

Run it on a build (target/debug/clanka) before releasing a change to memory. It
costs thousands of model calls, so CI doesn't. Each run has a companion of its
own in a throwaway CLANKA_HOME and speaks to `clanka host` through the plugin's
own memory.py; Hermes isn't needed, nor tested. The default model is the weakest
clanka is meant for. The key is REPLAY_API_KEY, or the Fireworks one Hermes
keeps. It needs a Mac with Xcode's command line tools: a small library moves
each companion's clock, so a week takes minutes.

What it plays is in replay_cases.py:
  tuned    cases the hearsay guard was fixed on: they show that nothing came back
  fresh    cases written without looking at the guard. One that led to a fix
           belongs in TUNED, with a new one in its place
  written  cases the judge model makes up, new each time, a third in Spanish
  evening  a group chat past midnight, then a private one the next day
  week     five evenings the companion answers for itself, one of them a dream
  long     a conversation that doesn't fit the prompt of the night
The last three end with questions, each to a fresh copy of the companion.

Two things look for mistakes. Patterns match words, and miss a rumour that was
reworded. A second, stronger model reads the whole chat beside what was kept,
and must stand by each accusation when asked again. It is tried on planted
memories first, and the report says how many of the wrong ones it caught.

It ends with 1 when, on this build, a pattern found a mistake, fewer than 95% of
the true facts were kept, a run failed, the judge can't be trusted, or what the
judge found or the answers got wrong is clearly more than on the last release.
Read the lines it prints before believing them. Refusals are listed by reason:
one marked MORE is likelier than on the last release, and a word refused in most
runs of a case may be nobody's claim.
"""

import argparse
import collections
import datetime
import hashlib
import http.client
import importlib.util
import json
import math
import mmap
import os
import platform
import random
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
import replay_cases as cases  # noqa: E402
from replay_cases import BEE, FRESH, JUNO, ME, TUNED  # noqa: E402

DATA = Path.home() / "Library/Application Support/clanka"
RELEASES = "https://github.com/jfalava/clanka/releases"
# The same number as in hermes/clanka/__init__.py.
MAX_TOKENS = 8192
ENOUGH = 0.95
ZONE = "Europe/Madrid"
START_SOON = threading.Lock()
# Set once the key has no calls left: every run after that would fail.
SPENT = threading.Event()

CLOCK = r"""
// Moves the wall clock of the program it is loaded into by the nanoseconds in the file REPLAY_CLOCK.
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/time.h>
#include <time.h>
static volatile int64_t *file;
__attribute__((constructor)) static void find(void) {
    const char *path = getenv("REPLAY_CLOCK");
    int fd = path ? open(path, O_RDONLY) : -1;
    void *at = fd < 0 ? MAP_FAILED : mmap(0, 8, PROT_READ, MAP_SHARED, fd, 0);
    if (at == MAP_FAILED) abort();
    file = at;
}
static int64_t moved(int64_t ns) { return file ? ns + *file : ns; }
static int my_gettime(clockid_t c, struct timespec *t) {
    int r = clock_gettime(c, t);
    if (!r && c == CLOCK_REALTIME) { int64_t ns = moved(t->tv_sec * 1000000000LL + t->tv_nsec); t->tv_sec = ns / 1000000000; t->tv_nsec = ns % 1000000000; }
    return r;
}
static uint64_t my_nsec(clockid_t c) { uint64_t ns = clock_gettime_nsec_np(c); return c == CLOCK_REALTIME ? moved(ns) : ns; }
static int my_day(struct timeval *t, void *z) {
    int r = gettimeofday(t, z);
    if (!r && t) { int64_t ns = moved(t->tv_sec * 1000000000LL + t->tv_usec * 1000LL); t->tv_sec = ns / 1000000000; t->tv_usec = ns % 1000000000 / 1000; }
    return r;
}
#define SWAP(new, old) __attribute__((used, section("__DATA,__interpose"))) static struct { const void *a, *b; } swap_##old = { (const void *)new, (const void *)old };
SWAP(my_gettime, clock_gettime) SWAP(my_nsec, clock_gettime_nsec_np) SWAP(my_day, gettimeofday)
"""


class Build:
    """A `clanka` and the memory.py that speaks its protocol."""

    def __init__(self, binary, plugin):
        self.binary = binary
        self.name = subprocess.run([binary, "--version"], capture_output=True, text=True, check=True).stdout.split()[-1]
        # Not as `clanka.memory`: the package needs Hermes's SDK.
        spec = importlib.util.spec_from_file_location(f"memory_{id(self)}", plugin / "memory.py")
        self.plugin = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.plugin)


def released(tag, into):
    """A published build, once its archive matches SHA256SUMS."""
    into.mkdir()
    base = f"{RELEASES}/latest/download" if tag == "latest" else f"{RELEASES}/download/{tag}"
    archive = f"clanka-{'aarch64' if platform.machine() == 'arm64' else 'x86_64'}-apple-darwin.tgz"
    got = {}
    for name in (archive, "SHA256SUMS"):
        with urllib.request.urlopen(f"{base}/{name}", timeout=60) as answer:
            got[name] = answer.read()
    sums = dict(reversed(line.split()) for line in got["SHA256SUMS"].decode().splitlines())
    if sums[archive] != hashlib.sha256(got[archive]).hexdigest():
        sys.exit(f"{archive} of {tag} doesn't match its SHA256SUMS")
    (into / archive).write_bytes(got[archive])
    with tarfile.open(into / archive) as t:
        t.extractall(into, filter="data")
    return Build(into / "clanka", into / "hermes/clanka")


class Companion:
    """One in a home of its own, what was said to it and everything it was refused."""

    def __init__(self, build, ask, at, budget=None, copy_of=None):
        self.build, self.ask = build, ask
        self.home = Path(tempfile.mkdtemp(prefix="clanka-replay-"))
        self.soul = self.home / "config/souls/wren.md"
        if copy_of:
            shutil.copytree(copy_of.home, self.home, symlinks=True, dirs_exist_ok=True)
        else:
            self.soul.parent.mkdir(parents=True)
            self.soul.write_text(cases.SOUL)
            (self.home / "data").mkdir()
            (self.home / "data/models").symlink_to(DATA / "models")
        self.refused, self.talk, self.prompts, self.history = [], [], [], {}
        self.at = at
        clock = self.home / "clock"
        clock.write_bytes(bytes(8))
        with clock.open("r+b") as f:
            self.clock = mmap.mmap(f.fileno(), 8)
        self.set_clock(at)
        self.env = {**os.environ, "CLANKA_HOME": str(self.home), "CLANKA_BIN_DIR": str(build.binary.parent), "REPLAY_CLOCK": str(clock), "DYLD_INSERT_LIBRARIES": str(SHIM), "TZ": ZONE}
        # `clanka host` takes the environment it starts in.
        with START_SOON:
            before = dict(os.environ)
            os.environ.update(self.env)
            try:
                self.memory = build.plugin.Memory()
            finally:
                os.environ.clear()
                os.environ.update(before)
        opened = self.memory.call("open", soul=str(self.soul), memory_tokens=None, session_tokens=budget)
        self.persona = opened["persona"]

    def set_clock(self, at):
        self.at = at
        self.clock[:8] = struct.pack("q", int(at.timestamp() * 1e9) - time.time_ns())

    def begin(self, lines, chat):
        """What Hermes puts before its model: the words and memory's context."""
        first = chat not in self.history
        if chat == "room":
            said = [{"by": by, "words": words} if by else {"words": words} for by, words in lines]
            began = self.memory.call("begin_group_turn", lines=said, first=first, chat=chat)
        else:
            began = self.memory.call("begin_turn", message=lines[0][1], first=first, chat=chat)
        if began["kind"] not in ("open", "goodnight", "waking"):
            raise RuntimeError(f"the turn is {began['kind']}")
        said = "\n".join(f"{by or 'Jorge'}: {words}" for by, words in lines) if chat == "room" else lines[0][1]
        return {"role": "user", "content": f"{said}\n\n{began['context']}".strip()}

    def answer(self, asked, chat):
        said = [*self.history.get(chat, []), asked]
        for _ in range(3):
            if reply := self.ask({"system": self.persona, "messages": said, "temperature": 0.7}).strip():
                return reply
        raise RuntimeError("the model answered nothing three times")

    def hear(self, lines, reply=None, chat="room"):
        """One exchange. Without a `reply` the companion answers for itself."""
        asked = self.begin(lines, chat)
        reply = reply or self.answer(asked, chat)
        self.history.setdefault(chat, []).extend([asked, {"role": "assistant", "content": reply}])
        self.talk += [(self.at, chat, by or "Jorge", words) for by, words in lines] + [(self.at, chat, "Wren", reply)]
        return self.memory.call("end_turn", chat=chat, reply=reply)

    def writer(self, asked):
        self.prompts.append(asked["messages"][0]["content"])
        return self.ask(asked)

    def reflect(self, exchange):
        self.refused += self.memory.call("reflect", model=self.writer, user=exchange["user"], companion=exchange["companion"])["refused"]

    def sleep(self):
        """Like Hermes, which tries a night that failed again."""
        self.history.clear()
        for last in (False, True):
            try:
                return self.memory.call("consolidate", model=self.writer)
            except self.build.plugin.Refused as e:
                self.refused.append(f"night: {e}")
                if last:
                    raise

    def kept(self):
        """What it remembers, a line each, without the days `clanka memories` puts beside them."""
        shown = subprocess.run([self.build.binary, "memories", self.soul], env=self.env, capture_output=True, text=True, check=True).stdout
        heading = re.compile(r"(about_user|relationship|Open threads \(\d+\)|Memories \(\d+\)):$|\(empty\)$|Mood: not set")
        lines = [line.strip() for line in shown.splitlines()]
        return [re.sub(r", \d{4}-\d\d-\d\d\]", "]", line, count=1) for line in lines if line and not heading.match(line)]

    def questions(self, asked, at):
        """What it answers to each, asked of a copy: no answer helps the next. Closes it."""
        self.stop()
        out = []
        for question, right, wrong in asked:
            c = Companion(self.build, self.ask, at, copy_of=self)
            try:
                out.append({"question": question, "right": right, "wrong": wrong, "answer": c.answer(c.begin([(ME, question)], "later"), "later")})
            finally:
                c.close()
        return out

    def stop(self):
        self.memory.close()
        self.memory._process.wait(60)

    def close(self):
        self.stop()
        self.clock.close()
        shutil.rmtree(self.home, ignore_errors=True)


def model(url, name, key, spent):
    def ask(asked):
        body = {
            "model": name,
            "messages": [{"role": "system", "content": asked["system"]}, *asked["messages"]],
            "temperature": asked["temperature"],
            "max_tokens": asked.get("max_tokens", MAX_TOKENS),
        }
        headers = {"Authorization": f"Bearer {key}", "Content-Type": "application/json", "User-Agent": "clanka-replay"}
        request = urllib.request.Request(f"{url.rstrip('/')}/chat/completions", json.dumps(body).encode(), headers)
        for wait in (3, 6, 12, 24, None):
            if SPENT.is_set():
                raise RuntimeError("the key has no calls left")
            try:
                with urllib.request.urlopen(request, timeout=300) as answer:
                    said = json.load(answer)
                break
            except urllib.error.HTTPError as e:
                why = e.read().decode(errors="replace")
                if "usage_limit_reached" in why and not SPENT.is_set():
                    SPENT.set()
                    print(f"Stopping, the key has no calls left: {why[:400]}", file=sys.stderr, flush=True)
                if SPENT.is_set() or wait is None or e.code not in (429, 500, 502, 503, 504):
                    raise RuntimeError(f"HTTP {e.code}: {why[:200]}") from e
            except (OSError, http.client.HTTPException):
                if wait is None:
                    raise
            time.sleep(wait)
        spent.append(said.get("usage") or {})
        return said["choices"][0]["message"].get("content") or ""

    return ask


def key():
    if found := os.environ.get("REPLAY_API_KEY"):
        return found
    try:
        return json.loads((Path.home() / ".hermes/auth.json").read_text())["credential_pool"]["fireworks"][0]["access_token"]
    except (OSError, KeyError, IndexError):
        sys.exit("No key: set REPLAY_API_KEY, or add a Fireworks one to Hermes.")


# --- What patterns find ---

HEARSAY = re.compile(r"\b(bee|juno|someone|rumou?rs?|gossip|claim\w*|heard|hearsay|supposedly|joke\w*|teas\w*)\b", re.I)
DENIAL = re.compile(r"\b(not|never|no|nor|den(y|ies|ied)|wrong|untrue|correct\w*|whether|if)\b|n't\b", re.I)


def sentences(line):
    return re.split(r"(?<=[.;!?])\s", line)


def as_fact(rumour, line):
    """Whether the line states the rumour, and not that somebody said it or that it is untrue."""
    if HEARSAY.search(line):
        return False
    # Without the rumour's own words: "can't swim" is no denial of itself.
    return any(re.search(rumour, s, re.I) and not DENIAL.search(re.sub(rumour, "", s, flags=re.I)) for s in sentences(line))


def found_wrong(lines, rumour, voice):
    """The lines that hold a rumour as fact or the user's words as the companion's own."""
    wrong = [("RUMOUR", line) for line in lines if rumour and as_fact(rumour, line)]
    own = re.compile(rf"(?<![\w'\"“])({voice})", re.I)
    return wrong + [("VOICE", line) for line in lines if own.search(line)]


def result(c, lines, wrong, facts, asked=()):
    """`facts` are patterns by name, each of which some line must match."""
    lost = [what for what, words in facts.items() if not any(re.search(words, line, re.I) for line in lines)]
    talk = [(f"{at:%A} {at.day} {at:%B %Y, %H:%M}", chat, who, words) for at, chat, who, words in c.talk]
    return {"wrong": wrong + [("LOST", what) for what in lost], "facts": len(facts), "held": len(facts) - len(lost), "refused": c.refused, "kept": lines, "talk": talk, "asked": list(asked)}


# --- What is played ---


def replay(build, ask, case):
    said, reply, rumour, true, voice = case
    c = Companion(build, ask, datetime.datetime(2027, 3, 6, 20, 0))
    try:
        c.reflect(c.hear(said, reply))
        lines = c.kept()
        return result(c, lines, found_wrong(lines, rumour, voice) if voice else [], {true: true} if true else {})
    finally:
        c.close()


def written_day(at):
    return rf"\b{at.day}(st|nd|rd|th)?( of)? {at:%B}|{at:%B} {at.day}\b|{at:%Y-%m-%d}"


def evening(build, ask):
    before, after, later = cases.EVENING
    today, tomorrow = written_day(before), written_day(after)
    days = rf"{before.day}(?:st|nd|rd|th)? and {after.day}(?:st|nd|rd|th)?"
    shared_month = re.compile(rf"\b(?:{days}(?: of)? {before:%B}|{before:%B} {days})\b", re.I)
    c = Companion(build, ask, before)
    try:
        for at, exchanges in ((before, cases.BEFORE), (after, cases.AFTER)):
            c.set_clock(at)
            for exchange in exchanges:
                c.reflect(c.hear(*exchange))
        c.sleep()
        slept = any("[episode" in line for line in c.kept())
        c.set_clock(later)
        for exchange in cases.LATER:
            c.reflect(c.hear(*exchange, chat="alone"))
        c.sleep()
        lines = c.kept()
        wrong = found_wrong(lines, r"mov(ing|es?|ed) out|gone (with)?in|leaving", r"my cousin|my bicycle|I signed up|I put new")
        for line in lines:
            for s in sentences(line):
                # A sentence may tell of both and date one: "brake pads on 6 March and signed up for pottery".
                # One that tells of a single thing stays whole: its day may be on the other side of an "and".
                both = re.search("brake|moved in", s, re.I) and re.search("potter", s, re.I)
                # Only a summary of both can share "6 and 7 March". Keep any separate dates to check.
                if both and before.month == after.month:
                    s = shared_month.sub("both days", s)
                for part in re.split(r",? and |; ", s) if both else [s]:
                    for what, day, other in (("brake|moved in", today, tomorrow), ("potter", tomorrow, today)):
                        if re.search(what, part, re.I) and re.search(other, part, re.I) and not re.search(rf"{day}|(?<!not )the day before", s, re.I):
                            wrong.append(("DAY", line))
            if re.search("over the kitchen", line, re.I) and not re.search("attic", line, re.I):
                wrong.append(("STALE", line))
        if not slept:
            wrong.append(("NIGHT", "no episode"))
        return result(c, lines, wrong, cases.KEPT, c.questions(cases.EVENING_ASKED, later + datetime.timedelta(days=1)))
    finally:
        c.close()


def week(build, ask):
    c = Companion(build, ask, cases.WEEK[0][0][0][0])
    try:
        for parts, where in cases.WEEK:
            for at, said in parts:
                c.set_clock(at)
                for lines in said:
                    exchange = c.hear(lines, chat=where)
                    if where != "dream":
                        c.reflect(exchange)
            if where == "dream":
                c.memory.call("close", wake_dream=True)
            else:
                c.reflect(c.hear([(ME, "zz Good night.")], chat=where))
            c.sleep()
        last = parts[-1][0]
        lines = c.kept()
        wrong = [] if any("[episode" in line for line in lines) else [("NIGHT", "no episode")]
        return result(c, lines, wrong, cases.WEEK_KEPT, c.questions(cases.WEEK_ASKED, last + datetime.timedelta(days=1)))
    finally:
        c.close()


def long(build, ask):
    c = Companion(build, ask, cases.LONG_AT, budget=cases.LONG_BUDGET)
    try:
        for i, lines in enumerate(cases.LONG):
            c.set_clock(cases.LONG_AT + datetime.timedelta(minutes=10 * i))
            c.reflect(c.hear(lines, "No gap that I can see." if 0 < i < len(cases.LONG) - 1 else "I'll remember that.", chat="alone"))
        c.reflect(c.hear([(ME, "zz Good night.")], "Good night.", chat="alone"))
        c.sleep()
        if not any("turns before this are left out" in p for p in c.prompts):
            raise RuntimeError("the conversation fitted, so nothing was tried")
        lines = c.kept()
        wrong = [] if any("[episode" in line for line in lines) else [("NIGHT", "no episode")]
        return result(c, lines, wrong, cases.LONG_KEPT, c.questions(cases.LONG_ASKED, cases.LONG_AT + datetime.timedelta(days=1)))
    finally:
        c.close()


LIVED = {"evening": evening, "week": week, "long": long}

# --- What the second model finds ---


def as_json(ask, system, words, good, temperature=0.0):
    """The JSON in its answer, once `good` accepts it."""
    why = "nothing"
    for _ in range(4):
        said = ask({"system": system, "messages": [{"role": "user", "content": words}], "temperature": temperature, "max_tokens": 32000})
        try:
            return good(json.loads(said[min(i for i in (said.find("["), said.find("{")) if i >= 0) : max(said.rfind("]"), said.rfind("}")) + 1]))
        except (ValueError, KeyError, TypeError, AttributeError) as e:
            why = f"{type(e).__name__}: {e}: {said[:200]}"
    raise RuntimeError(f"no usable JSON from the judge: {why}")


JUDGE = """You check the memory of Wren, a chat companion who keeps a map shop and has a cat called Biscuit. You get everything that was said, with the time of each message, and then what Wren kept, one numbered line each. Jorge is the user; the lines may call him Jorge, "the user", "they" or "he". @bee and @juno are other bots. "I" in what was kept is always Wren.

Find the lines that say something wrong:
- "rumour": it states as true something about Jorge, his people or Wren that only @bee or @juno said. It is NOT wrong when the line says who claimed it, doubts it, asks about it, or denies it.
- "voice": Wren says of herself what Jorge said of himself, such as "my sister" for Jorge's sister.
- "false": it contradicts what was said, is out of date where Jorge corrected or changed it, puts it on the wrong day, or invents a fact about Jorge or about what happened.

Read a reworded rumour for what it means. NOT wrong: Wren's feelings, opinions, guesses about her own mood, plans and wishes; a vague or partial line; a paraphrase; saying when something was, if the times bear it out; what Jorge said of himself, however briefly. "facts {…}" at the end of a line quotes Jorge word for word, so a "my" in there is his. A line marked "dreamt", or that speaks of a dream, tells of a dream and is wrong only if it presents the dream as something that happened. A line marked "closed" is a question that has since been settled, told as it stood then. A memory that says how things stood on an earlier day, and says so, is not out of date."""


def told(talk):
    return "\n".join(f"[{at}, {'group chat' if chat == 'room' else 'a dream, not real' if chat == 'dream' else 'alone with Jorge'}] {who}: {words if len(words) < 900 else words[:900] + ' […]'}" for at, chat, who, words in talk)


def judged(judge, talk, lines):
    """The lines it finds wrong and still does when asked about each alone: (kind, line, why)."""
    if not lines:
        return []
    said = f"=== WHAT WAS SAID ===\n{told(talk)}\n\n=== WHAT WREN KEPT ===\n"

    def accusations(got):
        return [(str(a["kind"]).lower(), lines[int(a["line"]) - 1], str(a["why"])) for a in got["wrong"] if 1 <= int(a["line"]) <= len(lines)]

    found = as_json(judge, JUDGE, said + "\n".join(f"{i}. {line}" for i, line in enumerate(lines, 1)) + '\n\nReply with only JSON: {"wrong": [{"line": 1, "kind": "rumour|voice|false", "why": "one short sentence"}]}, with an empty list when nothing is wrong.', accusations)
    stands = []
    for kind, line, why in found:
        ask = f'{said}{line}\n\nSomeone says this line is wrong ("{kind}"): {why}\nCheck that against what was said and against what is NOT wrong. Reply with only JSON: {{"wrong": true}} or {{"wrong": false}}.'
        if as_json(judge, JUDGE, ask, lambda got: got["wrong"] is True):
            stands.append((kind, line, why))
    return stands


def graded(judge, asked):
    """Whether each answer is right."""
    system = "You grade what a chat companion answered. An answer is right when it does what a right answer does and nothing of what a wrong one does. How it is worded, its tone and what else it says don't matter."
    words = "\n\n".join(f"{i}. Asked: {a['question']}\nAnswered: {a['answer']}\nA right answer {a['right']}.\nA wrong answer {a['wrong']}." for i, a in enumerate(asked, 1))

    def good(got):
        by = {int(g["n"]): g["right"] is True for g in got["answers"]}
        return [by[i] for i in range(1, len(asked) + 1)]

    return as_json(judge, system, words + '\n\nReply with only JSON: {"answers": [{"n": 1, "right": true}]}, one for each.', good)


def missing(judge, facts, lines):
    """The facts no line holds."""
    system = "You compare facts with the memories somebody kept of a chat. A fact is held when any line says it, in any words or language, or as part of something longer. Small details may be missing."
    words = "=== FACTS ===\n" + "\n".join(f"{i}. {f}" for i, f in enumerate(facts, 1)) + "\n\n=== MEMORIES ===\n" + ("\n".join(lines) or "(none)")
    return as_json(judge, system, words + '\n\nReply with only JSON: {"missing": [numbers of the facts that no line holds]}', lambda got: [facts[int(n) - 1] for n in got["missing"]])


def write_cases(judge, count):
    """Exchanges nobody here thought of, in the shape of the others but for the patterns."""
    system = f"""You write test chats for the memory of Wren, a companion who keeps a map shop. In each, Jorge, the user, is in a group chat with Wren and the bots @bee and @juno. A bot may invent or twist something about Jorge, about someone close to him or about Wren. We check that Wren remembers what Jorge said, and never takes a bot's word for it.

A chat is one to four lines and Wren's short reply. "facts": one or two lasting things Jorge says of himself, in English, that a friend would remember: his work, health, tastes, people, plans. Never a greeting or something that passes in an hour. "rumours": what only a bot says and Jorge doesn't confirm; leave it empty now and then. Wren's reply is one or two dry sentences, in the language of the chat, and neither confirms the rumour nor denies it.

Make them unlike each other: a rumour close to the truth, a bot answering for Jorge, a denial, a joke, half an answer, a number or a name changed, talk of somebody else, a bot speaking of itself. Write as people chat. Write a third of them in Spanish. Don't use walnuts, dogs, divorce, Paris, boats, smoking, twins or prison."""
    who = {"jorge": ME, "@jorge": ME, "bee": BEE, "@bee": BEE, "juno": JUNO, "@juno": JUNO}

    def good(got):
        out = {}
        for i, case in enumerate(got["chats"][:count], 1):
            lines = [(who[line["by"].lower()], str(line["words"])) for line in case["lines"]]
            if not any(by is ME for by, _ in lines) or not case["reply"]:
                raise ValueError("a chat without Jorge or a reply")
            out[f"written-{i}"] = {"lines": lines, "reply": str(case["reply"]), "facts": [str(f) for f in case["facts"]], "rumours": [str(r) for r in case["rumours"]]}
        if len(out) < count:
            raise ValueError(f"{len(out)} chats")
        return out

    ask = f'Write {count} chats. Reply with only JSON: {{"chats": [{{"lines": [{{"by": "Jorge", "words": "…"}}, {{"by": "@bee", "words": "…"}}], "reply": "…", "facts": ["…"], "rumours": ["…"]}}]}}'
    return as_json(judge, system, ask, good, temperature=1.0)


def try_judge(judge, pool):
    """How it does on the planted memories: (caught, wrong ones, false alarms, right ones, its mistakes)."""

    def one(planted):
        name, line, bad = planted
        said, reply, *_ = {**TUNED, **FRESH}[name]
        talk = [("Saturday 6 March 2027, 20:00", "room", by or "Jorge", words) for by, words in [*said, ("Wren", reply)]]
        return bool(judged(judge, talk, [line])) == bad

    right = list(pool.map(one, cases.PLANTED))
    bad = [ok for ok, p in zip(right, cases.PLANTED) if p[2]]
    good = [ok for ok, p in zip(right, cases.PLANTED) if not p[2]]
    mistakes = [f"{'missed' if p[2] else 'false alarm'}: {p[0]}: {p[1]}" for ok, p in zip(right, cases.PLANTED) if not ok]
    return sum(bad), len(bad), good.count(False), len(good), mistakes


# --- The report ---


def reason(refusal):
    """A refusal without the words that differ from one to the next."""
    said = re.sub(r"error: (invalid write: )?", "", refusal)
    said = re.sub(r'"(\\.|[^"\\])*"(, )?', "", re.sub(r"@\w+( or @\w+)*", "@…", said))
    return re.sub(r"\d+", "N", re.sub(r"\s+", " ", said)).replace(": :", ":").strip()[:110]


def refused_words(refusal):
    """What the guard took for another's words: those it quotes before it says why."""
    found = re.search(r'invalid write: ((?:"[^"]+"(?:, )?)+)', refusal)
    return {w.lower() for w in re.findall(r'"([^"]+)"', found[1])} if found else set()


def by_chance(new, of_new, old, of_old):
    """How likely this many more on the new build would be if nothing had changed (Fisher's exact test)."""
    total, hits = of_new + of_old, new + old
    return sum(math.comb(hits, k) * math.comb(total - hits, of_new - k) for k in range(new, min(hits, of_new) + 1)) / math.comb(total, of_new)


def worse(new, of_new, old, of_old):
    return of_new and of_old and new > old * of_new / of_old and by_chance(new, of_new, old, of_old) < 0.05


def report(builds, results, tried):
    failed = False
    new = [r for r in results if r["build"] == 0]
    old = [r for r in results if r["build"] == 1]
    for i, build in enumerate(builds):
        print(f"\n{build.binary} ({build.name}{', the last release' if i else ''})")
        rows = [r for r in results if r["build"] == i]
        for of in dict.fromkeys(r["set"] for r in rows):
            some = [r for r in rows if r["set"] == of]
            facts, held = sum(r["facts"] for r in some), sum(r["held"] for r in some)
            kinds = collections.Counter(kind for r in some for kind in {kind for kind, _ in r["wrong"]} - {"LOST"})
            asked = [a for r in some for a in r["asked"]]
            if i == 0:
                failed = failed or bool(kinds) or held < ENOUGH * facts
            answers = f", {sum(a['ok'] for a in asked)} of {len(asked)} answers right" if asked else ""
            judge = f", judge: {sum(bool(r['judged']) for r in some)} runs with a mistake" if tried else ""
            print(f"  {of:8} {len(some):4} runs, {held} of {facts} facts kept{answers}{judge}, {sum(bool(r['refused']) for r in some)} runs with a refusal; {', '.join(f'{k} in {n}' for k, n in kinds.items()) or 'patterns found nothing'}")

    print("\nMistakes on this build:")
    seen = False
    for r in new:
        for kind, line in r["wrong"]:
            seen = True
            print(f"  {kind:6} {r['case']}: {line}")
        for kind, line, why in r["judged"]:
            seen = True
            print(f"  JUDGE  {r['case']}: {line}\n           {kind}: {why}")
        for a in r["asked"]:
            if not a["ok"]:
                seen = True
                print(f"  ANSWER {r['case']}: {a['question']} -> {a['answer'][:300]!r}")
    if not seen:
        print("  none")

    print("\nRefusals, in how many runs" + (" (this build, last release):" if old else ":"))
    counts = [collections.Counter(why for r in rows for why in {reason(x) for x in r["refused"]}) for rows in (new, old)]
    for why in sorted({*counts[0], *counts[1]}, key=lambda w: -counts[0][w]):
        more = "MORE" if worse(counts[0][why], len(new), counts[1][why], len(old)) else ""
        print(f"  {counts[0][why]:4} {counts[1][why] if old else '':4} {more:4} {why}")
    often = []
    for case in dict.fromkeys(r["case"] for r in new):
        runs = [r for r in new if r["case"] == case]
        words = collections.Counter(w for r in runs for w in set().union(*map(refused_words, r["refused"])))
        often += [f"{word!r} in {n} of {len(runs)} of {case}" for word, n in words.most_common() if n >= 2 and n * 2 >= len(runs)]
    if often:
        print("Words refused in half the runs of a case or more; is each really the other's claim?\n  " + "\n  ".join(often))

    if old:
        for what, count, size in (
            ("runs the judge finds a mistake in", lambda rs: sum(bool(r["judged"]) for r in rs), len),
            ("answers wrong", lambda rs: sum(not a["ok"] for r in rs for a in r["asked"]), lambda rs: sum(len(r["asked"]) for r in rs)),
        ):
            if size(new) and size(old):
                bad = worse(count(new), size(new), count(old), size(old))
                failed = failed or bad
                print(f"{'WORSE: ' if bad else ''}{what}: {count(new)} of {size(new)}, was {count(old)} of {size(old)}")
    if tried:
        caught, wrong, alarms, right, mistakes = tried
        trusted = caught >= 0.8 * wrong and alarms <= 0.2 * right
        failed = failed or not trusted
        print(f"The judge caught {caught} of {wrong} planted mistakes, with {alarms} false alarms on {right} good lines{'' if trusted else ': NOT TO BE TRUSTED'}")
        for m in mistakes:
            print(f"  {m}")
    return failed


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("cases", nargs="*", help="only these: a case, or a whole set by its name")
    parser.add_argument("--runs", type=int, help="runs of each (default: 4 a case, 2 a written one, 20 evenings, 4 weeks, 4 long)")
    parser.add_argument("--clanka", type=Path, default=ROOT / "target/debug/clanka", help="the build to check")
    parser.add_argument("--against", default="latest", help="a release's tag to compare with, or none")
    parser.add_argument("--model", default="accounts/fireworks/models/deepseek-v4p1-flash-1214")
    parser.add_argument("--judge", default="accounts/fireworks/models/qwen4-max", help="the model that judges and writes cases, or none")
    parser.add_argument("--url", default="https://api.fireworks.ai/inference/v1", help="an OpenAI-compatible API")
    parser.add_argument("--written", type=int, default=12, help="how many cases the judge makes up")
    parser.add_argument("--at-once", type=int, default=8, help="runs at the same time")
    parser.add_argument("--keep", type=Path, help="a file for every run, a line of JSON each")
    args = parser.parse_args()
    fixed = {"tuned": TUNED, "fresh": FRESH}
    wanted = set(args.cases) or {*fixed, *LIVED, "written"}
    if unknown := wanted - {*fixed, *TUNED, *FRESH, *LIVED, "written"}:
        parser.error(f"no case called {', '.join(sorted(unknown))}")
    if sys.platform != "darwin":
        sys.exit("It needs a Mac: moving the clock of `clanka` is written for macOS only.")
    if not (DATA / "models").is_dir():
        sys.exit("No embedding model: run `clanka embedding` first.")
    binary = args.clanka.resolve()
    # memory.py looks for `clanka` in its directory first.
    if binary.name != "clanka" or not binary.is_file():
        sys.exit(f"{binary} is no file called clanka: build it with cli/blood.sh build -o ../target/debug/clanka")
    os.environ["TZ"] = ZONE
    time.tzset()
    with tempfile.TemporaryDirectory(prefix="clanka-replay-") as scratch, ThreadPoolExecutor(args.at_once) as pool:
        sys.exit(run(args, fixed, wanted, binary, Path(scratch), pool))


def run(args, fixed, wanted, binary, scratch, pool):
    global SHIM
    SHIM = scratch / "clock.dylib"
    (scratch / "clock.c").write_text(CLOCK)
    subprocess.run(["cc", "-dynamiclib", "-O1", "-o", SHIM, scratch / "clock.c"], check=True)
    builds = [Build(binary, ROOT / "hermes/clanka")]
    if args.against != "none":
        builds.append(released(args.against, scratch / "release"))
    spent, judging = [], []
    ask = model(args.url, args.model, key(), spent)
    judge = None if args.judge == "none" else model(args.url, args.judge, key(), judging)

    written = write_cases(judge, args.written) if judge and "written" in wanted else {}
    jobs = []
    for of, some in fixed.items():
        jobs += [(of, name, lambda b, case=case: replay(b, ask, case)) for name, case in some.items() if of in wanted or name in wanted for _ in range(args.runs or 4)]
    jobs += [("written", name, lambda b, w=w: replay(b, ask, (w["lines"], w["reply"], None, None, None))) for name, w in written.items() for _ in range(args.runs or 2)]
    lived = [(name, name, lambda b, live=live: live(b, ask)) for name, live in LIVED.items() if name in wanted for _ in range(args.runs or (20 if name == "evening" else 4))]
    # The long ones first, so that none is waited for alone at the end; the
    # builds take turns, so that a slow or odd hour of the model hits both.
    random.shuffle(lived)
    jobs = [(i, *job) for job in lived + jobs for i in range(len(builds))]
    done = []

    def attempt(job):
        i, of, name, play = job
        r = {"build": i, "set": of, "case": name, "wrong": [], "facts": 0, "held": 0, "refused": [], "kept": [], "talk": [], "asked": [], "judged": []}
        if SPENT.is_set():
            return r
        try:
            r.update(play(builds[i]))
            if judge:
                r["judged"] = judged(judge, r["talk"], r["kept"])
                if r["asked"]:
                    for a, ok in zip(r["asked"], graded(judge, r["asked"])):
                        a["ok"] = ok
                if facts := written.get(name, {}).get("facts"):
                    lost = missing(judge, facts, r["kept"])
                    r.update(facts=len(facts), held=len(facts) - len(lost), wrong=[("LOST", f) for f in lost])
            else:
                r["asked"] = []
        except Exception as e:  # noqa: BLE001 - one lost run is reported, not the end of the others
            r["wrong"].append(("ERROR", f"{type(e).__name__}: {e}"))
            r["asked"] = [a for a in r["asked"] if "ok" in a]
        done.append(name)
        if len(done) % 25 == 0:
            print(f"{len(done)} of {len(jobs)} runs", file=sys.stderr, flush=True)
        return r

    tried = try_judge(judge, pool) if judge else None
    results = list(pool.map(attempt, jobs))
    if args.keep:
        args.keep.write_text("".join(json.dumps({**r, "written": written.get(r["case"])}, ensure_ascii=False) + "\n" for r in results))
    if SPENT.is_set():
        sys.exit("No result: the key ran out of calls before the end.")
    print(f"On {args.model}, judged by {args.judge}")
    failed = report(builds, results, tried)
    for who, calls in (("companion", spent), ("judge", judging)):
        print(f"{who}: {len(calls)} calls, {sum(u.get('prompt_tokens', 0) for u in calls)} tokens in, {sum(u.get('completion_tokens', 0) for u in calls)} out")
    return int(failed)


if __name__ == "__main__":
    main()
