//! What the model picker decides, without GTK: which models a search
//! matches and what a provider is called above its models.

use std::collections::HashMap;

/// Whether `query` finds a model.
///
/// Every whitespace-separated word of the query must occur, ignoring case,
/// in the model's name, its id or its provider's title, so `claude opus`
/// finds `Claude Opus 4` and `codex` finds the models under a provider
/// titled `ChatGPT Plus/Pro (Codex Subscription)`. An empty query finds
/// everything.
#[must_use]
pub fn matches(query: &str, name: &str, id: &str, provider_title: &str) -> bool {
    let haystack = format!("{name}\n{id}\n{provider_title}").to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

/// The title of a provider's group: the name Accounts shows for it, or its
/// id when omp does not list it.
#[must_use]
pub fn provider_title(provider_id: &str, names: &HashMap<String, String>) -> String {
    names
        .get(provider_id)
        .cloned()
        .unwrap_or_else(|| provider_id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_query_finds_everything() {
        assert!(matches("", "Claude Opus 4", "claude-opus-4", "Anthropic"));
        assert!(matches("  ", "x", "y", "z"));
    }

    #[test]
    fn every_word_must_match_in_any_field() {
        assert!(matches("claude opus", "Claude Opus 4", "id", "Anthropic"));
        assert!(matches(
            "OPUS anthropic",
            "Claude Opus 4",
            "id",
            "Anthropic"
        ));
        assert!(!matches("claude gpt", "Claude Opus 4", "id", "Anthropic"));
    }

    #[test]
    fn the_id_and_the_provider_title_count() {
        assert!(matches("gpt-5", "GPT Five", "gpt-5.1", "OpenAI"));
        assert!(matches("codex", "GPT Five", "gpt-5", "ChatGPT (Codex)"));
    }

    #[test]
    fn a_provider_without_a_name_keeps_its_id() {
        let names = HashMap::from([("openai-codex".to_owned(), "ChatGPT (Codex)".to_owned())]);
        assert_eq!(provider_title("openai-codex", &names), "ChatGPT (Codex)");
        assert_eq!(provider_title("local", &names), "local");
    }
}
