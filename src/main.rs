mod cat;
mod error;
mod line_range;
mod template;

use cat::{NumberingMode, OutputOptions};
use clap::{ArgAction, CommandFactory, Parser, ValueEnum};
use line_range::{LineRange, RangeSet};
use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use template::Template;

const STDIN_AT_RANGE_ARG_PREFIX: &str = "\x1Flat-stdin-at-range:";
const RANGE_SUFFIX_FORMS: &str = "range suffix must be @N, @START:END, @:END, or @START:";

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ErrorMode {
    /// Report unreadable inputs as error banners in the output
    Banner,
    /// Report unreadable inputs on standard error, like cat
    Stderr,
}

#[derive(Parser)]
#[command(
    name = "lat",
    version,
    about = "cat with extras",
    long_about = "Concatenate FILE(s) to standard output, like cat(1).\n\n\
        In addition to common cat flags, lat can filter output to specific line \
        ranges and print a configurable heading before each file.",
    args_override_self = true,
    after_long_help = "\
LINE RANGES:
  A range is one of:
    N          Single line N
    START:END  Lines START through END, inclusive
    :END       Lines 1 through END
    START:     Lines START through end of file

  Ranges are 1-based and apply independently to each file. With -n or -b,
  displayed line numbers match original file positions (so may be non-contiguous).
  Do not prefix positive line numbers with +; @N:+COUNT is not count syntax.

  A negative line number counts from the end of the file: -1 is the last
  line. Examples:
    -5:        Last 5 lines (like tail -5)
    :-3        Everything through the 3rd-from-last line
    20:-20     Line 20 through the 20th-from-last
    -20:-10    A window near the end

  Negative bounds resolve against each file's total line count; a start
  before line 1 is clamped (-100: on a 5-line file shows all 5 lines) and
  a range that resolves empty shows nothing. Reading stdin with a negative
  bound buffers all input to find the end.

PER-FILE RANGES (-R):
  With -R, append @RANGE to any file argument:
    file.txt@5             Line 5 only
    file.txt@1:10          Lines 1-10
    file.txt@:20           First 20 lines
    file.txt@10:           Line 10 to end
    file.txt@-5:           Last 5 lines
    file.txt@1:10@50:60    Both ranges (stack any number of @RANGE)

  Stacked ranges are shown in file order, merged where they overlap.
  Files without @ are shown in full. The same file can appear multiple
  times with different ranges. Use -@RANGE (or @RANGE) to filter stdin
  (e.g. -@1:10, @1:10, or @1:10@50:60).

  Existing filenames containing @ are read literally. Otherwise, a final
  @ component that looks like a range but is malformed is an error.

ERRORS:
  In lat mode, an input that cannot be read (missing file, permission
  denied, ...) is reported as an error banner in the file's position in
  the output, and lat still exits non-zero. Use --errors=stderr (or -C)
  for cat-style reporting on standard error. Mid-read and usage errors
  always go to stderr.

HEADING TEMPLATES:
  The default template is: \\R─── {} ({#C} shown / {#T} total){{1* }}{{-3*─}}\\R
  It prints a blank line, a filename with line counts, and a right border on a terminal.

  Doubled braces make any placeholder terminal-only. For example, {{/}} expands
  like {/} on a terminal and is omitted when stdout is redirected.

  Path placeholders:
    {}    Full path          {/}   Basename
    {//}  Parent directory   {.}   Path without extension
    {/.}  Basename without extension

  Repeat placeholders:
    {N*TEXT}   Repeat TEXT N times
    {*TEXT}    Repeat TEXT to fill remaining terminal width
    {-N*TEXT}  Fill remaining width, but repeat TEXT at least N times

  Line/entry count placeholders:
    {#B}  Range begin line (or first directory entry)
    {#E}  Range end line (or last directory entry)
    {#C}  Count of lines or directory entries shown
    {#T}  Total number of lines or directory entries

  Escapes: \\a \\b \\f \\n \\r \\t \\v \\\\ \\{ \\uNNNN \\R (platform newline)
  Inside placeholders: \\} for literal }, \\\\ for literal \\

  Standard input is shown as <stdin> in headings. For portable ranged stdin,
  prefer -@RANGE or @RANGE. On Unix, /dev/stdin and /dev/fd/0 are also treated
  as aliases for -."
)]
struct Args {
    /// Files to concatenate (- for stdin)
    #[arg(value_name = "FILE", default_value = "-")]
    files: Vec<PathBuf>,

    // --- lat-specific ---
    /// Act as plain cat
    #[arg(
        short = 'C',
        long = "cat",
        long_help = "By default, lat implicitly enables -R (per-file @RANGE syntax), \
            --heading (file headings), -D (directory listing), and -n (line numbering), \
            and reports unreadable inputs as error banners (see --errors). \
            Use -C to disable these defaults; each can still be re-enabled explicitly \
            (e.g. -C -n for plain cat with line numbers)."
    )]
    cat_mode: bool,

    /// Filter output to line range
    #[arg(
        short = 'r', long = "line-range", value_name = "RANGE",
        action = ArgAction::Append,
        allow_hyphen_values = true,
        long_help = "Display only lines within RANGE (e.g. 5, 5:10, :10, 5:). \
            Negative line numbers count from the end of the file (-1 is the \
            last line), so -r -5: shows the last 5 lines like tail. \
            May be repeated; lines matching any range are shown."
    )]
    line_ranges: Vec<String>,

    /// Enable FILE@RANGE syntax for per-file ranges
    #[arg(
        short = 'R',
        long = "at-range",
        conflicts_with = "line_ranges",
        long_help = "Enable FILE@RANGE syntax in file arguments for per-file line ranges \
            (e.g. file.txt@1:10, or file.txt@-5: for the last 5 lines). \
            Ranges can be stacked: file.txt@1:10@50:60 shows both ranges. \
            Files without @RANGE are shown in full. \
            Use -@RANGE (or @RANGE) to filter stdin (e.g. -@1:10 or @1:10). \
            Existing filenames containing @ win; otherwise a malformed range-like \
            final @ component is an error. \
            Cannot be combined with -r."
    )]
    at_range: bool,

    /// Enable directory listing
    #[arg(
        short = 'D',
        long = "dir",
        long_help = "Enable passing directory names to lat. Otherwise lat produces \
            an error when passed the path to a directory. Lat will display the \
            directory in a manner similar to how it displays files, with the \
            \"content\" being roughly equivalent to default `ls -1F <dir>`. \
            Heading counts report the number of entries emitted. \
            With -r or -R, line ranges are ignored for directories and lat prints a warning. \
            On by default (see -C)."
    )]
    dir_mode: bool,

    /// Show headings, optionally with a custom template
    #[arg(
        long,
        value_name = "TEMPLATE",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = template::DEFAULT_HEADING,
        overrides_with = "no_heading",
        long_help = "Show a heading before each file. Use --heading=TEMPLATE to set a \
            custom template. A bare --heading selects the built-in template. Headings \
            are enabled by default in lat mode (see -C). The last heading flag wins. \
            See HEADING TEMPLATES."
    )]
    heading: Option<String>,

    /// Hide file headings
    #[arg(long, overrides_with = "heading")]
    no_heading: bool,

    /// Use absolute paths in heading placeholders
    #[arg(
        short = 'B',
        long = "absolute-paths",
        long_help = "Use absolute paths when expanding heading path placeholders \
            like {} and {/}. By default, placeholders use the original path \
            string from the command line."
    )]
    absolute_paths: bool,

    /// Where to report unreadable-input errors
    #[arg(
        long = "errors",
        value_name = "MODE",
        value_enum,
        long_help = "Where to report errors for inputs that cannot be read \
            (missing files, permission denied, and similar). 'banner' prints \
            the error as a banner on stdout, in the file's position \
            in the output; 'stderr' prints errors to standard error after all \
            output, like cat. The default is banner in lat mode and stderr \
            with -C. banner requires headings; when headings are disabled, \
            errors fall back to stderr. The exit status is non-zero either \
            way. Errors that occur mid-read, and usage errors, always go to \
            stderr."
    )]
    errors: Option<ErrorMode>,

    /// Replace OS path separator in placeholders
    #[arg(
        long = "path-separator",
        value_name = "STRING",
        long_help = "Replace the OS path separator (e.g. \\ on Windows, / on Unix) \
            with STRING when expanding heading path placeholders. This only affects \
            placeholder output, not file lookup."
    )]
    path_separator: Option<String>,

    // --- cat-compatible ---
    /// Number all output lines
    #[arg(
        short = 'n',
        long = "number",
        long_help = "Number all output lines. Enabled by default in lat mode (see -C). \
            With -r or -R ranges, displayed line numbers match original file positions \
            (so may be non-contiguous)."
    )]
    number: bool,

    /// Number non-empty output lines (overrides -n)
    #[arg(
        short = 'b',
        long = "number-nonblank",
        long_help = "Number non-empty output lines. Overrides -n."
    )]
    number_nonblank: bool,

    /// Suppress repeated empty output lines
    #[arg(
        short = 's',
        long = "squeeze-blank",
        long_help = "Suppress repeated empty output lines (like cat -s)."
    )]
    squeeze_blank: bool,

    /// Equivalent to -vET
    #[arg(
        short = 'A',
        long = "show-all",
        long_help = "Show all non-printing characters and ends/tabs. Equivalent to -vET."
    )]
    show_all: bool,

    /// Display $ at end of each line
    #[arg(
        short = 'E',
        long = "show-ends",
        long_help = "Display a $ at end of each line (like cat -E)."
    )]
    show_ends: bool,

    /// Display TAB characters as ^I
    #[arg(
        short = 'T',
        long = "show-tabs",
        long_help = "Display TAB characters as ^I (like cat -T)."
    )]
    show_tabs: bool,

    /// Use ^ and M- notation, except for LF and TAB
    #[arg(
        short = 'v',
        long = "show-nonprinting",
        long_help = "Use ^ and M- notation, except for LF and TAB (like cat -v)."
    )]
    show_nonprinting: bool,

    /// Equivalent to -vE
    #[arg(short = 'e', long_help = "Equivalent to -vE.")]
    show_nonprinting_ends: bool,

    /// Equivalent to -vT
    #[arg(short = 't', long_help = "Equivalent to -vT.")]
    show_nonprinting_tabs: bool,

    /// (ignored)
    #[arg(short = 'u', hide = true)]
    _ignored_u: bool,
}

/// Parse one or more @-separated ranges (e.g. "1:10" or "1:10@50:60").
fn parse_stacked_ranges(s: &str) -> Result<Vec<LineRange>, error::LatError> {
    s.split('@').map(LineRange::parse).collect()
}

fn looks_like_line_range(s: &str) -> bool {
    let s = s.trim();
    s.is_empty()
        || s.contains(':')
        || s.as_bytes()
            .first()
            .is_some_and(|&b| b.is_ascii_digit() || matches!(b, b'+' | b'-'))
}

/// Parse a file argument with optional stacked @RANGE suffixes (used with
/// -R), e.g. file@1:10 or file@1:10@50:60.
fn parse_file_at_range(arg: &str) -> Result<(PathBuf, Option<RangeSet>), String> {
    // Stdin: bare "-" or -@RANGE / @RANGE
    if arg == "-" {
        return Ok((PathBuf::from(arg), None));
    }
    if let Some(range_part) = arg
        .strip_prefix("-@")
        .or_else(|| arg.strip_prefix(STDIN_AT_RANGE_ARG_PREFIX))
    {
        let ranges = parse_stacked_ranges(range_part)
            .map_err(|e| format!("-@{range_part}: {e}; {RANGE_SUFFIX_FORMS}"))?;
        return Ok((PathBuf::from("-"), Some(RangeSet::new(ranges))));
    }

    // If the full string exists as a file on disk, treat as literal filename
    let full_path = PathBuf::from(arg);
    if full_path.exists() {
        return Ok((full_path, None));
    }

    // Strip @RANGE suffixes from the right, stopping early if the remaining
    // string exists on disk (so filenames containing @ still win).
    let mut rest = arg;
    let mut ranges: Vec<LineRange> = Vec::new();
    while let Some(at_pos) = rest.rfind('@') {
        let range_text = &rest[at_pos + 1..];
        let range = match LineRange::parse(range_text) {
            Ok(range) => range,
            Err(error) if looks_like_line_range(range_text) => {
                return Err(format!("{arg}: {error}; {RANGE_SUFFIX_FORMS}"));
            }
            Err(_) => break,
        };
        ranges.push(range);
        rest = &rest[..at_pos];
        if std::path::Path::new(rest).exists() {
            break;
        }
    }

    if ranges.is_empty() {
        // No @ or unparseable range: treat as literal filename
        return Ok((PathBuf::from(arg), None));
    }
    Ok((PathBuf::from(rest), Some(RangeSet::new(ranges))))
}

fn preprocess_stdin_at_range_args<I>(args: I) -> Vec<OsString>
where
    I: IntoIterator<Item = OsString>,
{
    args.into_iter()
        .enumerate()
        .map(|(i, arg)| {
            if i > 0
                && let Some(s) = arg.as_os_str().to_str()
                && let Some(range_part) = s.strip_prefix("-@").or_else(|| {
                    let range_part = s.strip_prefix("@")?;
                    parse_stacked_ranges(range_part).ok().map(|_| range_part)
                })
            {
                return OsString::from(format!("{STDIN_AT_RANGE_ARG_PREFIX}{range_part}"));
            }
            arg
        })
        .collect()
}

fn is_preprocessed_stdin_at_range_arg(path: &std::path::Path) -> bool {
    path.to_string_lossy()
        .starts_with(STDIN_AT_RANGE_ARG_PREFIX)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SeenFlag {
    Short(char),
    Long(String),
}

fn push_unique(seen: &mut Vec<SeenFlag>, flag: SeenFlag) {
    if !seen.contains(&flag) {
        seen.push(flag);
    }
}

fn short_takes_value(short: char) -> bool {
    short == 'r'
}

fn long_takes_value(long: &str) -> bool {
    matches!(long, "line-range" | "path-separator" | "errors")
}

fn find_arg<'a>(cmd: &'a clap::Command, flag: &SeenFlag) -> Option<&'a clap::Arg> {
    cmd.get_arguments().find(|arg| match flag {
        SeenFlag::Short(s) => arg.get_short() == Some(*s),
        SeenFlag::Long(l) => arg.get_long() == Some(l.as_str()),
    })
}

fn indent_lines(s: &str, prefix: &str) -> String {
    let mut out = String::new();
    for (i, line) in s.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(prefix);
        out.push_str(line);
    }
    out
}

/// Special help behavior:
/// - `--help` always uses clap's full help (default behavior).
/// - `-h` uses clap's summary help (default behavior).
/// - `-h` plus any other flags prints the summary help plus detailed help for the other flags.
fn maybe_print_help_plus_flag_details_then_exit() {
    let argv: Vec<OsString> = std::env::args_os().collect();

    let mut has_short_help = false;
    let mut has_long_help = false;
    let mut other_flags: Vec<SeenFlag> = Vec::new();

    let mut i = 1usize;
    while i < argv.len() {
        let s = argv[i].to_string_lossy();
        if s == "--" {
            break;
        }

        if s == "--help" {
            has_long_help = true;
            i += 1;
            continue;
        }

        if s == "-h" {
            has_short_help = true;
            i += 1;
            continue;
        }

        if s == "-" || s.starts_with("-@") {
            i += 1;
            continue;
        }

        if let Some(long) = s.strip_prefix("--") {
            if long.is_empty() {
                i += 1;
                continue;
            }

            let (name, has_equals) = match long.split_once('=') {
                Some((n, _)) => (n, true),
                None => (long, false),
            };

            if name == "help" {
                has_long_help = true;
                i += 1;
                continue;
            }

            push_unique(&mut other_flags, SeenFlag::Long(name.to_string()));
            if long_takes_value(name) && !has_equals && i + 1 < argv.len() {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(shorts) = s.strip_prefix('-') {
            if shorts.is_empty() {
                i += 1;
                continue;
            }

            let mut consumed = 1usize;
            let mut chars = shorts.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == 'h' {
                    has_short_help = true;
                } else {
                    push_unique(&mut other_flags, SeenFlag::Short(ch));
                }

                if short_takes_value(ch) {
                    if chars.peek().is_none() && i + 1 < argv.len() {
                        consumed = 2;
                    }
                    break;
                }
            }

            i += consumed;
            continue;
        }

        i += 1;
    }

    if has_long_help {
        let _ = Args::command().print_long_help();
        println!();
        std::process::exit(0);
    }

    if !has_short_help || other_flags.is_empty() {
        return;
    }

    let mut cmd = Args::command();
    if cmd.print_help().is_ok() {
        println!();
    }

    let cmd_lookup = Args::command();
    for flag in other_flags {
        if let Some(arg) = find_arg(&cmd_lookup, &flag) {
            let mut names = Vec::new();
            if let Some(s) = arg.get_short() {
                names.push(format!("-{s}"));
            }
            if let Some(l) = arg.get_long() {
                names.push(format!("--{l}"));
            }
            let header = if names.is_empty() {
                "Argument".to_string()
            } else {
                names.join(", ")
            };

            let help = arg
                .get_long_help()
                .or_else(|| arg.get_help())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "(no detailed help available)".to_string());

            println!();
            println!("{header}:");
            println!("{}", indent_lines(&help, "  "));
        } else {
            let header = match &flag {
                SeenFlag::Short(c) => format!("-{c}"),
                SeenFlag::Long(l) => format!("--{l}"),
            };
            println!();
            println!("{header}:");
            println!("  (unknown flag)");
        }
    }

    std::process::exit(0);
}

fn main() {
    // Reset SIGPIPE to default (Rust ignores it). Without this,
    // piping to `head` etc. produces "Broken pipe" errors.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    maybe_print_help_plus_flag_details_then_exit();

    let args = Args::parse_from(preprocess_stdin_at_range_args(std::env::args_os()));

    // Build files with per-file ranges
    let implicit_lat = !args.cat_mode;
    let has_stdin_at_range_arg = args
        .files
        .iter()
        .any(|path| is_preprocessed_stdin_at_range_arg(path));
    if has_stdin_at_range_arg && !args.line_ranges.is_empty() {
        eprintln!("lat: -@RANGE cannot be combined with -r/--line-range");
        std::process::exit(1);
    }
    let at_range_active =
        args.at_range || has_stdin_at_range_arg || (implicit_lat && args.line_ranges.is_empty());

    let files_with_ranges: Vec<(PathBuf, Option<RangeSet>)> = if at_range_active {
        // -R mode: parse FILE@RANGE syntax
        let mut results = Vec::new();
        for arg in &args.files {
            let arg_str = arg.to_string_lossy();
            match parse_file_at_range(&arg_str) {
                Ok(parsed) => results.push(parsed),
                Err(e) => {
                    eprintln!("lat: {e}");
                    std::process::exit(1);
                }
            }
        }
        results
    } else {
        // Normal mode: parse -r flags into global RangeSet, pair with each file
        let ranges: Vec<LineRange> = match args
            .line_ranges
            .iter()
            .map(|s| LineRange::parse(s))
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("lat: {e}");
                std::process::exit(1);
            }
        };
        let range_set = if ranges.is_empty() {
            None
        } else {
            Some(RangeSet::new(ranges))
        };

        args.files
            .iter()
            .map(|f| (f.clone(), range_set.clone()))
            .collect()
    };

    let stdout_is_tty = io::stdout().is_terminal();
    let heading_template = if !args.no_heading && (implicit_lat || args.heading.is_some()) {
        let tmpl_str = args.heading.as_deref().unwrap_or(template::DEFAULT_HEADING);
        match Template::parse(tmpl_str, stdout_is_tty) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("lat: {e}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };

    // Determine output options
    let show_ends = args.show_all || args.show_ends || args.show_nonprinting_ends;
    let show_tabs = args.show_all || args.show_tabs || args.show_nonprinting_tabs;
    let show_nonprint = args.show_all
        || args.show_nonprinting_ends
        || args.show_nonprinting_tabs
        || args.show_nonprinting;

    let number = if args.number_nonblank {
        NumberingMode::NonEmpty
    } else if args.number || implicit_lat {
        NumberingMode::All
    } else {
        NumberingMode::None
    };

    let list_dirs = args.dir_mode || implicit_lat;

    let options = OutputOptions {
        number,
        squeeze_blank: args.squeeze_blank,
        show_tabs,
        show_ends,
        show_nonprint,
        list_dirs,
    };

    // Terminal width: tty > $COLUMNS > 80
    let terminal_width = terminal_size::terminal_size()
        .map(|(w, _)| w.0 as usize)
        .or_else(|| std::env::var("COLUMNS").ok().and_then(|s| s.parse().ok()))
        .unwrap_or(80);

    // Error banners are a lat-mode default; -C opts into cat-conformant
    // stderr reporting. Either default can be overridden with --errors,
    // but inline banners require headings.
    let error_mode = args.errors.unwrap_or(if implicit_lat {
        ErrorMode::Banner
    } else {
        ErrorMode::Stderr
    });
    let inline_errors = error_mode == ErrorMode::Banner && heading_template.is_some();

    let outcome = cat::cat_files(
        &files_with_ranges,
        &options,
        heading_template.as_ref(),
        args.absolute_paths,
        args.path_separator.as_deref(),
        cat::TerminalOutput {
            width: terminal_width,
            is_tty: stdout_is_tty,
        },
        inline_errors,
    );

    for warning in &outcome.warnings {
        eprintln!("lat: warning: {warning}");
    }
    for e in &outcome.stderr_errors {
        eprintln!("lat: {e}");
    }
    if outcome.error_count > 0 {
        std::process::exit(outcome.error_count.min(125) as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAN_PAGE: &str = include_str!("../man/lat.1");

    #[test]
    fn man_page_documents_every_visible_cli_option() {
        let normalized = MAN_PAGE.replace("\\-", "-");
        let command = Args::command();

        for arg in command.get_arguments().filter(|arg| !arg.is_hide_set()) {
            if let Some(short) = arg.get_short() {
                let flag = format!("-{short}");
                assert!(
                    normalized.contains(&flag),
                    "man page does not document {flag}"
                );
            }
            if let Some(long) = arg.get_long() {
                let flag = format!("--{long}");
                assert!(
                    normalized.contains(&flag),
                    "man page does not document {flag}"
                );
            }
        }

        assert!(
            !normalized.contains("--lat"),
            "man page still documents removed --lat"
        );
        assert!(
            !MAN_PAGE.contains(".BR \\-N"),
            "man page still documents removed -N"
        );
    }

    #[test]
    fn man_page_header_matches_package_version() {
        let header = MAN_PAGE.lines().next().expect("man page has a header");
        let expected = format!("\"lat {}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            header.contains(&expected),
            "man page header {header:?} does not contain {expected:?}"
        );
    }
}
