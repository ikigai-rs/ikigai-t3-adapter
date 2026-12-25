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

/// Unicode's bidirectional controls, and the two separators terminals may treat as line breaks.
fn reorders(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line on standard error, where this program writes everything a person reads except a key.
pub fn log(line: &str) {
    // Not `eprintln!`, which panics when whatever was reading the log has gone away.
    let _ = writeln!(std::io::stderr(), "{}", plain(line));
}
