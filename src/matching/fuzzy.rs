//! Fuzzy (subsequence) scoring.
//!
//! Every query character must appear in the candidate in order. Among all
//! such alignments the scorer finds the best one with a small dynamic program
//! (`O(candidate length × query length)`), in the spirit of fzf's algorithm:
//!
//! - every matched character scores [`MATCH`];
//! - a match at the start of the command gets [`BONUS_START`], right after
//!   whitespace [`BONUS_WHITESPACE`], after punctuation such as `/`, `-` or
//!   `.` [`BONUS_DELIMITER`], and at a camelCase or letter-to-digit change
//!   [`BONUS_CAMEL`];
//! - a match right after the previous one adds [`BONUS_CONSECUTIVE`];
//! - skipped characters between two matches cost [`GAP_OPEN`] for the first
//!   one and [`GAP_EXTEND`] for each additional one. Characters before the
//!   first match or after the last one are free.

/// Score of every matched character.
pub const MATCH: i32 = 16;
/// Match on the first character of the command.
pub const BONUS_START: i32 = 12;
/// Match on the first character after whitespace.
pub const BONUS_WHITESPACE: i32 = 10;
/// Match on the first alphanumeric character after punctuation.
pub const BONUS_DELIMITER: i32 = 8;
/// Match on an uppercase letter after a lowercase one, or on a digit after a
/// letter.
pub const BONUS_CAMEL: i32 = 6;
/// Match immediately after the previous matched character.
pub const BONUS_CONSECUTIVE: i32 = 6;
/// Cost of the first skipped character between two matches.
pub const GAP_OPEN: i32 = 3;
/// Cost of every further skipped character in the same gap.
pub const GAP_EXTEND: i32 = 1;

const NONE: i32 = i32::MIN / 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Whitespace,
    Punctuation,
    Lower,
    Upper,
    Digit,
    Other,
}

fn class(character: char) -> Class {
    if character.is_whitespace() {
        Class::Whitespace
    } else if character.is_ascii_punctuation() {
        Class::Punctuation
    } else if character.is_lowercase() {
        Class::Lower
    } else if character.is_uppercase() {
        Class::Upper
    } else if character.is_numeric() {
        Class::Digit
    } else {
        Class::Other
    }
}

fn bonus(previous: Option<Class>, current: Class) -> i32 {
    match (previous, current) {
        (_, Class::Whitespace) => 0,
        (None, _) => BONUS_START,
        (Some(Class::Whitespace), _) => BONUS_WHITESPACE,
        (Some(Class::Punctuation), Class::Punctuation) => 0,
        (Some(Class::Punctuation), _) => BONUS_DELIMITER,
        (Some(Class::Lower), Class::Upper) => BONUS_CAMEL,
        (Some(Class::Lower | Class::Upper | Class::Other), Class::Digit) => BONUS_CAMEL,
        _ => 0,
    }
}

/// Scores candidates against one query, reusing its buffers between calls.
#[derive(Debug, Clone)]
pub struct FuzzyScorer {
    case_sensitive: bool,
    /// Query characters, folded when matching is case-insensitive.
    query: Vec<char>,
    query_is_ascii: bool,
    /// The query as bytes when it is ASCII.
    query_bytes: Vec<u8>,
    text: Vec<char>,
    bonuses: Vec<i32>,
    previous: Vec<i32>,
    current: Vec<i32>,
}

impl FuzzyScorer {
    pub fn new(query: &str, case_sensitive: bool) -> Self {
        let query = query
            .chars()
            .map(|character| fold(character, case_sensitive))
            .collect::<Vec<_>>();
        let query_is_ascii = query.iter().all(char::is_ascii);
        Self {
            case_sensitive,
            query_is_ascii,
            query_bytes: if query_is_ascii {
                query.iter().map(|&character| character as u8).collect()
            } else {
                query.iter().map(|_| 0).collect()
            },
            query,
            text: Vec::new(),
            bonuses: Vec::new(),
            previous: Vec::new(),
            current: Vec::new(),
        }
    }

    /// An upper bound of [`FuzzyScorer::score`] for this query: every
    /// character matched with the largest bonus, consecutively.
    pub fn max_score(&self) -> i32 {
        let length = i32::try_from(self.query.len()).unwrap_or(i32::MAX / 64);
        let next = BONUS_WHITESPACE.max(BONUS_DELIMITER).max(BONUS_CAMEL) + BONUS_CONSECUTIVE;
        length * MATCH + BONUS_START + (length - 1).max(0) * next
    }

    /// Whether `candidate` is equal to the query under the configured case
    /// sensitivity.
    pub fn is_query(&self, candidate: &str) -> bool {
        let mut characters = candidate.chars();
        self.query.iter().all(|&expected| {
            characters.next().map(|c| fold(c, self.case_sensitive)) == Some(expected)
        }) && characters.next().is_none()
    }

    /// Returns the best alignment score, or `None` when the query is not a
    /// subsequence of `candidate`.
    pub fn score(&mut self, candidate: &str) -> Option<i32> {
        if self.query.is_empty() || !self.is_subsequence(candidate) {
            return None;
        }
        self.text.clear();
        self.text.extend(candidate.chars());
        self.bonuses.clear();
        let mut previous = None;
        for &character in &self.text {
            let current = class(character);
            self.bonuses.push(bonus(previous, current));
            previous = Some(current);
        }
        for character in &mut self.text {
            *character = fold(*character, self.case_sensitive);
        }

        let length = self.text.len();
        self.previous.clear();
        self.previous.resize(length, NONE);
        self.current.clear();
        self.current.resize(length, NONE);
        for (index, &character) in self.text.iter().enumerate() {
            if character == self.query[0] {
                self.previous[index] = MATCH + self.bonuses[index];
            }
        }
        for row in 1..self.query.len() {
            let wanted = self.query[row];
            // Best score of the previous row followed by a gap ending just
            // before `index`.
            let mut gap = NONE;
            self.current.fill(NONE);
            for index in row..length {
                if index >= 2 {
                    gap = (gap - GAP_EXTEND)
                        .max(self.previous[index - 2] - GAP_OPEN)
                        .max(NONE);
                }
                if self.text[index] != wanted {
                    continue;
                }
                let consecutive = self.previous[index - 1] + BONUS_CONSECUTIVE;
                let best = consecutive.max(gap);
                if best > NONE / 2 {
                    self.current[index] = best + MATCH + self.bonuses[index];
                }
            }
            std::mem::swap(&mut self.previous, &mut self.current);
        }
        self.previous
            .iter()
            .copied()
            .filter(|&score| score > NONE / 2)
            .max()
    }

    /// Whether the query is a subsequence of `candidate` (a cheap test that
    /// [`FuzzyScorer::score`] also performs).
    pub fn is_subsequence(&self, candidate: &str) -> bool {
        if self.query.is_empty() {
            return false;
        }
        if !self.query_is_ascii {
            return self.is_char_subsequence(candidate);
        }
        // For an ASCII query, searching the bytes is exact: non-ASCII bytes
        // never match. The only exception is a candidate with one of the two
        // characters that fold to ASCII (U+0130, U+212A), which is rare and
        // only matters when the byte search fails.
        self.is_byte_subsequence(candidate.as_bytes())
            || (!self.case_sensitive
                && may_lowercase_to_ascii(candidate)
                && self.is_char_subsequence(candidate))
    }

    /// Searches each (ASCII) query byte after the previous match.
    fn is_byte_subsequence(&self, mut bytes: &[u8]) -> bool {
        for &wanted in &self.query_bytes {
            let found = if !self.case_sensitive && wanted.is_ascii_lowercase() {
                // `byte | 0x20` maps only the uppercase form onto `wanted`.
                bytes.iter().position(|&byte| byte | 0x20 == wanted)
            } else {
                bytes.iter().position(|&byte| byte == wanted)
            };
            match found {
                Some(index) => bytes = &bytes[index + 1..],
                None => return false,
            }
        }
        true
    }

    fn is_char_subsequence(&self, candidate: &str) -> bool {
        let mut wanted = self.query.iter().peekable();
        for character in candidate.chars() {
            if wanted.peek() == Some(&&fold(character, self.case_sensitive)) {
                wanted.next();
            }
        }
        wanted.peek().is_none()
    }
}

/// Whether `text` contains a non-ASCII character whose lowercase form
/// contains ASCII: U+0130 (`İ`, lowercase `i̇`) or U+212A (Kelvin sign,
/// lowercase `k`). These are the only two such characters.
pub(crate) fn may_lowercase_to_ascii(text: &str) -> bool {
    !text.is_ascii() && (text.contains('\u{130}') || text.contains('\u{212a}'))
}

/// Case folding used by fuzzy matching: the first character of the Unicode
/// lowercase mapping (so `İ` folds to `i`).
fn fold(character: char, case_sensitive: bool) -> char {
    if case_sensitive {
        character
    } else if character.is_ascii() {
        character.to_ascii_lowercase()
    } else {
        character.to_lowercase().next().unwrap_or(character)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, candidate: &str) -> Option<i32> {
        FuzzyScorer::new(query, false).score(candidate)
    }

    /// Exhaustive reference: tries every alignment of `query` in `candidate`.
    fn brute_force(query: &str, candidate: &str) -> Option<i32> {
        fn search(
            query: &[char],
            text: &[char],
            bonuses: &[i32],
            from: usize,
            last: Option<usize>,
        ) -> Option<i32> {
            let Some((&wanted, rest)) = query.split_first() else {
                return Some(0);
            };
            (from..text.len())
                .filter(|&index| text[index] == wanted)
                .filter_map(|index| {
                    let link = match last {
                        None => 0,
                        Some(last) if last + 1 == index => BONUS_CONSECUTIVE,
                        Some(last) => -GAP_OPEN - GAP_EXTEND * (index - last - 2) as i32,
                    };
                    let tail = search(rest, text, bonuses, index + 1, Some(index))?;
                    Some(MATCH + bonuses[index] + link + tail)
                })
                .max()
        }
        let original = candidate.chars().collect::<Vec<_>>();
        let mut previous = None;
        let bonuses = original
            .iter()
            .map(|&character| {
                let current = class(character);
                let value = bonus(previous, current);
                previous = Some(current);
                value
            })
            .collect::<Vec<_>>();
        let text = original
            .iter()
            .map(|&character| fold(character, false))
            .collect::<Vec<_>>();
        let query = query.chars().map(|c| fold(c, false)).collect::<Vec<_>>();
        if query.is_empty() {
            return None;
        }
        search(&query, &text, &bonuses, 0, None)
    }

    #[test]
    fn max_score_is_an_upper_bound() {
        for query in ["g", "gs", "test", "a b", "/b"] {
            let mut scorer = FuzzyScorer::new(query, false);
            for candidate in [
                "g",
                "gs",
                "test",
                "a b",
                "/b",
                "a /b",
                "g s",
                "Gs",
                "git status",
                "x/b/b",
                "a  b",
            ] {
                if let Some(score) = scorer.score(candidate) {
                    assert!(score <= scorer.max_score(), "{query:?} {candidate:?}");
                }
            }
        }
        // Reached by an exact match at the start of a single character.
        assert_eq!(
            FuzzyScorer::new("g", false).max_score(),
            score("g", "g").unwrap()
        );
    }

    #[test]
    fn dynamic_program_finds_the_optimal_alignment() {
        let candidates = [
            "cargo test",
            "cat a/e/s/t.txt",
            "the east star",
            "tree --exclude st t",
            "gcc -o out main.c",
            "git checkout main",
            "grep -c foo",
            "fooBar_baz-qux9 ab ba",
            "ssss tttt sts",
        ];
        let queries = [
            "test", "gco", "t", "st", "sts", "ab", "ba", "fbq", "o", "xyz",
        ];
        for candidate in candidates {
            for query in queries {
                assert_eq!(
                    score(query, candidate),
                    brute_force(query, candidate),
                    "{query:?} in {candidate:?}"
                );
            }
        }
    }

    #[test]
    fn requires_an_ordered_subsequence() {
        assert!(score("gst", "git status").is_some());
        assert!(score("gts", "git status").is_some());
        assert!(score("stg", "git status").is_none());
        assert!(score("x", "git status").is_none());
        assert!(score("", "git").is_none());
    }

    #[test]
    fn scores_follow_the_documented_weights() {
        // g (start) + i, t consecutive.
        assert_eq!(
            score("git", "git"),
            Some(3 * MATCH + BONUS_START + 2 * BONUS_CONSECUTIVE)
        );
        // g at the start, then "s" after a 3-character gap ("it "), at a
        // word boundary, then "t" consecutive.
        assert_eq!(
            score("gst", "git status"),
            Some(
                3 * MATCH + BONUS_START - GAP_OPEN - 2 * GAP_EXTEND
                    + BONUS_WHITESPACE
                    + BONUS_CONSECUTIVE
            )
        );
        // camelCase and delimiter bonuses.
        assert_eq!(score("b", "fooBar"), Some(MATCH + BONUS_CAMEL));
        assert_eq!(score("b", "foo/bar"), Some(MATCH + BONUS_DELIMITER));
        assert_eq!(score("b", "foobar"), Some(MATCH));
    }

    #[test]
    fn finds_the_best_alignment_not_the_first() {
        // The first "t" is mid-word; the best alignment uses "test" at the
        // word boundary.
        let greedy_trap = score("test", "cat tests/test.rs").unwrap();
        assert_eq!(
            greedy_trap,
            4 * MATCH + BONUS_WHITESPACE + 3 * BONUS_CONSECUTIVE
        );
    }

    #[test]
    fn contiguous_and_boundary_matches_rank_higher() {
        assert!(score("test", "cargo test") > score("test", "the east station"));
        assert!(score("gp", "git push") > score("gp", "grep x"));
        assert!(score("make", "make build") > score("make", "cmake build"));
        assert!(score("ab", "a b") > score("ab", "a----b"));
    }

    #[test]
    fn respects_case_sensitivity() {
        assert!(FuzzyScorer::new("GS", true).score("git status").is_none());
        assert!(FuzzyScorer::new("gs", true).score("Git Status").is_none());
        assert!(FuzzyScorer::new("GS", false).score("git status").is_some());
        assert!(FuzzyScorer::new("ñú", false).score("ÑANDÚ").is_some());
        assert!(FuzzyScorer::new("ñú", true).score("ÑANDÚ").is_none());
        assert!(FuzzyScorer::new("i", false).score("İ").is_some());
    }

    #[test]
    fn handles_non_ascii_candidates() {
        assert_eq!(
            score("日本", "echo 日本"),
            Some(2 * MATCH + BONUS_WHITESPACE + BONUS_CONSECUTIVE)
        );
        assert!(score("cafe", "café").is_none());
        assert!(score("caf", "café").is_some());
    }

    #[test]
    fn only_two_non_ascii_characters_lowercase_to_ascii() {
        let found = (0x80..=0x10ffff_u32)
            .filter_map(char::from_u32)
            .filter(|character| character.to_lowercase().any(|lower| lower.is_ascii()))
            .collect::<Vec<_>>();
        assert_eq!(found, vec!['\u{130}', '\u{212a}']);
        assert!(may_lowercase_to_ascii("x\u{130}"));
        assert!(may_lowercase_to_ascii("\u{212a}"));
        assert!(!may_lowercase_to_ascii("café … 日本"));
    }

    #[test]
    fn subsequence_fast_path_handles_folding_to_ascii() {
        assert!(
            FuzzyScorer::new("ik", false)
                .score("\u{130}\u{212a}")
                .is_some()
        );
        assert!(
            FuzzyScorer::new("ik", true)
                .score("\u{130}\u{212a}")
                .is_none()
        );
        assert!(FuzzyScorer::new("ce", false).score("café").is_none());
    }

    #[test]
    fn recognizes_the_query_itself() {
        let scorer = FuzzyScorer::new("Git", false);
        assert!(scorer.is_query("git"));
        assert!(scorer.is_query("GIT"));
        assert!(!scorer.is_query("gi"));
        assert!(!scorer.is_query("gits"));
        assert!(!FuzzyScorer::new("Git", true).is_query("git"));
    }
}
