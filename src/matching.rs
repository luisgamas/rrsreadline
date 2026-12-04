use crate::config::MatchingMode;
use std::collections::HashSet;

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

    /// Returns up to `max_suggestions` distinct entries matching `query`,
    /// newest first. Entries equal to the query itself (under the configured
    /// case sensitivity) are never suggested: accepting them would change
    /// nothing.
    pub fn suggest(&self, entries: &[String], query: &str) -> Vec<Suggestion> {
        if query.is_empty() || self.max_suggestions == 0 {
            return Vec::new();
        }

        let normalized_query = self.normalize(query);
        let mut seen = HashSet::new();
        entries
            .iter()
            .rev()
            .filter(|entry| {
                let candidate = self.normalize(entry);
                let query = normalized_query.as_ref();
                let matches = match self.mode {
                    MatchingMode::Prefix => candidate.starts_with(query),
                    MatchingMode::Contains => candidate.contains(query),
                };
                matches && candidate != query
            })
            .filter(|entry| seen.insert(*entry))
            .take(self.max_suggestions)
            .map(|text| Suggestion { text: text.clone() })
            .collect()
    }

    fn normalize<'a>(&self, value: &'a str) -> std::borrow::Cow<'a, str> {
        if self.case_sensitive {
            std::borrow::Cow::Borrowed(value)
        } else {
            std::borrow::Cow::Owned(value.to_lowercase())
        }
    }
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

    #[test]
    fn returns_newest_matching_entries_first() {
        let matcher = Matcher::new(MatchingMode::Prefix, false, 3);
        let result = matcher.suggest(&entries(), "git");
        assert_eq!(
            result.into_iter().map(|item| item.text).collect::<Vec<_>>(),
            vec!["git status", "git diff"]
        );
    }

    #[test]
    fn applies_limit_after_removing_duplicates() {
        let entries = ["git status", "git diff", "git checkout", "git status"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let matcher = Matcher::new(MatchingMode::Prefix, false, 2);
        let result = matcher.suggest(&entries, "git");
        assert_eq!(
            result.into_iter().map(|item| item.text).collect::<Vec<_>>(),
            vec!["git status", "git checkout"]
        );
    }

    #[test]
    fn supports_contains_matching() {
        let matcher = Matcher::new(MatchingMode::Contains, false, 8);
        assert_eq!(matcher.suggest(&entries(), "TEST")[0].text, "cargo test");
    }

    fn texts(suggestions: Vec<Suggestion>) -> Vec<String> {
        suggestions.into_iter().map(|item| item.text).collect()
    }

    #[test]
    fn never_suggests_the_query_itself() {
        let entries = ["git", "git status", "GIT"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let insensitive = Matcher::new(MatchingMode::Prefix, false, 10);
        assert_eq!(
            texts(insensitive.suggest(&entries, "git")),
            vec!["git status"]
        );
        let contains = Matcher::new(MatchingMode::Contains, false, 10);
        assert_eq!(texts(contains.suggest(&entries, "Git")), vec!["git status"]);
    }

    #[test]
    fn query_exclusion_respects_case_sensitivity() {
        let entries = ["git", "GIT", "git status"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let sensitive = Matcher::new(MatchingMode::Contains, true, 10);
        assert_eq!(
            texts(sensitive.suggest(&entries, "GIT")),
            Vec::<String>::new()
        );
        assert_eq!(
            texts(sensitive.suggest(&entries, "git")),
            vec!["git status"]
        );
        let entries = ["Git", "git log"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let sensitive_prefix = Matcher::new(MatchingMode::Prefix, true, 10);
        assert_eq!(
            texts(sensitive_prefix.suggest(&entries, "git")),
            vec!["git log"]
        );
        assert_eq!(texts(sensitive_prefix.suggest(&entries, "G")), vec!["Git"]);
    }

    #[test]
    fn excluding_the_query_does_not_reduce_the_limit() {
        let entries = ["git log", "git diff", "git"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let matcher = Matcher::new(MatchingMode::Prefix, false, 2);
        assert_eq!(
            texts(matcher.suggest(&entries, "git")),
            vec!["git diff", "git log"]
        );
    }
}
