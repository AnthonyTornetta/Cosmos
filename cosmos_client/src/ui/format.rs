//! Formatting helpers for numbers shown in the UI

/// Formats a number with thousands separators (1234567 -> "1,234,567")
pub fn format_number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Formats an amount of credits (1234 -> "$1,234")
pub fn format_credits(n: u64) -> String {
    format!("${}", format_number(n))
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn formats_numbers_with_separators() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1_000), "1,000");
        assert_eq!(format_number(1_234_567), "1,234,567");
    }
}
