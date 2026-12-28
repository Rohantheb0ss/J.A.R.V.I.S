//! Only the approved Calculator display admits equivalent decimal integer formatting.
pub(crate) fn integer(label: &str) -> Option<String> {
    let raw = label.strip_prefix("Display is ").unwrap_or(label);
    let mut parts = raw.split(',');
    let first = parts.next()?;
    if first.is_empty()
        || !first.bytes().all(|c| c.is_ascii_digit())
        || (raw.contains(',')
            && (first.len() > 3
                || parts.any(|p| p.len() != 3 || !p.bytes().all(|c| c.is_ascii_digit()))))
    {
        return None;
    }
    Some(raw.replace(',', ""))
}

pub(crate) fn matches_result(id: &str, before: &str, actual: &str, expected: &str) -> bool {
    if id == "CalculatorResults"
        && let Some(wanted) = integer(expected)
    {
        return integer(actual).as_ref() == Some(&wanted)
            && integer(before).as_ref() != Some(&wanted);
    }
    actual != before && actual == expected
}

// Only recognize unambiguous integer keypad expressions. Other sequences
// retain exact final readback without guessing intermediate display values.
pub(crate) fn keypad<'a>(buttons: impl Iterator<Item = &'a str>) -> Option<Vec<Option<String>>> {
    let mut checks = Vec::new();
    let mut digits = String::new();
    let mut operator = false;
    let mut keys = buttons.peekable();
    while let Some(id) = keys.next() {
        let value = match id {
            "clearButton" if checks.is_empty() => Some("0".into()),
            "multiplyButton" | "plusButton" | "minusButton" | "divideButton"
                if !operator && !digits.is_empty() =>
            {
                digits.clear();
                operator = true;
                None
            }
            "equalButton" if operator && !digits.is_empty() && keys.peek().is_none() => None,
            _ => {
                let digit = id.strip_prefix("num")?.strip_suffix("Button")?;
                if digit.len() != 1 || !digit.as_bytes()[0].is_ascii_digit() {
                    return None;
                }
                if digits == "0" {
                    digits.clear()
                }
                digits.push_str(digit);
                Some(digits.clone())
            }
        };
        checks.push(value);
    }
    Some(checks)
}

// A missing operator or no-op Equals cannot be verified by an unchanged operand.
#[cfg(feature = "desktop")]
pub(super) fn pilot_expression<'a>(
    buttons: impl Iterator<Item = &'a str>,
    display: Option<&str>,
    expected: Option<&str>,
) -> bool {
    if display != Some("CalculatorResults") {
        return false;
    }
    let (Some(checks), Some(result)) = (keypad(buttons), expected.and_then(integer)) else {
        return false;
    };
    matches!(&checks[..],[prefix @ .., Some(operand), None] if prefix.contains(&None) && *operand!=result)
}

// Only a complete Calculator keypad readback is eligible for transfer. Keep
// the actual separators so the ordinary text safety rules see the exact value.
#[cfg(feature = "desktop")]
pub(super) fn pilot_number<'a>(
    app: &str,
    buttons: impl Iterator<Item = &'a str>,
    display: &str,
    before: &str,
    actual: &str,
    expected: &str,
) -> Option<String> {
    if !(app.eq_ignore_ascii_case("CalculatorApp.exe")
        || app.eq_ignore_ascii_case("Calculator.exe"))
        || !pilot_expression(buttons, Some(display), Some(expected))
        || !matches_result(display, before, actual, expected)
    {
        return None;
    }
    Some(
        actual
            .strip_prefix("Display is ")
            .unwrap_or(actual)
            .to_owned(),
    )
}

#[derive(Default)]
pub(crate) struct Progress {
    attempted: usize,
    returned: usize,
    last_display: usize,
    #[cfg(feature = "desktop")]
    pub(super) pilot_number: Option<String>,
    stopped: bool,
}
impl Progress {
    #[cfg(feature = "desktop")]
    pub(super) fn stopped(&self) -> bool {
        self.stopped
    }
    pub(crate) fn begin(&mut self) -> bool {
        if self.stopped {
            return false;
        }
        self.attempted += 1;
        true
    }
    pub(crate) fn returned(&mut self) {
        self.returned += 1;
    }
    pub(crate) fn checked(&mut self) {
        self.last_display = self.returned;
    }
    pub(crate) fn stop(&mut self, total: usize, why: &str) -> String {
        self.stopped = true;
        let last = if self.last_display == 0 {
            String::new()
        } else {
            format!(" Last matching display at step {}.", self.last_display)
        };
        format!(
            "Interaction unverified ({why}). {} of {total} attempted, {} returned, {} not attempted.{last} Check the app before retrying.",
            self.attempted,
            self.returned,
            total - self.attempted
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_comparison_requires_the_exact_integer_and_a_real_change() {
        let before = "Display is 0";
        for name in ["8,256", "Display is 8,256", "Display is 8256"] {
            assert!(
                matches_result("CalculatorResults", before, name, "8256"),
                "{name}"
            );
        }
        for name in [
            "8,255",
            "82,56",
            "8,256.1",
            "8 256",
            "8256 more",
            "0,008,256",
        ] {
            assert!(
                !matches_result("CalculatorResults", before, name, "8256"),
                "{name}"
            );
        }
        assert!(!matches_result(
            "CalculatorResults",
            "8256",
            "Display is 8,256",
            "8256"
        ));
        assert!(!matches_result(
            "OtherText",
            before,
            "Display is 8,256",
            "8256"
        ));
        assert!(matches_result(
            "OtherText",
            before,
            "Practice: 2",
            "Practice: 2"
        ));
    }

    #[test]
    fn calculator_keypad_verifies_each_operand_without_inventing_an_operator_change() {
        let buttons = [
            "num1Button",
            "num7Button",
            "num2Button",
            "multiplyButton",
            "num4Button",
            "num8Button",
            "equalButton",
        ];
        let checks = keypad(buttons.into_iter()).unwrap();
        assert_eq!(
            checks.iter().map(|v| v.as_deref()).collect::<Vec<_>>(),
            [
                Some("1"),
                Some("17"),
                Some("172"),
                None,
                Some("4"),
                Some("48"),
                None
            ]
        );
        assert!(
            keypad(["num1Button", "decimalSeparatorButton", "num2Button"].into_iter()).is_none()
        );
        assert!(keypad(["num1Button", "multiplyButton", "multiplyButton"].into_iter()).is_none());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn pilot_expression_requires_an_observable_equals_result() {
        let eligible = |keys: &[&str], result| {
            pilot_expression(
                keys.iter().copied(),
                Some("CalculatorResults"),
                Some(result),
            )
        };
        assert!(eligible(
            &[
                "num1Button",
                "num7Button",
                "num2Button",
                "multiplyButton",
                "num4Button",
                "num8Button",
                "equalButton"
            ],
            "8,256"
        ));
        assert!(!eligible(&["num1Button", "multiplyButton"], "1"));
        assert!(!eligible(
            &["num1Button", "multiplyButton", "num7Button", "equalButton"],
            "7"
        ));
        assert!(!eligible(
            &["num2Button", "multiplyButton", "num7Button"],
            "7"
        ));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn pilot_transfer_requires_a_verified_calculator_expression_and_preserves_grouping() {
        let buttons = [
            "num1Button",
            "num7Button",
            "num2Button",
            "multiplyButton",
            "num4Button",
            "num8Button",
            "equalButton",
        ];
        let read = |app, count, display, before, actual| {
            pilot_number(
                app,
                buttons[..count].iter().copied(),
                display,
                before,
                actual,
                "8256",
            )
        };
        let app = "CalculatorApp.exe";
        let display = "CalculatorResults";
        let result = "Display is 8,256";
        assert_eq!(read(app, 7, display, "0", result).as_deref(), Some("8,256"));
        assert!(read("Other.exe", 7, display, "0", result).is_none());
        assert!(read(app, 6, display, "0", result).is_none());
        assert!(read(app, 7, "Other", "0", result).is_none());
        assert!(read(app, 7, display, "8256", result).is_none());
        for invalid in ["Display is 8,257", "8,256 more", "82,56", "PIN 8256"] {
            assert!(read(app, 7, display, "0", invalid).is_none());
        }
    }

    #[test]
    fn interrupted_dispatch_keeps_prefix_and_cannot_restart() {
        let mut progress = Progress::default();
        assert!(progress.begin());
        progress.returned();
        progress.checked();
        assert!(progress.begin());
        let receipt = progress.stop(7, "timeout");
        assert!(receipt.starts_with("Interaction unverified"));
        assert!(
            receipt.contains("2 of 7 attempted") && receipt.contains("1 returned"),
            "{receipt}"
        );
        assert!(
            receipt.contains("step 1") && receipt.contains("5 not attempted"),
            "{receipt}"
        );
        assert!(!progress.begin());
        assert!(!receipt.starts_with("Verified"));
    }
}
