use crate::error::LatError;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    Literal(String),
    PathFull,
    PathBasename,
    PathParent,
    PathNoExt,
    PathBasenameNoExt,
    RepeatFixed(String, usize),
    RepeatFill(String),
    RepeatFillMin(String, usize),
    LineBegin,
    LineEnd,
    LineCount,
    LineTotal,
}

#[derive(Debug, Clone, Default)]
pub struct LineInfo {
    pub range_begin: Option<usize>,
    pub range_end: Option<usize>,
    pub range_count: Option<usize>,
    pub total_lines: Option<usize>,
}

type SegmentText<'a> = (&'a str, Option<(&'a str, usize)>);
type LineSegments<'a> = Vec<SegmentText<'a>>;

#[derive(Debug, Clone)]
pub struct Template {
    parts: Vec<TemplatePart>,
}

impl Template {
    pub fn parse(input: &str, stdout_is_tty: bool) -> Result<Self, LatError> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut chars = input.chars().peekable();

        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    let esc = parse_escape(&mut chars, input)?;
                    literal.push_str(&esc);
                }
                '{' => {
                    if !literal.is_empty() {
                        parts.push(TemplatePart::Literal(std::mem::take(&mut literal)));
                    }
                    let tty_only = chars.next_if_eq(&'{').is_some();
                    let part = parse_placeholder(&mut chars, input)?;
                    if tty_only && chars.next_if_eq(&'}').is_none() {
                        return Err(LatError::InvalidTemplate(format!(
                            "expected '}}}}' to close terminal-only placeholder in '{input}'"
                        )));
                    }
                    if !tty_only || stdout_is_tty {
                        parts.push(part);
                    }
                }
                _ => literal.push(ch),
            }
        }

        if !literal.is_empty() {
            parts.push(TemplatePart::Literal(literal));
        }

        Ok(Template { parts })
    }

    pub fn has_line_placeholders(&self) -> bool {
        self.parts.iter().any(|p| {
            matches!(
                p,
                TemplatePart::LineBegin
                    | TemplatePart::LineEnd
                    | TemplatePart::LineCount
                    | TemplatePart::LineTotal
            )
        })
    }

    pub fn render(
        &self,
        file_path: &Path,
        absolute: bool,
        path_separator: Option<&str>,
        terminal_width: Option<usize>,
        suffix: Option<&str>,
        line_info: Option<&LineInfo>,
    ) -> String {
        let path = if absolute {
            std::fs::canonicalize(file_path).unwrap_or_else(|_| {
                std::path::absolute(file_path).unwrap_or(file_path.to_path_buf())
            })
        } else {
            file_path.to_path_buf()
        };
        let suffix = suffix.unwrap_or("");

        // Pass 1: expand all fixed-width parts into segments, keeping fills separate
        enum Segment {
            Text(String),
            Fill { text: String, min_reps: usize },
        }

        let mut segments: Vec<Segment> = Vec::new();

        // Helper: append text to the last Text segment or create a new one
        fn push_text(segments: &mut Vec<Segment>, s: &str) {
            if let Some(Segment::Text(last)) = segments.last_mut() {
                last.push_str(s);
            } else {
                segments.push(Segment::Text(s.to_string()));
            }
        }

        for part in &self.parts {
            match part {
                TemplatePart::Literal(s) => push_text(&mut segments, s),
                TemplatePart::PathFull => {
                    push_text(
                        &mut segments,
                        &format!("{}{suffix}", format_path(&path, path_separator)),
                    );
                }
                TemplatePart::PathBasename => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    push_text(
                        &mut segments,
                        &format!("{}{suffix}", apply_separator(&name, path_separator)),
                    );
                }
                TemplatePart::PathParent => {
                    let parent = path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    push_text(&mut segments, &apply_separator(&parent, path_separator));
                }
                TemplatePart::PathNoExt => {
                    let s = path.display().to_string();
                    let no_ext = strip_extension(&s);
                    push_text(
                        &mut segments,
                        &format!("{}{suffix}", apply_separator(&no_ext, path_separator)),
                    );
                }
                TemplatePart::PathBasenameNoExt => {
                    let name = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    push_text(
                        &mut segments,
                        &format!("{}{suffix}", apply_separator(&name, path_separator)),
                    );
                }
                TemplatePart::RepeatFixed(s, n) => {
                    let repeated: String = s.repeat(*n);
                    push_text(&mut segments, &repeated);
                }
                TemplatePart::RepeatFill(s) => {
                    segments.push(Segment::Fill {
                        text: s.clone(),
                        min_reps: 0,
                    });
                }
                TemplatePart::RepeatFillMin(s, min_reps) => {
                    segments.push(Segment::Fill {
                        text: s.clone(),
                        min_reps: *min_reps,
                    });
                }
                TemplatePart::LineBegin => {
                    if let Some(info) = line_info {
                        if let Some(n) = info.range_begin {
                            push_text(&mut segments, &n.to_string());
                        }
                    }
                }
                TemplatePart::LineEnd => {
                    if let Some(info) = line_info {
                        if let Some(n) = info.range_end {
                            push_text(&mut segments, &n.to_string());
                        }
                    }
                }
                TemplatePart::LineCount => {
                    if let Some(info) = line_info {
                        if let Some(n) = info.range_count {
                            push_text(&mut segments, &n.to_string());
                        }
                    }
                }
                TemplatePart::LineTotal => {
                    if let Some(info) = line_info {
                        if let Some(n) = info.total_lines {
                            push_text(&mut segments, &n.to_string());
                        }
                    }
                }
            }
        }

        // Pass 2: distribute fills per line
        // Flatten into lines, where each line is a vec of segments
        let has_fills = segments.iter().any(|s| matches!(s, Segment::Fill { .. }));
        if !has_fills || terminal_width.is_none() {
            // No width info: render only the guaranteed minimum fill repeats.
            let mut out = String::new();
            for seg in &segments {
                match seg {
                    Segment::Text(s) => out.push_str(s),
                    Segment::Fill { text, min_reps } => {
                        for _ in 0..*min_reps {
                            out.push_str(text);
                        }
                    }
                }
            }
            return out;
        }

        let tw = terminal_width.unwrap();

        // Split segments into lines at \n boundaries within Text segments
        // Each line is a list of (text, Option<(fill_string, min_reps)>) pairs
        let mut lines: Vec<LineSegments<'_>> = vec![vec![]];

        for seg in &segments {
            match seg {
                Segment::Text(s) => {
                    let mut first = true;
                    for part in s.split('\n') {
                        if !first {
                            lines.push(vec![]);
                        }
                        first = false;
                        lines.last_mut().unwrap().push((part, None));
                    }
                }
                Segment::Fill { text, min_reps } => {
                    lines
                        .last_mut()
                        .unwrap()
                        .push(("", Some((text.as_str(), *min_reps))));
                }
            }
        }

        // Render each line, distributing fill space
        let rendered: Vec<String> = lines
            .iter()
            .map(|line_parts| {
                let fill_count = line_parts.iter().filter(|(_, f)| f.is_some()).count();
                if fill_count == 0 {
                    return line_parts.iter().map(|(t, _)| *t).collect::<String>();
                }

                let fixed_width: usize = line_parts
                    .iter()
                    .filter(|(_, f)| f.is_none())
                    .map(|(t, _)| UnicodeWidthStr::width(*t))
                    .sum();

                let remaining = tw.saturating_sub(fixed_width);
                let per_fill = remaining / fill_count;

                let mut out = String::new();
                for (text, fill) in line_parts {
                    if let Some((fill_str, min_reps)) = fill {
                        if !fill_str.is_empty() {
                            let fill_char_width = UnicodeWidthStr::width(*fill_str);
                            let dynamic_reps = per_fill.checked_div(fill_char_width).unwrap_or(0);
                            for _ in 0..dynamic_reps.max(*min_reps) {
                                out.push_str(fill_str);
                            }
                        }
                    } else {
                        out.push_str(text);
                    }
                }
                out
            })
            .collect();

        rendered.join("\n")
    }
}

fn format_path(path: &Path, separator: Option<&str>) -> String {
    let s = path.display().to_string();
    apply_separator(&s, separator)
}

fn apply_separator(s: &str, separator: Option<&str>) -> String {
    match separator {
        Some(sep) => s.replace(std::path::MAIN_SEPARATOR, sep),
        None => s.to_string(),
    }
}

fn strip_extension(path_str: &str) -> String {
    match path_str.rfind('.') {
        Some(i) if i > 0 && !path_str[..i].ends_with(std::path::MAIN_SEPARATOR) => {
            path_str[..i].to_string()
        }
        _ => path_str.to_string(),
    }
}

fn parse_escape(
    chars: &mut std::iter::Peekable<std::str::Chars>,
    _original: &str,
) -> Result<String, LatError> {
    match chars.next() {
        Some('a') => Ok("\x07".into()),
        Some('b') => Ok("\x08".into()),
        Some('f') => Ok("\x0C".into()),
        Some('n') => Ok("\n".into()),
        Some('r') => Ok("\r".into()),
        Some('t') => Ok("\t".into()),
        Some('v') => Ok("\x0B".into()),
        Some('\\') => Ok("\\".into()),
        Some('{') => Ok("{".into()),
        Some('R') => {
            if cfg!(windows) {
                Ok("\r\n".into())
            } else {
                Ok("\n".into())
            }
        }
        Some('u') => {
            let mut hex = String::new();
            for _ in 0..4 {
                match chars.next() {
                    Some(c) if c.is_ascii_hexdigit() => hex.push(c),
                    Some(c) => {
                        return Err(LatError::InvalidTemplate(format!(
                            "invalid unicode escape: expected hex digit, got '{c}'"
                        )));
                    }
                    None => {
                        return Err(LatError::InvalidTemplate(
                            "incomplete \\uNNNN escape".into(),
                        ));
                    }
                }
            }
            let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                LatError::InvalidTemplate(format!("invalid unicode codepoint: {hex}"))
            })?;
            let c = char::from_u32(code).ok_or_else(|| {
                LatError::InvalidTemplate(format!("invalid unicode codepoint: U+{hex}"))
            })?;
            Ok(c.to_string())
        }
        Some(c) => Err(LatError::InvalidTemplate(format!(
            "unknown escape sequence: \\{c}"
        ))),
        None => Err(LatError::InvalidTemplate("trailing backslash".into())),
    }
}

fn parse_placeholder(
    chars: &mut std::iter::Peekable<std::str::Chars>,
    original: &str,
) -> Result<TemplatePart, LatError> {
    let mut content = String::new();

    loop {
        match chars.next() {
            Some('}') => break,
            Some('\\') => {
                // Allow \} inside placeholders for literal }
                match chars.peek() {
                    Some('}') => {
                        chars.next();
                        content.push('}');
                    }
                    Some('\\') => {
                        chars.next();
                        content.push('\\');
                    }
                    _ => content.push('\\'),
                }
            }
            Some(c) => content.push(c),
            None => {
                return Err(LatError::InvalidTemplate(format!(
                    "unclosed placeholder in '{original}'"
                )));
            }
        }
    }

    // First-char dispatch: the first character of content determines the
    // placeholder kind, with no ambiguity or backtracking.
    match content.as_str() {
        "" => Ok(TemplatePart::PathFull),
        "/" => Ok(TemplatePart::PathBasename),
        "//" => Ok(TemplatePart::PathParent),
        "." => Ok(TemplatePart::PathNoExt),
        "/." => Ok(TemplatePart::PathBasenameNoExt),
        "#B" => Ok(TemplatePart::LineBegin),
        "#E" => Ok(TemplatePart::LineEnd),
        "#C" => Ok(TemplatePart::LineCount),
        "#T" => Ok(TemplatePart::LineTotal),
        s if s.starts_with('*') => {
            // Repeat-fill: {*TEXT}
            let text = &s[1..];
            if text.is_empty() {
                return Err(LatError::InvalidTemplate(
                    "repeat placeholder has empty text: {*}".into(),
                ));
            }
            Ok(TemplatePart::RepeatFill(text.to_string()))
        }
        s if s.starts_with('-') => {
            // Repeat-fill with minimum repetitions: {-N*TEXT}
            let star_pos = s.find('*').ok_or_else(|| {
                LatError::InvalidTemplate(format!(
                    "expected '*' after repeat-fill minimum in '{{{s}}}'"
                ))
            })?;
            let count_part = &s[1..star_pos];
            let text = &s[star_pos + 1..];

            let min_reps: usize = count_part.parse().map_err(|_| {
                LatError::InvalidTemplate(format!("invalid repeat-fill minimum '{count_part}'"))
            })?;
            if text.is_empty() {
                return Err(LatError::InvalidTemplate(format!(
                    "repeat placeholder has empty text: {{{s}}}"
                )));
            }
            Ok(TemplatePart::RepeatFillMin(text.to_string(), min_reps))
        }
        s if s.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) => {
            // Repeat-fixed: {N*TEXT}
            let star_pos = s.find('*').ok_or_else(|| {
                LatError::InvalidTemplate(format!("expected '*' after repeat count in '{{{s}}}'"))
            })?;
            let count_part = &s[..star_pos];
            let text = &s[star_pos + 1..];

            let count: usize = count_part.parse().map_err(|_| {
                LatError::InvalidTemplate(format!("invalid repeat count '{count_part}'"))
            })?;
            if text.is_empty() {
                return Err(LatError::InvalidTemplate(format!(
                    "repeat placeholder has empty text: {{{s}}}"
                )));
            }
            Ok(TemplatePart::RepeatFixed(text.to_string(), count))
        }
        s => Err(LatError::InvalidTemplate(format!(
            "unknown placeholder '{{{s}}}'"
        ))),
    }
}

pub const DEFAULT_HEADING: &str = r"\R─── {} ({#C} shown / {#T} total){{1* }}{{-3*─}}\R";

/// Template text for an inline error banner, like DEFAULT_HEADING but
/// with the error message in place of the line counts. The message is
/// escaped so it cannot be interpreted as template syntax.
pub fn error_heading(msg: &str) -> String {
    let escaped = msg.replace('\\', "\\\\").replace('{', "\\{");
    format!(r"\R─── {{}} (error: {escaped}){}", r"{{1* }}{{-3*─}}\R")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_heading_escapes_template_syntax() {
        let t = Template::parse(&error_heading("weird {msg} with \\ backslash"), true).unwrap();
        let out = t.render(Path::new("f.txt"), false, None, Some(60), None, None);
        assert!(out.contains("error: weird {msg} with \\ backslash"));
        assert!(out.contains("f.txt"));
    }

    #[test]
    fn parse_literal_only() {
        let t = Template::parse("hello world", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::Literal("hello world".into())]);
    }

    #[test]
    fn parse_path_placeholders() {
        let t = Template::parse("{} {/} {//} {.} {/.}", true).unwrap();
        assert_eq!(
            t.parts,
            vec![
                TemplatePart::PathFull,
                TemplatePart::Literal(" ".into()),
                TemplatePart::PathBasename,
                TemplatePart::Literal(" ".into()),
                TemplatePart::PathParent,
                TemplatePart::Literal(" ".into()),
                TemplatePart::PathNoExt,
                TemplatePart::Literal(" ".into()),
                TemplatePart::PathBasenameNoExt,
            ]
        );
    }

    #[test]
    fn parse_repeat_fixed() {
        let t = Template::parse("{3*─}", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFixed("─".into(), 3)]);
    }

    #[test]
    fn parse_repeat_fill() {
        let t = Template::parse("{*─}", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFill("─".into())]);
    }

    #[test]
    fn parse_repeat_fill_min() {
        let t = Template::parse("{-2*─}", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFillMin("─".into(), 2)]);
    }

    #[test]
    fn parse_escapes() {
        let t = Template::parse("\\n\\t\\r\\\\\\{", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::Literal("\n\t\r\\{".into())]);
    }

    #[test]
    fn parse_unicode_escape() {
        let t = Template::parse("\\u0041", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::Literal("A".into())]);
    }

    #[test]
    fn parse_escaped_brace_in_placeholder() {
        // {*\}} means fill with }
        let t = Template::parse("{*\\}}", true).unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFill("}".into())]);
    }

    #[test]
    fn terminal_only_placeholders_reuse_placeholder_syntax() {
        let input = r"\{\{literal}} {{}} {{/}} {{#T}} {{2*\}}}";
        let tty = Template::parse(input, true).unwrap();
        let redirected = Template::parse(input, false).unwrap();
        assert!(tty.has_line_placeholders());
        assert!(!redirected.has_line_placeholders());
        let path = Path::new("dir/file");
        let info = LineInfo {
            total_lines: Some(7),
            ..LineInfo::default()
        };
        assert_eq!(
            tty.render(path, false, None, Some(60), None, Some(&info)),
            "{{literal}} dir/file file 7 }}"
        );
        assert_eq!(
            redirected.render(path, false, None, Some(60), None, Some(&info)),
            "{{literal}}    "
        );
    }

    #[test]
    fn malformed_terminal_only_placeholders_are_rejected_for_all_outputs() {
        for is_tty in [true, false] {
            for input in ["{{#T}", "{{#T", "{{unknown}}"] {
                assert!(Template::parse(input, is_tty).is_err(), "{input}");
            }
        }
    }

    #[test]
    fn render_simple_path() {
        let t = Template::parse("file: {}", true).unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None, None, None);
        assert_eq!(result, "file: foo/bar.txt");
    }

    #[test]
    fn render_basename() {
        let t = Template::parse("{/}", true).unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None, None, None);
        assert_eq!(result, "bar.txt");
    }

    #[test]
    fn render_parent() {
        let t = Template::parse("{//}", true).unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None, None, None);
        assert_eq!(result, "foo");
    }

    #[test]
    fn render_no_ext() {
        let t = Template::parse("{.}", true).unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None, None, None);
        assert_eq!(result, "foo/bar");
    }

    #[test]
    fn render_basename_no_ext() {
        let t = Template::parse("{/.}", true).unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None, None, None);
        assert_eq!(result, "bar");
    }

    #[test]
    fn render_repeat_fixed() {
        let t = Template::parse("{5*─}", true).unwrap();
        let result = t.render(Path::new("x"), false, None, None, None, None);
        assert_eq!(result, "─────");
    }

    #[test]
    fn render_fill_with_width() {
        let t = Template::parse("ab{*=}cd", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10), None, None);
        // "ab" (2) + "cd" (2) = 4 fixed. 10-4=6 fill chars of "="
        assert_eq!(result, "ab======cd");
    }

    #[test]
    fn render_fill_min_when_content_exceeds_width() {
        let t = Template::parse("abcdefghij{-2*=}", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(5), None, None);
        assert_eq!(result, "abcdefghij==");
    }

    #[test]
    fn render_fill_min_only_when_dynamic_fill_is_smaller() {
        let t = Template::parse("ab{-2*=}cd", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10), None, None);
        assert_eq!(result, "ab======cd");
    }

    #[test]
    fn render_fill_min_without_width_info() {
        let t = Template::parse("ab{-2*=}cd", true).unwrap();
        let result = t.render(Path::new("x"), false, None, None, None, None);
        assert_eq!(result, "ab==cd");
    }

    #[test]
    fn render_fill_min_with_multi_char_text() {
        let t = Template::parse("long{-2*==}", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(1), None, None);
        assert_eq!(result, "long====");
    }

    #[test]
    fn render_two_fills_on_one_line() {
        let t = Template::parse("{*=}XX{*=}", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10), None, None);
        // "XX" = 2 fixed. 10-2=8, split between 2 fills = 4 each
        assert_eq!(result, "====XX====");
    }

    #[test]
    fn render_fill_multiline() {
        let t = Template::parse("{*=}\\n{}\\n{*=}", true).unwrap();
        let result = t.render(Path::new("hi"), false, None, Some(10), None, None);
        // Line 1: all fill, 10 chars. Line 2: "hi" no fill. Line 3: all fill, 10 chars.
        assert_eq!(result, "==========\nhi\n==========");
    }

    #[test]
    fn render_default_heading() {
        let info = LineInfo {
            range_begin: Some(1),
            range_end: Some(42),
            range_count: Some(42),
            total_lines: Some(42),
        };
        let prefix = "─── foo.txt (42 shown / 42 total)";
        let border = if cfg!(windows) {
            "─────"
        } else {
            "──────"
        };
        for (is_tty, width, expected) in [
            (true, 40, format!("{prefix} {border}")),
            (true, 20, format!("{prefix} ───")),
            (false, 40, prefix.to_owned()),
        ] {
            let t = Template::parse(DEFAULT_HEADING, is_tty).unwrap();
            let result = t.render(
                Path::new("foo.txt"),
                false,
                None,
                Some(width),
                None,
                Some(&info),
            );
            assert_eq!(result.lines().collect::<Vec<_>>(), ["", &expected]);
        }
    }

    #[test]
    fn render_fill_remainder_truncated() {
        // Width 11, fixed "ab" (2) + "cd" (2) = 4, remaining 7 for fill "==" (width 2)
        // 7 / 2 = 3 reps (6 chars), remainder truncated
        let t = Template::parse("ab{*==}cd", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(11), None, None);
        assert_eq!(result, "ab======cd");
    }

    #[test]
    fn render_fill_with_null_bytes_in_text() {
        // Null bytes in literals shouldn't cause issues (no sentinel collision).
        // The old sentinel-based approach would break on this input.
        let t = Template::parse("\\u0000{*=}\\u0000", true).unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10), None, None);
        // Null bytes have display width 1 per unicode-width, so 2 fixed + 8 fill
        assert_eq!(result, "\x00========\x00");
    }

    #[test]
    fn render_path_separator() {
        let t = Template::parse("{}", true).unwrap();
        let path = if cfg!(windows) {
            Path::new(r"a\b\c.txt")
        } else {
            Path::new("a/b/c.txt")
        };
        let result = t.render(path, false, Some("::"), None, None, None);
        assert_eq!(result, "a::b::c.txt");
    }

    #[test]
    fn parse_line_placeholders() {
        let t = Template::parse("{#B}-{#E} ({#C}/{#T})", true).unwrap();
        assert_eq!(
            t.parts,
            vec![
                TemplatePart::LineBegin,
                TemplatePart::Literal("-".into()),
                TemplatePart::LineEnd,
                TemplatePart::Literal(" (".into()),
                TemplatePart::LineCount,
                TemplatePart::Literal("/".into()),
                TemplatePart::LineTotal,
                TemplatePart::Literal(")".into()),
            ]
        );
    }

    #[test]
    fn render_line_placeholders() {
        let t = Template::parse("{}: {#B}-{#E} ({#C}/{#T})", true).unwrap();
        let info = LineInfo {
            range_begin: Some(5),
            range_end: Some(10),
            range_count: Some(6),
            total_lines: Some(100),
        };
        let result = t.render(Path::new("foo.txt"), false, None, None, None, Some(&info));
        assert_eq!(result, "foo.txt: 5-10 (6/100)");
    }

    #[test]
    fn render_line_placeholders_no_info() {
        let t = Template::parse("{#T} lines", true).unwrap();
        let result = t.render(Path::new("foo.txt"), false, None, None, None, None);
        assert_eq!(result, " lines");
    }

    #[test]
    fn has_line_placeholders_true() {
        let t = Template::parse("{#T}", true).unwrap();
        assert!(t.has_line_placeholders());
    }

    #[test]
    fn has_line_placeholders_false() {
        let t = Template::parse("{} {*─}", true).unwrap();
        assert!(!t.has_line_placeholders());
    }
}
