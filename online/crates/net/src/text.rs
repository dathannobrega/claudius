//! Strings on their way to C.

/// The longest beginning that fits in `max` bytes without cutting a character.
pub fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let end = (0..=max).rev().find(|&end| text.is_char_boundary(end)).unwrap_or(0);
    &text[..end]
}

/// For what is kept: does not hold the memory of a longer string.
pub fn shorten(text: String, max: usize) -> String {
    if text.len() <= max {
        text
    } else {
        truncate(&text, max).to_owned()
    }
}

/// NUL terminated. The text ends at a NUL of its own, if it has one.
pub fn to_c<const N: usize>(text: &str) -> [u8; N] {
    let text = truncate(text, N - 1);
    let text = text.split('\0').next().unwrap_or("");
    let mut bytes = [0; N];
    bytes[..text.len()].copy_from_slice(text.as_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_cuts_a_character() {
        assert_eq!(truncate("añb", 2), "a");
        assert_eq!(truncate("añb", 3), "añ");
        assert_eq!(truncate("€", 2), "");
        assert_eq!(to_c::<4>("a€"), *b"a\0\0\0");
        assert_eq!(to_c::<5>("a€"), [b'a', 0xe2, 0x82, 0xac, 0]);
        assert_eq!(to_c::<4>("a\0b"), *b"a\0\0\0");
        assert_eq!(shorten("añb".into(), 2), "a");
    }
}
