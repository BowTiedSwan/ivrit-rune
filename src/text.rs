//! Byte ranges preserve Unicode shaping and bidi layout: never reverse Hebrew characters.
pub fn word_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut result = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        let is_word = c.is_alphabetic() || ('\u{0591}'..='\u{05c7}').contains(&c)
            || (start.is_some() && matches!(c, '\'' | '׳' | '״'));
        if is_word {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            result.push((s, i));
        }
    }
    if let Some(s) = start { result.push((s, text.len())); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn niqqud_punctuation_and_bidi_text_keep_valid_byte_ranges() {
        let text = "שָׁלוֹם, עולם! API חדש.";
        let words: Vec<_> = word_ranges(text).into_iter().map(|(a,b)| &text[a..b]).collect();
        assert_eq!(words, ["שָׁלוֹם", "עולם", "API", "חדש"]);
    }
}
