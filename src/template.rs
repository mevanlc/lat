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
}

#[derive(Debug, Clone)]
pub struct Template {
    parts: Vec<TemplatePart>,
}

impl Template {
    pub fn parse(input: &str) -> Result<Self, LatError> {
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
                    parts.push(parse_placeholder(&mut chars, input)?);
                }
                _ => literal.push(ch),
            }
        }

        if !literal.is_empty() {
            parts.push(TemplatePart::Literal(literal));
        }

        Ok(Template { parts })
    }

    pub fn render(
        &self,
        file_path: &Path,
        absolute: bool,
        path_separator: Option<&str>,
        terminal_width: Option<usize>,
    ) -> String {
        let path = if absolute {
            std::fs::canonicalize(file_path)
                .unwrap_or_else(|_| std::path::absolute(file_path).unwrap_or(file_path.to_path_buf()))
        } else {
            file_path.to_path_buf()
        };

        // Pass 1: expand all fixed-width parts, leave fills as sentinels
        const SENTINEL: &str = "\x00FILL\x00";

        let mut expanded = String::new();
        let mut fills: Vec<String> = Vec::new();

        for part in &self.parts {
            match part {
                TemplatePart::Literal(s) => expanded.push_str(s),
                TemplatePart::PathFull => {
                    expanded.push_str(&format_path(&path, path_separator));
                }
                TemplatePart::PathBasename => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    expanded.push_str(&apply_separator(&name, path_separator));
                }
                TemplatePart::PathParent => {
                    let parent = path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    expanded.push_str(&apply_separator(&parent, path_separator));
                }
                TemplatePart::PathNoExt => {
                    let s = path.display().to_string();
                    let no_ext = strip_extension(&s);
                    expanded.push_str(&apply_separator(&no_ext, path_separator));
                }
                TemplatePart::PathBasenameNoExt => {
                    let name = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    expanded.push_str(&apply_separator(&name, path_separator));
                }
                TemplatePart::RepeatFixed(s, n) => {
                    for _ in 0..*n {
                        expanded.push_str(s);
                    }
                }
                TemplatePart::RepeatFill(s) => {
                    fills.push(s.clone());
                    expanded.push_str(SENTINEL);
                }
            }
        }

        // Pass 2: distribute fills per line
        if fills.is_empty() || terminal_width.is_none() {
            // No fills or no width info: just remove sentinels
            return expanded.replace(SENTINEL, "");
        }

        let tw = terminal_width.unwrap();
        let mut fill_idx = 0;
        let rendered_lines: Vec<String> = expanded
            .split('\n')
            .map(|line| {
                let fill_count = line.matches(SENTINEL).count();
                if fill_count == 0 {
                    return line.to_string();
                }

                let fixed_width: usize = line
                    .split(SENTINEL)
                    .map(|seg| UnicodeWidthStr::width(seg))
                    .sum();

                let remaining = tw.saturating_sub(fixed_width);
                let per_fill = remaining / fill_count;

                let segments: Vec<&str> = line.split(SENTINEL).collect();
                let mut out = String::new();
                for (i, seg) in segments.iter().enumerate() {
                    out.push_str(seg);
                    if i < segments.len() - 1 {
                        let fill_str = &fills[fill_idx];
                        fill_idx += 1;
                        if !fill_str.is_empty() {
                            let fill_char_width = UnicodeWidthStr::width(fill_str.as_str());
                            if fill_char_width > 0 {
                                let reps = per_fill / fill_char_width;
                                for _ in 0..reps {
                                    out.push_str(fill_str);
                                }
                            }
                        }
                    }
                }
                out
            })
            .collect();

        rendered_lines.join("\n")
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
        Some('n') => Ok("\n".into()),
        Some('r') => Ok("\r".into()),
        Some('t') => Ok("\t".into()),
        Some('f') => Ok("\x0C".into()),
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
        None => Err(LatError::InvalidTemplate(
            "trailing backslash".into(),
        )),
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

    match content.as_str() {
        "" => Ok(TemplatePart::PathFull),
        "/" => Ok(TemplatePart::PathBasename),
        "//" => Ok(TemplatePart::PathParent),
        "." => Ok(TemplatePart::PathNoExt),
        "/." => Ok(TemplatePart::PathBasenameNoExt),
        s => {
            // Check for repeat pattern: str*N or str*
            if let Some(star_pos) = s.rfind('*') {
                let str_part = &s[..star_pos];
                let count_part = &s[star_pos + 1..];

                if str_part.is_empty() {
                    return Err(LatError::InvalidTemplate(
                        "repeat placeholder has empty string".into(),
                    ));
                }

                if count_part.is_empty() {
                    Ok(TemplatePart::RepeatFill(str_part.to_string()))
                } else {
                    let count: usize = count_part.parse().map_err(|_| {
                        LatError::InvalidTemplate(format!(
                            "invalid repeat count '{count_part}'"
                        ))
                    })?;
                    Ok(TemplatePart::RepeatFixed(str_part.to_string(), count))
                }
            } else {
                Err(LatError::InvalidTemplate(format!(
                    "unknown placeholder '{{{s}}}'"
                )))
            }
        }
    }
}

pub const DEFAULT_DELIMITER: &str = "\\R{─*}\\R{}\\R{─*}\\R";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_literal_only() {
        let t = Template::parse("hello world").unwrap();
        assert_eq!(t.parts, vec![TemplatePart::Literal("hello world".into())]);
    }

    #[test]
    fn parse_path_placeholders() {
        let t = Template::parse("{} {/} {//} {.} {/.}").unwrap();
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
        let t = Template::parse("{─*3}").unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFixed("─".into(), 3)]);
    }

    #[test]
    fn parse_repeat_fill() {
        let t = Template::parse("{─*}").unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFill("─".into())]);
    }

    #[test]
    fn parse_escapes() {
        let t = Template::parse("\\n\\t\\r\\\\\\{").unwrap();
        assert_eq!(
            t.parts,
            vec![TemplatePart::Literal("\n\t\r\\{".into())]
        );
    }

    #[test]
    fn parse_unicode_escape() {
        let t = Template::parse("\\u0041").unwrap();
        assert_eq!(t.parts, vec![TemplatePart::Literal("A".into())]);
    }

    #[test]
    fn parse_escaped_brace_in_placeholder() {
        // {\}*} means fill with }
        let t = Template::parse("{\\}*}").unwrap();
        assert_eq!(t.parts, vec![TemplatePart::RepeatFill("}".into())]);
    }

    #[test]
    fn render_simple_path() {
        let t = Template::parse("file: {}").unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None);
        assert_eq!(result, "file: foo/bar.txt");
    }

    #[test]
    fn render_basename() {
        let t = Template::parse("{/}").unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None);
        assert_eq!(result, "bar.txt");
    }

    #[test]
    fn render_parent() {
        let t = Template::parse("{//}").unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None);
        assert_eq!(result, "foo");
    }

    #[test]
    fn render_no_ext() {
        let t = Template::parse("{.}").unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None);
        assert_eq!(result, "foo/bar");
    }

    #[test]
    fn render_basename_no_ext() {
        let t = Template::parse("{/.}").unwrap();
        let result = t.render(Path::new("foo/bar.txt"), false, None, None);
        assert_eq!(result, "bar");
    }

    #[test]
    fn render_repeat_fixed() {
        let t = Template::parse("{─*5}").unwrap();
        let result = t.render(Path::new("x"), false, None, None);
        assert_eq!(result, "─────");
    }

    #[test]
    fn render_fill_with_width() {
        let t = Template::parse("ab{=*}cd").unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10));
        // "ab" (2) + "cd" (2) = 4 fixed. 10-4=6 fill chars of "="
        assert_eq!(result, "ab======cd");
    }

    #[test]
    fn render_two_fills_on_one_line() {
        let t = Template::parse("{=*}XX{=*}").unwrap();
        let result = t.render(Path::new("x"), false, None, Some(10));
        // "XX" = 2 fixed. 10-2=8, split between 2 fills = 4 each
        assert_eq!(result, "====XX====");
    }

    #[test]
    fn render_fill_multiline() {
        let t = Template::parse("{=*}\\n{}\\n{=*}").unwrap();
        let result = t.render(Path::new("hi"), false, None, Some(10));
        // Line 1: all fill, 10 chars. Line 2: "hi" no fill. Line 3: all fill, 10 chars.
        assert_eq!(result, "==========\nhi\n==========");
    }

    #[test]
    fn render_default_delimiter() {
        let t = Template::parse(DEFAULT_DELIMITER).unwrap();
        let result = t.render(Path::new("foo.txt"), false, None, Some(20));
        let lines: Vec<&str> = result.split('\n').collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], ""); // leading \R
        assert_eq!(lines[2], "foo.txt");
        assert_eq!(lines[4], ""); // trailing \R
    }
}
