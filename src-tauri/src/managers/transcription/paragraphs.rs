struct Break {
    start: usize,
    end: usize,
    chars_before: usize,
    chars_after: usize,
}

fn ends_sentence(word: &str) -> bool {
    let word = word.trim_end_matches(['"', '\'', '»', '”', '’', ')', ']', '}', '」', '』']);
    if word.ends_with(['!', '?', '。', '！', '？']) {
        return true;
    }
    let Some(stem) = word.strip_suffix('.') else {
        return false;
    };
    if stem.ends_with('.') || stem.chars().count() <= 1 && stem.chars().all(char::is_alphabetic) {
        return false;
    }
    !matches!(
        stem.to_lowercase().as_str(),
        "г" | "ул"
            | "рис"
            | "стр"
            | "им"
            | "др"
            | "см"
            | "руб"
            | "коп"
            | "mr"
            | "mrs"
            | "ms"
            | "dr"
            | "prof"
            | "e.g"
            | "i.e"
    )
}

fn format_line(line: &str, target: usize, global: bool, separator: &str, result: &mut String) {
    let mut breaks = vec![Break {
        start: 0,
        end: 0,
        chars_before: 0,
        chars_after: 0,
    }];
    let mut chars = 0;
    let mut word_start = 0;
    let mut gap = None;
    for (offset, ch) in line.char_indices() {
        if ch.is_whitespace() {
            gap.get_or_insert((offset, chars));
        } else if let Some((start, count)) = gap.take() {
            if ends_sentence(&line[word_start..start]) {
                breaks.push(Break {
                    start,
                    end: offset,
                    chars_before: count,
                    chars_after: chars,
                });
            }
            word_start = offset;
        }
        chars += 1;
    }
    breaks.push(Break {
        start: line.len(),
        end: line.len(),
        chars_before: chars,
        chars_after: chars,
    });
    let last = breaks.len() - 1;
    if last == 1 || chars <= target {
        result.push_str(line);
        return;
    }

    let mut costs = vec![0.0; last + 1];
    let mut next = vec![last; last];
    for from in (0..last).rev() {
        let mut best = f64::INFINITY;
        for to in from + 1..=last {
            let length = breaks[to].chars_before - breaks[from].chars_after;
            let ratio = length as f64 / target as f64;
            let mut cost = (ratio - 1.0).abs();
            if global {
                cost += (0.48 - ratio).max(0.0) * 3.0 + costs[to];
                if to < last {
                    cost += 0.25;
                }
            }
            if cost < best {
                best = cost;
                next[from] = to;
            }
            // Longer blocks can only add more length penalty.
            if ratio >= 1.0 && ratio - 1.0 >= best {
                break;
            }
        }
        costs[from] = best;
    }

    let mut from = 0;
    while from < last {
        let to = next[from];
        result.push_str(&line[breaks[from].end..breaks[to].start]);
        if to < last {
            result.push_str(separator);
        }
        from = to;
    }
}

pub(super) fn format(text: &str, target: usize, global: bool, separator: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            result.push('\n');
        }
        format_line(line, target, global, separator, &mut result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_avoids_short_tail_when_a_complete_block_is_close_to_target() {
        let first = "Первое предложение. ".repeat(12);
        let second = "Второе предложение. ".repeat(15);
        let text = format!("{first}{second}Вот.");
        let global = format(&text, 300, true, "\n");
        assert_eq!(global.lines().count(), 2);
        assert!(global.lines().all(|line| line.chars().count() > 120));
        assert_eq!(global.replace('\n', " "), text);
    }

    #[test]
    fn keeps_explicit_lines_and_indivisible_sentence_content() {
        let text = "См. версию v4.2 у А. Иванова. Число равно 3,14!\n\n- Первый\n- Второй";
        assert_eq!(
            format(text, 5, false, "\n"),
            text.replace("Иванова. Число", "Иванова.\nЧисло")
        );
        assert_eq!(format("", 300, true, "\n"), "");
    }

    #[test]
    fn a_custom_separator_only_changes_new_boundaries() {
        let text = "Первое. Второе.\nУже есть новая строка.";
        assert_eq!(
            format(text, 7, false, " … "),
            "Первое. … Второе.\nУже есть новая строка."
        );
        assert_eq!(
            format(text, 7, false, "\n\n"),
            "Первое.\n\nВторое.\nУже есть новая строка."
        );
    }
}
