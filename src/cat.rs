use crate::line_range::RangeSet;
use crate::template::{Template, error_heading};
use memchr::memchr2;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::Path;

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum NumberingMode {
    None,
    NonEmpty,
    All,
}

pub struct OutputOptions {
    pub number: NumberingMode,
    pub squeeze_blank: bool,
    pub show_tabs: bool,
    pub show_ends: bool,
    pub show_nonprint: bool,
    pub list_dirs: bool,
}

#[derive(Clone, Copy)]
pub struct TerminalOutput {
    pub width: usize,
    pub is_tty: bool,
}

impl OutputOptions {
    fn tab(&self) -> &'static str {
        if self.show_tabs { "^I" } else { "\t" }
    }

    fn end_of_line(&self) -> &'static str {
        if self.show_ends { "$\n" } else { "\n" }
    }

    pub fn can_write_fast(&self) -> bool {
        !(self.show_tabs
            || self.show_nonprint
            || self.show_ends
            || self.squeeze_blank
            || self.number != NumberingMode::None)
    }
}

// Line number stored as ASCII bytes for fast formatting.
// Buffer is initialized to "     1\t" and incremented in-place.
const LINE_NUMBER_BUF_SIZE: usize = 32;

struct LineNumber {
    buf: [u8; LINE_NUMBER_BUF_SIZE],
    print_start: usize,
    num_start: usize,
    num_end: usize,
}

impl LineNumber {
    fn new() -> Self {
        let mut buf = [b' '; LINE_NUMBER_BUF_SIZE];
        let init = b"     1\t";
        let print_start = buf.len() - init.len();
        let num_start = buf.len() - 2;
        let num_end = buf.len() - 1;
        buf[print_start..].copy_from_slice(init);
        Self {
            buf,
            print_start,
            num_start,
            num_end,
        }
    }

    fn set(&mut self, n: usize) {
        // Reset buffer and write number + tab, right-aligned to match
        // the 6-wide padded format used by normal sequential numbering.
        self.buf = [b' '; LINE_NUMBER_BUF_SIZE];
        let s = format!("{n}\t");
        let start = self.buf.len() - s.len();
        self.buf[start..].copy_from_slice(s.as_bytes());
        // Keep print_start at the standard width (6 chars + tab = 7 from end)
        // so numbers are right-aligned with leading spaces, unless the number
        // is wider than 6 digits.
        let standard_start = self.buf.len() - 7;
        self.print_start = start.min(standard_start);
        self.num_start = start;
        self.num_end = self.buf.len() - 1;
    }

    fn increment(&mut self) {
        fast_inc_one(&mut self.buf, &mut self.num_start, self.num_end);
        self.print_start = self.print_start.min(self.num_start);
    }

    fn write(&self, writer: &mut impl Write) -> io::Result<()> {
        writer.write_all(&self.buf[self.print_start..])
    }
}

// Increment an ASCII decimal number stored in buf[num_start..num_end].
// Adapted from uucore's fast_inc_one.
fn fast_inc_one(buf: &mut [u8], num_start: &mut usize, num_end: usize) {
    let mut i = num_end - 1;
    loop {
        if buf[i] < b'9' {
            buf[i] += 1;
            return;
        }
        buf[i] = b'0';
        if i == *num_start {
            // Need more digits
            if *num_start == 0 {
                // Buffer full — extremely unlikely
                return;
            }
            *num_start -= 1;
            buf[*num_start] = b'1';
            return;
        }
        i -= 1;
    }
}

pub struct OutputState {
    line_number: LineNumber,
    at_line_start: bool,
    skipped_carriage_return: bool,
    one_blank_kept: bool,
    /// Current line in the file (1-based). Tracks original position for range filtering.
    file_line: usize,
    /// When true, we are mid-skip of an out-of-range line that spans read buffers.
    skipping_line: bool,
}

impl OutputState {
    pub fn new() -> Self {
        Self {
            line_number: LineNumber::new(),
            at_line_start: true,
            skipped_carriage_return: false,
            one_blank_kept: false,
            file_line: 0,
            skipping_line: false,
        }
    }

    /// Reset per-file state so displayed line numbers are file-local.
    pub fn new_file(&mut self) {
        self.line_number = LineNumber::new();
        self.file_line = 0;
        self.skipping_line = false;
    }
}

enum InputType {
    Directory,
    File {
        regular: bool,
    },
    StdIn,
    #[cfg(unix)]
    Socket,
}

fn is_stdin_path(path: &Path) -> bool {
    if path == Path::new("-") {
        return true;
    }

    #[cfg(unix)]
    {
        path == Path::new("/dev/stdin") || path == Path::new("/dev/fd/0")
    }

    #[cfg(not(unix))]
    {
        false
    }
}

fn get_input_type(path: &Path) -> io::Result<InputType> {
    if is_stdin_path(path) {
        return Ok(InputType::StdIn);
    }
    let md = fs::metadata(path)?;
    let ft = md.file_type();
    if ft.is_dir() {
        Ok(InputType::Directory)
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if ft.is_socket() {
                return Ok(InputType::Socket);
            }
        }
        Ok(InputType::File {
            regular: ft.is_file(),
        })
    }
}

struct DirectoryListing {
    entries: Vec<(String, &'static str)>,
}

impl DirectoryListing {
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// An input that has been probed and opened or prepared, but not yet written.
enum Input {
    Stdin,
    Dir(DirectoryListing),
    File { file: File, regular: bool },
}

impl Input {
    fn is_dir(&self) -> bool {
        matches!(self, Self::Dir(_))
    }

    fn is_one_shot(&self) -> bool {
        matches!(self, Self::Stdin | Self::File { regular: false, .. })
    }

    fn is_regular_file(&self) -> bool {
        matches!(self, Self::File { regular: true, .. })
    }

    fn directory_entry_count(&self) -> Option<usize> {
        match self {
            Self::Dir(listing) => Some(listing.len()),
            _ => None,
        }
    }
}

/// Probe and open an input before any output for it is produced, so read
/// errors can be reported in the file's place in the output. On error,
/// returns the bare message (no path prefix).
fn open_input(path: &Path, options: &OutputOptions) -> Result<Input, String> {
    match get_input_type(path) {
        Ok(InputType::StdIn) => Ok(Input::Stdin),
        Ok(InputType::Directory) => {
            if options.list_dirs {
                read_directory(path).map(Input::Dir)
            } else {
                Err("Is a directory".into())
            }
        }
        #[cfg(unix)]
        Ok(InputType::Socket) => Err("No such device or address".into()),
        Ok(InputType::File { regular }) => match File::open(path) {
            Ok(file) => Ok(Input::File { file, regular }),
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    }
}

/// Stream a successfully opened input to the writer.
fn cat_input(
    input: Input,
    path: &Path,
    options: &OutputOptions,
    state: &mut OutputState,
    ranges: Option<&RangeSet>,
    writer: &mut impl Write,
) -> Result<(), String> {
    state.new_file();
    let result = match input {
        Input::Stdin => {
            let stdin = io::stdin();
            cat_reader(stdin.lock(), options, state, ranges, false, writer)
        }
        Input::Dir(listing) => return write_directory(path, &listing, writer),
        Input::File { file, .. } => cat_reader(file, options, state, ranges, false, writer),
    };
    result.map_err(|e| format!("{}: {e}", path.display()))
}

fn read_one_shot_input(input: Input) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    match input {
        Input::Stdin => {
            io::stdin().lock().read_to_end(&mut data)?;
        }
        Input::File { mut file, .. } => {
            file.read_to_end(&mut data)?;
        }
        Input::Dir(_) => unreachable!("directories are never buffered as one-shot inputs"),
    }
    Ok(data)
}

/// Render the in-band error banner for `msg`, or None when inline reporting
/// is disabled (the caller reports on stderr instead).
fn error_banner(
    inline: bool,
    msg: &str,
    display_path: &Path,
    absolute_paths: bool,
    path_separator: Option<&str>,
    terminal: TerminalOutput,
) -> Option<String> {
    if !inline {
        return None;
    }
    let tmpl = Template::parse(&error_heading(msg), terminal.is_tty).ok()?;
    Some(tmpl.render(
        display_path,
        absolute_paths,
        path_separator,
        Some(terminal.width),
        None,
        None,
    ))
}

/// Get the ls -F style suffix for a file type.
/// Order matches ls: directory, symlink, socket, fifo, executable, regular.
#[cfg(unix)]
fn classify_suffix(ft: std::fs::FileType, mode: u32) -> &'static str {
    use std::os::unix::fs::FileTypeExt;
    if ft.is_dir() {
        "/"
    } else if ft.is_symlink() {
        "@"
    } else if ft.is_socket() {
        "="
    } else if ft.is_fifo() {
        "|"
    } else if ft.is_file() && (mode & 0o111) != 0 {
        "*"
    } else {
        ""
    }
}

#[cfg(not(unix))]
fn classify_suffix(ft: std::fs::FileType, _mode: u32) -> &'static str {
    if ft.is_dir() {
        "/"
    } else if ft.is_symlink() {
        "@"
    } else {
        ""
    }
}

fn read_directory(path: &Path) -> Result<DirectoryListing, String> {
    let mut entries: Vec<_> = fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let ft = entry.file_type().ok()?;
            // Get mode for executable check; symlink_metadata to avoid following symlinks
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                entry
                    .metadata()
                    .map(|m| m.permissions().mode())
                    .unwrap_or(0)
            };
            #[cfg(not(unix))]
            let mode = 0u32;
            let suffix = classify_suffix(ft, mode);
            Some((name, suffix))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(DirectoryListing { entries })
}

fn write_directory(
    path: &Path,
    listing: &DirectoryListing,
    writer: &mut impl Write,
) -> Result<(), String> {
    for (name, suffix) in &listing.entries {
        writer
            .write_all(format!("{name}{suffix}\n").as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn cat_reader<R: Read>(
    mut reader: R,
    options: &OutputOptions,
    state: &mut OutputState,
    ranges: Option<&RangeSet>,
    _is_interactive: bool,
    writer: &mut impl Write,
) -> io::Result<()> {
    let has_ranges = ranges.is_some();
    if options.can_write_fast() && !has_ranges {
        write_fast(&mut reader, writer)
    } else {
        write_lines(&mut reader, options, state, ranges, writer)
    }
}

fn write_fast(reader: &mut impl Read, writer: &mut impl Write) -> io::Result<()> {
    let mut buf = [0u8; 1024 * 64];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => writer.write_all(&buf[..n])?,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    writer.flush()?;
    Ok(())
}

fn write_lines(
    reader: &mut impl Read,
    options: &OutputOptions,
    state: &mut OutputState,
    ranges: Option<&RangeSet>,
    writer: &mut impl Write,
) -> io::Result<()> {
    let mut in_buf = [0u8; 1024 * 31];

    loop {
        let n = match reader.read(&mut in_buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let buf = &in_buf[..n];
        let mut pos = 0;

        while pos < n {
            // Continue skipping an out-of-range line that spans read buffers
            if state.skipping_line {
                let (next_pos, found_nl) = skip_to_newline(buf, pos);
                pos = next_pos;
                if found_nl {
                    state.skipping_line = false;
                    state.at_line_start = true;
                }
                continue;
            }

            // If a \r byte is present at the cursor, treat it as a pending CR for CRLF.
            // This prevents the "start-of-line" logic from counting/numbering it as content.
            if buf[pos] == b'\r' {
                state.skipped_carriage_return = true;
                pos += 1;
                continue;
            }

            // Handle newline
            if buf[pos] == b'\n' {
                // Newline should only advance the file line number when it's a blank line
                // (we haven't started a content line yet), or when we're at the beginning
                // of a new file and the previous file ended without a trailing newline
                // (so `at_line_start` is false but `file_line` is still 0).
                let blank_line = state.at_line_start || state.file_line == 0;
                if blank_line {
                    state.file_line += 1;
                }

                if let Some(rs) = ranges {
                    let current_line = state.file_line;
                    if !rs.contains(current_line) {
                        state.skipped_carriage_return = false;
                        pos += 1;
                        state.at_line_start = true;
                        continue;
                    }
                    // For -n with ranges: set line_number to match file position
                    if options.number != NumberingMode::None && blank_line {
                        state.line_number.set(current_line);
                    }
                }

                write_new_line(writer, options, state)?;
                state.at_line_start = true;
                pos += 1;
                continue;
            }

            // Non-newline: if at line start, this is the beginning of a content line.
            // Also enter when ranges are active and we're at the start of a new
            // file whose previous file ended without a trailing newline (file_line == 0
            // but at_line_start is false).
            if state.at_line_start || (ranges.is_some() && state.file_line == 0) {
                state.file_line += 1;

                if let Some(rs) = ranges {
                    if !rs.contains(state.file_line) {
                        // Skip to next newline (or to end of buffer for long lines)
                        let (next_pos, found_nl) = skip_to_newline(buf, pos);
                        pos = next_pos;
                        if found_nl {
                            state.at_line_start = true;
                        } else {
                            state.skipping_line = true;
                        }
                        continue;
                    }
                    // Set line number to file position for range mode
                    if options.number != NumberingMode::None {
                        state.line_number.set(state.file_line);
                    }
                }
            }

            if state.skipped_carriage_return {
                writer.write_all(b"\r")?;
                state.skipped_carriage_return = false;
                state.at_line_start = false;
            }
            state.one_blank_kept = false;
            if state.at_line_start && options.number != NumberingMode::None {
                if ranges.is_none() {
                    // Normal mode: sequential numbering
                    state.line_number.write(writer)?;
                    state.line_number.increment();
                } else {
                    // Range mode: already set by set()
                    state.line_number.write(writer)?;
                }
            }

            // We've started (or continued) a content line, so we are no longer at its start.
            // This matters for CRLF, where the '\n' byte is processed separately.
            state.at_line_start = false;

            // Print to end of line or end of buffer
            let offset = write_end(writer, &buf[pos..], options)?;

            if offset + pos == buf.len() {
                state.at_line_start = false;
                break;
            }
            if buf[pos + offset] == b'\r' {
                state.skipped_carriage_return = true;
            } else {
                debug_assert_eq!(buf[pos + offset], b'\n');
                writer.write_all(options.end_of_line().as_bytes())?;
                state.at_line_start = true;
            }
            pos += offset + 1;
        }
    }

    writer.flush()?;
    Ok(())
}

/// Skip past the next newline (or to end of buffer).
/// Returns `(next_position, found_newline)`.
fn skip_to_newline(buf: &[u8], from: usize) -> (usize, bool) {
    match memchr::memchr(b'\n', &buf[from..]) {
        Some(offset) => (from + offset + 1, true),
        None => (buf.len(), false),
    }
}

fn write_new_line(
    writer: &mut impl Write,
    options: &OutputOptions,
    state: &mut OutputState,
) -> io::Result<()> {
    let blank_line = state.at_line_start;

    if blank_line && options.squeeze_blank && state.one_blank_kept {
        state.skipped_carriage_return = false;
        return Ok(());
    }

    if state.skipped_carriage_return {
        if options.show_ends {
            writer.write_all(b"^M")?;
        } else {
            writer.write_all(b"\r")?;
        }
        state.skipped_carriage_return = false;
    }

    if blank_line && options.number == NumberingMode::All {
        state.line_number.write(writer)?;
        state.line_number.increment();
    }

    writer.write_all(options.end_of_line().as_bytes())?;
    state.one_blank_kept = blank_line;
    Ok(())
}

fn write_end(writer: &mut impl Write, in_buf: &[u8], options: &OutputOptions) -> io::Result<usize> {
    if options.show_nonprint {
        write_nonprint_to_end(in_buf, writer, options.tab().as_bytes())
    } else if options.show_tabs {
        write_tab_to_end(in_buf, writer)
    } else {
        write_to_end(in_buf, writer)
    }
}

fn write_to_end(in_buf: &[u8], writer: &mut impl Write) -> io::Result<usize> {
    if let Some(p) = memchr2(b'\n', b'\r', in_buf) {
        writer.write_all(&in_buf[..p])?;
        Ok(p)
    } else {
        writer.write_all(in_buf)?;
        Ok(in_buf.len())
    }
}

fn write_tab_to_end(mut in_buf: &[u8], writer: &mut impl Write) -> io::Result<usize> {
    let mut count = 0;
    loop {
        if let Some(p) = in_buf
            .iter()
            .position(|c| *c == b'\n' || *c == b'\t' || *c == b'\r')
        {
            writer.write_all(&in_buf[..p])?;
            if in_buf[p] == b'\t' {
                writer.write_all(b"^I")?;
                in_buf = &in_buf[p + 1..];
                count += p + 1;
            } else {
                return Ok(count + p);
            }
        } else {
            writer.write_all(in_buf)?;
            return Ok(in_buf.len() + count);
        }
    }
}

fn write_nonprint_to_end(in_buf: &[u8], writer: &mut impl Write, tab: &[u8]) -> io::Result<usize> {
    let mut count = 0;
    for byte in in_buf.iter().copied() {
        if byte == b'\n' {
            break;
        }
        match byte {
            9 => writer.write_all(tab),
            0..=8 | 10..=31 => writer.write_all(&[b'^', byte + 64]),
            32..=126 => writer.write_all(&[byte]),
            127 => writer.write_all(b"^?"),
            128..=159 => writer.write_all(&[b'M', b'-', b'^', byte - 64]),
            160..=254 => writer.write_all(&[b'M', b'-', byte - 128]),
            _ => writer.write_all(b"M-^?"),
        }?;
        count += 1;
    }
    Ok(count)
}

/// Count lines in a byte slice (the final partial line counts).
fn count_lines_bytes(data: &[u8]) -> usize {
    let mut count = memchr::memchr_iter(b'\n', data).count();
    if data.last().is_some_and(|&b| b != b'\n') {
        count += 1;
    }
    count
}

/// Count the number of lines in a file (like wc -l but counts the final
/// partial line too). Uses memchr for speed.
fn count_lines(path: &Path) -> io::Result<usize> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; 64 * 1024];
    let mut count = 0usize;
    let mut last_byte = 0u8;
    let mut saw_any = false;
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                saw_any = true;
                count += memchr::memchr_iter(b'\n', &buf[..n]).count();
                last_byte = buf[n - 1];
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    if saw_any && last_byte != b'\n' {
        count += 1;
    }
    Ok(count)
}

/// Result of a cat_files run: how many inputs failed (for the exit code),
/// non-fatal warnings, and the error messages that still need to be printed to
/// stderr (errors already reported in-band as banners are counted but not
/// included).
pub struct CatOutcome {
    pub error_count: usize,
    pub warnings: Vec<String>,
    pub stderr_errors: Vec<String>,
}

/// Run cat on all files, writing to stdout. With `inline_errors`, inputs
/// that cannot be opened are reported as an error banner in the file's
/// place in the output instead of on stderr.
pub fn cat_files(
    files: &[(std::path::PathBuf, Option<RangeSet>)],
    options: &OutputOptions,
    heading: Option<&Template>,
    absolute_paths: bool,
    path_separator: Option<&str>,
    terminal: TerminalOutput,
    inline_errors: bool,
) -> CatOutcome {
    let stdout = io::stdout();
    let mut writer = BufWriter::with_capacity(32 * 1024, stdout.lock());
    let mut state = OutputState::new();
    let mut error_count = 0usize;
    let mut warnings: Vec<String> = Vec::new();
    let mut stderr_errors: Vec<String> = Vec::new();
    let needs_lines = heading.is_some_and(|t| t.has_line_placeholders());

    for (path, ranges) in files {
        let is_stdin = is_stdin_path(path);
        let display_path = if is_stdin {
            Path::new("<stdin>")
        } else {
            path.as_path()
        };

        // Probe/open the input before any output for it is produced, so
        // open errors can take the file's place in the output.
        let input = match open_input(path, options) {
            Ok(input) => input,
            Err(msg) => {
                error_count += 1;
                match error_banner(
                    inline_errors,
                    &msg,
                    display_path,
                    absolute_paths,
                    path_separator,
                    terminal,
                ) {
                    Some(banner) if writer.write_all(banner.as_bytes()).is_ok() => {}
                    _ => stderr_errors.push(format!("{}: {msg}", path.display())),
                }
                continue;
            }
        };
        let is_dir = input.is_dir();
        let is_one_shot = input.is_one_shot();
        let is_regular_file = input.is_regular_file();
        let directory_entry_count = input.directory_entry_count();
        let mut input = Some(input);

        if is_dir && ranges.is_some() {
            warnings.push(format!(
                "{}: line ranges are ignored for directories",
                path.display()
            ));
        }

        // Resolve from-end (negative) range bounds against the input's total
        // line count. One-shot inputs must be buffered once to know where the
        // end is; reopening them can consume the stream before it is rendered.
        let mut buffered_data: Option<Vec<u8>> = None;
        let mut known_total = directory_entry_count;
        let mut resolved: Option<RangeSet> = None;
        if let Some(rs) = ranges
            && rs.has_relative()
            && !is_dir
        {
            let total_result = if is_one_shot {
                match read_one_shot_input(input.take().expect("input is available")) {
                    Ok(data) => {
                        let total = count_lines_bytes(&data);
                        buffered_data = Some(data);
                        Ok(total)
                    }
                    Err(e) => Err(e.to_string()),
                }
            } else {
                count_lines(path).map_err(|e| e.to_string())
            };
            let total = match total_result {
                Ok(total) => total,
                Err(msg) => {
                    error_count += 1;
                    match error_banner(
                        inline_errors,
                        &msg,
                        display_path,
                        absolute_paths,
                        path_separator,
                        terminal,
                    ) {
                        Some(banner) if writer.write_all(banner.as_bytes()).is_ok() => {}
                        _ => stderr_errors.push(format!("{}: {msg}", path.display())),
                    }
                    continue;
                }
            };
            known_total = Some(total);
            resolved = Some(rs.resolve(total));
        }
        let ranges = if is_dir {
            None
        } else {
            resolved.as_ref().or(ranges.as_ref())
        };

        // Render the heading before file content (the probe above succeeded,
        // so the input is known to be readable)
        if let Some(tmpl) = heading {
            let suffix = if is_dir { Some("/") } else { None };

            let line_info = if needs_lines {
                use crate::template::LineInfo;
                let total_lines = if known_total.is_some() {
                    known_total
                } else if is_regular_file {
                    count_lines(path).ok()
                } else {
                    None
                };
                let (rb, re, rc) = if let Some(rs) = ranges {
                    let count = rs.line_count(total_lines);
                    let (begin, end) = match total_lines {
                        Some(t) => rs.effective_begin_end(t),
                        None => {
                            let raw_begin = rs.first_start();
                            let raw_end = rs.last_end();
                            let end = if raw_end == usize::MAX {
                                None
                            } else {
                                Some(raw_end)
                            };
                            (Some(raw_begin), end)
                        }
                    };
                    (begin, end, count)
                } else {
                    match total_lines {
                        Some(0) => (None, None, Some(0)),
                        Some(t) => (Some(1), Some(t), Some(t)),
                        None => (None, None, None),
                    }
                };
                Some(LineInfo {
                    range_begin: rb,
                    range_end: re,
                    range_count: rc,
                    total_lines,
                })
            } else {
                None
            };

            let rendered = tmpl.render(
                display_path,
                absolute_paths,
                path_separator,
                Some(terminal.width),
                suffix,
                line_info.as_ref(),
            );
            if let Err(e) = writer.write_all(rendered.as_bytes()) {
                error_count += 1;
                stderr_errors.push(format!("{e}"));
                continue;
            }
        }

        let result = if let Some(data) = buffered_data.as_deref() {
            // A one-shot input was already buffered to resolve from-end ranges.
            state.new_file();
            cat_reader(data, options, &mut state, ranges, false, &mut writer)
                .map_err(|e| format!("{}: {e}", path.display()))
        } else {
            cat_input(
                input.expect("unbuffered input is available"),
                path,
                options,
                &mut state,
                ranges,
                &mut writer,
            )
        };
        if let Err(msg) = result {
            // Mid-read errors always go to stderr: the file's heading (or
            // partial content) has already been written.
            error_count += 1;
            stderr_errors.push(msg);
        }
    }

    if state.skipped_carriage_return {
        let _ = writer.write_all(b"\r");
    }
    let _ = writer.flush();

    CatOutcome {
        error_count,
        warnings,
        stderr_errors,
    }
}
