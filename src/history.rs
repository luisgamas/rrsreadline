//! Shell history loading.
//!
//! History files are read as raw bytes and decoded entry by entry, so a single
//! line with invalid UTF-8 never prevents the rest of the history from being
//! used. Entries that are still invalid after the format-specific decoding are
//! skipped (and counted) instead of being replaced with U+FFFD.

use std::fs;
use std::io;
use std::path::Path;

/// Zsh's `Meta` byte: the byte following it is stored XORed with `0x20`.
const ZSH_META: u8 = 0x83;

/// On-disk layout of a shell history file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFormat {
    /// Zsh `$HISTFILE`: metafied bytes, optional `EXTENDED_HISTORY` prefixes
    /// (`: <start>:<duration>;command`) and multi-line commands stored with a
    /// trailing backslash on every line but the last.
    Zsh,
    /// Bash `$HISTFILE`: one command per line, optionally preceded by
    /// `HISTTIMEFORMAT` timestamp comments (`#1710000000`).
    Bash,
}

/// Commands loaded from a history file, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<String>,
    invalid_entries: usize,
}

impl History {
    pub fn new(entries: impl IntoIterator<Item = String>) -> Self {
        Self {
            entries: entries.into_iter().collect(),
            invalid_entries: 0,
        }
    }

    /// Parses the raw contents of a history file.
    pub fn parse(bytes: &[u8], format: HistoryFormat) -> Self {
        let raw_entries = match format {
            HistoryFormat::Zsh => zsh_entries(&unmetafy(bytes)),
            HistoryFormat::Bash => bash_entries(bytes),
        };
        let mut history = Self::default();
        for raw in raw_entries {
            match String::from_utf8(raw) {
                Ok(entry) if !entry.is_empty() => history.entries.push(entry),
                Ok(_) => {}
                Err(_) => history.invalid_entries += 1,
            }
        }
        history
    }

    /// Commands in file order (oldest first). Entries may contain `\n` when
    /// the shell stored a multi-line command.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn into_entries(self) -> Vec<String> {
        self.entries
    }

    /// Number of entries skipped because they were not valid UTF-8.
    pub fn invalid_entries(&self) -> usize {
        self.invalid_entries
    }
}

/// Reads and parses a history file.
pub fn load_file(path: &Path, format: HistoryFormat) -> io::Result<History> {
    let bytes = fs::read(path)?;
    Ok(History::parse(&bytes, format))
}

/// Reverses Zsh's metafication: `Meta` followed by `b` encodes `b ^ 0x20`.
/// A trailing lone `Meta` byte is dropped.
pub fn unmetafy(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut iter = bytes.iter();
    while let Some(&byte) = iter.next() {
        if byte == ZSH_META {
            if let Some(&next) = iter.next() {
                output.push(next ^ 0x20);
            }
        } else {
            output.push(byte);
        }
    }
    output
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes
        .split(|&byte| byte == b'\n')
        .filter(move |_| !bytes.is_empty())
}

/// Splits unmetafied Zsh history into raw entries, joining continuation lines
/// (a trailing backslash means "the command continues on the next line") the
/// same way Zsh's `readhistline` does.
fn zsh_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut continuing = false;
    for line in lines(bytes) {
        if !continuing {
            current.clear();
        }
        current.extend_from_slice(line);
        if current.last() == Some(&b'\\') {
            current.pop();
            current.push(b'\n');
            continuing = true;
            continue;
        }
        continuing = false;
        entries.push(strip_zsh_extended_prefix(&current).to_vec());
    }
    if continuing {
        // The file ended in the middle of a multi-line command.
        current.pop();
        entries.push(strip_zsh_extended_prefix(&current).to_vec());
    }
    entries
}

/// Strips the `EXTENDED_HISTORY` prefix `: <start>:<duration>;`. Lines that do
/// not match the exact shape are treated as plain commands.
fn strip_zsh_extended_prefix(entry: &[u8]) -> &[u8] {
    fn digits(bytes: &[u8]) -> usize {
        bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    }
    let Some(rest) = entry.strip_prefix(b": ") else {
        return entry;
    };
    let start = digits(rest);
    if start == 0 {
        return entry;
    }
    let Some(rest) = rest[start..].strip_prefix(b":") else {
        return entry;
    };
    let duration = digits(rest);
    if duration == 0 {
        return entry;
    }
    rest[duration..].strip_prefix(b";").unwrap_or(entry)
}

/// Splits Bash history into raw entries, skipping `HISTTIMEFORMAT` timestamp
/// lines (`#` followed only by digits).
fn bash_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    lines(bytes)
        .filter(|line| !is_bash_timestamp(line))
        .map(<[u8]>::to_vec)
        .collect()
}

fn is_bash_timestamp(line: &[u8]) -> bool {
    line.strip_prefix(b"#")
        .is_some_and(|rest| !rest.is_empty() && rest.iter().all(u8::is_ascii_digit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zsh(bytes: &[u8]) -> Vec<String> {
        History::parse(bytes, HistoryFormat::Zsh).into_entries()
    }

    fn bash(bytes: &[u8]) -> Vec<String> {
        History::parse(bytes, HistoryFormat::Bash).into_entries()
    }

    #[test]
    fn parses_plain_and_extended_zsh_history() {
        assert_eq!(
            zsh(b"git status\n: 1710000000:0;cargo test\n: 1710000000:0;\n"),
            vec!["git status", "cargo test"]
        );
    }

    #[test]
    fn keeps_lines_that_only_resemble_the_extended_prefix() {
        assert_eq!(
            zsh(b": not-a-timestamp; echo hi\n:  1:0;x\n"),
            vec![": not-a-timestamp; echo hi", ":  1:0;x"]
        );
    }

    #[test]
    fn unmetafies_zsh_bytes() {
        // "é" is 0xC3 0xA9 in UTF-8; "ă" (U+0103) is 0xC4 0x83, whose second
        // byte Zsh stores as Meta followed by 0x83 ^ 0x20.
        assert_eq!(
            unmetafy(&[b'a', ZSH_META, 0xa3, b'b']),
            vec![b'a', 0x83, b'b']
        );
        assert_eq!(unmetafy(&[b'a', ZSH_META]), vec![b'a']);
        assert_eq!(zsh(b"echo \xc4\x83\xa3\n"), vec!["echo \u{0103}"]);
        assert_eq!(zsh("echo é\n".as_bytes()), vec!["echo é"]);
    }

    #[test]
    fn skips_invalid_utf8_entries_without_losing_the_rest() {
        let history = History::parse(
            b"git status\nbad \xff\xfe line\ncargo test\n",
            HistoryFormat::Zsh,
        );
        assert_eq!(history.entries(), ["git status", "cargo test"]);
        assert_eq!(history.invalid_entries(), 1);

        let history = History::parse(b"ls\n\xc3\n", HistoryFormat::Bash);
        assert_eq!(history.entries(), ["ls"]);
        assert_eq!(history.invalid_entries(), 1);
    }

    #[test]
    fn joins_zsh_multiline_commands() {
        let file = b": 1710000000:0;for i in 1 2; do\\\n  echo $i\\\ndone\n: 1710000001:0;ls\n";
        assert_eq!(zsh(file), vec!["for i in 1 2; do\n  echo $i\ndone", "ls"]);
    }

    #[test]
    fn joins_plain_zsh_multiline_commands_and_truncated_files() {
        assert_eq!(zsh(b"echo a\\\nb\n"), vec!["echo a\nb"]);
        assert_eq!(zsh(b"ls\necho a\\\n"), vec!["ls", "echo a"]);
    }

    #[test]
    fn skips_bash_timestamp_lines() {
        assert_eq!(
            bash(b"#1710000000\ngit status\n#1710000001\n# a comment\n#\ncargo test\n"),
            vec!["git status", "# a comment", "#", "cargo test"]
        );
    }

    #[test]
    fn bash_does_not_unmetafy_or_join_lines() {
        assert_eq!(bash(b"echo a\\\nb\n"), vec!["echo a\\", "b"]);
    }

    #[test]
    fn handles_empty_files_and_missing_trailing_newline() {
        assert!(zsh(b"").is_empty());
        assert!(bash(b"\n").is_empty());
        assert_eq!(bash(b"ls\n\npwd"), vec!["ls", "pwd"]);
    }
}
