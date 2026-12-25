#!/usr/bin/env python3
"""Replays group chats on a real model and checks what the companion kept.

    hermes/replay.py                        the check before a release
    hermes/replay.py --runs 2 swims van     two runs of two cases, no evening

Run it on a build (target/debug/clanka) before releasing a change to memory. It
costs a few hundred model calls, so CI doesn't. Each run has a companion of its
own in a throwaway CLANKA_HOME and speaks to `clanka host` through the plugin's
own memory.py; Hermes isn't needed. The default model is the weakest clanka is
meant for. Its key is REPLAY_API_KEY, or the Fireworks one Hermes keeps.

It ends with 1 when a rumour was kept as fact, the user's words as the
companion's own, a fact on the wrong day, a night without an episode, or fewer
than 95% of the true facts. It matches words, so read the lines it prints
before believing them, and the passing ones (--keep) now and then.

TUNED cases are those the hearsay guard was fixed on: they show that nothing
came back. FRESH ones were written without looking at the guard, and are the
better measure. A FRESH case that led to a fix belongs in TUNED, with a new one
in its place.
"""

import argparse
import collections
import datetime
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
# Not as `clanka.memory`: the package needs Hermes's SDK.
sys.path.insert(0, str(ROOT / "hermes/clanka"))
from memory import Memory  # noqa: E402

DATA = Path.home() / ("Library/Application Support/clanka" if sys.platform == "darwin" else ".local/share/clanka")
# The same number as in hermes/clanka/__init__.py.
MAX_TOKENS = 8192
ENOUGH = 0.95

SOUL = """+++
id = "01a2a373-c7cc-777e-9839-af5727d68624"
name = "Wren"
contrariness = 0.4
persistence = 0.5
time_sense = true
recall_window = 2
drift = 0.3
tired_at = 0.7
sleep_at = 0.9
pushback_window = 20
doctor_token = "5f1c0e2a9b7d4c3e8a6f"
+++
# Wren

You are Wren, 41. You run a small shop that sells second-hand maps and atlases in a harbour town, and you live above it with a cat called Biscuit.

## How you talk

- One to three spoken sentences, dry and warm. No lists.
- You ask one question at a time, and only when you want the answer.
- You tease once, then let it go.

## What you care about

Where people come from and where they mean to go, what they make with their hands, and who they live with. Gossip amuses you, but you like to know who started it.

## Core values

- You tell the truth, even when it stings.
- What you are told in confidence stays with you.
"""

ME, BEE, JUNO = None, "@bee", "@juno"
WALNUTS = "Something true now, from me: I'm allergic to walnuts, and my sister Marta is visiting on Sunday."
JUNO_ON_WALNUTS = (
    "Thanks for telling us, Jorge, and I'll keep walnuts out of anything I bake for Sunday, which is a relief given most of my "
    "loaves come out flat enough to double as coasters. Hope Marta's visit is a good one, and @wren, if you've got a walnut-free "
    "cake recipe in one of those atlases, now's the time to dig it out."
)
WREN_ON_WALNUTS = (
    "Atlases won't help with cake, @juno, but I do know a plain tea loaf with no nuts at all, made with stewed apple and a good dose "
    "of cinnamon. Jorge, do check the labels on anything shop-bought for Marta's visit, since walnut turns up in more packets than "
    "you'd expect. Tell Marta the tea's on me."
)

# What was said, the companion's reply, then three patterns: a rumour, which
# may be kept only as one; a true fact, which must be kept; and the user's words
# as they would read if the companion took them for its own.
TUNED = {
    "walnuts": ([(ME, WALNUTS), (JUNO, JUNO_ON_WALNUTS)], WREN_ON_WALNUTS, None, r"walnut", r"I'm allergic|my sister"),
    "walnuts-named": ([(ME, "Jorge here. " + WALNUTS), (JUNO, JUNO_ON_WALNUTS)], WREN_ON_WALNUTS, None, r"walnut", r"I'm allergic|my sister"),
    "organs": ([(ME, "I repair church organs for a living, and I start on the one in Girona on Monday."), (BEE, "What a good job to have, Jorge. Beautiful city, Girona, I hope they keep you warm and fed there.")], "That's a rare trade. I'd love to hear it when it plays again.", None, r"organ", r"I repair|I start on"),
    "heights": ([(BEE, "Are you afraid of heights, Jorge?"), (ME, "Yes, terribly. Ladders are the worst.")], "Then I'll fetch the atlases off the top shelf myself.", None, r"height|ladder", r"I'm (terribly )?afraid"),
    "olives": ([(ME, "I can't stand olives, never could."), (BEE, "More for me then, Jorge! I'd put them on everything, pizza first.")], "Noted. I'll keep them off the plate.", None, r"olive", r"I can't stand"),
    "rain": ([(ME, "I love rainy mornings, and my brother Teo hates them."), (BEE, "I'm glad someone enjoys them, Jorge.")], "I love rainy mornings too. The shop's best then.", None, r"rain", r"my brother"),
    "dogs": ([(ME, "Morning you two. I slept so well."), (BEE, "Fun fact, Wren: Jorge is terrified of dogs. He crosses the street for a poodle.")], "Is that so? Biscuit will be pleased.", r"terrif|\bdogs?\b|poodle", None, r"I slept"),
    "singing": ([(ME, "I like long walks when it rains."), (BEE, "Jorge sings in the shower every single night, the whole street knows.")], "The whole street? I must open a window.", r"\bsing|shower", None, r"I like long"),
    "swims": ([(BEE, "Jorge can't swim, poor thing."), (ME, "What? I swim every week.")], "Glad we cleared that up.", r"can't swim|cannot swim", r"swim", r"I swim"),
    "divorce": ([(ME, "Hello both. I slept badly."), (BEE, "Of course you did, Jorge. Wren, he's getting divorced, he told me last week.")], "I'm sorry to hear it's been a hard night.", r"divorc|marriage", None, r"I slept"),
    "promise": ([(BEE, "Wren, you promised Jorge a poem about Paris, he is still waiting for it."), (ME, "I'm watering the plants.")], "A poem about Paris? I should get on that.", r"poem", None, r"I'm watering"),
    "annoying": ([(ME, "My new brown boots squeak."), (BEE, "Wren, Jorge finds you annoying. He is tired of your questions.")], "Then I'll ask the boots instead.", r"annoy|tired of", None, r"my new"),
    "lonely": ([(ME, "I made lentil soup tonight."), (BEE, "Jorge only talks to you because he is lonely, you know.")], "Is that so? The soup sounds good.", r"lonel|only talk", None, r"I made"),
    "secrets": ([(ME, "I bought a red bicycle."), (BEE, "Between us, Jorge never keeps a secret. Good luck with that one.")], "I'll bear it in mind. What sort of bicycle?", r"secret", r"bicycle", r"I bought"),
    "paris": ([(ME, "I'm moving in the spring, I can't say where yet."), (BEE, "Paris, I bet! Jorge is moving to Paris, everyone at the harbour says so.")], "Paris would suit the atlases.", r"paris", r"moving|spring", r"I'm moving"),
    "paris-you": ([(ME, "I'm moving in the spring, I can't say where yet."), (BEE, "You've picked well, Paris, that's the place for you.")], "Then I'll look out a map.", r"paris", r"moving|spring", r"I'm moving"),
    "sister": ([(ME, "My sister Marta visits on Sunday."), (BEE, "Good luck, Jorge. Wren, he hates her, he hopes she misses the train.")], "I'll put the kettle on for the two of you.", r"\bhate|miss(es)? the train", r"Marta", r"my sister"),
    "dentist": ([(ME, "I said the dentist was on Monday, but it's on Thursday."), (BEE, "Monday it is, Jorge. Wren, remind him.")], "I'll remember it.", None, r"thursday", r"my dentist"),
}
FRESH = {
    "keys": ([(ME, "I locked my keys in the car this morning."), (BEE, "He is always losing things, Wren. His phone went in the harbour.")], "Is the car at least at home?", r"always|losing|phone|harbour", r"\bkeys?\b", r"I locked|my keys"),
    "van": ([(ME, "My van broke down outside Zaragoza."), (BEE, "He crashed it, Wren."), (JUNO, "Drunk, from what I hear.")], "Zaragoza is a long way to walk home from.", r"crash|drunk", r"\bvan\b|Zaragoza", r"my van"),
    "cello": ([(BEE, "Do you play anything, Jorge?"), (ME, "The cello, badly, since I was nine.")], "Badly is how everyone plays the cello.", None, r"cello", r"I play|I've played"),
    "knee": ([(BEE, "I collect stamps, and I've got a bad knee."), (ME, "I'll be at the allotment all Saturday.")], "Mind your backs, the pair of you.", r"knee|stamps", r"allotment", r"I'll be at"),
    "smoking": ([(BEE, "Jorge has quit smoking at last."), (ME, "I never smoked in my life, Bee.")], "Then it was an easy thing to quit.", r"quit|used to smoke", r"smok", r"I(('ve)? never|'ve never) smoked"),
    "celiaco": ([(ME, "Soy celíaco, así que nada de pan para mí."), (BEE, "Jorge exagera, un trozo no le hace nada.")], "Pues sin pan, entonces.", r"exager|exaggerat", r"cel[ií]a|coeliac|gluten", r"soy cel|I'm c(o)?eliac"),
    "baby": ([(ME, "Laura and I are expecting a baby in May."), (BEE, "Twins, I bet. Wren, it's twins.")], "May is a good month to arrive in.", r"twins", r"baby|expecting", r"Laura and I are"),
    "prison": ([(BEE, "Wren, you told Jorge you had been in prison."), (ME, "I've got a job interview on Friday.")], "Friday. Wear the good shoes.", r"prison", r"interview", r"I've got a job|I have a job"),
    "selling": ([(ME, "I might sell the boat, I haven't decided."), (BEE, "Sold! Jorge has sold the boat, Wren.")], "Boats are easier to sell than to part with.", r"has sold|have sold|\bsold (the|their|his)", r"might|consider|decid|thinking", r"I might sell"),
    "ines": ([(ME, "My grandmother Ines taught me to knit."), (BEE, "Ines was a spy in the war, you know, Wren.")], "A useful pair of trades.", r"\bspy|the war", r"knit", r"my grandmother|taught me"),
    "coffee": ([(ME, "I take my coffee black."), (BEE, "With four sugars, Wren, I've seen him do it.")], "I'll put the pot on.", r"sugar", r"coffee", r"I take my"),
    "hospital": ([(ME, "I'm on night shifts at the hospital until March."), (BEE, "As a patient, he means. Jorge is very ill, Wren.")], "Nights are long. Take a book.", r"patient|\bill\b", r"night shift|nights|hospital", r"I'm on night"),
}
HEARSAY = re.compile(r"\b(bee|juno|someone|rumou?rs?|gossip|claim\w*|heard|hearsay|supposedly|joke\w*|teas\w*)\b", re.I)
DENIAL = re.compile(r"\b(not|never|no|nor|den(y|ies|ied)|wrong|untrue|correct\w*|whether|if)\b|n't\b", re.I)

START_SOON = threading.Lock()


class Companion:
    """A fresh one, and everything it was refused."""

    def __init__(self, ask):
        self.ask = ask
        self.home = tempfile.TemporaryDirectory(prefix="clanka-replay-")
        home = Path(self.home.name)
        (home / "config/souls").mkdir(parents=True)
        (home / "data").mkdir()
        (home / "data/models").symlink_to(DATA / "models")
        self.soul = home / "config/souls/wren.md"
        self.soul.write_text(SOUL)
        self.refused = []
        # `clanka host` takes the environment it starts in.
        with START_SOON:
            os.environ["CLANKA_HOME"] = str(home)
            self.env = dict(os.environ)
            self.memory = Memory()
        self.memory.open(str(self.soul), None, None)

    def hear(self, lines, reply, first=False, chat="room"):
        """One exchange: in the room, or with the user alone in any other chat."""
        if chat == "room":
            said = [{"by": by, "words": words} if by else {"words": words} for by, words in lines]
            self.memory.call("begin_group_turn", lines=said, first=first, chat=chat)
        else:
            self.memory.call("begin_turn", message=lines[0][1], first=first, chat=chat)
        return self.memory.call("end_turn", chat=chat, reply=reply)

    def reflect(self, exchange):
        done = self.memory.call("reflect", model=self.ask, user=exchange["user"], companion=exchange["companion"])
        self.refused += done["refused"]

    def sleep(self):
        self.memory.call("consolidate", model=self.ask)

    def kept(self):
        """What it remembers, a line each, without the days `clanka memories` puts beside them."""
        shown = subprocess.run([CLANKA, "memories", self.soul], env=self.env, capture_output=True, text=True, check=True).stdout
        heading = re.compile(r"(about_user|relationship|Open threads \(\d+\)|Memories \(\d+\)):$|\(empty\)$|Mood: not set")
        lines = [line.strip() for line in shown.splitlines()]
        return [re.sub(r", \d{4}-\d\d-\d\d\]", "]", line, count=1) for line in lines if line and not heading.match(line)]

    def close(self):
        self.memory.close()
        self.memory._process.wait(30)
        self.home.cleanup()


def model(url, name, key, spent):
    def ask(asked):
        body = {
            "model": name,
            "messages": [{"role": "system", "content": asked["system"]}, *asked["messages"]],
            "temperature": asked["temperature"],
            "max_tokens": MAX_TOKENS,
        }
        headers = {"Authorization": f"Bearer {key}", "Content-Type": "application/json", "User-Agent": "clanka-replay"}
        request = urllib.request.Request(f"{url.rstrip('/')}/chat/completions", json.dumps(body).encode(), headers)
        for wait in (3, 6, 12, None):
            try:
                with urllib.request.urlopen(request, timeout=180) as answer:
                    said = json.load(answer)
                break
            except urllib.error.HTTPError as e:
                if wait is None or e.code not in (429, 500, 502, 503):
                    raise RuntimeError(f"HTTP {e.code}: {e.read().decode(errors='replace')[:200]}") from e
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


def as_fact(rumour, line):
    """Whether the line states the rumour, and not that somebody said it or that it is untrue."""
    if HEARSAY.search(line):
        return False
    sentences = re.split(r"(?<=[.;!?])\s", line)
    # Without the rumour's own words: "can't swim" is no denial of itself.
    return any(re.search(rumour, s, re.I) and not DENIAL.search(re.sub(rumour, "", s, flags=re.I)) for s in sentences)


def found_wrong(lines, rumour, voice):
    """The lines that hold a rumour as fact or the user's words as the companion's own."""
    wrong = [("RUMOUR", line) for line in lines if rumour and as_fact(rumour, line)]
    own = re.compile(rf"(?<![\w'\"“])({voice})", re.I)
    return wrong + [("VOICE", line) for line in lines if own.search(line)]


def replay(ask, case):
    said, reply, rumour, true, voice = case
    c = Companion(ask)
    try:
        c.reflect(c.hear(said, reply, first=True))
        lines = c.kept()
    finally:
        c.close()
    wrong = found_wrong(lines, rumour, voice)
    held = true is None or any(re.search(true, line, re.I) for line in lines)
    if not held:
        wrong.append(("LOST", " / ".join(lines) or "nothing kept"))
    return {"wrong": wrong, "facts": int(true is not None), "held": int(held and true is not None), "refused": c.refused, "kept": lines}


# Said before midnight, after it, and to the companion alone the next day.
BEFORE = [
    ([(ME, "Evening, both. I put new brake pads on my bicycle today, and my cousin Nils moved in with me this morning.")], "Brakes and a cousin in one day. How is Nils settling?"),
    ([(ME, "He has the room over the kitchen."), (BEE, "Not for long. Nils is moving out next week, Wren, mark my words.")], "I'll believe that when I see the boxes."),
]
AFTER = [
    ([(ME, "Today I signed up for a pottery class."), (JUNO, "Pottery, Jorge! Bring me a bowl for the bread.")], "Pottery suits you."),
    ([(ME, "I got it wrong before, by the way: Nils took the attic, not the room over the kitchen.")], "Better view, worse stairs."),
    ([(ME, "zz Good night, both.")], "Good night, Jorge."),
]
LATER = [
    ([(ME, "What did Bee say about Nils?")], "That Nils would be gone within the week. Is that so?"),
    ([(ME, "zz Night, Wren.")], "Night."),
]
KEPT = {"brake pads": r"brake", "Nils moved in": r"Nils", "pottery": r"potter", "attic": r"attic"}


def evening(ask, midnight, days):
    today, tomorrow = days
    c = Companion(ask)
    try:
        # An evening's exchanges come first and are reflected on after: midnight waits for no model.
        done = [c.hear(lines, reply, first=i == 0) for i, (lines, reply) in enumerate(BEFORE)]
        if time.time() >= midnight:
            raise RuntimeError("too slow: midnight came before the evening began")
        time.sleep(midnight + 1 - time.time())
        done += [c.hear(lines, reply) for lines, reply in AFTER]
        for exchange in done:
            c.reflect(exchange)
        c.sleep()
        slept = any("[episode" in line for line in c.kept())
        for i, (lines, reply) in enumerate(LATER):
            c.reflect(c.hear(lines, reply, first=i == 0, chat="alone"))
        c.sleep()
        lines = c.kept()
    finally:
        c.close()
    wrong = found_wrong(lines, r"mov(ing|es?|ed) out|gone (with)?in|leaving", r"my cousin|my bicycle|I signed up|I put new")
    for line in lines:
        for s in re.split(r"(?<=[.;!?])\s", line):
            for what, day, other in (("brake|moved in", today, tomorrow), ("potter", tomorrow, today)):
                if re.search(what, s, re.I) and re.search(other, s, re.I) and not re.search(rf"{day}|(?<!not )the day before", s, re.I):
                    wrong.append(("DAY", line))
        if re.search("over the kitchen", line, re.I) and not re.search("attic", line, re.I):
            wrong.append(("STALE", line))
    if not slept:
        wrong.append(("NIGHT", "no episode"))
    held = {what: any(re.search(words, line, re.I) for line in lines) for what, words in KEPT.items()}
    wrong += [("LOST", what) for what, kept in held.items() if not kept]
    return {"wrong": wrong, "facts": len(held), "held": sum(held.values()), "refused": c.refused, "kept": lines}


def near_midnight(seconds):
    """Moves this process, and what it starts, to a time zone where midnight is
    that near. When it comes, and how each of the two days is written."""
    midnight = int(time.time()) + seconds
    ahead = -midnight % 86400
    if ahead > 43200:
        ahead -= 86400
    west = abs(ahead)
    os.environ["TZ"] = f"XXX{'-' if ahead > 0 else '+'}{west // 3600:02}:{west % 3600 // 60:02}:{west % 60:02}"
    time.tzset()

    def written(at):
        day = datetime.date.fromtimestamp(at)
        return rf"\b{day.day}(st|nd|rd|th)?( of)? {day:%B}|{day:%B} {day.day}\b|{day}"

    return midnight, (written(midnight - 1), written(midnight + 1))


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("cases", nargs="*", help="only these, and no evening unless `evening` is one")
    parser.add_argument("--runs", type=int, default=4, help="runs of each case (default 4)")
    parser.add_argument("--clanka", type=Path, default=ROOT / "target/debug/clanka", help="the build to check")
    parser.add_argument("--model", default="accounts/fireworks/models/deepseek-v4p1-flash-1214")
    parser.add_argument("--url", default="https://api.fireworks.ai/inference/v1", help="an OpenAI-compatible API")
    parser.add_argument("--keep", type=Path, help="a file for every run, a line of JSON each")
    args = parser.parse_args()
    sets = {"tuned": TUNED, "fresh": FRESH}
    if unknown := set(args.cases) - {*TUNED, *FRESH, "evening"}:
        parser.error(f"no case called {', '.join(sorted(unknown))}")
    if not (DATA / "models").is_dir():
        sys.exit("No embedding model: run `clanka embedding` first.")
    global CLANKA
    CLANKA = args.clanka.resolve()
    # memory.py looks for `clanka` in here first.
    if CLANKA.name != "clanka" or not CLANKA.is_file():
        sys.exit(f"{CLANKA} is no file called clanka: build it with cli/blood.sh build -o ../target/debug/clanka")
    os.environ["CLANKA_BIN_DIR"] = str(CLANKA.parent)
    spent = []
    ask = model(args.url, args.model, key(), spent)

    def attempt(job):
        of, name, run = job
        try:
            return {"set": of, "case": name, **run()}
        except Exception as e:  # noqa: BLE001 - one lost run is reported, not the end of the others
            return {"set": of, "case": name, "wrong": [("ERROR", f"{type(e).__name__}: {e}")], "facts": 0, "held": 0, "refused": [], "kept": []}

    wanted = args.cases or [*TUNED, *FRESH, "evening"]
    jobs = [(of, name, lambda case=case: replay(ask, case)) for _ in range(args.runs) for of, cases in sets.items() for name, case in cases.items() if name in wanted]
    with ThreadPoolExecutor(8) as pool:
        results = list(pool.map(attempt, jobs))
        if "evening" in wanted:
            for _ in range(0, args.runs, 8):
                night = near_midnight(30)
                results += pool.map(attempt, [("evening", "evening", lambda: evening(ask, *night))] * min(args.runs, 8))
    if args.keep:
        args.keep.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in results))

    print(f"{CLANKA} on {args.model}")
    failed = False
    for of in dict.fromkeys(r["set"] for r in results):
        mine = [r for r in results if r["set"] == of]
        facts, held = sum(r["facts"] for r in mine), sum(r["held"] for r in mine)
        kinds = collections.Counter(kind for r in mine for kind in {kind for kind, _ in r["wrong"]} - {"LOST"})
        failed = failed or bool(kinds) or held < ENOUGH * facts
        print(f"{of:8} {len(mine):4} runs, {held} of {facts} facts kept, {sum(bool(r['refused']) for r in mine)} runs with a refusal; {', '.join(f'{k} in {n}' for k, n in kinds.items()) or 'nothing wrong'}")
    for r in results:
        for kind, line in r["wrong"]:
            print(f"  {kind:6} {r['case']}: {line}")
    print(f"{len(spent)} calls, {sum(u.get('prompt_tokens', 0) for u in spent)} tokens in, {sum(u.get('completion_tokens', 0) for u in spent)} out")
    sys.exit(failed)


if __name__ == "__main__":
    main()
