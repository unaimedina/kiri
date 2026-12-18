//! CLDR cardinal plural rules (integer counts) for Bloom's locales, as `Intl.PluralRules`
//! reports them to i18next.

/// The categories `Intl.PluralRules(locale)` can produce (without `zero`).
pub fn categories(locale: &str) -> &'static [&'static str] {
    match base(locale) {
        "ru" => &["one", "few", "many", "other"],
        "it" | "fr" | "es" | "pt" => &["one", "many", "other"],
        _ => &["one", "other"],
    }
}

fn base(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale)
}

fn million_multiple(n: u64) -> bool {
    n != 0 && n.is_multiple_of(1_000_000)
}

/// The plural category of the integer `count` in `locale` (unknown locales use English).
pub fn category(locale: &str, count: i64) -> &'static str {
    let n = count.unsigned_abs();
    match locale {
        "ru" => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                "one"
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                "few"
            } else {
                "many"
            }
        }
        "fr" | "pt-BR" | "pt" => match n {
            0 | 1 => "one",
            _ if million_multiple(n) => "many",
            _ => "other",
        },
        "it" | "es" | "pt-PT" => match n {
            1 => "one",
            _ if million_multiple(n) => "many",
            _ => "other",
        },
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}
