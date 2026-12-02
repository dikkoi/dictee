use transcribe_cpp::{Transcript, Word};

pub(super) fn timed_words(transcript: &mut Transcript) -> Vec<Word> {
    if !transcript.words.is_empty() {
        return std::mem::take(&mut transcript.words);
    }

    // GigaAM's SentencePiece tokens carry timestamps but the engine does
    // not produce word rows. The leading marker starts a new word.
    let mut words: Vec<Word> = Vec::new();
    for token in &transcript.tokens {
        if let Some(text) = token.text.strip_prefix('▁') {
            if text.is_empty() {
                return Vec::new();
            }
            words.push(Word {
                text: text.to_owned(),
                t0_ms: token.t0_ms,
                t1_ms: token.t1_ms,
                ..Word::default()
            });
        } else if let Some(word) = words.last_mut() {
            word.text.push_str(&token.text);
            word.t1_ms = token.t1_ms;
        } else {
            return Vec::new();
        }
    }
    if words
        .iter()
        .map(|word| word.text.as_str())
        .eq(transcript.text.split_whitespace())
    {
        words
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use transcribe_cpp::Token;

    fn fixture(text: &str) -> Transcript {
        Transcript {
            text: text.into(),
            tokens: ["▁Да", ",", "▁да", "."]
                .into_iter()
                .enumerate()
                .map(|(index, text)| Token {
                    text: text.into(),
                    t0_ms: index as i64 * 40,
                    t1_ms: (index as i64 + 1) * 40,
                    ..Token::default()
                })
                .collect(),
            ..Transcript::default()
        }
    }

    #[test]
    fn sentencepiece_words_preserve_repetitions_and_punctuation() {
        let words = timed_words(&mut fixture("Да, да."));
        assert_eq!(words.len(), 2);
        assert_eq!(
            (&*words[0].text, words[0].t0_ms, words[0].t1_ms),
            ("Да,", 0, 80)
        );
        assert_eq!(
            (&*words[1].text, words[1].t0_ms, words[1].t1_ms),
            ("да.", 80, 160)
        );
    }

    #[test]
    fn token_rows_that_disagree_with_display_text_are_not_used() {
        assert!(timed_words(&mut fixture("Да.")).is_empty());
    }
}
