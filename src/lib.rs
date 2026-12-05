use std::io::{BufRead, BufReader, Seek, SeekFrom};

use chrono::{NaiveDate, NaiveDateTime};
use larry::Larry;
use regex::Regex;

// need to make this public so it can be seen in main.rs
#[doc(hidden)]
pub const DEFAULT_FORMAT: &str = r#"(?:[^\d'"`>]|^)(?P<year>[0-9]{4})\D{1,2}(?P<month>[0-9]{1,2})\D{1,2}(?P<day>[0-9]{1,2})\D{1,2}(?P<hour>[0-9]{1,2})\D{1,2}(?P<minute>[0-9]{1,2})\D{1,2}(?P<second>[0-9]{1,2})(?:[^\d'"`<]|$)"#;

// need to make this public so it can be seen in main.rs
#[doc(hidden)]
#[derive(Debug)]
pub enum Problem {
    LogAfter,
    LogBefore,
    NoTimestamps,
    MisorderedTimestamps(usize, NaiveDateTime, String, usize, NaiveDateTime, String),
    NormallyUnreachable, // to mark code that should only be reachable in testing
}

// need to make this public so it can be seen in main.rs
#[doc(hidden)]
pub fn fetch_lines(
    larry: &Larry,
    start: NaiveDateTime,
    end: NaiveDateTime,
    start_offset: Option<usize>,
    end_offset: Option<usize>,
    rx: Regex,
) -> Result<(usize, Vec<String>), Problem> {
    let i1 = start_offset.map_or(0, |o| o - 1);
    let Some((mut i1, mut t1)) = get_timestamp(larry, i1, &rx, true) else {
        return Err(Problem::NoTimestamps);
    };
    if t1 > end {
        return Err(Problem::LogAfter);
    }
    let i2 = end_offset.unwrap_or(larry.len()) - 1;
    let Some((mut i2, mut t2)) = get_timestamp(larry, i2, &rx, false) else {
        return Err(Problem::NormallyUnreachable);
    };
    if t2 < start {
        return Err(Problem::LogBefore);
    }
    if t2 < t1 {
        return Err(misordered(larry, i1, t1, i2, t2));
    }
    if t1 >= start {
        return show_from(larry, i1, end, &rx, end_offset);
    }
    // find first line in range via binary search
    loop {
        if i2 - i1 < 10 {
            // search linearly
            let mut i = i1 + 1;
            while i <= i2 {
                let (i3, t3) = get_timestamp(larry, i, &rx, true).unwrap();
                if t3 < t1 {
                    return Err(misordered(larry, i1, t1, i3, t3));
                }
                if t3 > t2 {
                    return Err(misordered(larry, i3, t3, i2, t2));
                }
                if t3 >= start {
                    return show_from(larry, i3, end, &rx, end_offset);
                }
                i = i3 + 1;
            }
            unreachable!();
        }
        let i = estimate_index(&start, i1, &t1, i2, &t2);
        let (i3, t3) = get_timestamp(larry, i, &rx, true).unwrap();
        let mut flipped_once = false;
        let (i3, t3) = if i3 == i2 {
            // we've found two adjacent timestamps that bracket the start time
            flipped_once = true;
            get_timestamp(larry, i, &rx, false).unwrap()
        } else {
            (i3, t3)
        };
        if flipped_once && i3 == i1 {
            return show_from(larry, i2, end, &rx, end_offset);
        }
        if t3 < t1 {
            return Err(misordered(larry, i1, t1, i3, t3));
        }
        if t3 > t2 {
            return Err(misordered(larry, i3, t3, i2, t2));
        }
        if t3 == start {
            return show_from(larry, i3, end, &rx, end_offset);
        } else if t3 < start {
            i1 = i3;
            t1 = t3;
        } else {
            i2 = i3;
            t2 = t3;
        }
    }
}

fn misordered(larry: &Larry, i1: usize, t1: NaiveDateTime, i2: usize, t2: NaiveDateTime) -> Problem {
    Problem::MisorderedTimestamps(i1, t1, line_lossy(larry, i1), i2, t2, line_lossy(larry, i2))
}

// read a line, replacing invalid UTF-8 rather than failing
fn line_lossy(larry: &Larry, i: usize) -> String {
    larry
        .read_bytes(i)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

// show the lines after start index i up to a timestamp at or after end
fn show_from(
    larry: &Larry,
    i: usize,
    end: NaiveDateTime,
    rx: &Regex,
    end_offset: Option<usize>,
) -> Result<(usize, Vec<String>), Problem> {
    let offset = larry.offset(i).map_err(|_| Problem::NormallyUnreachable)?;
    let end_offset = end_offset.unwrap_or(larry.len()) - i;
    let mut file = larry
        .try_clone_file()
        .map_err(|_| Problem::NormallyUnreachable)?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| Problem::NormallyUnreachable)?;
    let mut reader = BufReader::new(file);
    let mut vec = Vec::new();
    let mut buf = Vec::new();
    for _ in 0..end_offset {
        buf.clear();
        if reader
            .read_until(b'\n', &mut buf)
            .map_err(|_| Problem::NormallyUnreachable)?
            == 0
        {
            break; // EOF
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        let s = String::from_utf8_lossy(&buf).into_owned();
        if let Some(nd) = timestamp(&s, rx) {
            if nd >= end {
                break;
            }
        }
        vec.push(s);
    }
    Ok((i, vec))
}

// estimate the index of time t given the indices of times t1 and t2
fn estimate_index(
    t: &NaiveDateTime,
    i1: usize,
    t1: &NaiveDateTime,
    i2: usize,
    t2: &NaiveDateTime,
) -> usize {
    if t <= t1 {
        // at this point t cannot be after t2
        i1
    } else {
        let numerator = t.and_utc().timestamp() - t1.and_utc().timestamp();
        let denominator = t2.and_utc().timestamp() - t1.and_utc().timestamp();
        let f = numerator as f64 / denominator as f64;
        let n = (i2 + 1 - i1) as f64;
        let estimate = i1 + (n * f).round() as usize;
        // we know it is not either end point
        if estimate <= i1 {
            i1 + 1
        } else if estimate >= i2 {
            i2 - 1
        } else {
            estimate
        }
    }
}

fn get_timestamp(
    larry: &Larry,
    i: usize,
    time_format: &Regex,
    down: bool,
) -> Option<(usize, NaiveDateTime)> {
    let mut i = i;
    loop {
        match larry.read_bytes(i) {
            Ok(bytes) => {
                let s = String::from_utf8_lossy(&bytes);
                if let Some(nd) = timestamp(&s, time_format) {
                    return Some((i, nd));
                }
                if down {
                    i += 1
                } else if i == 0 {
                    return None;
                } else {
                    i -= 1
                }
            }
            Err(_) => return None,
        }
    }
}

fn timestamp(line: &str, time_format: &Regex) -> Option<NaiveDateTime> {
    let captures = time_format.captures(line)?;
    let year = captures.name("year")?.as_str().parse::<i32>().unwrap_or(0);
    let month = captures.name("month")?.as_str().parse::<u32>().ok()?;
    let day = captures.name("day")?.as_str().parse::<u32>().ok()?;
    let hour = captures.name("hour")?.as_str().parse::<u32>().ok()?;
    let minute = captures.name("minute")?.as_str().parse::<u32>().ok()?;
    let second = captures.name("second")?.as_str().parse::<u32>().ok()?;
    NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, second)
}
