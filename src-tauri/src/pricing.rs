//! Pure percentage adjustment for one nonnegative amount in cents.

use crate::db::{fail, Result};

const PERCENT_SCALE: i128 = 1_000_000;
const DENOMINATOR: i128 = 100 * PERCENT_SCALE;
const MAX_AMOUNT_CENTS: i128 = 1_000_000_000_000;

/// Adjust `amount_cents` by a positive percentage written with a comma and
/// at most six decimal places. `decrease` selects a reduction; `currency` is
/// the configured currency code. The returned amount is still in cents.
pub fn adjust_percentage(
    amount_cents: i64,
    percentage: &str,
    decrease: bool,
    currency: &str,
) -> Result<i64> {
    if amount_cents < 0 || i128::from(amount_cents) > MAX_AMOUNT_CENTS {
        return fail("Importe fuera del límite admitido");
    }

    let percentage = percentage.trim();
    let mut parts = percentage.split(',');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.is_some_and(|digits| {
            digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        || parts.next().is_some()
    {
        return fail("Porcentaje inválido");
    }
    let whole: i128 = whole.parse().map_err(|_| "Porcentaje fuera de rango")?;
    let fraction_scaled = match fraction {
        Some(digits) => digits.parse::<i128>()? * 10_i128.pow(6 - digits.len() as u32),
        None => 0,
    };
    let percent = whole
        .checked_mul(PERCENT_SCALE)
        .and_then(|value| value.checked_add(fraction_scaled))
        .ok_or("Porcentaje fuera de rango")?;
    if percent == 0 || (decrease && percent > DENOMINATOR) {
        return fail("Porcentaje inválido");
    }

    let factor = if decrease {
        DENOMINATOR - percent
    } else {
        DENOMINATOR.checked_add(percent).ok_or("Resultado fuera de rango")?
    };
    let numerator = i128::from(amount_cents)
        .checked_mul(factor)
        .ok_or("Resultado fuera de rango")?;
    let rounded = if currency == "ARS" {
        let unit_denominator = DENOMINATOR * 100;
        let units = numerator / unit_denominator + i128::from(numerator % unit_denominator != 0);
        units.checked_mul(100).ok_or("Resultado fuera de rango")?
    } else {
        numerator / DENOMINATOR + i128::from(numerator % DENOMINATOR >= DENOMINATOR / 2)
    };
    if rounded > MAX_AMOUNT_CENTS {
        return fail("Resultado fuera del límite admitido");
    }
    Ok(i64::try_from(rounded)?)
}

#[cfg(test)]
mod tests {
    use super::adjust_percentage;

    #[test]
    fn increases_and_decreases() {
        assert_eq!(adjust_percentage(10_000, "10", false, "EUR").unwrap(), 11_000);
        assert_eq!(adjust_percentage(10_000, "10", true, "EUR").unwrap(), 9_000);
        assert_eq!(adjust_percentage(10_000, "100", true, "EUR").unwrap(), 0);
    }

    #[test]
    fn ars_exact_and_fractional_units() {
        assert_eq!(adjust_percentage(10_000, "10", false, "ARS").unwrap(), 11_000);
        assert_eq!(adjust_percentage(10_000, "0,000001", false, "ARS").unwrap(), 10_100);
    }

    #[test]
    fn other_currency_rounds_below_and_at_half_cent() {
        assert_eq!(adjust_percentage(10_000, "0,000001", false, "EUR").unwrap(), 10_000);
        assert_eq!(adjust_percentage(10_000, "0,005", false, "EUR").unwrap(), 10_001);
    }

    #[test]
    fn rejects_invalid_percentages() {
        for percentage in ["", "0", "-1", "+1", "1.", "1,", ",5", "1,0000001", "1,2,3", "abc"] {
            assert!(adjust_percentage(10_000, percentage, false, "EUR").is_err(), "{percentage}");
        }
        assert!(adjust_percentage(10_000, "100,000001", true, "EUR").is_err());
        assert!(adjust_percentage(-1, "1", false, "EUR").is_err());
    }

    #[test]
    fn rejects_overflow_and_amounts_above_existing_limit() {
        assert!(adjust_percentage(1_000_000_000_000, "0,000001", false, "ARS").is_err());
        assert!(adjust_percentage(i64::MAX, "1", false, "EUR").is_err());
        assert!(adjust_percentage(1_000_000_000_000, &"9".repeat(100), false, "EUR").is_err());
    }
}
