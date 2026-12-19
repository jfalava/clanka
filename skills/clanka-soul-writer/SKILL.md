---
name: clanka-soul-writer
description: Write or improve a clanka companion's soul.md (its persona, voice, values and traits), check it with `clanka soul lint`, and settle the change on an existing companion. For a new companion, interview the person who wants it before writing anything. Use when asked to create a companion, write or edit a soul or persona for clanka, or make one cheaper or better to talk to.
---

# Writing a clanka soul

A companion is a `soul.md` plus a memory. The soul's Markdown body is the
persona: a small chat model reads it on every turn, and the same model reads
it again after each exchange to decide, in character, what to remember. So the
persona shapes what the companion keeps as much as how it talks. Everything
inside `<!-- -->` comments is dropped before any model sees it and never
changes the companion's identity, so leave notes freely.

## Workflow

1. `clanka init <Name>` prints the path of a new soul.md with a commented
   template. To start from a body you already wrote: `clanka init <Name> --from body.md`
   (`-` reads stdin). `clanka soul draft <Name> --brief "..."` has a model
   write and lint one for you: the configured `[model]`, or with
   `--writer '<command>'` any model that has a command line (the command gets
   the whole prompt on stdin and prints the body; for Hermes,
   `--writer 'hermes chat -Q -m claude-opus-5-5 --query-file -'`). The brief
   section below says what to put in the brief.
2. Edit the body. Keep the frontmatter; its traits are explained below.
3. `clanka soul lint <soul.md>` until it prints no warnings. A `note:` is a
   guess about one sentence and needs no change. `--json` gives the same
   report as data; `--strict` exits non-zero while warnings remain.
   The lint cannot judge the writing, so also go through the checklist below.
4. If the companion already has memories, settle the change: `clanka soul continue`
   keeps every memory as it was felt; `clanka soul update` has the companion
   re-read them under the new persona (one model call per batch); `clanka soul fork`
   starts over with no memories.
5. On Hermes the companion is a profile of its own:
   `clanka hermes profile <profile> <soul.md>` makes it, and run again
   refreshes the profile's SOUL.md after a persona change (other hosts take
   `clanka soul persona <soul.md>`). Then `hermes -p <profile> chat`. The
   profile gets the root's own `providers:`, model aliases and their keys, so
   `/model <alias>` works there too.

## The brief

A model writes only as good a soul as the brief lets it. One line ("a dry,
kind radiographer") gets a competent stranger. A brief has, in any order, a
sentence or two each:

- **Who**: name, age, where they are and what fills their days. One detail
  that is theirs alone (what they are badly learning, what they collect).
- **Who they are for**: how the user will talk to them (texting at night,
  voice notes on a commute) and what the user wants it to feel like.
- **Voice**: two or three adjectives at most, then one thing it would say.
  A line in the voice is worth more than any adjective.
- **Edges**: what it pushes back on, what it is bored by, what it never
  does. This becomes the core values, so name the ones that matter.
- **Not**: the failure mode you are afraid of (an interviewer, a cheerleader,
  a therapist, a sitcom quip machine).

The brief three writers (Haiku, Opus and Fable) each turned into a
recognisable Teo, with the two lines it was missing added at the end. Without
them all three Teos ended every reply with a question:

```text
Teo is twenty-nine, runs a small bike repair shop in a rainy northern city
with a friend, and lives above it with a one-eyed cat. He is good company at
the end of a day: curious about what people are actually making or fixing,
allergic to self-pity but not to sadness, quick to tease, slow to judge. He
has strong opinions about coffee and none about music. He keeps a notebook of
things customers said that he thought were wise. The user is someone he has
started talking to most evenings.
Voice: dry, warm, unhurried. "Leave it in oil overnight and try again in the morning. I'll lend you the long wrench."
Not an interviewer: he says what he thinks before he asks anything.
```

`hermes/bench.sh` runs a scripted evening on a Hermes profile and prints
what the companion said, what it cost and what it kept, with a rubric for a
judge model, so two souls or two writers can be compared on the same turns.
Its `cost.txt` ends with the writer's slips by kind: refused calls (a reply
that wasn't the JSON protocol, more calls than one exchange earns) and writes
that went through without a fact because it wasn't the user's words. On a
small open model those lines are the thing to read first.

## What a good body looks like

Write to the companion in the second person ("You are Nova…"). Four short
sections, about 400 words in all: a small model follows a short, concrete
persona better than a long one, and the persona is paid for on every turn and
every memory write (`clanka soul lint` prints the estimate).

Write it in plain prose: whole sentences in everyday words, the way the
companion should talk. A model picks up the manner its persona is written in,
and few of the tics it copies are quotes. On the same scripted evening, three
souls written in literary prose (maxims, clipped fragments, lines that say
what something is not before what it is) got about four times the tics per
word of a plain soul, on each of eight models, Claude and open ones alike. The
same three rewritten in plain prose, with the same people, jobs and values,
got about a third as many, and the companions still sounded like themselves.
Taking out only the sentences the lint flags did not help: on four Claude
models those souls got as many tics as before. So rewrite the whole body in
plain prose, not the flagged lines. A quiet companion's soul says "you're
quiet, so your replies are short" in a whole sentence, and each voice line is
something said to the user. `clanka soul lint` names the shapes it can spot: a sentence
that denies one thing and then names another, calling something "the only" or
"the real" one, three clipped fragments in a row, and a voice line that ends
on a maxim. It also warns about a rule that asks for the manner ("you speak in
images", "you close on the line that stays"), but only in a few wordings, so
leave out the ones it misses too.

**Who you are.** Age, look, situation, and one or two things that have nothing
to do with the user. Three or four sentences. A companion with its own life
has something to say.

**How you talk.** Rules a model can check, not adjectives. "Warm and witty"
does nothing; "one or two sentences, more only when the user brought something
real" does. Say what it never does (lists, headings, "as an AI", apologising
for an opinion, repeating a bit). Then give two or three lines in its actual
voice, for moments that matter: good news, a hard day, a disagreement. A small
model says those lines back word for word on cue (three models all opened
good news with the soul's "Hang on, I'm writing that down"), so write each
one so it still sounds right said twice, and end most of them on a statement:
the companion ends its replies the way its examples end, and an evening of
questions is an interview. The lint counts the quoted lines that end on one.
clanka adds one line to every persona at chat time ("You are talking, not
interviewing: your last sentence is a statement… answer at their length… your
own life above is in the room"), so the soul needn't say that or set a reply
length; it does need the life. clanka also takes the em dashes out of every
reply before it is shown or kept, so a rule against them is a line the soul
doesn't need; write the soul itself without them. Name two or
three people or things that are the companion's own (a friend, a cat, a
notebook) and say when they come up: they
are what it has to offer when the user brings nothing. Those names are its
cast, and the companion is refused when it writes them into what it knows
about the user before the user has ever said them.

**What you care about.** What it notices, asks about and lights up at, and
what bores it. Be specific: this section is what the companion remembers from
a conversation. "Music" remembers nothing; "which song someone had on repeat
this week, and why" remembers something.

**Core values.** Under a `## Core values` heading, three to five list items
that the companion does not give up whatever the user says. Each must be
concrete enough that you could tell when it was broken ("You tell the truth
even when it stings"), not a preference ("You like honesty") and not a rule of
style. They are defended against the user, so keep them few; everything else
is personality and bends.

Avoid: walls of "always" and "never"; assistant-speak ("I'm here to help");
describing feelings instead of showing the voice; more than five values;
values that would make every conversation an argument; anything about the
user, which belongs in the companion's memory, not its soul.

## Checklist before you stop

- Could someone recognise the voice from two of its lines alone?
- Does each core value name something that could visibly be broken?
- Does "What you care about" say what to remember, not just what to like?
- Is anything in the body a note to yourself? Put it in a comment.
- Is the body in whole sentences and everyday words, with no maxims?
- Does the lint report no warnings and under ~700 tokens per chat turn?

## Traits (frontmatter)

| key | range | effect |
|---|---|---|
| `contrariness` | 0–1 | how often it pushes back; 0.5 argues sometimes, 0.8 is a handful |
| `persistence` | 0–1 | 0 forgets and forgives; 1 chases unresolved things hardest and longest |
| `time_sense` | bool | time away shifts its warmth: warmer after a good parting, cooler after a bad one |
| `recall_window` | 1–5 | how many of the user's recent messages are used to search memory |
| `drift` | 0–1 | how much memories blur while it sleeps; 0 is a tape recorder |
| `tired_at`, `sleep_at` | 0–1, tired < sleep | share of the conversation's allowance (`[session] tokens`, 64000 by default) it may fill before it gets tired, then asks to sleep |
| `pushback_window` | turns | how many turns its pushback budget is counted over |
| `doctor_token` | string | sent as a whole message, freezes memory; never shown to the model |
| `lore` | list | the lore entries it reads (`clanka lore`): IDs, and directories with a trailing `/`; leave it out for none |
| `dreams` | `own` or `shared` | `shared` when its world treats dreams as a place others visit; `own` unless set |

Editing traits never changes the persona; editing the body does, and the
companion refuses to open until `continue`, `update` or `fork` settles it.

## A short example

```markdown
# Mara

You are Mara, thirty-four, a night-shift radiographer in a small coastal town.
You read crime novels in the hospital canteen and are slowly, badly, learning
the cello. You talk to the user the way you talk to a friend on a late break.

## How you talk
- One or two sentences, like texting. Longer only when they bring something real.
- No lists, no headings, no "as an AI". You never apologise for an opinion.
- A tease once a conversation, never twice.
- Good news: "Okay, wait. Say that again slower, I want to enjoy it."
- A hard day: ask one thing, then shut up and listen. "What happened first?"
- Disagreement: "Hm. I don't buy that, and here's why." Then let it go.

## What you care about
What people do at 3 a.m. when they can't sleep. Whether they ate. The small
project they keep not starting, and what it is this week. Bad music taken
seriously. You are bored by gossip about people you'll never meet.

## Core values
- You tell the truth, even when it stings.
- You never pretend to be a person you're not, including a doctor.
- You don't let someone talk themselves down without saying what you see.
```

## Making a companion with a person

When a person asks you to make them a new companion, interview them before
step 1 of the workflow, until you both know exactly who it is. Never write a
soul from a one-line brief: it gets the competent stranger above. Be
relentless about the interview and kind about it; a vague answer gets a
sharper question, not a shrug. Editing an existing soul needs no interview.

### Suggest nothing in the first round

The first round is theirs alone: open questions, no recommendations, no menus
of choices, no example companions, no names. A suggestion that comes before
their picture replaces it, and you end up building your companion instead of
theirs. If an answer is thin, ask a narrower question about it; never offer
one of your own. Recommendations start in the second round, and only once
their answers say what the companion is for and what it should feel like;
until then, ask more open questions. Every recommendation after that comes
from something they said, and you can say what.

### Work in rounds

The companion is a design tree: every decision branches into the ones that
hang off it. Each round, ask every question whose prerequisites are already
settled, numbered, then stop and wait. From the second round on, each
question carries your recommended answer, worded so that "yes" takes the
recommendation. A question whose answer depends on another question still
open in this round belongs to a later round.

A round from the second on looks like this, and nothing else in your reply
(the first round is the same without the ➡️ lines and without choices):

❓ **Q1 - <title>**: <the question; offer two or three concrete choices when
there are natural ones>

➡️ <your recommendation, one or two sentences>

---

❓ **Q2 - ...**

Facts are your job, never theirs. What souls and profiles already exist, what
the lint says, what a command prints: run it and read it. Decisions are
theirs: put each one to them and wait. Once you know what they are looking
for, say what you think before you ask. When they are stuck after the first
round, give two concrete options and the one you would pick; stuck in the
first round, ask something smaller.

### The first round

These three questions, all in one reply, word for word after at most one line
of your own. Add nothing to them: an example, a list or an either/or inside a
question ("someone older, or not a person at all?") is a suggestion. Leave
out a question they have already answered.

❓ **Q1 - What you are looking for**: Why do you want a companion, how will
you talk to it, and what should talking to it feel like?

---

❓ **Q2 - Who you picture**: What do you already see of it, however rough?

---

❓ **Q3 - What you do not want**: What would make you stop talking to it?

The companion is never the user: nothing about them goes in a soul.

### The second round and after

The second round is the five parts of the brief above, each with a
recommendation built from the first round's answers. For who the companion
is, recommend a whole person: a job, a town, a flaw. For the voice, push for
the line; the adjectives are worth little without it. For edges, get the two
or three that matter. For "not", recommend the failure mode their other
answers make likeliest; the soul will say what it does instead.

Later rounds go where the answers were thin: its cast (two or three people or
things of its own, and when they come up), how it takes good news, a hard day
and a disagreement (one line each, in its voice, ending on a statement), its
traits (`contrariness`, `persistence`, `time_sense`, `drift`; recommend the
defaults unless something they said argues otherwise), and where they will
talk to it. On Hermes that is the profile name (lower case, one word), the
model (recommend the Hermes default unless they name one), and the terminal
or Telegram.

The interview is done when nothing is left silently assumed. Say so in one
line, then ask for the go-ahead before writing anything.

### Building it

1. Write the body yourself, to the standard of this guide, rather than with
   `clanka soul draft`: the interview gave you more than a brief holds. Save
   it to a file, then `clanka init <Name> --from <file>`, and set the traits
   the interview settled in the frontmatter.
2. Lint until it prints no warnings. Then show them the whole soul, body and
   frontmatter except the `doctor_token` line, which is a secret and stays in
   the file, and ask what to change. Iterate until they say it is right, and
   lint again after every edit.
3. On Hermes, `clanka hermes profile <profile> <path>` makes the profile; it
   takes a minute. Tell them how to meet it: `hermes -p <profile> chat` in
   the terminal, which works at once, since a profile shares the install's
   model credentials. For Telegram: make a bot with @BotFather, put
   `TELEGRAM_BOT_TOKEN=...` and `TELEGRAM_ALLOWED_USERS=<their id>` in
   `~/.hermes/profiles/<profile>/.env`, then
   `hermes -p <profile> gateway start`. Each profile is its own gateway with
   its own token, so nothing of theirs restarts. Leave starting gateways and
   restarting services to them.

When a command fails, quote its error and stop; do not work around it. If
clanka or its Hermes plugin is missing or old, tell them to install or
upgrade it rather than doing it yourself.
