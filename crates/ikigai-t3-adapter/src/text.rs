//! Text that came from somewhere else, made safe to print in a terminal.

use std::io::Write;

/// `text` with every control character, and every character that reorders the text around it,
/// written as its escape. A ledger name or an error from outside cannot move the cursor, change a
/// color, start a new log line or display as something it is not.
///
/// ```
/// use ikigai_t3_adapter::text::plain;
/// assert_eq!(plain("a\u{1b}[2J\nb"), "a\\u{1b}[2J\\nb");
/// assert_eq!(plain("caf\u{e9} \u{202e}x"), "caf\u{e9} \\u{202e}x");
/// ```
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || reorders(c) {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// The most characters of somebody else's text that go into a sentence of ours.
const BRIEF: usize = 300;

/// [`plain`], cut short: an error from outside may be any length.
///
/// ```
/// use ikigai_t3_adapter::text::brief;
/// assert_eq!(brief("no\n"), "no\\n");
/// assert_eq!(brief(&"x".repeat(1000)).chars().count(), 301);
/// ```
pub fn brief(text: &str) -> String {
    cut(text, BRIEF)
}

/// [`plain`], cut short after `most` characters.
///
/// ```
/// use ikigai_t3_adapter::text::cut;
/// assert_eq!(cut("abc\n", 2), "ab…");
/// ```
pub fn cut(text: &str, most: usize) -> String {
    let mut start = plain(&text.chars().take(most + 1).collect::<String>());
    if let Some((end, _)) = start.char_indices().nth(most) {
        start.truncate(end);
        start.push('…');
    }
    start
}

/// Unicode's bidirectional controls, and the two separators terminals may treat as line breaks.
fn reorders(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line on standard error, where this program writes everything a person reads except a key.
pub fn log(line: &str) {
    // Not `eprintln!`, which panics when whatever was reading the log has gone away.
    let _ = writeln!(std::io::stderr(), "{}", plain(line));
}
