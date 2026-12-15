use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

/// Original byte offsets. Only the literal is ASCII, boundaries use Unicode word characters.
pub fn ultracode_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(?i-u:ultracode)\b").expect("valid keyword"));
    WORD.find_iter(text).map(|m| m.range())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ultracode_preserves_paste_offsets_and_case() {
        let text = "🌈ultracode!\nPlease UltraCode this. ULTRACODE.";
        let hits: Vec<_> = ultracode_ranges(text).map(|r| &text[r]).collect();
        assert_eq!(hits, ["ultracode", "UltraCode", "ULTRACODE"]);
    }

    #[test]
    fn ultracode_requires_unicode_word_boundaries() {
        for text in [
            "ultracoder",
            "my_ultracode",
            "éultracode",
            "ultracode猫",
            "ultracode\u{301}",
            "ultracode2",
            "ultracod",
        ] {
            assert_eq!(ultracode_ranges(text).next(), None, "{text}");
        }
    }
}
