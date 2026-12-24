//! `clanka soul lint`: what a soul.md's persona does that a small model will
//! copy or trip on. Shared by the CLI, the app and `/ooc`'s direct apply.

use clanka_core::soul::Soul;
use clanka_protocol::model::Lint;

/// Lines of a persona still holding a `TODO` from the template. The persona is
/// read without its comments, so a note about TODOs is not one.
pub fn todos(body: &str) -> Vec<&str> {
    body.lines()
        .map(str::trim)
        .filter(|line| line.contains("TODO"))
        .collect()
}

/// The span of a line that quotes the companion's voice, in straight or
/// curly quote marks.
fn quote(line: &str) -> Option<&str> {
    let start = line.find(['"', '\u{201c}'])?;
    let open = line[start..].chars().next()?.len_utf8();
    let end = line.rfind(['"', '\u{201d}'])?;
    (end >= start + open).then(|| &line[start + open..end])
}

/// Lines of the body that quote the companion's voice (a quoted span of four
/// words or more), and how many of those quotes end on a question. A small
/// model says its examples back word for word, so they decide how it ends.
fn voice_lines(body: &str) -> (usize, usize) {
    let quotes = body
        .lines()
        .filter_map(quote)
        .filter(|q| q.split_whitespace().count() >= 4);
    let (mut quoted, mut questions) = (0, 0);
    for q in quotes {
        quoted += 1;
        questions += usize::from(q.trim_end().ends_with('?'));
    }
    (quoted, questions)
}

/// The prose tics in a body, as warnings and notes: a model talks the way its
/// persona is written, so a shape the persona repeats comes back in replies.
/// The shapes are guessed from a few words (see [`clanka_core::tics`]), so
/// one sentence of a shape is a note and only a shape that comes back is a
/// warning. Maxims are looked for at the end of a voice line, which a model
/// recites.
pub fn tics(body: &str) -> (Vec<String>, Vec<String>) {
    use clanka_core::tics::{Kind, closing_maxim, in_prose};
    let mut found = in_prose(body);
    found.extend(body.lines().filter_map(quote).filter_map(closing_maxim));
    let (mut warnings, mut notes) = (Vec::new(), Vec::new());
    for kind in Kind::ALL {
        let quotes: Vec<_> = found
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| format!("\"{}\"", t.quote))
            .collect();
        match quotes.as_slice() {
            [] => {}
            [one] => notes.push(format!(
                "{}, once: {one}. Fine once; a shape the persona repeats is one its companion \
                 copies",
                kind.name()
            )),
            many => warnings.push(format!(
                "{}, {} times: {}. {}",
                kind.name(),
                many.len(),
                many.join(", "),
                kind.instead()
            )),
        }
    }
    (warnings, notes)
}

/// Notes on em dashes: clanka takes them out of every reply (see
/// [`clanka_core::tics::Dashless`]), so a rule against them is a line the
/// persona pays for on every turn and does not need, and a persona written
/// with them shows the model a mark its replies will not keep.
pub fn dashes(body: &str) -> Vec<String> {
    let mut notes: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| {
            let line = line.to_lowercase();
            ["em dash", "em-dash", "emdash"]
                .iter()
                .any(|d| line.contains(d))
        })
        .map(|line| {
            format!(
                "clanka takes the em dashes out of every reply, so this line can go: \"{line}\""
            )
        })
        .collect();
    let written = body.matches('\u{2014}').count();
    if written > 0 {
        notes.push(format!(
            "the persona has {written} em dash{}; each one in a reply becomes a comma, so write \
             the persona with commas and full stops",
            if written == 1 { "" } else { "es" }
        ));
    }
    notes
}

/// Rules of the body that ask for a tic outright: "You speak in images",
/// "You close on the one sentence that will stay". A rule about manner is
/// followed in every reply, which is what makes a turn of phrase a tic.
pub fn asked_tics(body: &str) -> Vec<String> {
    const IN: &str = "images metaphor metaphors riddles proverbs aphorisms maxims fragments \
        parables";
    const SPEAK: &str = "speak speaks talk talks write writes answer answers reply replies \
        think thinks";
    const CLOSE: &str = "close closes end ends finish finishes";
    const ON: &str = "sentence line image truth thought";
    let asks = |sentence: &str| {
        let w: Vec<String> = sentence
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .collect();
        let any = |list: &str, word: &str| list.split_whitespace().any(|l| l == word);
        // "You never speak in riddles" forbids it; "you speak in images,
        // never in explanations" asks.
        let forbidden = |at: usize| {
            w[..at]
                .iter()
                .any(|word| any("never not no without", word) || word.ends_with("n't"))
        };
        w.iter().enumerate().any(|(i, word)| {
            // "You speak only in images"; "you trained in images" is a fact.
            let speaks_in = word == "in"
                && w.get(i + 1).is_some_and(|next| any(IN, next))
                && w[i.saturating_sub(3)..i].iter().any(|v| any(SPEAK, v));
            // "You close on the one sentence that will stay"; "whatever line
            // comes" is no rule about the line.
            let closes_on = any(CLOSE, word)
                && w.get(i + 1)
                    .is_some_and(|next| next == "on" || next == "with")
                && w[i + 2..]
                    .windows(2)
                    .take(3)
                    .any(|p| any("a an the one", &p[0]) && any(ON, &p[1]));
            (speaks_in || closes_on) && !forbidden(i)
        })
    };
    body.lines()
        .filter(|line| quote(line).is_none() && !line.starts_with('#'))
        .flat_map(|line| clanka_core::tics::sentences(line.trim().trim_start_matches("- ")))
        .filter(|s| asks(s))
        .map(|s| {
            format!(
                "asks for a tic: \"{s}\". A rule about manner is followed in every reply; say \
                 who the person is and let the manner follow"
            )
        })
        .collect()
}

/// Above this the persona, sent every turn and again for every memory write,
/// starts to cost more than it adds.
const LONG_PERSONA_TOKENS: usize = 1000;

/// What `clanka soul lint` has to say about a soul: the report as text for
/// a person, and as JSON for a script or a model rewriting the persona.
pub fn lint(soul: &Soul) -> Lint {
    let mut warnings = Vec::new();
    for line in todos(&soul.body) {
        warnings.push(format!("still to fill in: \"{line}\""));
    }
    if soul.core_values.is_empty() {
        warnings.push("no core values: nothing is defended against the user".to_string());
    }
    for value in &soul.core_values {
        if value.split_whitespace().count() < 3 {
            warnings.push(format!("core value \"{value}\" may be too vague to defend"));
        }
    }
    let (quoted, questions) = voice_lines(&soul.body);
    if quoted >= 2 && questions * 2 >= quoted {
        warnings.push(format!(
            "{questions} of {quoted} lines in the voice end on a question; a small model \
             recites its examples, so an evening of these is an interview. End most of them \
             on a statement"
        ));
    }
    let (repeated, mut notes) = tics(&soul.body);
    notes.extend(dashes(&soul.body));
    warnings.extend(repeated);
    warnings.extend(asked_tics(&soul.body));
    let chat_tokens = clanka_core::context::estimate_tokens(&soul.persona());
    let memory_tokens =
        clanka_core::context::estimate_tokens(&clanka_core::writer::reflection_system_prompt(soul));
    if chat_tokens > LONG_PERSONA_TOKENS {
        warnings.push(format!(
            "the persona is about {chat_tokens} tokens; it is sent every turn and again for \
             every memory write, so keep it short"
        ));
    }
    Lint {
        valid: true,
        core_values: soul.core_values.len(),
        chat_tokens,
        memory_tokens,
        warnings,
        notes,
    }
}

#[cfg(test)]
mod tests {
    fn soul(body: &str) -> clanka_core::soul::Soul {
        clanka_core::soul::Soul::parse(&format!(
            "+++\nid = \"01a2a373-c7cc-777e-9839-af5727d68623\"\nname = \"Harrow\"\n\
             contrariness = 0.5\npersistence = 0.5\ntime_sense = true\nrecall_window = 2\n\
             drift = 0.3\ntired_at = 0.7\nsleep_at = 0.9\npushback_window = 20\n\
             doctor_token = \"{}\"\n+++\n{body}",
            "0".repeat(32)
        ))
        .unwrap()
    }

    #[test]
    fn lint_warns_of_a_tic_the_persona_repeats_and_only_notes_one_seen_once() {
        // Each tic here came back in bench replies of souls written this way.
        let ticced = "You are Harrow.\n\nThat is not superstition. That is a promise. Weather \
                      is the only honest thing in town.\n\n## How you talk\n\n- Few words. Hard \
                      ones. No speeches.\n- Good news: \u{201c}Good. Hold onto that. The river \
                      takes the rest.\u{201d}\n- A hard day: \"That's a stuck bolt, not a \
                      verdict.\"\n- \"It's not stupid to be happy, it's a good morning's work.\"\n\
                      - You speak in images, never in explanations.\n- You close on the one \
                      sentence that will stay with them.\n";
        let (warnings, notes) = super::tics(ticced);
        assert_eq!(
            warnings,
            [
                "negation-first reveal, 3 times: \"That is not superstition. That is a promise.\", \
              \"That's a stuck bolt, not a verdict.\", \"It's not stupid to be happy, it's a \
              good morning's work.\". Say what it is without first saying what it is not"
            ]
        );
        let expected = [
            "significance label, once: \"Weather is the only honest thing in town.\"",
            "clipped fragments, once: \"Few words. Hard ones. No speeches.\"",
            "closing maxim, once: \"The river takes the rest.\"",
        ];
        assert_eq!(notes.len(), expected.len(), "{notes:#?}");
        for (note, expected) in notes.iter().zip(expected) {
            assert!(note.starts_with(expected), "{note}");
        }
        let asked = super::asked_tics(ticced);
        assert_eq!(asked.len(), 2, "{asked:#?}");
        assert!(asked[0].starts_with("asks for a tic: \"You speak in images"));
        assert!(asked[1].starts_with("asks for a tic: \"You close on the one sentence"));

        // The same person in plain prose, with the near misses: a denied act,
        // a "not" with no reveal after it, a line that ends on a remark, what
        // the two people talking are and are not, a rule that forbids the
        // manner or only has its words, a voice line of one sentence.
        let plain = "You are Harrow. You don't talk about the war much, but you think about \
                     it. You were not born here. You were raised in Porto.\n\n- Good news: \
                     \"Good, I'm glad. That sounds like it took some work.\"\n- Disagreement: \
                     \"I don't think that's right, to be honest. I think you're being hard on \
                     yourself.\"\n- If a crossing isn't safe, you say so.\n- You never pretend \
                     to be a person you're not, including a doctor.\n- \"You don't need to \
                     apologise. I'd be upset too.\"\n- \"I'm not sure, I'm still thinking about \
                     it.\"\n- You end most replies on a statement, and you keep them short.\n- You \
                     never speak in riddles.\n- You trained in images: ten years retouching \
                     photographs.\n- You finish with whatever line comes, no flourish.\n- \
                     \"The kettle is on.\"\n";
        assert_eq!(super::tics(plain), (Vec::new(), Vec::new()));
        assert_eq!(super::asked_tics(plain), Vec::<String>::new());

        // A note is not a warning: `/ooc` lets it be.
        let once = super::lint(&soul(
            "# Harrow\n\nYou are Harrow, a ferryman.\n\n- You never lie about the river.\n- You never leave a passenger behind.\n- You say so when a crossing isn't safe.\n\nThat is not superstition. That is a promise.\n",
        ));
        assert!(once.valid && once.notes.len() == 1, "{once:?}");
        assert!(
            !once.warnings.iter().any(|w| w.contains("negation")),
            "{once:?}"
        );

        // The tool takes em dashes out of replies, so the soul needn't.
        let notes = super::dashes(
            "You are Harrow \u{2014} a ferryman.\n\n- Never write an em dash. Full stops \
             instead.\n- A well-kept boat - two oars.\n",
        );
        assert_eq!(notes.len(), 2, "{notes:#?}");
        assert!(
            notes[0]
                .ends_with("this line can go: \"- Never write an em dash. Full stops instead.\"")
        );
        assert!(notes[1].starts_with("the persona has 1 em dash;"));
        assert_eq!(
            super::dashes("You are Harrow, a ferryman."),
            Vec::<String>::new()
        );
    }
}
