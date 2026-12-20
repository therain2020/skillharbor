//! Deterministic tokenizer for ASCII words and CJK text (chars + bigrams).

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
    )
}

fn push_ascii(buf: &mut String, out: &mut Vec<String>) {
    if buf.len() >= 2 {
        out.push(std::mem::take(buf));
    } else {
        buf.clear();
    }
}

fn push_cjk(run: &mut Vec<char>, out: &mut Vec<String>) {
    for &ch in run.iter() {
        out.push(ch.to_string());
    }
    for pair in run.windows(2) {
        let mut gram = String::with_capacity(8);
        gram.push(pair[0]);
        gram.push(pair[1]);
        out.push(gram);
    }
    run.clear();
}

/// Lowercase tokens. ASCII words: lowercase alphanumeric runs, len >= 2.
/// CJK chars: emit each CJK char AND adjacent CJK bigrams. Order deterministic.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut ascii = String::new();
    let mut cjk: Vec<char> = Vec::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            push_cjk(&mut cjk, &mut out);
            ascii.push(ch.to_ascii_lowercase());
        } else if is_cjk(ch) {
            push_ascii(&mut ascii, &mut out);
            cjk.push(ch);
        } else {
            push_ascii(&mut ascii, &mut out);
            push_cjk(&mut cjk, &mut out);
        }
    }
    push_ascii(&mut ascii, &mut out);
    push_cjk(&mut cjk, &mut out);
    out
}

#[cfg(test)]
mod unit {
    use super::tokenize;

    #[test]
    fn cjk_chars_then_bigrams() {
        assert_eq!(tokenize("写周报"), ["写", "周", "报", "写周", "周报"]);
    }

    #[test]
    fn ascii_lowercase_len_at_least_two() {
        assert_eq!(tokenize("Hello A b2 SQL"), ["hello", "b2", "sql"]);
    }
}
