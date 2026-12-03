//! Manipulation horodatage UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`) sans dépendance externe.
//! Sûr sur toute entrée UTF-8 arbitraire (aucun panic sur octets multi-octets).

/// Convertit un horodatage UNIX (secondes UTC) en chaîne ISO-8601 `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_utc(unix_secs: i64) -> String {
    let secs_per_day = 86_400i64;
    let days = unix_secs.div_euclid(secs_per_day);
    let rem = unix_secs.rem_euclid(secs_per_day);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Parse une chaîne ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`, `YYYY-MM-DDTHH:MM:SS`, ou avec fractions `.123Z`)
/// en secondes UNIX UTC. Renvoie `None` si invalide ou non-ASCII.
pub fn parse_utc(s: &str) -> Option<i64> {
    let s = s.trim();
    if !s.is_ascii() || s.len() < 19 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let min: u32 = s.get(14..16)?.parse().ok()?;
    let sec: u32 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    if day > days_in_month(year, month) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let mut ts = days * 86_400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64);

    let rest = s.get(19..)?;
    let tz = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = tz.bytes().next().filter(|&b| b == b'+' || b == b'-') {
        if tz.len() >= 6 && tz.as_bytes()[3] == b':' {
            let off_h: i64 = tz.get(1..3)?.parse().ok()?;
            let off_m: i64 = tz.get(4..6)?.parse().ok()?;
            let off = off_h * 3600 + off_m * 60;
            if sign == b'+' {
                ts -= off;
            } else {
                ts += off;
            }
        }
    }
    Some(ts)
}

pub fn max_timestamp(candidates: &[&str], fallback: i64) -> i64 {
    candidates.iter().filter_map(|s| parse_utc(s)).max().unwrap_or(fallback)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap(y) { 29 } else { 28 },
        _ => 0,
    }
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = m as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + (d as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + i64::from(m <= 2);
    (y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_non_ascii_safety() {
        assert_eq!(parse_utc("2026-12-03T11:40:00+01:00"), Some(1_796_294_400));
        assert_eq!(format_utc(1_796_294_400), "2026-12-03T10:40:00Z");
        // Ne doit JAMAIS paniquer sur des caractères UTF-8 multi-octets
        assert_eq!(parse_utc("éééé-12-03T10:40:00Z"), None);
        assert_eq!(parse_utc("🚀🔥2026-12-03T10:40:00Z"), None);
        assert_eq!(parse_utc("2026-02-29T00:00:00Z"), None);
    }
}
