mod cat;
mod error;
mod line_range;
mod template;

use cat::{NumberingMode, OutputOptions};
use clap::{ArgAction, Parser};
use line_range::{LineRange, RangeSet};
use std::path::PathBuf;
use template::Template;

#[derive(Parser)]
#[command(
    name = "lat",
    version,
    about = "cat with extras",
    long_about = "Concatenate FILE(s) to standard output, like cat(1).\n\n\
        In addition to common cat flags, lat can filter output to specific line \
        ranges and print a configurable separator before each file.",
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

PER-FILE RANGES (-R):
  With -R, append @RANGE to any file argument:
    file.txt@5        Line 5 only
    file.txt@1:10     Lines 1-10
    file.txt@:20      First 20 lines
    file.txt@10:      Line 10 to end

  Files without @ are shown in full. The same file can appear multiple
  times with different ranges. Use -@RANGE to filter stdin (e.g. -@1:10).

SEPARATOR TEMPLATES:
  The default template is: \\R{─*}\\R{} ({#C}/{#T})\\R{─*}\\R
  (blank line, full-width rule, filename with line counts, rule, blank line)

  Path placeholders:
    {}    Full path          {/}   Basename
    {//}  Parent directory   {.}   Path without extension
    {/.}  Basename without extension

  Repeat placeholders:
    {TEXT*N}  Repeat TEXT N times
    {TEXT*}   Repeat TEXT to fill remaining terminal width

  Line number placeholders:
    {#B}  Range begin line
    {#E}  Range end line
    {#C}  Count of lines in range
    {#T}  Total number of lines in file

  Escapes: \\a \\b \\f \\n \\r \\t \\v \\\\ \\{ \\uNNNN \\R (platform newline)
  Inside placeholders: \\} for literal }, \\\\ for literal \\

  Standard input is shown as <stdin> in separators."
)]
struct Args {
    /// Files to concatenate (- for stdin)
    #[arg(value_name = "FILE", default_value = "-")]
    files: Vec<PathBuf>,

    // --- lat-specific ---
    /// Disable implicit -RFDn (act as plain cat)
    #[arg(
        short = 'C', long = "cat",
        long_help = "By default, lat implicitly enables -R (per-file @RANGE syntax), \
            -F (filename separators), -D (directory listing), and -n (line numbering). \
            Use -C to disable these defaults; each can still be re-enabled explicitly \
            (e.g. -C -n for plain cat with line numbers)."
    )]
    cat_mode: bool,

    /// Filter output to line range
    #[arg(
        short = 'r', long = "line-range", value_name = "RANGE",
        action = ArgAction::Append,
        long_help = "Display only lines within RANGE (e.g. 5, 5:10, :10, 5:). \
            May be repeated; lines matching any range are shown."
    )]
    line_ranges: Vec<String>,

    /// Enable FILE@RANGE syntax for per-file ranges
    #[arg(
        short = 'R', long = "at-range",
        conflicts_with = "line_ranges",
        long_help = "Enable FILE@RANGE syntax in file arguments for per-file line ranges \
            (e.g. file.txt@1:10). Files without @RANGE are shown in full. \
            Use -@RANGE to filter stdin (e.g. -@1:10). Cannot be combined with -r."
    )]
    at_range: bool,

    /// Enable directory listing
    #[arg(
        short = 'D', long = "dir",
        long_help = "Enable passing directory names to lat. Otherwise lat produces \
            an error when passed the path to a directory. Lat will display the \
            directory in a manner similar to how it displays files, with the \
            \"content\" being roughly equivalent to default `ls -1F <dir>`. \
            With -R: any @RANGE suffix is silently ignored. On by default (see -C)."
    )]
    dir_mode: bool,

    /// Show filename separator before each file
    #[arg(short = 'F', long = "show-filename")]
    show_filename: bool,

    /// Separator template (implies -F, see --help)
    #[arg(
        short = 'S', long = "separator", value_name = "TEMPLATE",
        long_help = "Set separator template (implies -F). See SEPARATOR TEMPLATES."
    )]
    separator: Option<String>,

    /// Use absolute paths in separator placeholders
    #[arg(short = 'B', long = "absolute-paths")]
    absolute_paths: bool,

    /// Replace OS path separator in placeholders
    #[arg(long = "path-separator", value_name = "STRING")]
    path_separator: Option<String>,

    // --- cat-compatible ---
    /// Number all output lines
    #[arg(short = 'n', long = "number")]
    number: bool,

    /// Number non-empty output lines (overrides -n)
    #[arg(short = 'b', long = "number-nonblank")]
    number_nonblank: bool,

    /// Suppress repeated empty output lines
    #[arg(short = 's', long = "squeeze-blank")]
    squeeze_blank: bool,

    /// Equivalent to -vET
    #[arg(short = 'A', long = "show-all")]
    show_all: bool,

    /// Display $ at end of each line
    #[arg(short = 'E', long = "show-ends")]
    show_ends: bool,

    /// Display TAB characters as ^I
    #[arg(short = 'T', long = "show-tabs")]
    show_tabs: bool,

    /// Use ^ and M- notation, except for LF and TAB
    #[arg(short = 'v', long = "show-nonprinting")]
    show_nonprinting: bool,

    /// Equivalent to -vE
    #[arg(short = 'e')]
    show_nonprinting_ends: bool,

    /// Equivalent to -vT
    #[arg(short = 't')]
    show_nonprinting_tabs: bool,

    /// (ignored)
    #[arg(short = 'u', hide = true)]
    _ignored_u: bool,
}

/// Parse a file argument with optional @RANGE suffix (used with -R).
fn parse_file_at_range(arg: &str) -> Result<(PathBuf, Option<RangeSet>), String> {
    // Stdin: bare "-" or "-@RANGE"
    if arg == "-" {
        return Ok((PathBuf::from(arg), None));
    }
    if let Some(range_part) = arg.strip_prefix("-@") {
        let range = LineRange::parse(range_part)
            .map_err(|e| format!("-@{range_part}: {e}"))?;
        return Ok((PathBuf::from("-"), Some(RangeSet::new(vec![range]))));
    }

    // If the full string exists as a file on disk, treat as literal filename
    let full_path = PathBuf::from(arg);
    if full_path.exists() {
        return Ok((full_path, None));
    }

    // Try splitting at last @
    if let Some(at_pos) = arg.rfind('@') {
        let path_part = &arg[..at_pos];
        let range_part = &arg[at_pos + 1..];

        if let Ok(range) = LineRange::parse(range_part) {
            return Ok((PathBuf::from(path_part), Some(RangeSet::new(vec![range]))));
        }
    }

    // No @ or unparseable range: treat as literal filename
    Ok((PathBuf::from(arg), None))
}

fn main() {
    // Reset SIGPIPE to default (Rust ignores it). Without this,
    // piping to `head` etc. produces "Broken pipe" errors.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args = Args::parse();

    // Build files with per-file ranges
    let implicit_lat = !args.cat_mode;
    let at_range_active = args.at_range || (implicit_lat && args.line_ranges.is_empty());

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

    // Parse separator template
    let show_filename = args.show_filename || implicit_lat || args.separator.is_some();
    let separator_template = if show_filename {
        let tmpl_str = args
            .separator
            .as_deref()
            .unwrap_or(template::DEFAULT_SEPARATOR);
        match Template::parse(tmpl_str) {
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
    let show_nonprint =
        args.show_all || args.show_nonprinting_ends || args.show_nonprinting_tabs || args.show_nonprinting;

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
        .or_else(|| {
            std::env::var("COLUMNS")
                .ok()
                .and_then(|s| s.parse().ok())
        })
        .unwrap_or(80);

    let errors = cat::cat_files(
        &files_with_ranges,
        &options,
        separator_template.as_ref(),
        args.absolute_paths,
        args.path_separator.as_deref(),
        Some(terminal_width),
    );

    if !errors.is_empty() {
        for e in &errors {
            eprintln!("lat: {e}");
        }
        std::process::exit(errors.len().min(125) as i32);
    }
}
