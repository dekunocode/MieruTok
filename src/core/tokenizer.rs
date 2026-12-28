/// Estimates character count and LLM token count offline using script-weighted heuristics.
///
/// - ASCII characters (code, English prose, JSON): ~4 chars/token (0.25 tokens/char)
/// - CJK / Kana / Fullwidth characters: ~1.33 chars/token (0.75 tokens/char)
/// - Other Unicode characters: ~1.67 chars/token (0.60 tokens/char)
pub fn estimate_chars_and_tokens(text: &str) -> (u64, u64) {
    let mut chars: u64 = 0;
    let mut weighted: f64 = 0.0;

    for ch in text.chars() {
        chars += 1;
        if ch.is_ascii() {
            weighted += 0.25;
        } else if is_cjk_or_kana(ch) {
            weighted += 0.75;
        } else {
            weighted += 0.60;
        }
    }

    let tokens = if chars == 0 {
        0
    } else {
        weighted.ceil().max(1.0) as u64
    };
    (chars, tokens)
}

fn is_cjk_or_kana(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303F // CJK Symbols and Punctuation
        | 0x3040..=0x309F // Hiragana
        | 0x30A0..=0x30FF // Katakana
        | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0xFF00..=0xFFEF // Halfwidth and Fullwidth Forms
    )
}
