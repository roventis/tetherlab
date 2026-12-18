//! Client validation mirroring the existing desktop exactly. The server
//! remains authoritative; these checks only reproduce existing UX copy/order.

pub fn valid_email(email: &str) -> bool {
    let email = email.trim();
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && !email.chars().any(char::is_whitespace)
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.split('.').all(|part| !part.is_empty())
}

pub fn password_issues(password: &str) -> Vec<&'static str> {
    let mut issues = Vec::new();
    if password.chars().count() < 10 {
        issues.push("at least 10 characters");
    }
    if !password.chars().any(|c| c.is_ascii_lowercase()) {
        issues.push("a lowercase letter");
    }
    if !password.chars().any(|c| c.is_ascii_uppercase()) {
        issues.push("an uppercase letter");
    }
    if !password.chars().any(|c| c.is_ascii_digit()) {
        issues.push("a number");
    }
    issues
}

pub fn validate_auth(
    view: &str,
    full_name: &str,
    email: &str,
    password: &str,
    confirm: &str,
    terms: bool,
) -> Result<(), String> {
    if !valid_email(email) {
        return Err("Enter a valid email address.".into());
    }
    if view == "register" {
        if full_name.trim().chars().count() < 2 {
            return Err("Enter your full name.".into());
        }
        let issues = password_issues(password);
        if !issues.is_empty() {
            return Err(format!("Password needs {}.", issues.join(", ")));
        }
        if password != confirm {
            return Err("Passwords do not match.".into());
        }
        if !terms {
            return Err("Accept the terms to create an account.".into());
        }
    }
    Ok(())
}

pub fn parse_credit_amount(value: &str) -> Result<i64, String> {
    // Existing UI uses parseInt: leading integer wins, fraction truncated.
    let trimmed = value.trim();
    let mut end = 0;
    for (index, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() || (index == 0 && (ch == '-' || ch == '+')) {
            end = index + ch.len_utf8();
        } else {
            break;
        }
    }
    let parsed: i64 = trimmed[..end]
        .parse()
        .map_err(|_| "Enter a positive number of demo credits.".to_owned())?;
    if parsed <= 0 {
        return Err("Enter a positive number of demo credits.".into());
    }
    Ok(parsed)
}

pub fn validate_support(subject: &str, message: &str) -> Result<(), String> {
    if subject.trim().chars().count() < 4 || message.trim().chars().count() < 10 {
        return Err("Give a subject and a message of at least 10 characters.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_validation_order_and_copy() {
        assert_eq!(
            validate_auth("login", "", "bad", "", "", false).unwrap_err(),
            "Enter a valid email address."
        );
        assert_eq!(
            validate_auth("register", "A", "a@b.co", "weak", "weak", true).unwrap_err(),
            "Enter your full name."
        );
        assert_eq!(
            validate_auth("register", "Ada Lovelace", "a@b.co", "weak", "weak", true).unwrap_err(),
            "Password needs at least 10 characters, an uppercase letter, a number."
        );
        assert!(validate_auth(
            "register",
            "Ada Lovelace",
            "a@b.co",
            "Strongpass1",
            "Strongpass1",
            true
        )
        .is_ok());
    }

    #[test]
    fn credit_amount_matches_parse_int() {
        assert_eq!(parse_credit_amount("500.9").unwrap(), 500);
        assert!(parse_credit_amount("0").is_err());
        assert!(parse_credit_amount("abc").is_err());
    }
}
