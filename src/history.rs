//! Shell history loading.
//!
//! History files are read as raw bytes and decoded entry by entry, so a single
//! line with invalid UTF-8 never prevents the rest of the history from being
//! used. Entries that are still invalid after the format-specific decoding are
//! skipped (and counted) instead of being replaced with U+FFFD.
//!
//! Zsh lines are decoded one by one: a line is unmetafied unless that makes it
//! invalid UTF-8 while its raw bytes are valid, in which case the raw bytes
//! are used. Zsh itself always metafies what it writes, but other tools that
//! append to `$HISTFILE` may write plain UTF-8, whose bytes can include Zsh's
//! `Meta` byte (`0x83`, as in `テ`, `e3 83 86`); unmetafying those lines
//! would corrupt them. Valid metafied lines are never affected.
//!
//! Bash writes one command per line, but with `HISTTIMEFORMAT` set every
//! entry is preceded by a `#<seconds>` timestamp line, and with `cmdhist` and
//! `lithist` (and for here-documents even without `lithist`) a multi-line
//! command is written as several lines up to the next timestamp. Like Bash's
//! own reader (`read_history_range`), a file whose first line is a timestamp
//! is read as timestamped entries, each made of every line up to the next
//! timestamp line; any other file is read one line per entry, skipping
//! timestamp lines (see [`bash_uses_timestamps`]).
//!
//! Two readers share the same format rules:
//!
//! - [`History::parse`] / [`load_file`] decode a whole file oldest first. They
//!   are the reference implementation and are used by `rrsreadline doctor`.
//! - [`scan_file_newest_first`] reads the file backwards in chunks and hands
//!   entries to a callback newest first, so `suggest` can stop as soon as it
//!   has enough suggestions without reading (or allocating) the rest of the
//!   file. It yields exactly the entries of [`History::parse`], reversed.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::path::Path;

/// Zsh's `Meta` byte: the byte following it is stored XORed with `0x20`.
const ZSH_META: u8 = 0x83;

/// First chunk read from the end of the file by [`scan_file_newest_first`].
const INITIAL_CHUNK: usize = 64 * 1024;
/// Upper bound for the (doubling) chunk size.
const MAX_CHUNK: usize = 4 * 1024 * 1024;
/// Bytes read at a time from the start of a Bash history file to tell whether
/// its first line is a timestamp (`#` and ten digits today).
const TIMESTAMP_PROBE: usize = 64;

/// On-disk layout of a shell history file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFormat {
    /// Zsh `$HISTFILE`: metafied lines, optional `EXTENDED_HISTORY` prefixes
    /// (`: <start>:<duration>;command`) and multi-line commands stored with a
    /// trailing backslash on every line but the last.
    Zsh,
    /// Bash `$HISTFILE`: one command per line, optionally preceded by
    /// `HISTTIMEFORMAT` timestamp comments (`#1710000000`). When the file
    /// starts with a timestamp, an entry spans every line up to the next
    /// timestamp, so multi-line commands (`lithist`) are kept whole.
    Bash,
    /// Fish `fish_history`: YAML-like records `- cmd: <command>` followed by
    /// indented `when:`/`paths:` fields. In the command, `\n` encodes a
    /// newline and `\\` a backslash.
    Fish,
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
            HistoryFormat::Zsh => zsh_entries(bytes),
            HistoryFormat::Bash => bash_entries(bytes),
            HistoryFormat::Fish => fish_entries(bytes),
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

/// Calls `visit` with every entry of the history file, newest first, until it
/// returns [`ControlFlow::Break`]. Entries are the same as those of
/// [`History::parse`]: decoded, non-empty and valid UTF-8 (invalid ones are
/// skipped). The file is read backwards in chunks, so stopping early avoids
/// reading the older part of the file.
pub fn scan_file_newest_first(
    path: &Path,
    format: HistoryFormat,
    visit: impl FnMut(&str) -> ControlFlow<()>,
) -> io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    scan_newest_first(&mut file, len, format, INITIAL_CHUNK, visit)
}

/// Like [`scan_file_newest_first`], over the first `len` bytes of `reader`,
/// starting with chunks of `chunk` bytes.
fn scan_newest_first<R: Read + Seek>(
    reader: &mut R,
    len: u64,
    format: HistoryFormat,
    chunk: usize,
    mut visit: impl FnMut(&str) -> ControlFlow<()>,
) -> io::Result<()> {
    let bash_timestamps =
        format == HistoryFormat::Bash && bash_file_starts_with_timestamp(reader, len, chunk)?;
    let mut scanner = ReverseScanner::new(format, bash_timestamps);
    // `buffer` holds the file bytes starting at offset `base`; only the first
    // `scanner.remaining` of them have not been consumed yet.
    let mut buffer = Vec::new();
    let mut base = len;
    let mut chunk = chunk.max(1);
    loop {
        match scanner.next(&buffer, base == 0) {
            Scan::Entry(bytes) => {
                if let Ok(entry) = std::str::from_utf8(bytes)
                    && !entry.is_empty()
                    && visit(entry).is_break()
                {
                    return Ok(());
                }
            }
            Scan::Done => return Ok(()),
            // The scanner never needs more bytes at the start of the file.
            Scan::NeedMore if base == 0 => {
                unreachable!("reverse scanner asked for more bytes at the start")
            }
            Scan::NeedMore => {
                let size = usize::try_from(base).map_or(chunk, |base| base.min(chunk));
                let start = base - size as u64;
                let keep = scanner.remaining;
                let mut next = vec![0; size];
                reader.seek(SeekFrom::Start(start))?;
                reader.read_exact(&mut next)?;
                next.extend_from_slice(&buffer[..keep]);
                buffer = next;
                base = start;
                scanner.remaining += size;
                chunk = (chunk * 2).min(MAX_CHUNK);
            }
        }
    }
}

/// Whether the first `len` bytes of `reader` start with a Bash timestamp line
/// (see [`bash_uses_timestamps`]), reading at most `chunk` (and
/// [`TIMESTAMP_PROBE`]) bytes at a time from the start of the file only until
/// the first line is known to be a timestamp or not. A timestamp line is
/// short, and any other first line is rejected by its first non-digit byte,
/// so this is one small read.
fn bash_file_starts_with_timestamp<R: Read + Seek>(
    reader: &mut R,
    len: u64,
    chunk: usize,
) -> io::Result<bool> {
    let chunk = chunk.clamp(1, TIMESTAMP_PROBE);
    let mut prefix = Vec::new();
    reader.seek(SeekFrom::Start(0))?;
    loop {
        let read = prefix.len() as u64;
        if let Some(answer) = timestamp_prefix(&prefix, read == len) {
            return Ok(answer);
        }
        let size = usize::try_from(len - read).map_or(chunk, |left| left.min(chunk));
        let old = prefix.len();
        prefix.resize(old + size, 0);
        reader.read_exact(&mut prefix[old..])?;
    }
}

/// Whether the first line of a file whose first bytes are `prefix` is a Bash
/// timestamp (see [`is_bash_timestamp`]); `complete` says whether `prefix`
/// is the whole file. Returns `None` when more bytes are needed to decide.
fn timestamp_prefix(prefix: &[u8], complete: bool) -> Option<bool> {
    let Some((&first, rest)) = prefix.split_first() else {
        return complete.then_some(false);
    };
    if first != b'#' {
        return Some(false);
    }
    for (index, &byte) in rest.iter().enumerate() {
        match byte {
            b'\n' => return Some(index > 0),
            b'0'..=b'9' => {}
            _ => return Some(false),
        }
    }
    complete.then_some(!rest.is_empty())
}

/// Result of one [`ReverseScanner::next`] call.
enum Scan<'a> {
    /// The next entry (newest first), still to be validated as UTF-8.
    Entry(&'a [u8]),
    /// The unconsumed bytes do not hold a complete entry: prepend more of the
    /// file and call again.
    NeedMore,
    /// Every entry has been returned.
    Done,
}

/// Incremental newest-first parser over a window of the file that ends where
/// the previously returned entry started.
struct ReverseScanner {
    format: HistoryFormat,
    /// Whether a Bash file is read as timestamped (possibly multi-line)
    /// entries; see [`bash_uses_timestamps`].
    bash_timestamps: bool,
    /// Length of the unconsumed prefix of the window.
    remaining: usize,
    /// Whether the final newline of the file has been handled.
    started: bool,
    /// Whether the unconsumed bytes still hold a (possibly empty) line.
    has_line: bool,
    /// Decoded bytes of the current entry when it cannot be borrowed.
    scratch: Vec<u8>,
    /// Start offsets of the lines of the current Zsh entry, newest first.
    starts: Vec<usize>,
}

impl ReverseScanner {
    fn new(format: HistoryFormat, bash_timestamps: bool) -> Self {
        Self {
            format,
            bash_timestamps,
            remaining: 0,
            started: false,
            has_line: false,
            scratch: Vec::new(),
            starts: Vec::new(),
        }
    }

    /// `window` holds the file bytes from some offset onwards and `at_start`
    /// says whether that offset is the start of the file.
    fn next<'a>(&'a mut self, window: &'a [u8], at_start: bool) -> Scan<'a> {
        if !self.started {
            if window.is_empty() && !at_start {
                return Scan::NeedMore;
            }
            // Like the forward reader, ignore one final newline.
            self.remaining = window.strip_suffix(b"\n").unwrap_or(window).len();
            self.started = true;
            self.has_line = !(self.remaining == 0 && at_start);
        }
        loop {
            if !self.has_line {
                return Scan::Done;
            }
            let window = &window[..self.remaining];
            let Some(Line {
                start,
                separator,
                has_meta,
            }) = last_line(window, at_start)
            else {
                return Scan::NeedMore;
            };
            match self.format {
                HistoryFormat::Zsh => {
                    return self.zsh_entry(window, at_start, start, separator, has_meta);
                }
                HistoryFormat::Bash if self.bash_timestamps => {
                    match self.bash_timestamped_entry(window, at_start, start, separator) {
                        Scan::Entry([]) => {}
                        scan => return scan,
                    }
                }
                HistoryFormat::Bash => {
                    self.consume(separator);
                    let line = &window[start..];
                    if !is_bash_timestamp(line) {
                        return Scan::Entry(line);
                    }
                }
                HistoryFormat::Fish => {
                    self.consume(separator);
                    match fish_command(&window[start..]) {
                        Some(Cow::Borrowed(command)) => return Scan::Entry(command),
                        Some(Cow::Owned(command)) => {
                            self.scratch = command;
                            return Scan::Entry(&self.scratch);
                        }
                        None => {}
                    }
                }
            }
        }
    }

    /// Marks everything from the line before `separator` onwards as consumed.
    fn consume(&mut self, separator: Option<usize>) {
        self.remaining = separator.unwrap_or(0);
        self.has_line = separator.is_some();
    }

    /// Returns the timestamped Bash entry whose last line starts at `start`:
    /// the lines after the closest timestamp line before it, which is
    /// consumed as well. The lines are contiguous in the file, so the entry
    /// is borrowed from the window; it is empty when the lines are (see
    /// [`trim_bash_entry`]). Such a file starts with a timestamp, so the
    /// start of the file is only reached defensively.
    fn bash_timestamped_entry<'a>(
        &mut self,
        window: &'a [u8],
        at_start: bool,
        start: usize,
        separator: Option<usize>,
    ) -> Scan<'a> {
        let (mut start, mut separator, mut end) = (start, separator, window.len());
        loop {
            if is_bash_timestamp(&window[start..end]) {
                self.consume(separator);
                // The entry starts after the newline that ends the timestamp
                // line, if any (a timestamp may be the last line).
                return Scan::Entry(trim_bash_entry(&window[(end + 1).min(window.len())..]));
            }
            let Some(newline) = separator else {
                self.consume(None);
                return Scan::Entry(trim_bash_entry(window));
            };
            let Some(line) = last_line(&window[..newline], at_start) else {
                return Scan::NeedMore;
            };
            (start, separator, end) = (line.start, line.separator, newline);
        }
    }

    /// Returns the Zsh entry whose last line starts at `start`, joining the
    /// preceding lines that end with a backslash.
    fn zsh_entry<'a>(
        &'a mut self,
        window: &'a [u8],
        at_start: bool,
        start: usize,
        separator: Option<usize>,
        has_meta: bool,
    ) -> Scan<'a> {
        self.starts.clear();
        self.starts.push(start);
        let mut first_separator = separator;
        while let Some(end) = first_separator {
            match zsh_line_continues(window, end, at_start) {
                None => return Scan::NeedMore,
                Some(false) => break,
                Some(true) => {}
            }
            let Some(line) = last_line(&window[..end], at_start) else {
                return Scan::NeedMore;
            };
            self.starts.push(line.start);
            first_separator = line.separator;
        }
        self.consume(first_separator);

        let last = &window[start..];
        if self.starts.len() == 1 && !has_meta && last.last() != Some(&b'\\') {
            return Scan::Entry(strip_zsh_extended_prefix(last));
        }
        self.scratch.clear();
        for (index, &start) in self.starts.iter().enumerate().rev() {
            // Lines are stored newest first; each ends at the separator
            // before the next (newer) line, the newest at the window end.
            let end = match index {
                0 => window.len(),
                _ => self.starts[index - 1] - 1,
            };
            decode_zsh_line_into(&window[start..end], &mut self.scratch);
            if index > 0 {
                // The decoded line ends with the continuation backslash.
                self.scratch.pop();
                self.scratch.push(b'\n');
            } else if self.scratch.last() == Some(&b'\\') {
                // The file ended in the middle of a multi-line command.
                self.scratch.pop();
            }
        }
        Scan::Entry(strip_zsh_extended_prefix(&self.scratch))
    }
}

/// Number of consecutive `Meta` bytes immediately before `index`.
fn meta_run_before(bytes: &[u8], index: usize) -> usize {
    bytes[..index]
        .iter()
        .rev()
        .take_while(|&&byte| byte == ZSH_META)
        .count()
}

/// The last line of a window.
struct Line {
    start: usize,
    /// The newline separating it from the previous line; `None` when it is
    /// the first line of the file.
    separator: Option<usize>,
    /// Whether the line contains a Zsh `Meta` byte.
    has_meta: bool,
}

/// Finds the last line of `window`. Returns `None` when more bytes are
/// needed.
fn last_line(window: &[u8], at_start: bool) -> Option<Line> {
    let (newline, has_meta) = last_newline(window);
    match newline {
        Some(newline) => Some(Line {
            start: newline + 1,
            separator: Some(newline),
            has_meta,
        }),
        None => at_start.then_some(Line {
            start: 0,
            separator: None,
            has_meta,
        }),
    }
}

/// Index of the last `\n` in `bytes`, and whether a `Meta` byte follows it,
/// testing eight bytes at a time.
fn last_newline(bytes: &[u8]) -> (Option<usize>, bool) {
    const ONES: u64 = u64::from_ne_bytes([0x01; 8]);
    const HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);
    const NEWLINES: u64 = u64::from_ne_bytes([b'\n'; 8]);
    const METAS: u64 = u64::from_ne_bytes([ZSH_META; 8]);
    // Non-zero exactly when some byte of `word` is zero.
    let has_zero_byte = |word: u64| word.wrapping_sub(ONES) & !word & HIGHS != 0;
    let mut has_meta = false;
    let mut end = bytes.len();
    while end >= 8 {
        let start = end - 8;
        let word = u64::from_ne_bytes(bytes[start..end].try_into().expect("8 bytes"));
        if has_zero_byte(word ^ NEWLINES) {
            break;
        }
        has_meta |= has_zero_byte(word ^ METAS);
        end = start;
    }
    for index in (0..end).rev() {
        match bytes[index] {
            b'\n' => return (Some(index), has_meta),
            ZSH_META => has_meta = true,
            _ => {}
        }
    }
    (None, has_meta)
}

/// Whether the Zsh line ending at the newline `end` ends with a backslash
/// once unmetafied. Returns `None` when more bytes are needed to decide.
///
/// Only the end of the line is inspected: a run of `Meta` bytes always starts
/// at a pair boundary, because any other byte (including the newline before
/// the line) ends a pair, so its parity tells how the bytes after it decode.
fn ends_with_backslash(window: &[u8], end: usize, at_start: bool) -> Option<bool> {
    let run = meta_run_before(window, end);
    if run == end && !at_start {
        return None;
    }
    if run > 0 && (run.is_multiple_of(2) || run >= 3) {
        // Ends with a `Meta` pair, which never decodes to a backslash.
        return Some(false);
    }
    // Skip a lone trailing `Meta`, which is dropped.
    let end = end - run;
    let Some(last) = end.checked_sub(1) else {
        return Some(false);
    };
    let byte = window[last];
    if byte != b'\\' && byte != b'\\' ^ 0x20 {
        // Includes the newline before an empty line.
        return Some(false);
    }
    let run = meta_run_before(window, last);
    if run == last && !at_start {
        return None;
    }
    Some((byte == b'\\') == (run.is_multiple_of(2)))
}

/// Whether the decoded form of the Zsh line ending at the newline `end` (see
/// [`decode_zsh_line_into`]) ends with a continuation backslash. Returns
/// `None` when more bytes are needed to decide.
///
/// The raw and the unmetafied forms usually agree, which only needs the end
/// of the line; otherwise the whole line decides which form is used.
fn zsh_line_continues(window: &[u8], end: usize, at_start: bool) -> Option<bool> {
    let unmetafied = ends_with_backslash(window, end, at_start)?;
    let raw = end.checked_sub(1).is_some_and(|last| window[last] == b'\\');
    if unmetafied == raw {
        return Some(raw);
    }
    let line = last_line(&window[..end], at_start)?;
    Some(if zsh_line_is_raw(&window[line.start..end]) {
        raw
    } else {
        unmetafied
    })
}

/// Whether a Zsh history line is kept as is instead of being unmetafied:
/// it contains a `Meta` byte and is valid UTF-8, but unmetafying it is not.
fn zsh_line_is_raw(line: &[u8]) -> bool {
    line.contains(&ZSH_META)
        && std::str::from_utf8(line).is_ok()
        && std::str::from_utf8(&unmetafy(line)).is_err()
}

/// Appends the decoded form of one Zsh history line (split at newline bytes
/// of the file) to `output`: unmetafied, or the raw bytes when only they are
/// valid UTF-8 (see the module documentation).
fn decode_zsh_line_into(line: &[u8], output: &mut Vec<u8>) {
    if zsh_line_is_raw(line) {
        output.extend_from_slice(line);
    } else {
        unmetafy_into(line, output);
    }
}

/// Reverses Zsh's metafication: `Meta` followed by `b` encodes `b ^ 0x20`.
/// A trailing lone `Meta` byte is dropped.
pub fn unmetafy(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    unmetafy_into(bytes, &mut output);
    output
}

fn unmetafy_into(bytes: &[u8], output: &mut Vec<u8>) {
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
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes
        .split(|&byte| byte == b'\n')
        .filter(move |_| !bytes.is_empty())
}

/// Splits Zsh history into raw entries. Like Zsh's `readhistline`, lines are
/// split at every newline byte of the file; each line is then decoded (see
/// [`decode_zsh_line_into`]; when unmetafied, a lone `Meta` at its end is
/// dropped) and continuation lines (a trailing backslash means "the command
/// continues on the next line") are joined.
fn zsh_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut continuing = false;
    for line in lines(bytes) {
        if !continuing {
            current.clear();
        }
        decode_zsh_line_into(line, &mut current);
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

/// Splits Bash history into raw entries.
///
/// When the file uses timestamps (see [`bash_uses_timestamps`]), an entry is
/// every line between two timestamp lines (or the end of the file), joined
/// with `\n` and without leading or trailing empty lines (see
/// [`trim_bash_entry`]). Otherwise every line is an entry and timestamp lines
/// are skipped: without timestamps, the lines of a multi-line command cannot
/// be told apart from separate commands.
fn bash_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    if !bash_uses_timestamps(bytes) {
        return lines(bytes)
            .filter(|line| !is_bash_timestamp(line))
            .map(<[u8]>::to_vec)
            .collect();
    }
    let mut entries = Vec::new();
    let mut current: Vec<&[u8]> = Vec::new();
    for line in lines(bytes) {
        if is_bash_timestamp(line) {
            entries.push(current.join(&b'\n'));
            current.clear();
        } else {
            current.push(line);
        }
    }
    entries.push(current.join(&b'\n'));
    entries
        .iter()
        .map(|entry| trim_bash_entry(entry).to_vec())
        .collect()
}

/// Whether a Bash history file is read as timestamped entries: like Bash's
/// `read_history_range`, which decides it from the first line only
/// (`HIST_TIMESTAMP_START (buffer)`), its first line must be a timestamp.
///
/// Deciding from the first line keeps a file that gained timestamps later
/// (older plain lines, then `HISTTIMEFORMAT` was set) one line per entry,
/// as Bash itself reloads it, and lets the reverse reader decide with one
/// small read at the start of the file instead of reading all of it.
fn bash_uses_timestamps(bytes: &[u8]) -> bool {
    lines(bytes).next().is_some_and(is_bash_timestamp)
}

/// Strips the empty lines at both ends of a timestamped Bash entry. Bash
/// skips empty lines after a timestamp, and stores a here-document with an
/// empty line after its delimiter line, which is not part of the command a
/// user would accept again.
fn trim_bash_entry(entry: &[u8]) -> &[u8] {
    let start = entry.iter().position(|&byte| byte != b'\n');
    let end = entry.iter().rposition(|&byte| byte != b'\n');
    match (start, end) {
        (Some(start), Some(end)) => &entry[start..=end],
        _ => &[],
    }
}

/// Whether a Bash history line is a `HISTTIMEFORMAT` timestamp: `#` followed
/// only by (at least one) digit, which is what Bash writes (`#%lu`). Bash's
/// own check (`HIST_TIMESTAMP_START`) only looks at the character after the
/// `#`; requiring digits up to the end of the line also keeps lines such as
/// `#1st step` inside a multi-line command. A line of a multi-line command
/// that is exactly `#<digits>` is indistinguishable from a timestamp (for
/// Bash too) and splits the command there.
fn is_bash_timestamp(line: &[u8]) -> bool {
    line.strip_prefix(b"#")
        .is_some_and(|rest| !rest.is_empty() && rest.iter().all(u8::is_ascii_digit))
}

/// Extracts the commands of Fish history. Only `- cmd:` lines start a record;
/// the indented `when:`/`paths:` fields and any malformed line are ignored.
fn fish_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    lines(bytes)
        .filter_map(fish_command)
        .map(Cow::into_owned)
        .collect()
}

/// Decodes the command of a `- cmd: <value>` line (the space after the colon
/// is optional, as in Fish's own reader).
fn fish_command(line: &[u8]) -> Option<Cow<'_, [u8]>> {
    let value = line.strip_prefix(b"- cmd:")?;
    let value = value.strip_prefix(b" ").unwrap_or(value);
    Some(unescape_fish(value))
}

/// Reverses Fish's escaping: `\n` is a newline and `\\` a backslash; any
/// other backslash is kept literally.
fn unescape_fish(value: &[u8]) -> Cow<'_, [u8]> {
    if !value.contains(&b'\\') {
        return Cow::Borrowed(value);
    }
    let mut output = Vec::with_capacity(value.len());
    let mut iter = value.iter().copied().peekable();
    while let Some(byte) = iter.next() {
        if byte != b'\\' {
            output.push(byte);
            continue;
        }
        match iter.peek() {
            Some(b'n') => {
                iter.next();
                output.push(b'\n');
            }
            Some(b'\\') => {
                iter.next();
                output.push(b'\\');
            }
            _ => output.push(b'\\'),
        }
    }
    Cow::Owned(output)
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

    fn fish(bytes: &[u8]) -> Vec<String> {
        History::parse(bytes, HistoryFormat::Fish).into_entries()
    }

    /// Entries returned by the reverse scanner reading `chunk` bytes at a time.
    fn reverse(bytes: &[u8], format: HistoryFormat, chunk: usize) -> Vec<String> {
        let mut entries = Vec::new();
        scan_newest_first(
            &mut io::Cursor::new(bytes),
            bytes.len() as u64,
            format,
            chunk,
            |entry| {
                entries.push(entry.to_owned());
                ControlFlow::Continue(())
            },
        )
        .expect("in-memory scan");
        entries
    }

    fn assert_reverse_matches_forward(bytes: &[u8], format: HistoryFormat) {
        let mut forward = History::parse(bytes, format).into_entries();
        forward.reverse();
        for chunk in [1, 2, 3, 5, 8, 64, 1 << 20] {
            assert_eq!(
                reverse(bytes, format, chunk),
                forward,
                "{format:?}, chunk {chunk}, input {bytes:?}"
            );
        }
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
    fn keeps_raw_utf8_lines_that_unmetafying_would_corrupt() {
        // Written by another tool: `テ` (e3 83 86) contains the `Meta` byte.
        assert_eq!(
            zsh("echo 漢字テスト\n: 1710000000:0;git commit -m テ\n".as_bytes()),
            vec!["echo 漢字テスト", "git commit -m テ"]
        );
        // The same text as Zsh writes it (metafied) is unmetafied.
        assert_eq!(zsh(b"echo \xe3\x83\xa3\x86\n"), vec!["echo \u{30c6}"]);
        // Each line is decoded on its own, including continuation lines.
        assert_eq!(
            zsh(b"echo \xe3\x83\x86\\\n\xe3\x83\xa3\x86\nls\n"),
            vec!["echo テ\nテ", "ls"]
        );
        // `Ã|` is valid UTF-8, while its unmetafied form (c3 5c) is not: the
        // line is kept as is and does not continue.
        assert_eq!(zsh("Ã|\nls\n".as_bytes()), vec!["Ã|", "ls"]);
        // Lines invalid both ways are still skipped.
        let history = History::parse(b"\xe3\x83\nok\n", HistoryFormat::Zsh);
        assert_eq!(history.entries(), ["ok"]);
        assert_eq!(history.invalid_entries(), 1);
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
    fn zsh_lines_are_split_before_unmetafying() {
        // Like Zsh, lines end at newline bytes of the file: `Meta` + `*`
        // decodes to a newline inside the entry, and a lone `Meta` before a
        // newline is dropped (it cannot escape the newline).
        assert_eq!(zsh(b"a\x83*b\nc\x83\nd\n"), vec!["a\nb", "c", "d"]);
        // `Meta` + `|` decodes to a backslash, which continues the command.
        assert_eq!(zsh(b"a\x83|\nb\n"), vec!["a\nb"]);
        assert_eq!(zsh(b"a\\\x83\nb\n"), vec!["a\nb"]);
    }

    #[test]
    fn skips_bash_timestamp_lines_when_the_first_line_is_not_one() {
        // Like Bash, a file that does not start with a timestamp is read one
        // line per entry, even if timestamps were added later.
        assert_eq!(
            bash(b"ls\n#1710000000\ngit status\n#1710000001\n# a comment\n#\ncargo test\n"),
            vec!["ls", "git status", "# a comment", "#", "cargo test"]
        );
    }

    /// Written by Bash 5.3 with `shopt -s cmdhist lithist` and
    /// `HISTTIMEFORMAT='%F '` (`history -w`).
    const BASH_LITHIST: &[u8] = b"#1796423396\necho one\n#1796423396\nfor i in 1 2; do\n  echo $i\ndone\n#1796423396\ncat <<X\na\n\nb\nX\n\n#1796423396\nhistory -w\n";

    #[test]
    fn joins_timestamped_bash_multiline_commands() {
        assert_eq!(
            bash(BASH_LITHIST),
            vec![
                "echo one",
                "for i in 1 2; do\n  echo $i\ndone",
                // The trailing empty line Bash stores after a here-document
                // is dropped; empty lines inside the command are kept.
                "cat <<X\na\n\nb\nX",
                "history -w",
            ]
        );
        // Without `lithist`, Bash joins the lines with `;` and the entry is
        // a single line.
        assert_eq!(
            bash(b"#1\nfor i in 1 2; do   echo $i; done\n#2\nls\n"),
            vec!["for i in 1 2; do   echo $i; done", "ls"]
        );
        // Without timestamps the lines cannot be grouped.
        assert_eq!(
            bash(b"for i in 1 2; do\n  echo $i\ndone\n"),
            vec!["for i in 1 2; do", "  echo $i", "done"]
        );
    }

    #[test]
    fn timestamped_bash_entries_follow_the_digits_only_heuristic() {
        // Only `#` followed by digits up to the end of the line separates
        // entries; other `#` lines (comments) belong to the command.
        assert_eq!(
            bash(
                b"#1\nif true; then\n#1st step\n# note\n#\n  :\nfi\n#2\n\n\nls\n#3\n#4\n\n#5\npwd"
            ),
            vec!["if true; then\n#1st step\n# note\n#\n  :\nfi", "ls", "pwd"]
        );
        // A command line that is exactly `#<digits>` cannot be told apart
        // from a timestamp and splits the command, as it does for Bash.
        assert_eq!(bash(b"#1\necho a\n#42\necho b\n"), vec!["echo a", "echo b"]);
        // The first line decides: `#` alone or `#12x` is not a timestamp.
        assert_eq!(bash(b"#\na\n#1\nb\nc\n"), vec!["#", "a", "b", "c"]);
        assert_eq!(bash(b"#12x\na\n#1\nb\nc\n"), vec!["#12x", "a", "b", "c"]);
    }

    #[test]
    fn timestamped_bash_entries_are_validated_as_a_whole() {
        let history = History::parse(b"#1\nok\n#2\nbad\n\xff\n#3\nfine\n", HistoryFormat::Bash);
        assert_eq!(history.entries(), ["ok", "fine"]);
        assert_eq!(history.invalid_entries(), 1);
    }

    #[test]
    fn timestamp_prefix_matches_the_first_line_check() {
        let mut random = XorShift(0x0bad_cafe_dead_beef);
        let alphabet = b"#17\na ";
        for _ in 0..20_000 {
            let bytes = (0..random.below(8))
                .map(|_| alphabet[random.below(alphabet.len())])
                .collect::<Vec<_>>();
            let expected = bash_uses_timestamps(&bytes);
            assert_eq!(timestamp_prefix(&bytes, true), Some(expected), "{bytes:?}");
            for cut in 0..bytes.len() {
                let answer = timestamp_prefix(&bytes[..cut], false);
                assert!(
                    answer.is_none_or(|answer| answer == expected),
                    "{bytes:?} {cut}"
                );
            }
        }
    }

    #[test]
    fn bash_does_not_unmetafy_or_join_lines() {
        assert_eq!(bash(b"echo a\\\nb\n"), vec!["echo a\\", "b"]);
    }

    #[test]
    fn handles_empty_files_and_missing_trailing_newline() {
        assert!(zsh(b"").is_empty());
        assert!(bash(b"\n").is_empty());
        assert!(fish(b"").is_empty());
        assert_eq!(bash(b"ls\n\npwd"), vec!["ls", "pwd"]);
    }

    #[test]
    fn parses_fish_history() {
        let file = b"- cmd: git status\n  when: 1700000000\n- cmd: cd /tmp\n  when: 1700000001\n  paths:\n    - /tmp\n- cmd: echo 'a\\nb' \\\\ c\n  when: 1700000002\n";
        assert_eq!(
            fish(file),
            vec!["git status", "cd /tmp", "echo 'a\nb' \\ c"]
        );
    }

    #[test]
    fn fish_skips_malformed_lines_and_keeps_unknown_escapes() {
        let file = b"garbage\n- when: 1\n-cmd: nope\n- cmd:tight\n- cmd: \n  when: 2\n- cmd: a\\tb\\\n- cmd: caf\xc3\xa9\n- cmd: bad \xff\n";
        let history = History::parse(file, HistoryFormat::Fish);
        assert_eq!(history.entries(), ["tight", "a\\tb\\", "café"]);
        assert_eq!(history.invalid_entries(), 1);
    }

    #[test]
    fn reverse_scan_matches_forward_parse_on_examples() {
        let examples: [&[u8]; 25] = [
            b"",
            b"\n",
            b"\n\n",
            b"ls\n\npwd",
            b": 1710000000:0;for i in 1 2; do\\\n  echo $i\\\ndone\n: 1710000001:0;ls\n",
            b"ls\necho a\\\n",
            b"echo a\\\n\nls\n",
            b"echo \xc4\x83\xa3\nx\x83\n\x83\x83\ny\n",
            b"a\x83|\nb\n\x83",
            b"#1710000000\ngit status\n#1\n# c\n",
            b"- cmd: git status\n  when: 1\n  paths:\n    - /tmp\n- cmd: a\\nb\n",
            b"bad \xff\nok\n",
            // Raw (non-metafied) UTF-8 with `Meta` bytes, written by other
            // tools: `テ` is e3 83 86 and `Ã` c3 83.
            "echo 漢字テスト\nls\n: 1:0;echo テ\n".as_bytes(),
            "a テ\\\nb\nc\n".as_bytes(),
            "x\nÃ|\ny\nÃ\\\nz\n".as_bytes(),
            b"\xe3\x83\x86\\\n\xe3\x83\xa3\x86\n\xe3\x83\x86",
            // Timestamped Bash files with multi-line entries.
            BASH_LITHIST,
            b"#1",
            b"#1\n",
            b"#1\n\n",
            b"#1\n#2\n",
            b"#1\na\n\n\nb\n\n#2\n\n#3\nc",
            b"#1\nok\n#2\nbad\n\xff\n#3\nfine\n",
            b"#1\nif true; then\n#1st\n#\nfi\n#2\nls",
            b"ls\n#1\na\nb\n",
        ];
        for bytes in examples {
            for format in [HistoryFormat::Zsh, HistoryFormat::Bash, HistoryFormat::Fish] {
                assert_reverse_matches_forward(bytes, format);
            }
        }
    }

    /// Small deterministic generator so the property test needs no crate.
    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, bound: usize) -> usize {
            (self.next() % bound as u64) as usize
        }
    }

    #[test]
    fn reverse_scan_matches_forward_parse_on_random_histories() {
        // Bytes that exercise every special case: separators, continuation
        // backslashes, `Meta` pairs (including `Meta` + `|` = `\` and
        // `Meta` + `*` = `\n`), extended prefixes, Fish records and escapes,
        // Bash timestamps and invalid UTF-8.
        let pieces: [&[u8]; 22] = [
            b"\n",
            b"\n",
            b"\\",
            b"|",
            b"*",
            b"\x83",
            b"\x83",
            b"\xa3",
            b": 17:0;",
            b"- cmd: ",
            b"  when: 1",
            b"#17",
            b"#",
            b"\\n",
            b"git st",
            b"a",
            b" ",
            b"\xc4",
            b"\xff",
            b"\xc3\xa9",
            "テ".as_bytes(),
            "Ã".as_bytes(),
        ];
        let mut random = XorShift(0x2545_f491_4f6c_dd1d);
        for _ in 0..3000 {
            let mut bytes = Vec::new();
            for _ in 0..random.below(24) {
                bytes.extend_from_slice(pieces[random.below(pieces.len())]);
            }
            for format in [HistoryFormat::Zsh, HistoryFormat::Bash, HistoryFormat::Fish] {
                assert_reverse_matches_forward(&bytes, format);
            }
        }
    }

    #[test]
    fn reverse_scan_matches_forward_parse_on_random_bash_histories() {
        // Bash-specific pieces: timestamps (complete lines or split across
        // pieces), comment lines, empty lines and invalid UTF-8; half of the
        // files start with a timestamp so they are read as grouped entries.
        let pieces: [&[u8]; 14] = [
            b"\n",
            b"\n",
            b"\n#1710000000\n",
            b"#1\n",
            b"#",
            b"1",
            b"7",
            b"x",
            b"echo a",
            b"  done",
            b" ",
            b"\xff",
            "é".as_bytes(),
            b"\r",
        ];
        let mut random = XorShift(0x5851_f42d_4c95_7f2d);
        for _ in 0..5000 {
            let mut bytes = Vec::new();
            if random.below(2) == 0 {
                bytes.extend_from_slice(b"#1710000000\n");
            }
            for _ in 0..random.below(24) {
                bytes.extend_from_slice(pieces[random.below(pieces.len())]);
            }
            assert_reverse_matches_forward(&bytes, HistoryFormat::Bash);
        }
    }

    #[test]
    fn line_end_checks_match_full_decoding() {
        let mut random = XorShift(0x9e37_79b9_7f4a_7c15);
        let alphabet = [ZSH_META, b'\\', b'|', b'a', 0xa3, 0xc3, 0xe3, 0x86];
        for _ in 0..20_000 {
            let line = (0..random.below(7))
                .map(|_| alphabet[random.below(alphabet.len())])
                .collect::<Vec<_>>();
            let window = [line.as_slice(), b"\n"].concat();
            assert_eq!(
                ends_with_backslash(&window, line.len(), true),
                Some(unmetafy(&line).last() == Some(&b'\\')),
                "{line:?}"
            );
            let mut decoded = Vec::new();
            decode_zsh_line_into(&line, &mut decoded);
            assert_eq!(
                zsh_line_continues(&window, line.len(), true),
                Some(decoded.last() == Some(&b'\\')),
                "{line:?}"
            );
        }
    }

    #[test]
    fn last_newline_matches_rposition() {
        let mut random = XorShift(0x1234_5678_9abc_def1);
        for _ in 0..2000 {
            let bytes = (0..random.below(40))
                .map(|_| [b'\n', b'a', 0x8a, 0x0b, 0x09, ZSH_META][random.below(6)])
                .collect::<Vec<_>>();
            let newline = bytes.iter().rposition(|&byte| byte == b'\n');
            let line = &bytes[newline.map_or(0, |newline| newline + 1)..];
            assert_eq!(
                last_newline(&bytes),
                (newline, line.contains(&ZSH_META)),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn scan_stops_when_the_visitor_breaks() {
        let bytes = b"one\ntwo\nthree\n";
        let mut seen = Vec::new();
        scan_newest_first(
            &mut io::Cursor::new(bytes),
            bytes.len() as u64,
            HistoryFormat::Bash,
            4,
            |entry| {
                seen.push(entry.to_owned());
                if seen.len() == 2 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        )
        .unwrap();
        assert_eq!(seen, ["three", "two"]);

        let mut seen = Vec::new();
        scan_newest_first(
            &mut io::Cursor::new(BASH_LITHIST),
            BASH_LITHIST.len() as u64,
            HistoryFormat::Bash,
            4,
            |entry| {
                seen.push(entry.to_owned());
                ControlFlow::Break(())
            },
        )
        .unwrap();
        assert_eq!(seen, ["history -w"]);
    }

    #[test]
    fn reverse_scan_reads_only_the_newest_part_and_the_first_line() {
        // A reader that records which byte ranges were read.
        struct Recorder<'a> {
            inner: io::Cursor<&'a [u8]>,
            reads: Vec<(u64, usize)>,
        }
        impl Read for Recorder<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let position = self.inner.position();
                let read = self.inner.read(buf)?;
                self.reads.push((position, read));
                Ok(read)
            }
        }
        impl Seek for Recorder<'_> {
            fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
                self.inner.seek(position)
            }
        }
        let mut file = Vec::new();
        for index in 0..1000 {
            file.extend_from_slice(
                format!("#{index}\nfor x in {index}; do\n  :\ndone\n").as_bytes(),
            );
        }
        let mut reader = Recorder {
            inner: io::Cursor::new(&file),
            reads: Vec::new(),
        };
        let mut seen = Vec::new();
        scan_newest_first(
            &mut reader,
            file.len() as u64,
            HistoryFormat::Bash,
            64,
            |entry| {
                seen.push(entry.to_owned());
                ControlFlow::Break(())
            },
        )
        .unwrap();
        assert_eq!(seen, ["for x in 999; do\n  :\ndone"]);
        let total: usize = reader.reads.iter().map(|&(_, read)| read).sum();
        assert!(total <= 64 * 3, "{:?}", reader.reads);
        assert_eq!(reader.reads[0], (0, 64));
    }
}
