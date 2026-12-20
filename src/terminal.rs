use std::borrow::Cow;

/// Strip terminal controls and Unicode directional formatting at display time.
pub(crate) fn safe_text(text: &str) -> Cow<'_, str> {
    let safe = |ch: char| {
        (!ch.is_control() || matches!(ch, '\n' | '\t'))
            && !matches!(
                ch,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
            )
    };
    if text.chars().all(safe) {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.chars().filter(|&ch| safe(ch)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_strips_controls_without_changing_unicode_or_source() {
        let text =
            "café\tالعربية\n\x1b[2J\r\x07\u{009b}H\u{061c}\u{200e}\u{200f}\u{202e}\u{2067}終";
        assert_eq!(safe_text(text), "café\tالعربية\n[2JH終");
        assert!(text.contains('\x1b'));
        assert!(matches!(safe_text("café\n終"), Cow::Borrowed(_)));
    }
}
