//! Numbers read, rounded and written as JavaScript does. The settings file keeps every number as
//! text in that form, so files from every version of Kiri mean the same.

/// `Math.round`: halves round towards positive infinity.
pub fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `String(number)` for the finite values Kiri produces: no `-0`, integers
/// without a fraction, otherwise the shortest round-trip form.
pub fn num(x: f64) -> String {
    if x == 0.0 {
        return "0".to_owned();
    }
    if x.is_nan() {
        return "NaN".to_owned();
    }
    format!("{x}")
}

/// `parseFloat`: the longest leading decimal number, ignoring leading
/// whitespace; `None` where JavaScript returns `NaN`.
pub fn parse_float(s: &str) -> Option<f64> {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        let neg = bytes.first() == Some(&b'-');
        return Some(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut mantissa_digits = i - digits_start;
    if i < bytes.len() && bytes[i] == b'.' {
        let dot = i;
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        mantissa_digits += i - frac_start;
        if mantissa_digits == 0 {
            i = dot;
        }
    }
    if mantissa_digits == 0 {
        return None;
    }
    let mantissa_end = i;
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let end = if i > mantissa_end { i } else { mantissa_end };
    s[..end].parse().ok()
}

/// `parseInt(s, 16)`: the leading hexadecimal digits; `None` for `NaN`.
pub fn parse_hex_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let rest = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))
        .unwrap_or(rest);
    let digits: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return None;
    }
    let value = i64::from_str_radix(&digits, 16).ok()?;
    Some(if neg { -value } else { value })
}

/// `a.localeCompare(b)` closely enough for device names: case-insensitive,
/// lower case before upper case on a tie.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_and_parsing_follow_javascript() {
        assert_eq!(round(449.75), 450.0);
        assert_eq!(round(-4.5), -4.0);
        assert_eq!(round(2.5), 3.0);
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(18.0), "18");
        assert_eq!(num(0.92), "0.92");
        assert_eq!(parse_float("3.59281%"), Some(3.59281));
        assert_eq!(parse_float("18px"), Some(18.0));
        assert_eq!(parse_float(" .5"), Some(0.5));
        assert_eq!(parse_float("1e3x"), Some(1000.0));
        assert_eq!(parse_float("1e"), Some(1.0));
        assert_eq!(parse_float("px"), None);
        assert_eq!(parse_float("."), None);
        assert_eq!(parse_hex_int("0g"), Some(0));
        assert_eq!(parse_hex_int("g0"), None);
        assert_eq!(parse_hex_int("ff"), Some(255));
    }
}
