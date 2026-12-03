use crate::data::Granularity;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Counter label for fractional-year time `t`: "1999", "Feb 1999" or "Q2 1999".
pub fn format_time(t: f64, g: Granularity) -> String {
    let t = t + 1e-6; // float drift (1999.0833333 - ε) still lands in the right month
    let year = t.floor();
    let frac = t - year;
    match g {
        Granularity::Year => format!("{year:.0}"),
        Granularity::Quarter => format!("Q{} {year:.0}", ((frac * 4.0).floor() as usize).min(3) + 1),
        Granularity::Month => format!("{} {year:.0}", MONTHS[((frac * 12.0).floor() as usize).min(11)]),
    }
}

/// How value labels and axis ticks are written.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NumberStyle {
    /// Every digit: 4,806 (low digits spin as values change). From 10 million up
    /// this switches to the short form: 13-digit money doesn't fit a Short.
    #[default]
    Full,
    /// Short form, 3 significant digits: 77.2B, $2.14T.
    Compact,
}

/// From here up, `Full` is written in the short form ($2.14T, not $2,136,371,935,732).
pub const FULL_MAX: f64 = 1e7;

fn with_commas(a: f64) -> String {
    let digits = format!("{:.0}", a.round());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 3 significant digits with a K/M/B/T unit: 1.23K, 45.6M, 583B, 2.14T.
/// `trim` drops trailing zeros (axis ticks: $1.5T, not $1.50T).
fn compact(a: f64, trim: bool) -> String {
    const UNITS: [(f64, &str); 4] = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
    let Some(&(u, s)) = UNITS.iter().find(|(u, _)| a >= u * 0.9995) else {
        return if a.fract() == 0.0 || a >= 100.0 { format!("{a:.0}") } else { format!("{a:.1}") };
    };
    let x = a / u;
    let mut num = if x >= 99.95 { format!("{x:.0}") } else if x >= 9.995 { format!("{x:.1}") } else { format!("{x:.2}") };
    if trim && num.contains('.') {
        num = num.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    format!("{num}{s}")
}

pub fn format_value(v: f64, prefix: &str, suffix: &str, style: NumberStyle) -> String {
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    let num = match style {
        NumberStyle::Full if a < 1000.0 => format!("{a:.1}"),
        NumberStyle::Full if a < FULL_MAX => with_commas(a),
        _ => compact(a, false),
    };
    format!("{sign}{prefix}{num}{suffix}")
}

/// Axis tick label: like `format_value`, but whole numbers never get a decimal and
/// short forms drop trailing zeros.
pub fn format_tick(v: f64, prefix: &str, suffix: &str, style: NumberStyle) -> String {
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    if style == NumberStyle::Full && a < FULL_MAX && v.fract() == 0.0 {
        return format!("{sign}{prefix}{}{suffix}", with_commas(a));
    }
    if style == NumberStyle::Compact || a >= FULL_MAX {
        return format!("{sign}{prefix}{}{suffix}", compact(a, true));
    }
    format_value(v, prefix, suffix, style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_full_and_compact() {
        use NumberStyle::*;
        assert_eq!(format_value(77_246_849_166.4, "$", "", Full), "$77.2B");
        assert_eq!(format_value(2_136_371_935_732.0, "$", "", Full), "$2.14T");
        assert_eq!(format_value(9_999_999.0, "", "", Full), "9,999,999");
        assert_eq!(format_value(583_000_000_000.0, "$", "", Full), "$583B");
        assert_eq!(format_value(999.94, "", "", Full), "999.9");
        assert_eq!(format_value(1000.4, "", "", Full), "1,000");
        assert_eq!(format_value(-1500.0, "$", "", Full), "-$1,500");
        assert_eq!(format_value(0.5, "", "", Full), "0.5");
        assert_eq!(format_value(99.96, "", "", Full), "100.0");
        assert_eq!(format_value(950.0, "", "", Compact), "950");
        assert_eq!(format_value(1_234.0, "", "", Compact), "1.23K");
        assert_eq!(format_value(3_400_000.0, "$", "", Compact), "$3.40M");
        assert_eq!(format_value(2.4e12, "", "", Compact), "2.40T");
        assert_eq!(format_value(7.5e9, "", "", Compact), "7.50B");
        assert_eq!(format_value(999_990.0, "", "", Compact), "1.00M");
    }

    #[test]
    fn number_style_from_toml() {
        let c: crate::config::VideoConfig = toml::from_str("number_style = \"compact\"").unwrap();
        assert_eq!(c.number_style, NumberStyle::Compact);
        assert_eq!(crate::config::VideoConfig::default().number_style, NumberStyle::Full);
    }

    #[test]
    fn formats_time_labels() {
        use crate::data::Granularity;
        assert_eq!(format_time(1999.0, Granularity::Year), "1999");
        assert_eq!(format_time(1999.0 + 1.0 / 12.0 + 0.01, Granularity::Month), "Feb 1999");
        assert_eq!(format_time(1999.0 + 1.0 / 12.0 - 1e-9, Granularity::Month), "Feb 1999");
        assert_eq!(format_time(1999.26, Granularity::Quarter), "Q2 1999");
        assert_eq!(format_time(1999.999, Granularity::Year), "1999");
        assert_eq!(format_time(1999.9999999999, Granularity::Year), "2000");
    }

    #[test]
    fn whole_tick_labels_have_no_decimal() {
        assert_eq!(format_tick(0.0, "", "", NumberStyle::Full), "0");
        assert_eq!(format_tick(5_000_000.0, "", "", NumberStyle::Full), "5,000,000");
        assert_eq!(format_tick(500_000_000_000.0, "$", "", NumberStyle::Full), "$500B");
        assert_eq!(format_tick(1.5e12, "$", "", NumberStyle::Full), "$1.5T");
        assert_eq!(format_tick(2e12, "$", "", NumberStyle::Compact), "$2T");
        assert_eq!(format_tick(0.2, "", "", NumberStyle::Full), "0.2");
        assert_eq!(format_tick(20.0, "$", "B", NumberStyle::Full), "$20B");
    }
}
