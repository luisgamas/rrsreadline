//! Terminal-safe, width-limited rendering of commands for the suggestion
//! list (`rrsreadline suggest --display-width N`).
//!
//! The rendering is a single line: a newline becomes ` ↵ ` (` \n ` outside
//! UTF-8 locales), a tab becomes one space, and every other control character
//! (C0, DEL and C1) becomes `?`. The result is then truncated to the
//! requested number of terminal columns and suffixed with `…` (`...` outside
//! UTF-8 locales) when something was cut.
//!
//! Widths come from the `unicode-width` crate: East Asian wide and fullwidth
//! characters take 2 columns, combining marks and other zero-width characters
//! take 0, and ambiguous-width characters take 1. Terminals disagree about
//! some sequences (for example emoji joined with U+200D, or a character
//! followed by the emoji variation selector), so a rendering is considered to
//! fit only if both the per-character sum and the sequence-aware string width
//! fit: the output never exceeds the limit under either measure.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Renders `command` for display in at most `max_columns` terminal columns.
/// `utf8` selects the UTF-8 or ASCII replacements for newlines and the
/// ellipsis.
pub fn render(command: &str, max_columns: usize, utf8: bool) -> String {
    let newline = if utf8 { " \u{21b5} " } else { " \\n " };
    let ellipsis = if utf8 { "\u{2026}" } else { "..." };

    let mut line = String::with_capacity(command.len());
    for character in command.chars() {
        match character {
            '\n' => line.push_str(newline),
            '\t' => line.push(' '),
            character if character.is_control() => line.push('?'),
            character => line.push(character),
        }
    }
    if columns(&line) <= max_columns {
        return line;
    }

    let ellipsis_columns = columns(ellipsis);
    if ellipsis_columns > max_columns {
        return ".".repeat(max_columns);
    }
    let budget = max_columns - ellipsis_columns;
    let mut end = 0;
    let mut used = 0;
    for (index, character) in line.char_indices() {
        let width = character.width().unwrap_or(0);
        if used + width > budget {
            break;
        }
        used += width;
        end = index + character.len_utf8();
    }
    line.truncate(end);
    // Sequence-aware widths can exceed the per-character sum (for example a
    // character followed by U+FE0F); drop characters until both fit.
    while columns(&line) > budget {
        line.pop();
    }
    line.push_str(ellipsis);
    line
}

/// Terminal columns taken by `text`: the larger of the per-character sum and
/// the sequence-aware string width.
pub fn columns(text: &str) -> usize {
    let per_character = text
        .chars()
        .map(|character| character.width().unwrap_or(0))
        .sum::<usize>();
    per_character.max(text.width())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf8(command: &str, width: usize) -> String {
        render(command, width, true)
    }

    #[test]
    fn short_commands_are_unchanged() {
        assert_eq!(utf8("git status", 10), "git status");
        assert_eq!(utf8("git status", 80), "git status");
        assert_eq!(render("git status", 10, false), "git status");
    }

    #[test]
    fn truncates_ascii_with_an_ellipsis() {
        assert_eq!(utf8("git status", 9), "git stat…");
        assert_eq!(utf8("git status", 1), "…");
        assert_eq!(render("git status", 9, false), "git st...");
        assert_eq!(render("git status", 3, false), "...");
        assert_eq!(render("git status", 2, false), "..");
        assert_eq!(render("git status", 1, false), ".");
    }

    #[test]
    fn counts_accented_letters_as_one_column() {
        // Precomposed ñ.
        assert_eq!(utf8("echo ñandú", 10), "echo ñandú");
        assert_eq!(utf8("echo ñandú", 8), "echo ña…");
        // Decomposed: n + U+0303 and u + U+0301 (combining marks, 0 columns).
        let decomposed = "echo n\u{303}andu\u{301}";
        assert_eq!(columns(decomposed), 10);
        assert_eq!(utf8(decomposed, 10), decomposed);
        // The combining mark stays with its base character.
        assert_eq!(utf8(decomposed, 7), "echo n\u{303}…");
    }

    #[test]
    fn wide_characters_take_two_columns_and_are_never_split() {
        assert_eq!(columns("漢字"), 4);
        assert_eq!(utf8("echo 漢字", 9), "echo 漢字");
        // "echo 漢" is 7 columns; with the ellipsis "字" does not fit.
        assert_eq!(utf8("echo 漢字", 8), "echo 漢…");
        // Only 6 columns before the ellipsis: "漢" (2) would need 7.
        assert_eq!(utf8("echo 漢字", 7), "echo …");
        assert_eq!(columns(&utf8("echo 漢字", 7)), 6);
    }

    #[test]
    fn emoji_are_wide() {
        assert_eq!(columns("🚀"), 2);
        assert_eq!(utf8("a🚀b", 4), "a🚀b");
        assert_eq!(utf8("a🚀b", 3), "a…");
        // Heart + VS16 is 2 columns as a sequence but 1 per character; the
        // conservative measure is used.
        assert_eq!(columns("\u{2764}\u{fe0f}"), 2);
        let family = "👨\u{200d}👩\u{200d}👧";
        assert_eq!(columns(family), 6);
        for width in 1..8 {
            assert!(columns(&utf8(&format!("x{family}y"), width)) <= width);
        }
    }

    #[test]
    fn renders_control_characters() {
        assert_eq!(
            utf8("for i in 1; do\n  echo\ndone", 80),
            "for i in 1; do ↵   echo ↵ done"
        );
        assert_eq!(render("a\nb", 80, false), "a \\n b");
        assert_eq!(utf8("a\tb", 80), "a b");
        assert_eq!(utf8("a\x1b[31mb\x07\r\x00\x7f\u{9b}c", 80), "a?[31mb?????c");
        assert_eq!(utf8("a\nb", 4), "a ↵…");
    }

    #[test]
    fn output_never_exceeds_the_width() {
        let samples = [
            "git commit -m 'añadir 漢字 🚀 e\u{301}'\n\techo \x1b done",
            "\u{2764}\u{fe0f}\u{2764}\u{fe0f}\u{2764}\u{fe0f}",
            "ｆｕｌｌｗｉｄｔｈ",
        ];
        for sample in samples {
            for width in 1..60 {
                for utf8 in [true, false] {
                    let rendered = render(sample, width, utf8);
                    assert!(columns(&rendered) <= width, "{rendered:?} > {width}");
                    assert!(!rendered.chars().any(char::is_control), "{rendered:?}");
                }
            }
        }
    }
}
