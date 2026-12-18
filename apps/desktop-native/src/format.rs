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
    format!("{} USDT", format_number(value))
}

pub fn credits(value: f64) -> String {
    format!("{} credits", format_number(value))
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
    let label = status.replace('_', " ");
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => label,
    }
}

/// Friendly display label for a wallet ledger entry type.
pub fn ledger_entry_label(entry_type: &str) -> String {
    match entry_type {
        "welcome_grant" => "Welcome grant".to_owned(),
        "simulation_spend" => "Run spend".to_owned(),
        "admin_grant" => "Admin grant".to_owned(),
        "admin_deduct" => "Admin deduction".to_owned(),
        "credit_request_approved" => "Request approved".to_owned(),
        "refund_simulation" => "Run refund".to_owned(),
        other => status_label(other),
    }
}

/// Clean display label for an invoice verification state.
pub fn verification_label(verification: &str) -> String {
    match verification {
        "unverified" => "Unverified".to_owned(),
        "webhook_verified" => "Webhook verified".to_owned(),
        "provider_requeried" => "Provider re-verified".to_owned(),
        other => status_label(other),
    }
}

/// Avatar initials: first letter of up to two name parts, letters only
/// (a part starting with punctuation, e.g. "(data)", contributes nothing).
pub fn avatar_initials(full_name: &str) -> String {
    full_name
        .split_whitespace()
        .filter_map(|part| part.chars().next().filter(|c| c.is_alphabetic()))
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

/// "1 run" / "2 runs" style pluralisation.
pub fn pluralize(count: i64, singular: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {singular}s")
    }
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
        assert_eq!(simulated(1000.0), "1,000 USDT");
        assert_eq!(credits(270.0), "270 credits");
        assert_eq!(format_date_only("2026-12-05"), "05 Dec 2026");
        assert_eq!(format_date("not-a-date"), "not-a-date");
    }

    #[test]
    fn friendly_labels_initials_and_pluralize() {
        assert_eq!(ledger_entry_label("simulation_spend"), "Run spend");
        assert_eq!(ledger_entry_label("admin_deduct"), "Admin deduction");
        assert_eq!(ledger_entry_label("refund_simulation"), "Run refund");
        assert_eq!(verification_label("unverified"), "Unverified");
        assert_eq!(verification_label("webhook_verified"), "Webhook verified");
        assert_eq!(avatar_initials("User (data)"), "U");
        assert_eq!(avatar_initials("Ada Lovelace Byron"), "AL");
        assert_eq!(pluralize(1, "run"), "1 run");
        assert_eq!(pluralize(2, "run"), "2 runs");
    }
}
