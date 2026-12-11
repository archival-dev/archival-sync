const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];

pub fn bytes(count: u64) -> String {
    let mut unit = 0;
    let mut value = count as f64;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let number = if unit == 0 || value >= 100.0 {
        format!("{value:.0}")
    } else {
        let tenths = format!("{value:.1}");
        tenths.strip_suffix(".0").unwrap_or(&tenths).to_string()
    };
    format!("{number}{}", UNITS[unit])
}

pub fn money(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

pub fn short_hash(hash: &str) -> &str {
    hash.get(..10).unwrap_or(hash)
}

#[cfg(target_os = "linux")]
fn local(ms: u64) -> Option<gtk::glib::DateTime> {
    gtk::glib::DateTime::from_unix_local((ms / 1000) as i64).ok()
}

#[cfg(target_os = "linux")]
fn formatted(ms: u64, format: &str) -> String {
    let text = local(ms).and_then(|time| time.format(format).ok());
    text.map(String::from).unwrap_or_default()
}

#[cfg(target_os = "linux")]
pub fn time(ms: u64) -> String {
    formatted(ms, "%b %-e, %Y, %-l:%M %p")
}

#[cfg(target_os = "linux")]
pub fn span(first_ms: u64, last_ms: u64) -> String {
    let same_day = formatted(first_ms, "%F") == formatted(last_ms, "%F");
    if first_ms / 60_000 == last_ms / 60_000 {
        time(first_ms)
    } else if same_day {
        format!("{} – {}", time(first_ms), formatted(last_ms, "%-l:%M %p"))
    } else {
        format!("{} – {}", time(first_ms), time(last_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_use_si_units() {
        assert_eq!(bytes(0), "0B");
        assert_eq!(bytes(999), "999B");
        assert_eq!(bytes(1500), "1.5kB");
        assert_eq!(bytes(2_000_000), "2MB");
        assert_eq!(bytes(123_400_000), "123MB");
        assert_eq!(bytes(5_000_000_000_000_000), "5000TB");
    }

    #[test]
    fn money_is_dollars_and_cents() {
        assert_eq!(money(500), "$5.00");
        assert_eq!(money(1050), "$10.50");
    }
}
