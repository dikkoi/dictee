use std::ops::Range;

use super::TIMESTAMP_TOLERANCE;

pub(super) struct Candidate {
    pub start: usize,
    pub end: usize,
    pub text: String,
    agreement: u32,
}

impl Candidate {
    pub fn new(start: usize, end: usize, text: String) -> Self {
        Self {
            start,
            end,
            text,
            agreement: 1,
        }
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        self.end.abs_diff(other.end) <= TIMESTAMP_TOLERANCE
            && self.start.abs_diff(other.start) <= TIMESTAMP_TOLERANCE
            && self.text.to_lowercase() == other.text.to_lowercase()
    }
}

/// Carry agreement by acoustic position instead of the index in a sliding
/// window. Require a unique match in both passes to preserve real repetitions.
pub(super) fn compare(words: &mut [Candidate], previous: &[Candidate]) {
    for index in 0..words.len() {
        let matching = |word: &Candidate| {
            let low = word.end.saturating_sub(TIMESTAMP_TOLERANCE);
            let high = word.end.saturating_add(TIMESTAMP_TOLERANCE);
            let band = previous.partition_point(|p| p.end < low)
                ..previous.partition_point(|p| p.end <= high);
            let mut matches = previous[band].iter().filter(|p| word.matches(p));
            matches.next().filter(|_| matches.next().is_none())
        };
        let Some(prior) = matching(&words[index]) else {
            continue;
        };
        let low = prior.end.saturating_sub(TIMESTAMP_TOLERANCE);
        let high = prior.end.saturating_add(TIMESTAMP_TOLERANCE);
        let band = words.partition_point(|w| w.end < low)..words.partition_point(|w| w.end <= high);
        if words[band]
            .iter()
            .filter(|word| word.matches(prior))
            .count()
            == 1
        {
            words[index].agreement = prior.agreement.saturating_add(1);
        }
    }
}

/// A verified boundary can extend a contiguous segment. After it is lost
/// the first independently stable run starts a new segment, leaving an
/// explicit hole. Recovery needs two adjacent words and at least two passes.
pub(super) fn confirmed_range(
    words: &[Candidate],
    continuation: Option<usize>,
    anchor: usize,
    safe_end: usize,
    agreement: u32,
) -> Option<Range<usize>> {
    let eligible = |word: &Candidate, passes| {
        word.end > anchor && word.end <= safe_end && word.agreement >= passes
    };
    let passes = if continuation.is_some() {
        agreement
    } else {
        agreement.max(2)
    };
    let start = match continuation {
        Some(index) => index,
        None => words.windows(2).position(|pair| {
            pair[0].start >= anchor && pair.iter().all(|word| eligible(word, passes))
        })?,
    };
    let mut end = start
        + words[start..]
            .iter()
            .take_while(|word| eligible(word, passes))
            .count();
    // Never split a group of words whose timestamps overlap at the cut.
    while end > start
        && words
            .get(end)
            .is_some_and(|next| next.start + (next.end - next.start) / 2 <= words[end - 1].end)
    {
        end -= 1;
    }
    let minimum = if continuation.is_some() { 1 } else { 2 };
    (end - start >= minimum).then_some(start..end)
}

pub(super) fn tail_is_worth_decoding(
    total: usize,
    origin: usize,
    has_hole: bool,
    boundary_verified: bool,
) -> bool {
    !has_hole && boundary_verified && origin >= total.div_ceil(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_words_confirm_after_anchor_is_lost_and_window_slides() {
        let scale = TIMESTAMP_TOLERANCE * 4;
        let word = |i, text: &str| Candidate::new(i * scale, (i + 1) * scale, text.into());
        let previous = [
            word(2, "обрыв"),
            word(3, "да"),
            word(4, "да"),
            word(5, "дальше"),
        ];
        let mut current = [word(3, "да"), word(4, "да"), word(5, "дальше")];
        compare(&mut current, &previous);
        assert_eq!(
            confirmed_range(&current, None, scale, 6 * scale, 2),
            Some(0..3)
        );
    }

    #[test]
    fn minute_regression_would_skip_speculative_work_after_stop() {
        assert!(!tail_is_worth_decoding(
            62_560,
            62_560 - 45_840,
            false,
            true
        ));
        assert!(!tail_is_worth_decoding(62_560, 59_000, true, true));
        assert!(!tail_is_worth_decoding(62_560, 59_000, false, false));
        assert!(tail_is_worth_decoding(62_560, 59_000, false, true));
    }
}
