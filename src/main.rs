use std::path::Path;
use std::process;

use clap::{CommandFactory, Parser};
use larry::Larry;
use regex::Regex;
use trufflehunter::{fetch_lines, Problem, DEFAULT_FORMAT};

#[derive(Parser)]
#[command(name = "hun", version, author, about)]
struct Args {
    /// The log file to search in
    log: Option<String>,
    /// The period of time to search for events in
    when: Vec<String>,
    /// The time stamp format
    #[arg(short = 'f', long, value_name = "rx")]
    format: Option<String>,
    /// Long help information explaining formats and time expressions
    #[arg(long)]
    long_help: bool,
    /// Provide the precise time range and line numbers
    #[arg(long)]
    verbose: bool,
    /// The first line to search from
    #[arg(short = 's', long = "start-line", value_name = "n")]
    start: Option<usize>,
    /// The last line to search to
    #[arg(short = 'e', long = "end-line", value_name = "n")]
    end: Option<usize>,
}

fn main() {
    let args = Args::parse();
    if args.long_help {
        let mut cmd = Args::command();
        cmd.print_help().ok();
        println!("\n\n{}", long_help());
        return;
    }
    if let Err(msg) = run(&args) {
        eprintln!("ERROR: {}\n\n{}", msg, Args::command().render_usage());
        process::exit(1);
    }
}

fn run(args: &Args) -> Result<(), String> {
    let Some(log) = &args.log else {
        return Err("no log file provided".to_string());
    };
    if args.when.is_empty() {
        return Err("no time expression provided".to_string());
    }
    let expr = args.when.join(" ");
    let range = two_timer::parse(&expr, None)
        .map_err(|e| format!("problem with time \"{}\": {}", expr, e.msg()))?;
    let (d1, d2) = (range.start, range.end);
    let larry = Larry::new(Path::new(log))
        .map_err(|e| format!("problem with file {}: {}", log, e))?;
    let pat = args.format.as_deref().unwrap_or(DEFAULT_FORMAT);
    let rx = Regex::new(pat)
        .map_err(|error| format!("problem with format \"{}\": {}", pat, error))?;
    let start_offset = check_line(args.start, "--start-line")?;
    let end_offset = check_line(args.end, "--end-line")?;
    if let (Some(s), Some(e)) = (start_offset, end_offset) {
        if s > e {
            return Err(format!(
                "--start-line {} is greater than --end-line {}",
                s, e
            ));
        }
    }
    if args.verbose {
        println!("searching for events in the range {} - {}", d1, d2);
    }
    match fetch_lines(&larry, d1, d2, start_offset, end_offset, rx) {
        Err(p) => Err(describe_problem(&p)),
        Ok((offset, lines)) => {
            if args.verbose {
                if lines.is_empty() {
                    println!("no events found");
                } else {
                    // fetch_lines returns a 0-based index; line numbers shown to the user are 1-based
                    println!("lines {} - {}", offset + 1, offset + lines.len());
                }
            }
            for line in &lines {
                println!("{}", line);
            }
            Ok(())
        }
    }
}

fn check_line(value: Option<usize>, flag: &str) -> Result<Option<usize>, String> {
    match value {
        Some(0) => Err(format!("{} must be greater than 0", flag)),
        other => Ok(other),
    }
}

fn describe_problem(p: &Problem) -> String {
    match p {
        Problem::NoTimestamps => "no timestamps found".to_string(),
        Problem::LogAfter => "events in log are after period sought".to_string(),
        Problem::LogBefore => "events in log are before period sought".to_string(),
        Problem::MisorderedTimestamps(i1, t1, l1, i2, t2, l2) => format!(
            "the timestamp on line {}, {}, is misordered relative to that on line {}, {}\nline {}: {}\nline {}: {}",
            i1 + 1, t1, i2 + 1, t2, i1 + 1, l1, i2 + 1, l2
        ),
        Problem::NormallyUnreachable => unreachable!(),
    }
}

fn long_help() -> String {
    String::from(
        r#"
Trufflehunter (hun) is a tool for quickly extracting lines from a log file
within a specified time range. Its required arguments are a log file name and
a time expression.

Examples
========

    > hun log.txt from 3 am today until 3:15
    2019-01-12 3:00:01 -- tomorrow and tomorrow and tomorrow
    sometimes there's garbage between timestamps
    2019-01-12 3:05:13 -- creeps in this petty pace from day to day
    2019-01-12 3:06:00 -- to the last syllable of recorded time
    [exit stage left pursued by bear]
    2019-01-12 3:10:23 -- and all our yesterdays have lighted fools
    2019-01-12 3:14:59 -- the way to dusty death

    > hun --verbose log.txt from 3 am today until 3:06
    lines 12345 - 12349
    2019-01-12 3:00:01 -- tomorrow and tomorrow and tomorrow
    sometimes there's garbage between timestamps
    2019-01-12 3:05:13 -- creeps in this petty pace from day to day
    2019-01-12 3:06:00 -- to the last syllable of recorded time
    [exit stage left pursued by bear]

Time Expressions
================

Trufflehunter uses the two_timer crate to parse time expressions. The
range of time expressions it will understand would be somewhat arduous to
enumerate. In general they fit one of these patterns

    <time>
    from <time a> to <time b>
    <period> around/before/after <time>

The two_timer parser is meant to emulate the semantics of English temporal
expressions. You can experiment to see what it will accept. When in doubt,
it doesn't hurt to be be specific. E.g.,
    
    5 minutes before and after 3:13:45 PM on June 5, 1910

Timestamp Formats
=================

A time stamp format must be a string that can compile to a regular expression
with named capturing groups for "year", "month", "day", "minute", "hour", and
"second". No named captures are required, but a format without any captures
won't do a very good job finding timestamps. Be aware that you cannot reuse a
named capture name in Rust regexes. The expression

    (?<foo>f) (?<bar>b) | (?<bar>b) (?<foo>f)

is ill-formed.

The default format is

    "#,
    ) + DEFAULT_FORMAT
        + r#"

This is meant to match most log timestamps without matching quoted timestamps
in logged SQL or a data serialization language such as JSON or XML.

This is obviously quite a bit to type on the command line. Most often the
default pattern will match a log file's timestamps.

If a line contains no timestamp it will be treated as having the same timestamp
as closest line before it with a timestamp.

Start and End Lines
===================

The --start-line and --end-line options allow one to work around misordered log
lines or failures of the time format. If trufflehunter errors out because it
encounters misordered, or "misordered", lines, you may be able to work around
these rough patches by specifying a sub-range of lines to search in.

The Name
========

The truffles trufflehunter hunts are the desired periods in logs. Trufflehunter
is also the name of a talking badger in the Chronicles of Narnia.
"#
}
