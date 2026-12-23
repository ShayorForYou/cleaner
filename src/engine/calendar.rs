//! Just enough calendar for charts and dates.

use super::junk::DAY;

/// Days since 1970 of a date (Howard Hinnant's algorithm).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// Year, month and day.
pub fn date(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}
pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEK: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub fn weekday(days: i64) -> usize {
    (days + 3).rem_euclid(7) as usize
}

/// "Today", "3 days ago" or a date.
pub fn ago(t: i64, now: i64, offset: i64) -> String {
    let (a, b) = ((t + offset).div_euclid(DAY), (now + offset).div_euclid(DAY));
    match b - a {
        i64::MIN..=0 => "Today".into(),
        1 => "Yesterday".into(),
        n @ 2..=30 => format!("{n} days ago"),
        _ => {
            let ((y, m, d), this) = (date(a), date(b).0);
            if y == this { format!("{d} {}", MONTHS[m as usize - 1]) } else { format!("{d} {} {y}", MONTHS[m as usize - 1]) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_go_both_ways() {
        assert_eq!((days(1970, 1, 1), days(2000, 3, 1)), (0, 11_017));
        for d in (-1000..40_000).step_by(17) {
            let (y, m, k) = date(d);
            assert_eq!(days(y, m, k), d);
        }
        assert_eq!(WEEK[weekday(days(2026, 12, 23))], "Wed");
    }
    #[test]
    fn times_in_words() {
        let now = days(2026, 12, 23) * DAY + 3600;
        assert_eq!(ago(now - 60, now, 0), "Today");
        assert_eq!(ago(now - 7200, now, 0), "Yesterday");
        assert_eq!(ago(now - 5 * DAY, now, 0), "5 days ago");
        assert_eq!(ago(now - 300 * DAY, now, 0), "26 Feb");
        assert_eq!(ago(now - 400 * DAY, now, 0), "18 Nov 2025");
    }
}
