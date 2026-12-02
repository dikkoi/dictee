fn word_key(word: &str) -> String {
    word.trim_matches(|c| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ';' | ':' | '…' | '«' | '»' | '"' | '(' | ')'
        )
    })
    .to_lowercase()
}

/// Match a sent prefix in order; ambiguous rewrites need manual handling.
pub(super) fn unsent<'a>(sent: &str, complete: &'a str) -> Option<&'a str> {
    let mut remaining = complete.trim_start();
    for expected in sent.split_whitespace() {
        let end = remaining
            .find(char::is_whitespace)
            .unwrap_or(remaining.len());
        let (word, rest) = remaining.split_at(end);
        if word.is_empty() || (word != expected && word_key(word) != word_key(expected)) {
            return None;
        }
        remaining = rest.trim_start();
    }
    Some(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_tail_excludes_only_already_sent_words() {
        assert_eq!(
            unsent("Да, да", "Да, да, да. Продолжаю."),
            Some("да. Продолжаю.")
        );
        assert_eq!(unsent("", "  Первое слово"), Some("Первое слово"));
        assert_eq!(unsent("Закончили", "Закончили."), Some(""));
    }

    #[test]
    fn rewritten_prefix_is_not_resent() {
        assert_eq!(unsent("Первая часть", "Другая часть и хвост"), None);
        assert_eq!(unsent("Первая часть", "Первая"), None);
        assert_eq!(unsent("C++", "C или Java"), None);
    }
}
