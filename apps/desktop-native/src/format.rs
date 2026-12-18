//! Formatting mirroring packages/shared/src/format.ts.

pub fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let negative = value < 0.0;
    let absolute = value.abs();
    let rounded = (absolute * 100.0).round() / 100.0;
    let integer = rounded.trunc() as i64;
    let fraction = ((rounded - integer as f64) * 100.0).round() as i64;
    let digits = integer.to_string();
    let mut grouped = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let mut out = if negative && rounded != 0.0 {
        format!("-{grouped}")
    } else {
        grouped
    };
    if fraction != 0 {
        if fraction % 10 == 0 {
            out.push_str(&format!(".{}", fraction / 10));
        } else {
            out.push_str(&format!(".{fraction:02}"));
        }
    }
    out
}

pub fn simulated(value: f64) -> String {
    format!("{} simulated USDT", format_number(value))
}

pub fn credits(value: f64) -> String {
    format!("{} demo credits", format_number(value))
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn parse_iso(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .ok()
}

pub fn format_date(value: &str) -> String {
    match parse_iso(value) {
        Some(dt) => {
            use chrono::{Datelike, Timelike};
            format!(
                "{:02} {} {}, {:02}:{:02}",
                dt.day(),
                MONTHS[(dt.month() - 1) as usize],
                dt.year(),
                dt.hour(),
                dt.minute()
            )
        }
        None => value.to_owned(),
    }
}

pub fn format_date_only(value: &str) -> String {
    // Activity dates may be plain YYYY-MM-DD.
    if let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        use chrono::Datelike;
        return format!(
            "{:02} {} {}",
            date.day(),
            MONTHS[(date.month() - 1) as usize],
            date.year()
        );
    }
    match parse_iso(value) {
        Some(dt) => {
            use chrono::Datelike;
            format!(
                "{:02} {} {}",
                dt.day(),
                MONTHS[(dt.month() - 1) as usize],
                dt.year()
            )
        }
        None => value.to_owned(),
    }
}

pub fn status_label(status: &str) -> String {
    status.replace('_', " ")
}

pub fn network_label(network: &str) -> &'static str {
    match network {
        "trc20" => "TRC20 · TRON",
        "erc20" => "ERC20 · Ethereum",
        "bep20" => "BEP20 · BNB Chain",
        _ => "Network",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_and_date_formatting() {
        assert_eq!(format_number(18_000.0), "18,000");
        assert_eq!(format_number(1234.5), "1,234.5");
        assert_eq!(simulated(1000.0), "1,000 simulated USDT");
        assert_eq!(credits(270.0), "270 demo credits");
        assert_eq!(format_date_only("2026-12-05"), "05 Dec 2026");
        assert_eq!(format_date("not-a-date"), "not-a-date");
    }
}
