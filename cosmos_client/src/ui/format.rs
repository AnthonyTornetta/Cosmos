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

/// Formats an amount given in kilo-units, moving up to mega, giga, and tera as it gets bigger
/// (950 -> "950 k{unit}", 1250 -> "1.25 M{unit}", 125000 -> "125 M{unit}")
fn format_kilo(value: f32, unit: &str) -> String {
    const PREFIXES: [&str; 4] = ["k", "M", "G", "T"];

    let mut amount = value.abs();
    let mut prefix = 0;

    loop {
        // Keeps about 3 significant figures, so the number doesn't jump around in size
        let decimals = if prefix == 0 || amount >= 100.0 {
            0
        } else if amount >= 10.0 {
            1
        } else {
            2
        };
        let factor = 10_f32.powi(decimals);
        let rounded = (amount * factor).round() / factor;

        if rounded >= 1000.0 && prefix + 1 < PREFIXES.len() {
            amount /= 1000.0;
            prefix += 1;
            continue;
        }

        let sign = if value < 0.0 && rounded != 0.0 { "-" } else { "" };
        return format!(
            "{sign}{rounded:.decimals$} {}{unit}",
            PREFIXES[prefix],
            decimals = decimals as usize
        );
    }
}

/// Formats an amount of energy given in kJ (1250 -> "1.25 MJ")
pub fn format_energy(kilojoules: f32) -> String {
    format_kilo(kilojoules, "J")
}

/// Formats an amount of power given in kW (1250 -> "1.25 MW")
pub fn format_power(kilowatts: f32) -> String {
    format_kilo(kilowatts, "W")
}

#[cfg(test)]
mod tests {
    use super::{format_energy, format_number, format_power};

    #[test]
    fn formats_numbers_with_separators() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1_000), "1,000");
        assert_eq!(format_number(1_234_567), "1,234,567");
    }

    #[test]
    fn energy_and_power_move_up_units_as_they_grow() {
        assert_eq!(format_energy(0.0), "0 kJ");
        assert_eq!(format_energy(950.0), "950 kJ");
        assert_eq!(format_energy(1_250.0), "1.25 MJ");
        assert_eq!(format_energy(12_500.0), "12.5 MJ");
        assert_eq!(format_energy(125_000.0), "125 MJ");
        assert_eq!(format_energy(3_400_000.0), "3.40 GJ");
        // Rounding up into the next unit uses that unit instead of "1000 MJ"
        assert_eq!(format_energy(999_999.0), "1.00 GJ");
        assert_eq!(format_power(-350.0), "-350 kW");
        assert_eq!(format_power(-2_500.0), "-2.50 MW");
        // No "-0"
        assert_eq!(format_power(-0.2), "0 kW");
    }
}
