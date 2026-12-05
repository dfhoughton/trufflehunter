use std::collections::VecDeque;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanEnd {
    /// a timestamp at or after the end of the requested range was seen
    EndReached,
    /// the input was exhausted
    Eof,
}

// need to make this public so it can be seen in main.rs
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn fetch_lines(
    larry: &Larry,
    start: NaiveDateTime,
    end: NaiveDateTime,
    start_offset: Option<usize>,
    end_offset: Option<usize>,
    rx: Regex,
    before: usize,
    after: usize,
) -> Result<(usize, Vec<String>), Problem> {
    let window_start = start_offset.map_or(0, |o| o - 1);
    let i1 = window_start;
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
        return show_from(larry, i1, end, &rx, end_offset, window_start, before, after);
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
                    return show_from(larry, i3, end, &rx, end_offset, window_start, before, after);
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
            return show_from(larry, i2, end, &rx, end_offset, window_start, before, after);
        }
        if t3 < t1 {
            return Err(misordered(larry, i1, t1, i3, t3));
        }
        if t3 > t2 {
            return Err(misordered(larry, i3, t3, i2, t2));
        }
        if t3 == start {
            return show_from(larry, i3, end, &rx, end_offset, window_start, before, after);
        } else if t3 < start {
            i1 = i3;
            t1 = t3;
        } else {
            i2 = i3;
            t2 = t3;
        }
    }
}

// Sequentially scan a stream of lines (standard input, or newly appended log
// lines when following), emitting each line in [start, end) plus context.
// `first_index` is the 0-based line number of the first line read, used only
// for the indices passed to `emit`. Stops early with `ScanEnd::EndReached`
// once a timestamp at or after `end` is seen.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn scan_stream<R: BufRead>(
    reader: &mut R,
    start: NaiveDateTime,
    end: NaiveDateTime,
    rx: &Regex,
    before: usize,
    after: usize,
    first_index: usize,
    mut emit: impl FnMut(usize, &str),
) -> Result<ScanEnd, Problem> {
    let mut last: Option<(usize, NaiveDateTime, String)> = None;
    let mut ring: VecDeque<(usize, String)> = VecDeque::with_capacity(before);
    let mut in_range = false;
    let mut after_left = after;
    let mut idx = first_index;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if reader
            .read_until(b'\n', &mut buf)
            .map_err(|_| Problem::NormallyUnreachable)?
            == 0
        {
            return Ok(ScanEnd::Eof);
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        let s = String::from_utf8_lossy(&buf).into_owned();
        if let Some(nd) = timestamp(&s, rx) {
            if let Some((pi, pt, pl)) = &last {
                if nd < *pt {
                    return Err(Problem::MisorderedTimestamps(
                        *pi, *pt, pl.clone(), idx, nd, s.clone(),
                    ));
                }
            }
            last = Some((idx, nd, s.clone()));
        }
        let eff = last.as_ref().map(|(_, t, _)| *t);
        if let Some(t) = eff {
            if t >= end {
                if !in_range || after_left == 0 {
                    return Ok(ScanEnd::EndReached);
                }
                emit(idx, &s); // after-context
                after_left -= 1;
                idx += 1;
                continue;
            }
            if t >= start {
                if !in_range {
                    in_range = true;
                    for (bi, bl) in ring.drain(..) {
                        emit(bi, &bl);
                    }
                }
                emit(idx, &s);
                idx += 1;
                continue;
            }
        }
        if !in_range {
            // hold back up to `before` lines in case the range starts here
            if before > 0 {
                if ring.len() == before {
                    ring.pop_front();
                }
                ring.push_back((idx, s));
            }
        } else {
            emit(idx, &s);
        }
        idx += 1;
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

// show the lines after start index i up to a timestamp at or after end,
// padded with up to `before` lines before i and `after` lines after the
// range; the printed window never extends outside [window_start, end_offset)
#[allow(clippy::too_many_arguments)]
fn show_from(
    larry: &Larry,
    i: usize,
    end: NaiveDateTime,
    rx: &Regex,
    end_offset: Option<usize>,
    window_start: usize,
    before: usize,
    after: usize,
) -> Result<(usize, Vec<String>), Problem> {
    let first = i.saturating_sub(before).max(window_start);
    let offset = larry.offset(first).map_err(|_| Problem::NormallyUnreachable)?;
    let limit = end_offset.unwrap_or(larry.len()); // 0-based exclusive end of the window
    let mut file = larry
        .try_clone_file()
        .map_err(|_| Problem::NormallyUnreachable)?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| Problem::NormallyUnreachable)?;
    let mut reader = BufReader::new(file);
    let mut vec = Vec::new();
    let mut buf = Vec::new();
    let mut after_left = after;
    let mut past_end = false;
    for j in 0..limit.saturating_sub(first) {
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
        let idx = first + j;
        if past_end {
            if after_left > 0 {
                vec.push(s); // after-context
                after_left -= 1;
            } else {
                break;
            }
            continue;
        }
        if idx < i {
            vec.push(s); // before-context
            continue;
        }
        if let Some(nd) = timestamp(&s, rx) {
            if nd >= end {
                past_end = true;
                if after_left > 0 {
                    vec.push(s); // first after-context line
                    after_left -= 1;
                } else {
                    break;
                }
                continue;
            }
        }
        vec.push(s);
    }
    Ok((first, vec))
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
