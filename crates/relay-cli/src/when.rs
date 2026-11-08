//! Port of web/src/lib/snooze.ts `parseWhen`, plus ISO dates: "in 2h", "tomorrow 9am", "fri", "next mon 14:30", "nov 12 5pm".

use jiff::{Span, Timestamp, ToSpan, Zoned, civil::DateTime};

const DAY_START: i8 = 8;
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn unit(u: &str) -> Option<i64> {
    Some(match u {
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        "w" | "wk" | "week" | "weeks" => 7 * 86_400,
        _ => return None,
    })
}

fn time(s: &str) -> Option<(i8, i8)> {
    match s {
        "morning" => return Some((8, 0)),
        "noon" => return Some((12, 0)),
        "afternoon" => return Some((14, 0)),
        "evening" => return Some((18, 0)),
        "tonight" => return Some((20, 0)),
        _ => {}
    }
    let s = s.replace(' ', "");
    let (num, ap) = match s.find(|c: char| c.is_ascii_alphabetic()) {
        Some(i) => (&s[..i], Some(&s[i..])),
        None => (&s[..], None),
    };
    let ap = match ap {
        None => None,
        Some("am" | "a") => Some('a'),
        Some("pm" | "p") => Some('p'),
        _ => return None,
    };
    let (h, m, has_min) = match num.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<i8>().ok()?, m.parse::<i8>().ok()?, true),
        Some(_) => return None,
        None if !num.is_empty() && num.len() <= 2 => (num.parse::<i8>().ok()?, 0, false),
        None => return None,
    };
    if m > 59 || h > 23 || (ap.is_some() && !(1..=12).contains(&h)) {
        return None;
    }
    let mut h = h;
    if ap == Some('p') && h < 12 {
        h += 12;
    }
    if ap == Some('a') && h == 12 {
        h = 0;
    }
    if ap.is_none() && !has_min && (1..=7).contains(&h) {
        h += 12;
    }
    Some((h, m))
}

fn day_index(w: &str) -> Option<i8> {
    DAYS.iter().position(|d| w.starts_with(d) && w.len() <= 9).map(|i| i as i8)
}

fn month_index(w: &str) -> Option<i8> {
    MONTHS.iter().position(|m| w.starts_with(m)).map(|i| i as i8 + 1)
}

fn at(now: &Zoned, days: i64, h: i8, m: i8) -> Option<Zoned> {
    let d = now.date().checked_add(days.days()).ok()?;
    d.at(h, m, 0, 0).to_zoned(now.time_zone().clone()).ok()
}

/// A future instant, in local time. None if it can't be read or isn't in the future.
pub fn parse(input: &str, now: &Zoned) -> Option<Timestamp> {
    let s = input.trim().to_lowercase().replace(',', "");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        return None;
    }
    if let Ok(t) = s.parse::<Timestamp>() {
        return (t > now.timestamp()).then_some(t);
    }
    if let Ok(dt) = s.to_uppercase().parse::<DateTime>() {
        let t = dt.to_zoned(now.time_zone().clone()).ok()?.timestamp();
        return (t > now.timestamp()).then_some(t);
    }
    let rel = s.strip_prefix("in ").unwrap_or(&s).replace(' ', "");
    if let Some(i) = rel.find(|c: char| c.is_ascii_alphabetic())
        && let (Ok(n), Some(u)) = (rel[..i].parse::<f64>(), unit(&rel[i..]))
    {
        return now.timestamp().checked_add(Span::new().seconds((n * u as f64) as i64)).ok();
    }

    let mut words: Vec<&str> = s.split(' ').collect();
    let mut days: Option<i64> = None;
    let mut date: Option<(i8, i8)> = None;
    let wd = now.weekday().to_sunday_zero_offset();
    match words[0] {
        "today" => (days, words) = (Some(0), words[1..].to_vec()),
        "tomorrow" | "tom" | "tmrw" => (days, words) = (Some(1), words[1..].to_vec()),
        _ => {
            let next = words[0] == "next";
            if next {
                words.remove(0);
            }
            if let Some(di) = words.first().and_then(|w| day_index(w)) {
                let d = (di - wd + 7) % 7;
                days = Some(if d == 0 { 7 } else { d as i64 });
                words.remove(0);
            } else if next && words.first() == Some(&"week") {
                let d = (8 - wd) % 7;
                days = Some(if d == 0 { 7 } else { d as i64 });
                words.remove(0);
            } else if next {
                return None;
            } else if words.len() >= 2 {
                let (a, b) = (words[0], words[1]);
                let num = |x: &str| if x.len() <= 2 { x.parse::<i8>().ok() } else { None };
                if let (Some(mo), Some(d)) = (month_index(a), num(b)) {
                    date = Some((mo, d));
                    words.drain(..2);
                } else if let (Some(mo), Some(d)) = (month_index(b), num(a)) {
                    date = Some((mo, d));
                    words.drain(..2);
                }
            }
        }
    }
    let rest = words.join(" ");
    let t = if rest.is_empty() { None } else { Some(time(&rest)?) };
    let out = if let Some((mo, d)) = date {
        let (h, m) = t.unwrap_or((DAY_START, 0));
        let mk = |y: i16| jiff::civil::date(y, mo, d).at(h, m, 0, 0).to_zoned(now.time_zone().clone()).ok();
        let first = mk(now.year())?;
        if first.timestamp() <= now.timestamp() { mk(now.year() + 1)? } else { first }
    } else if let Some(days) = days {
        let (h, m) = t.unwrap_or((DAY_START, 0));
        at(now, days, h, m)?
    } else if let Some((h, m)) = t {
        let today = at(now, 0, h, m)?;
        if today.timestamp() <= now.timestamp() { at(now, 1, h, m)? } else { today }
    } else {
        return None;
    };
    (out.timestamp() > now.timestamp()).then(|| out.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Zoned {
        // A Wednesday, 10:30 local.
        "2026-11-11T10:30:00[UTC]".parse().unwrap()
    }

    fn p(s: &str) -> Option<String> {
        parse(s, &now()).map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).strftime("%a %Y-%m-%d %H:%M").to_string())
    }

    #[test]
    fn reads_what_the_web_reads() {
        assert_eq!(p("in 2h").as_deref(), Some("Wed 2026-11-11 12:30"));
        assert_eq!(p("30m").as_deref(), Some("Wed 2026-11-11 11:00"));
        assert_eq!(p("tomorrow 9am").as_deref(), Some("Thu 2026-11-12 09:00"));
        assert_eq!(p("fri").as_deref(), Some("Fri 2026-11-13 08:00"));
        assert_eq!(p("wed").as_deref(), Some("Wed 2026-11-18 08:00"));
        assert_eq!(p("next mon 14:30").as_deref(), Some("Mon 2026-11-16 14:30"));
        assert_eq!(p("9am").as_deref(), Some("Thu 2026-11-12 09:00"));
        assert_eq!(p("5").as_deref(), Some("Wed 2026-11-11 17:00"));
        assert_eq!(p("tonight").as_deref(), Some("Wed 2026-11-11 20:00"));
        assert_eq!(p("nov 12 5pm").as_deref(), Some("Thu 2026-11-12 17:00"));
        assert_eq!(p("3 jan").as_deref(), Some("Sun 2027-01-03 08:00"));
        assert_eq!(p("2026-12-01T09:00").as_deref(), Some("Tue 2026-12-01 09:00"));
        assert_eq!(p("yesterday"), None);
        assert_eq!(p("2020-01-01T00:00"), None);
    }
}
