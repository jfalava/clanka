//! What a person watching the terminal sees while clanka works, drawn with
//! jfalava-ui-clap, the UI clanka shares with jfalava's other CLIs: one live
//! row on stderr while a step works, which the run's
//! [`Session`](crate::status::Session) draws from the same calls that report
//! program status, and marks and colors on the lines clanka prints.
//!
//! The row is there only when stderr is a terminal, and the marks and colors
//! only on a stream that is a terminal. Piped, clanka writes the plain line,
//! byte for byte what it was before there were any.

pub use jfalava_ui_clap::glyphs::GlyphSetting;
pub use jfalava_ui_clap::look::{Above, Look, log, look, print, start};
pub use jfalava_ui_clap::paint::{BOLD, CYAN, DIM, GREEN, Paint, RED, YELLOW};
pub use jfalava_ui_clap::style::Ui;

/// What a marked line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Success,
    Warning,
    Error,
}

/// `message` as a marked line where `ui` draws one, and otherwise `plain`
/// and the message, as clanka wrote it before.
fn marked(ui: Option<Ui>, mark: Mark, plain: &str, message: &str) -> String {
    let Some(ui) = ui else {
        return format!("{plain}{message}");
    };
    match mark {
        Mark::Success => ui.success(message),
        Mark::Warning => ui.warning(message),
        Mark::Error => ui.error(message),
    }
}

/// The lines for a stream, if it takes marks; `None` means the plain line.
/// Only then is the glyph set worked out: it may look through the font
/// directories.
pub fn lines(paint: Paint) -> Option<Ui> {
    paint.marks.then(|| jfalava_ui_clap::look::ui(paint))
}

/// Whole lines, each ending in `\n`, on stdout: `print` adds the last one.
pub fn print_lines(text: &str) {
    match text.strip_suffix('\n') {
        Some(lines) => print(lines),
        None if text.is_empty() => {}
        None => print(text),
    }
}

/// What a command did, on stdout.
pub fn success(message: &str) {
    print(&marked(lines(look().out), Mark::Success, "", message));
}

/// Something the user should know went wrong without stopping the command,
/// on stderr. Piped it reads `warning: …`.
pub fn warning(message: &str) {
    log(&marked(
        lines(look().err),
        Mark::Warning,
        "warning: ",
        message,
    ));
}

/// Something that failed, on stderr. Piped it reads `plain` and the message.
pub fn error(plain: &str, message: &str) {
    log(&marked(lines(look().err), Mark::Error, plain, message));
}

/// A command's failure, on stderr: what failed, then what caused it. Piped it
/// is what `main` returning the error prints.
pub fn failure(error: &anyhow::Error) {
    let paint = look().err;
    if !paint.marks {
        return log(&format!("Error: {error:?}"));
    }
    let mut message = error.to_string();
    for cause in error.chain().skip(1) {
        message += &format!("\n{}", paint.paint(DIM, &cause.to_string()));
    }
    log(&marked(lines(paint), Mark::Error, "", &message));
}

/// One of clanka's own asides, on stderr, dimmed where there is color.
pub fn note(line: &str) {
    log(&look().err.paint(DIM, line));
}

#[cfg(test)]
mod tests {
    use super::*;
    use jfalava_ui_clap::glyphs::GlyphSet;

    const MARKS: Paint = Paint {
        marks: true,
        color: false,
    };
    const COLOR: Paint = Paint {
        marks: true,
        color: true,
    };

    #[test]
    fn a_piped_line_is_what_it_was_and_a_terminal_gets_the_mark() {
        let message = "KEY is not set\nin ~/.hermes/.env";
        assert_eq!(
            marked(None, Mark::Warning, "warning: ", message),
            "warning: KEY is not set\nin ~/.hermes/.env"
        );
        // Later lines sit under the first one's text.
        assert_eq!(
            marked(
                Some(Ui::new(GlyphSet::Unicode, MARKS)),
                Mark::Warning,
                "warning: ",
                message
            ),
            "  ⚠ KEY is not set\n    in ~/.hermes/.env"
        );
        assert_eq!(
            marked(
                Some(Ui::new(GlyphSet::Nerd, MARKS)),
                Mark::Error,
                "error: ",
                message
            ),
            "  \u{f015a} KEY is not set\n    in ~/.hermes/.env"
        );
        assert_eq!(
            marked(
                Some(Ui::new(GlyphSet::Nerd, COLOR)),
                Mark::Success,
                "",
                "Created Nova."
            ),
            "\x1b[32m✓\x1b[0m Created Nova."
        );
    }
}
