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
#[command(name = "lat", version, about = "cat with extras", args_override_self = true)]
struct Args {
    /// Files to concatenate (- for stdin)
    #[arg(value_name = "FILE", default_value = "-")]
    files: Vec<PathBuf>,

    /// Equivalent to -vET
    #[arg(short = 'A', long = "show-all")]
    show_all: bool,

    /// Number non-empty output lines
    #[arg(short = 'b', long = "number-nonblank")]
    number_nonblank: bool,

    /// Equivalent to -vE
    #[arg(short = 'e')]
    show_nonprinting_ends: bool,

    /// Display $ at end of each line
    #[arg(short = 'E', long = "show-ends")]
    show_ends: bool,

    /// Number all output lines
    #[arg(short = 'n', long = "number")]
    number: bool,

    /// Suppress repeated empty output lines
    #[arg(short = 's', long = "squeeze-blank")]
    squeeze_blank: bool,

    /// Equivalent to -vT
    #[arg(short = 't')]
    show_nonprinting_tabs: bool,

    /// Display TAB characters as ^I
    #[arg(short = 'T', long = "show-tabs")]
    show_tabs: bool,

    /// Use ^ and M- notation, except for LF and TAB
    #[arg(short = 'v', long = "show-nonprinting")]
    show_nonprinting: bool,

    /// (ignored)
    #[arg(short = 'u', hide = true)]
    _ignored_u: bool,

    // --- lat-specific ---
    /// Display only lines in range (e.g. 5, 5:10, :10, 5:)
    #[arg(short = 'r', long = "line-range", value_name = "RANGE", action = ArgAction::Append)]
    line_ranges: Vec<String>,

    /// Show filename delimiter before each file
    #[arg(short = 'N', long = "show-filename")]
    show_filename: bool,

    /// Delimiter template (implies -N)
    #[arg(short = 'D', long = "delimiter", value_name = "TEMPLATE")]
    delimiter: Option<String>,

    /// Use absolute paths in filename placeholders
    #[arg(short = 'B', long = "absolute-paths")]
    absolute_paths: bool,

    /// Replace OS path separator in filename placeholders
    #[arg(long = "path-separator", value_name = "STRING")]
    path_separator: Option<String>,
}

fn main() {
    // Reset SIGPIPE to default (Rust ignores it). Without this,
    // piping to `head` etc. produces "Broken pipe" errors.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args = Args::parse();

    // Parse line ranges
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

    // Parse delimiter template
    let show_filename = args.show_filename || args.delimiter.is_some();
    let delimiter_template = if show_filename {
        let tmpl_str = args
            .delimiter
            .as_deref()
            .unwrap_or(template::DEFAULT_DELIMITER);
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
    } else if args.number {
        NumberingMode::All
    } else {
        NumberingMode::None
    };

    let options = OutputOptions {
        number,
        squeeze_blank: args.squeeze_blank,
        show_tabs,
        show_ends,
        show_nonprint,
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
        &args.files,
        &options,
        range_set.as_ref(),
        delimiter_template.as_ref(),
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
