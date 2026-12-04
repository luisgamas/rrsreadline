//! Turns a query into suggestions.
//!
//! Entries are fed to a [`Collector`] newest first. In `prefix` and
//! `contains` mode the collector is full (and asks the caller to stop) as
//! soon as it holds `max_suggestions` distinct matches, so only the recent end
//! of a long history is ever read. `fuzzy` mode has to see every entry: it
//! keeps the newest occurrence of each distinct match and ranks them by match
//! quality combined with recency.

mod fuzzy;

use crate::config::MatchingMode;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::ops::ControlFlow;

pub use fuzzy::FuzzyScorer;
use fuzzy::may_lowercase_to_ascii;

/// Score subtracted per doubling of a fuzzy match's age, where the age is the
/// number of distinct, more recent matches. With this weight a match must be
/// about 2^(10/3) ≈ 10 times further back to lose a word-boundary bonus.
pub const FUZZY_AGE_WEIGHT: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub text: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Matcher {
    mode: MatchingMode,
    case_sensitive: bool,
    max_suggestions: usize,
}

impl Matcher {
    pub fn new(mode: MatchingMode, case_sensitive: bool, max_suggestions: usize) -> Self {
        Self {
            mode,
            case_sensitive,
            max_suggestions,
        }
    }

    /// Returns up to `max_suggestions` distinct entries matching `query`.
    /// `entries` are in file order (oldest first). Entries equal to the query
    /// itself (under the configured case sensitivity) are never suggested:
    /// accepting them would change nothing.
    pub fn suggest(&self, entries: &[String], query: &str) -> Vec<Suggestion> {
        let mut collector = self.collector(query);
        for entry in entries.iter().rev() {
            if collector.push(entry).is_break() {
                break;
            }
        }
        collector.finish()
    }

    /// Starts collecting suggestions for `query` from entries pushed newest
    /// first.
    pub fn collector(&self, query: &str) -> Collector {
        let folded = if self.case_sensitive {
            query.to_owned()
        } else {
            query.to_lowercase()
        };
        let fuzzy = (self.mode == MatchingMode::Fuzzy).then(|| Fuzzy {
            scorer: FuzzyScorer::new(query, self.case_sensitive),
            seen: StringSet::default(),
            best: BinaryHeap::with_capacity(self.max_suggestions.min(1024) + 1),
        });
        Collector {
            matcher: *self,
            ascii_query: folded.is_ascii(),
            query: folded,
            full: query.is_empty() || self.max_suggestions == 0,
            accept: |_| true,
            seen: HashSet::new(),
            ordered: Vec::new(),
            fuzzy,
        }
    }
}

/// Accumulates suggestions from entries pushed newest first.
#[derive(Debug)]
pub struct Collector {
    matcher: Matcher,
    /// The query, lowercased when matching is case-insensitive.
    query: String,
    ascii_query: bool,
    /// No further entry can change the result.
    full: bool,
    /// Extra condition for matching entries, checked before deduplication.
    accept: fn(&str) -> bool,
    /// `prefix`/`contains`: distinct matches so far, newest first.
    seen: HashSet<String>,
    ordered: Vec<String>,
    fuzzy: Option<Fuzzy>,
}

#[derive(Debug)]
struct Fuzzy {
    scorer: FuzzyScorer,
    /// Distinct matches so far; a match's recency rank (0 = newest) is the
    /// size of this set when it is first seen.
    seen: StringSet,
    /// The best `max_suggestions` candidates so far, worst on top.
    best: BinaryHeap<Reverse<Candidate>>,
}

/// A scored fuzzy match, ordered from worst to best: lower total first, then
/// older (higher rank) first.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    total: i64,
    rank: Reverse<usize>,
    text: String,
}

impl Collector {
    /// Only suggests matching entries for which `accept` returns true (for
    /// example, entries the output format can represent). Rejected entries
    /// do not count towards `max_suggestions`.
    pub fn with_filter(mut self, accept: fn(&str) -> bool) -> Self {
        self.accept = accept;
        self
    }

    /// Offers the next (older) entry. Returns [`ControlFlow::Break`] once the
    /// result is final, so the caller can stop reading the history.
    pub fn push(&mut self, entry: &str) -> ControlFlow<()> {
        if self.full {
            return ControlFlow::Break(());
        }
        if let Some(fuzzy) = &mut self.fuzzy {
            // Cheapest test first: most entries are rejected by the
            // subsequence check without hashing or scoring.
            if fuzzy.scorer.is_subsequence(entry)
                && !fuzzy.scorer.is_query(entry)
                && (self.accept)(entry)
                && fuzzy.seen.insert(entry)
            {
                let rank = fuzzy.seen.len() - 1;
                fuzzy.offer(entry, rank, self.matcher.max_suggestions);
            }
            return ControlFlow::Continue(());
        }
        if !self.matches_literally(entry) || !(self.accept)(entry) || self.seen.contains(entry) {
            return ControlFlow::Continue(());
        }
        self.seen.insert(entry.to_owned());
        self.ordered.push(entry.to_owned());
        if self.ordered.len() >= self.matcher.max_suggestions {
            self.full = true;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    /// Returns the suggestions in display order.
    pub fn finish(self) -> Vec<Suggestion> {
        let Some(fuzzy) = self.fuzzy else {
            return self
                .ordered
                .into_iter()
                .map(|text| Suggestion { text })
                .collect();
        };
        // Ascending order of `Reverse<Candidate>` is best first.
        fuzzy
            .best
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse(candidate)| Suggestion {
                text: candidate.text,
            })
            .collect()
    }

    /// `prefix`/`contains` test, excluding the query itself.
    fn matches_literally(&self, entry: &str) -> bool {
        let query = self.query.as_str();
        if self.matcher.case_sensitive {
            return self.literal(entry, query) && entry != query;
        }
        if self.ascii_query {
            // Allocation-free paths for the common ASCII query. They are exact
            // because only ASCII characters, U+0130 and U+212A lowercase to
            // something containing ASCII (see
            // `fuzzy::tests::only_two_non_ascii_characters_lowercase_to_ascii`).
            match self.matcher.mode {
                MatchingMode::Prefix => {
                    if let Some(matches) = ascii_prefix(entry, query) {
                        return matches;
                    }
                }
                _ if !may_lowercase_to_ascii(entry) => {
                    let (entry, query) = (entry.as_bytes(), query.as_bytes());
                    return contains_ignore_ascii_case(entry, query)
                        && !entry.eq_ignore_ascii_case(query);
                }
                _ => {}
            }
        }
        let lowercase = entry.to_lowercase();
        self.literal(&lowercase, query) && lowercase != query
    }

    fn literal(&self, entry: &str, query: &str) -> bool {
        match self.matcher.mode {
            MatchingMode::Prefix => entry.starts_with(query),
            _ => entry.contains(query),
        }
    }
}

impl Fuzzy {
    /// Scores a new distinct match and keeps it if it is among the best
    /// `limit` so far.
    fn offer(&mut self, entry: &str, rank: usize, limit: usize) {
        if let Some(Reverse(worst)) = self.best.peek()
            && self.best.len() >= limit
        {
            // Every earlier candidate is newer, so a tie loses. Skip the
            // dynamic program when even a perfect score cannot win; as the
            // age penalty only grows, this prunes almost all old matches.
            if fuzzy_total(self.scorer.max_score(), rank) <= worst.total {
                return;
            }
        }
        let Some(score) = self.scorer.score(entry) else {
            return;
        };
        let candidate = Candidate {
            total: fuzzy_total(score, rank),
            rank: Reverse(rank),
            text: entry.to_owned(),
        };
        if self.best.len() < limit {
            self.best.push(Reverse(candidate));
        } else if let Some(mut worst) = self.best.peek_mut()
            && candidate > worst.0
        {
            *worst = Reverse(candidate);
        }
    }
}

/// Final fuzzy score: match quality minus a penalty that grows with the
/// logarithm of the recency rank.
fn fuzzy_total(score: i32, rank: usize) -> i64 {
    i64::from(score) - i64::from(FUZZY_AGE_WEIGHT) * i64::from((rank + 1).ilog2())
}

/// Case-insensitive "starts with `query` and is not `query`" for a lowercase
/// ASCII `query`, or `None` when `entry` needs full Unicode lowercasing.
fn ascii_prefix(entry: &str, query: &str) -> Option<bool> {
    let bytes = entry.as_bytes();
    for (index, &wanted) in query.as_bytes().iter().enumerate() {
        let Some(&byte) = bytes.get(index) else {
            return Some(false);
        };
        if byte.is_ascii() {
            if byte.to_ascii_lowercase() != wanted {
                return Some(false);
            }
            continue;
        }
        // `index` is a character boundary: everything before it is ASCII.
        return match entry[index..].chars().next() {
            Some('\u{130}' | '\u{212a}') => None,
            // Any other non-ASCII character lowercases to non-ASCII.
            _ => Some(false),
        };
    }
    // A longer entry lowercases to something longer than the query.
    Some(bytes.len() > query.len())
}

/// Set of distinct strings stored back to back in one buffer, so adding a
/// string does not allocate (amortized). Used to deduplicate fuzzy matches,
/// which may be most of a long history.
#[derive(Debug, Default)]
struct StringSet {
    text: String,
    /// End offset in `text` of each string; it starts where the previous ends.
    ends: Vec<usize>,
    /// Hash of each string, kept for growing the table.
    hashes: Vec<u64>,
    /// Open-addressing table (linear probing) of string index + 1; 0 is
    /// empty. Its length is zero or a power of two.
    slots: Vec<usize>,
}

impl StringSet {
    fn len(&self) -> usize {
        self.ends.len()
    }

    fn get(&self, index: usize) -> &str {
        let start = index
            .checked_sub(1)
            .map_or(0, |previous| self.ends[previous]);
        &self.text[start..self.ends[index]]
    }

    /// Adds `value`; returns false if it was already present.
    fn insert(&mut self, value: &str) -> bool {
        if (self.len() + 1) * 8 > self.slots.len() * 7 {
            self.grow();
        }
        let hash = hash_str(value);
        let mask = self.slots.len() - 1;
        let mut slot = self.home(hash);
        loop {
            match self.slots[slot] {
                0 => break,
                occupied => {
                    let index = occupied - 1;
                    if self.hashes[index] == hash && self.get(index) == value {
                        return false;
                    }
                }
            }
            slot = (slot + 1) & mask;
        }
        self.text.push_str(value);
        self.ends.push(self.text.len());
        self.hashes.push(hash);
        self.slots[slot] = self.len();
        true
    }

    /// Preferred slot: the top bits of the hash, which a multiplicative hash
    /// mixes best.
    fn home(&self, hash: u64) -> usize {
        let bits = self.slots.len().trailing_zeros();
        (hash >> (64 - bits)) as usize
    }

    fn grow(&mut self) {
        let size = (self.slots.len() * 2).max(64);
        self.slots = vec![0; size];
        let mask = size - 1;
        for (index, &hash) in self.hashes.iter().enumerate() {
            let mut slot = self.home(hash);
            while self.slots[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            self.slots[slot] = index + 1;
        }
    }
}

/// FxHash-style multiply-rotate hash. The keys are the user's own history,
/// so hash flooding is not a concern.
fn hash_str(value: &str) -> u64 {
    let add =
        |hash: u64, word: u64| (hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    let bytes = value.as_bytes();
    let mut hash = add(0, bytes.len() as u64);
    let (words, rest) = bytes.as_chunks::<8>();
    for &word in words {
        hash = add(hash, u64::from_le_bytes(word));
    }
    if !rest.is_empty() {
        let mut word = [0; 8];
        word[..rest.len()].copy_from_slice(rest);
        hash = add(hash, u64::from_le_bytes(word));
    }
    hash
}

/// ASCII case-insensitive substring search; `needle` is already lowercase.
fn contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let Some(last_start) = haystack.len().checked_sub(needle.len()) else {
        return false;
    };
    let mut start = 0;
    while start <= last_start {
        let candidates = &haystack[start..=last_start];
        let found = if first.is_ascii_lowercase() {
            // `byte | 0x20` maps only the uppercase form onto `first`.
            candidates.iter().position(|&byte| byte | 0x20 == first)
        } else {
            candidates.iter().position(|&byte| byte == first)
        };
        let Some(offset) = found else {
            return false;
        };
        let at = start + offset;
        if haystack[at + 1..at + needle.len()].eq_ignore_ascii_case(rest) {
            return true;
        }
        start = at + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<String> {
        ["git status", "cargo test", "git diff", "git status"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn owned(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn texts(suggestions: Vec<Suggestion>) -> Vec<String> {
        suggestions.into_iter().map(|item| item.text).collect()
    }

    #[test]
    fn returns_newest_matching_entries_first() {
        let matcher = Matcher::new(MatchingMode::Prefix, false, 3);
        let result = matcher.suggest(&entries(), "git");
        assert_eq!(texts(result), vec!["git status", "git diff"]);
    }

    #[test]
    fn applies_limit_after_removing_duplicates() {
        let entries = owned(&["git status", "git diff", "git checkout", "git status"]);
        let matcher = Matcher::new(MatchingMode::Prefix, false, 2);
        let result = matcher.suggest(&entries, "git");
        assert_eq!(texts(result), vec!["git status", "git checkout"]);
    }

    #[test]
    fn supports_contains_matching() {
        let matcher = Matcher::new(MatchingMode::Contains, false, 8);
        assert_eq!(matcher.suggest(&entries(), "TEST")[0].text, "cargo test");
    }

    #[test]
    fn never_suggests_the_query_itself() {
        let entries = owned(&["git", "git status", "GIT"]);
        let insensitive = Matcher::new(MatchingMode::Prefix, false, 10);
        assert_eq!(
            texts(insensitive.suggest(&entries, "git")),
            vec!["git status"]
        );
        let contains = Matcher::new(MatchingMode::Contains, false, 10);
        assert_eq!(texts(contains.suggest(&entries, "Git")), vec!["git status"]);
        let fuzzy = Matcher::new(MatchingMode::Fuzzy, false, 10);
        assert_eq!(texts(fuzzy.suggest(&entries, "Git")), vec!["git status"]);
    }

    #[test]
    fn query_exclusion_respects_case_sensitivity() {
        let entries = owned(&["git", "GIT", "git status"]);
        let sensitive = Matcher::new(MatchingMode::Contains, true, 10);
        assert_eq!(
            texts(sensitive.suggest(&entries, "GIT")),
            Vec::<String>::new()
        );
        assert_eq!(
            texts(sensitive.suggest(&entries, "git")),
            vec!["git status"]
        );
        let entries = owned(&["Git", "git log"]);
        let sensitive_prefix = Matcher::new(MatchingMode::Prefix, true, 10);
        assert_eq!(
            texts(sensitive_prefix.suggest(&entries, "git")),
            vec!["git log"]
        );
        assert_eq!(texts(sensitive_prefix.suggest(&entries, "G")), vec!["Git"]);
    }

    #[test]
    fn excluding_the_query_does_not_reduce_the_limit() {
        let entries = owned(&["git log", "git diff", "git"]);
        let matcher = Matcher::new(MatchingMode::Prefix, false, 2);
        assert_eq!(
            texts(matcher.suggest(&entries, "git")),
            vec!["git diff", "git log"]
        );
    }

    #[test]
    fn empty_query_and_zero_limit_suggest_nothing() {
        for mode in [
            MatchingMode::Prefix,
            MatchingMode::Contains,
            MatchingMode::Fuzzy,
        ] {
            assert!(
                Matcher::new(mode, false, 10)
                    .suggest(&entries(), "")
                    .is_empty()
            );
            assert!(
                Matcher::new(mode, false, 0)
                    .suggest(&entries(), "g")
                    .is_empty()
            );
        }
    }

    #[test]
    fn collector_stops_once_full() {
        let matcher = Matcher::new(MatchingMode::Prefix, false, 2);
        let mut collector = matcher.collector("git");
        assert!(collector.push("git a").is_continue());
        assert!(collector.push("ls").is_continue());
        assert!(collector.push("git a").is_continue());
        assert!(collector.push("git b").is_break());
        assert!(collector.push("git c").is_break());
        assert_eq!(texts(collector.finish()), vec!["git a", "git b"]);

        // Fuzzy matching must see the whole history.
        let mut collector = Matcher::new(MatchingMode::Fuzzy, false, 1).collector("g");
        assert!(collector.push("git a").is_continue());
        assert!(collector.push("git b").is_continue());
    }

    #[test]
    fn case_insensitive_matching_handles_unicode() {
        let entries = owned(&[
            "ÉCHO Ñandú",
            "echo plain",
            "Kelvin \u{212a}m",
            "\u{130}stanbul",
        ]);
        let contains = Matcher::new(MatchingMode::Contains, false, 10);
        assert_eq!(
            texts(contains.suggest(&entries, "ñand")),
            vec!["ÉCHO Ñandú"]
        );
        assert_eq!(
            texts(contains.suggest(&entries, "écho")),
            vec!["ÉCHO Ñandú"]
        );
        // U+212A KELVIN SIGN lowercases to an ASCII "k".
        assert_eq!(
            texts(contains.suggest(&entries, "km")),
            vec!["Kelvin \u{212a}m"]
        );
        // U+0130 lowercases to "i" followed by U+0307.
        let prefix = Matcher::new(MatchingMode::Prefix, false, 10);
        assert_eq!(texts(prefix.suggest(&entries, "i")), vec!["\u{130}stanbul"]);
        assert_eq!(texts(prefix.suggest(&entries, "ECHO")), vec!["echo plain"]);
    }

    #[test]
    fn ascii_prefix_is_exact() {
        assert_eq!(ascii_prefix("Git status", "git"), Some(true));
        assert_eq!(ascii_prefix("GIT", "git"), Some(false));
        assert_eq!(ascii_prefix("gi", "git"), Some(false));
        assert_eq!(ascii_prefix("gix", "git"), Some(false));
        assert_eq!(ascii_prefix("gí", "gi"), Some(false));
        assert_eq!(ascii_prefix("git ñ", "git"), Some(true));
        assert_eq!(ascii_prefix("\u{130}x", "i"), None);
        assert_eq!(ascii_prefix("\u{212a}m", "k"), None);
    }

    #[test]
    fn literal_fast_paths_agree_with_unicode_lowercasing() {
        let entries = [
            "git status",
            "GIT",
            "git",
            "Gİt",
            "\u{130}",
            "i\u{307}",
            "\u{212a}",
            "k",
            "ÉCHO é",
            "echo É",
            "git ñ",
            "ñgit",
            "x git",
            "x GİT y",
            "",
        ];
        let queries = ["git", "i", "k", "é", "echo", "gi", "ñ", "x g", "i\u{307}"];
        for mode in [MatchingMode::Prefix, MatchingMode::Contains] {
            for query in queries {
                let collector = Matcher::new(mode, false, 10).collector(query);
                for entry in entries {
                    let lowercase = entry.to_lowercase();
                    let folded = query.to_lowercase();
                    let expected = match mode {
                        MatchingMode::Prefix => lowercase.starts_with(&folded),
                        _ => lowercase.contains(&folded),
                    } && lowercase != folded;
                    assert_eq!(
                        collector.matches_literally(entry),
                        expected,
                        "{mode:?} {query:?} {entry:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn filter_rejections_do_not_use_up_the_limit() {
        let entries = owned(&["git a", "git\nb", "git c"]);
        for mode in [
            MatchingMode::Prefix,
            MatchingMode::Contains,
            MatchingMode::Fuzzy,
        ] {
            let mut collector = Matcher::new(mode, false, 2)
                .collector("git")
                .with_filter(|entry| !entry.contains('\n'));
            for entry in entries.iter().rev() {
                if collector.push(entry).is_break() {
                    break;
                }
            }
            assert_eq!(
                texts(collector.finish()),
                vec!["git c", "git a"],
                "{mode:?}"
            );
        }
    }

    #[test]
    fn ascii_substring_search() {
        assert!(contains_ignore_ascii_case(b"Cargo TEST x", b"test"));
        assert!(contains_ignore_ascii_case(b"abc", b""));
        assert!(!contains_ignore_ascii_case(b"ab", b"abc"));
        assert!(contains_ignore_ascii_case(b"aab", b"ab"));
        assert!(!contains_ignore_ascii_case(b"a-b", b"ab"));
        assert!(contains_ignore_ascii_case(b"x-1 -2", b"-2"));
        assert!(contains_ignore_ascii_case(b"AB", b"ab"));
        assert!(!contains_ignore_ascii_case(b"a@", b"a`"));
        assert!(!contains_ignore_ascii_case(b"x", b"xy"));
        // Exhaustive check against a naive search over a small alphabet.
        let alphabet = b"aAb-@`";
        for length in 0..6 {
            for code in 0..alphabet.len().pow(length) {
                let haystack = (0..length)
                    .map(|position| alphabet[code / alphabet.len().pow(position) % alphabet.len()])
                    .collect::<Vec<_>>();
                for needle in [&b"a"[..], b"ab", b"-", b"a-", b"`", b"@a"] {
                    let expected = haystack
                        .to_ascii_lowercase()
                        .windows(needle.len())
                        .any(|window| window == needle);
                    assert_eq!(
                        contains_ignore_ascii_case(&haystack, needle),
                        expected,
                        "{haystack:?} {needle:?}"
                    );
                }
            }
        }
    }

    fn fuzzy(entries: &[&str], query: &str, limit: usize) -> Vec<String> {
        texts(Matcher::new(MatchingMode::Fuzzy, false, limit).suggest(&owned(entries), query))
    }

    #[test]
    fn fuzzy_ranks_by_match_quality() {
        // Oldest first. Quality for "gp": "git push" 49 (g at the start, p at
        // a word start), "grep pattern" 48 (p at a word start, longer gap),
        // "gimp" 40 (p mid-word). The weak match is last although it is the
        // newest entry.
        let entries = ["git push", "grep pattern", "gimp", "ls"];
        assert_eq!(
            fuzzy(&entries, "gp", 10),
            vec!["git push", "grep pattern", "gimp"]
        );
    }

    #[test]
    fn fuzzy_prefers_recent_entries_among_equal_matches() {
        // All three score 49; ties (after the age penalty) keep recency order.
        let entries = ["git stash", "git status", "git show"];
        assert_eq!(
            fuzzy(&entries, "gs", 10),
            vec!["git show", "git status", "git stash"]
        );
    }

    #[test]
    fn fuzzy_deduplicates_and_limits_after_deduplication() {
        let entries = ["git status", "git stash", "git status", "gs", "git status"];
        assert_eq!(fuzzy(&entries, "gs", 2), vec!["git status", "git stash"]);
        assert_eq!(fuzzy(&entries, "gs", 10), vec!["git status", "git stash"]);
        assert_eq!(fuzzy(&entries, "gs", 1), vec!["git status"]);
    }

    #[test]
    fn fuzzy_balances_quality_and_recency() {
        // A clearly better match beats newer weak ones: "cargo test" scores
        // 92 at rank 2 (92 - 3), the others 83 and 77 - 3.
        let entries = ["cargo test", "cat a/e/s/t.txt", "tree --exclude st t"];
        assert_eq!(
            fuzzy(&entries, "test", 10),
            vec!["cargo test", "tree --exclude st t", "cat a/e/s/t.txt"]
        );
        // A small quality difference loses to recency: "git status" (49)
        // vs "grep s" (48).
        assert_eq!(
            fuzzy(&["git status", "grep s"], "gs", 10),
            vec!["grep s", "git status"]
        );
        assert_eq!(
            fuzzy(&["grep s", "git status"], "gs", 10),
            vec!["git status", "grep s"]
        );
    }

    #[test]
    fn fuzzy_respects_case_sensitivity() {
        let entries = owned(&["Git Status", "git status"]);
        let sensitive = Matcher::new(MatchingMode::Fuzzy, true, 10);
        assert_eq!(texts(sensitive.suggest(&entries, "GS")), vec!["Git Status"]);
        let insensitive = Matcher::new(MatchingMode::Fuzzy, false, 10);
        assert_eq!(
            texts(insensitive.suggest(&entries, "GS")),
            vec!["git status", "Git Status"]
        );
    }

    /// Reference fuzzy ranking without pruning or heaps.
    fn fuzzy_reference(entries: &[String], query: &str, limit: usize) -> Vec<String> {
        let mut scorer = FuzzyScorer::new(query, false);
        let mut seen = HashSet::new();
        let mut ranked = Vec::new();
        for entry in entries.iter().rev() {
            if seen.contains(entry) || scorer.is_query(entry) {
                continue;
            }
            if let Some(score) = scorer.score(entry) {
                let rank = seen.len();
                seen.insert(entry.clone());
                ranked.push((fuzzy_total(score, rank), rank, entry.clone()));
            }
        }
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        ranked
            .into_iter()
            .take(limit)
            .map(|(_, _, text)| text)
            .collect()
    }

    #[test]
    fn fuzzy_pruning_matches_the_reference_ranking() {
        let words = [
            "git", "status", "gst", "go", "test", "cargo", "s", "t", "g", "x", "-", "/", "Gs",
        ];
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        for _ in 0..300 {
            let entries = (0..next(400))
                .map(|_| {
                    (0..1 + next(4))
                        .map(|_| words[next(words.len())])
                        .collect::<Vec<_>>()
                        .join(if next(2) == 0 { " " } else { "" })
                })
                .collect::<Vec<_>>();
            for query in ["gs", "gst", "t", "git s", "xg"] {
                for limit in [1, 3, 10] {
                    let matcher = Matcher::new(MatchingMode::Fuzzy, false, limit);
                    assert_eq!(
                        texts(matcher.suggest(&entries, query)),
                        fuzzy_reference(&entries, query, limit),
                        "{query:?} {limit}"
                    );
                }
            }
        }
    }

    #[test]
    fn string_set_is_exact() {
        let mut set = StringSet::default();
        let mut reference = HashSet::new();
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..5000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let value = format!("v{}", state % 700);
            assert_eq!(
                set.insert(&value),
                reference.insert(value.clone()),
                "{value}"
            );
            assert_eq!(set.len(), reference.len());
        }
        assert!(set.insert(""));
        assert!(!set.insert(""));
        assert!(set.insert("\0"));
        assert!(set.insert("ñ"));
        for index in 0..set.len() {
            let value = set.get(index).to_owned();
            assert!(!set.insert(&value));
        }
    }

    #[test]
    fn age_penalty_grows_logarithmically() {
        assert_eq!(fuzzy_total(50, 0), 50);
        assert_eq!(fuzzy_total(50, 1), 47);
        assert_eq!(fuzzy_total(50, 2), 47);
        assert_eq!(fuzzy_total(50, 3), 44);
        assert_eq!(fuzzy_total(50, 1023), 50 - 30);
    }
}
