//! Russian number and time formatting. Uses a no-break space as the thousands separator.

const NBSP: char = '\u{a0}';

pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('−');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(NBSP);
        }
        out.push(c);
    }
    out
}

pub fn money(n: i64) -> String {
    // `grouped` prints the magnitude via unsigned_abs, so i64::MIN cannot overflow.
    let magnitude = grouped(n).trim_start_matches('−').to_owned();
    if n < 0 { format!("−{NBSP}${NBSP}{magnitude}") } else { format!("${NBSP}{magnitude}") }
}

/// "+ $ 5 000", "− $ 20 000" or "$ 0".
pub fn signed(n: i64) -> String {
    match n.signum() {
        1 => format!("+{NBSP}{}", money(n)),
        -1 => money(n),
        _ => money(0),
    }
}

/// Short axis label: 0, 750, 75k, 1.5M.
pub fn short(n: i64) -> String {
    let a = n.unsigned_abs();
    let sign = if n < 0 { "−" } else { "" };
    // Round half away from zero (format! rounds 1.25 down to 1.2).
    let trim = |v: f64| {
        let s = format!("{:.1}", (v * 10.0).round() / 10.0);
        s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
    };
    match a {
        0..1_000 => format!("{sign}{a}"),
        1_000..1_000_000 => format!("{sign}{}k", trim(a as f64 / 1e3)),
        _ => format!("{sign}{}M", trim(a as f64 / 1e6)),
    }
}

pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Local "HH:MM" of a unix-ms timestamp.
pub fn time_of_day(ts: i64, offset_s: i64) -> String {
    let m = (ts / 1000 + offset_s).rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Local "DD.MM HH:MM" of a unix-ms timestamp (civil date from days since epoch).
pub fn date_time(ts: i64, offset_s: i64) -> String {
    let secs = ts.div_euclid(1000) + offset_s;
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{d:02}.{m:02} {}", time_of_day(ts, offset_s))
}

/// Russian plural: plural(5, ["сделка", "сделки", "сделок"]) == "сделок".
pub fn plural(n: usize, forms: [&'static str; 3]) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => forms[2],
        (1, _) => forms[0],
        (2..=4, _) => forms[1],
        _ => forms[2],
    }
}

pub fn hours(h: f64) -> String {
    if h < 1.0 {
        format!("≈{NBSP}{}{NBSP}мин", (h * 60.0).ceil().max(1.0) as i64)
    } else if h < 100.0 {
        format!("≈{NBSP}{:.1}{NBSP}ч", h).replace('.', ",")
    } else {
        format!("≈{NBSP}{}{NBSP}ч", grouped(h.round() as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: String) -> String {
        s.replace(NBSP, " ")
    }

    #[test]
    fn money_groups_thousands_with_no_break_spaces() {
        assert_eq!(money(284_500), "$\u{a0}284\u{a0}500");
        assert_eq!(plain(money(0)), "$ 0");
        assert_eq!(plain(money(999)), "$ 999");
        assert_eq!(plain(money(1_000_000_000)), "$ 1 000 000 000");
        assert_eq!(plain(money(-20_000)), "− $ 20 000");
        assert_eq!(plain(money(i64::MIN)), "− $ 9 223 372 036 854 775 808");
    }

    #[test]
    fn signed_amounts() {
        assert_eq!(plain(signed(5000)), "+ $ 5 000");
        assert_eq!(plain(signed(-5)), "− $ 5");
        assert_eq!(plain(signed(0)), "$ 0");
    }

    #[test]
    fn short_axis_labels() {
        let cases = [(0, "0"), (750, "750"), (75_000, "75k"), (1_500, "1.5k"), (1_250_000, "1.3M"), (300_000, "300k"), (-2_000, "−2k")];
        for (n, s) in cases {
            assert_eq!(short(n), s, "{n}");
        }
    }

    #[test]
    fn clocks_and_dates() {
        assert_eq!(clock(9258 * 1000), "02:34:18");
        assert_eq!(clock(-5), "00:00:00");
        assert_eq!(clock(100 * 3600 * 1000), "100:00:00");
        // 2026-11-24 12:00 UTC
        let noon = 1_795_521_600_000;
        assert_eq!(time_of_day(noon, 0), "12:00");
        assert_eq!(time_of_day(noon, 3 * 3600), "15:00");
        assert_eq!(time_of_day(noon, -13 * 3600), "23:00");
        assert_eq!(date_time(noon, 0), "24.11 12:00");
        assert_eq!(date_time(noon, 13 * 3600), "25.11 01:00");
        assert_eq!(date_time(0, 0), "01.01 00:00");
        assert_eq!(date_time(951_782_400_000, 0), "29.02 00:00");
    }

    #[test]
    fn russian_plurals() {
        let f = ["сделка", "сделки", "сделок"];
        let cases = [(0, 2), (1, 0), (2, 1), (4, 1), (5, 2), (11, 2), (12, 2), (14, 2), (21, 0), (22, 1), (111, 2), (101, 0)];
        for (n, form) in cases {
            assert_eq!(plural(n, f), f[form], "{n}");
        }
    }

    #[test]
    fn hour_estimates() {
        assert_eq!(plain(hours(0.25)), "≈ 15 мин");
        assert_eq!(plain(hours(0.001)), "≈ 1 мин");
        assert_eq!(plain(hours(3.46)), "≈ 3,5 ч");
        assert_eq!(plain(hours(1234.4)), "≈ 1 234 ч");
    }
}
