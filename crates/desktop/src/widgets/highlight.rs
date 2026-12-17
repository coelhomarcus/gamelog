//! Match the same accent-insensitive spelling as the filters, then map to original UTF-8 bytes.
use crate::{
    format, motion,
    theme::{self, color},
};
use gpui_kit::{prelude::*, *};
use std::ops::Range;

fn ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut offsets = Vec::new();
    let mut folded = String::new();
    for (i, c) in text.char_indices() {
        let mut buf = [0; 4];
        folded.push_str(&format::fold(c.encode_utf8(&mut buf)));
        offsets.resize(folded.len(), (i, i + c.len_utf8()));
    }
    let query = format::fold(query);
    let mut matches = Vec::new();
    for word in query.split_whitespace() {
        for (start, part) in folded.match_indices(word) {
            matches.push(offsets[start].0..offsets[start + part.len() - 1].1);
        }
    }
    matches.sort_unstable_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in matches {
        if let Some(last) = merged.last_mut().filter(|r| r.end >= range.start) {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

pub fn highlight(text: String, query: &str) -> AnyElement {
    if query.trim().is_empty() {
        return text.into_any_element();
    }
    let matches = ranges(&text, query);
    if matches.is_empty() {
        return text.into_any_element();
    }
    motion::draw(move |w, cx| {
        let (_, progress) = motion::changed("matches", matches.clone(), motion::MEDIUM, w, cx);
        let t = progress.min(motion::enter("reveal-matches", motion::MEDIUM, w, cx));
        let count = matches.len() as f32;
        StyledText::new(text).with_highlights(matches.into_iter().enumerate().map(|(i, r)| {
            let strength = (t * 1.4 - 0.4 * i as f32 / count).clamp(0., 1.);
            (
                r,
                HighlightStyle {
                    background_color: Some(color(theme::GOLD).opacity(0.34 * strength)),
                    ..Default::default()
                },
            )
        }))
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::ranges;
    #[test]
    fn preserves_original_bytes_and_merges_overlapping_terms() {
        let text = "🎮 AÇÃO e Ação";
        assert_eq!(
            ranges(text, "acao çã")
                .iter()
                .map(|r| &text[r.clone()])
                .collect::<Vec<_>>(),
            ["AÇÃO", "Ação"]
        );
        assert_eq!(ranges("İcaro", "i car"), vec![0..5]);
        assert!(ranges(text, " ").is_empty());
    }
}
