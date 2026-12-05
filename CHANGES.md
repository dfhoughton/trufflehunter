# Change Log

## 0.3.0 *2026-12-05*
* added -C/--context, -A/--after-context, and -B/--before-context options (grep-style context lines; -C n equals -B n -A n, larger value wins per side)
* added --follow: prints events already in the log, then watches for appended lines in the range and stops once the end of the range is reached
* the log file may now be given as "-" to read from standard input (scanned sequentially, no binary search)
* renamed --format to --timestamp-format; --format still works as a deprecated alias
* 14 tests including context and stream-scan tests; clippy-clean

## 0.2.0 *2026-12-05*
* edition 2018 -> 2021; minimum supported Rust version is now 1.85 (`rust-version` in `Cargo.toml`)
* clap 2 -> clap 4 (derive API); the command-line interface is unchanged
* larry 0.3 -> 0.4, two_timer 1 -> 3 (`parse` now returns a `TimeRange` struct); rand 0.6 -> 0.9 (dev-dependency)
* dropped `extern crate` declarations and `lazy_static` (replaced by `std::sync::LazyLock`); deprecated chrono constructors replaced with their `_opt` variants
* release profile: `lto = true`, `codegen-units = 1`
* fixed crash on logs containing invalid UTF-8: lines are now decoded lossily instead of aborting the search
* user-facing line numbers (`--verbose` output and misordered-timestamp errors) are now 1-based, consistent with `--start-line`/`--end-line`
* 12 tests including an invalid-UTF-8 regression test; clippy-clean
