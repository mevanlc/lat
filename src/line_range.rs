use crate::error::LatError;

/// Sentinel for an open-ended range (e.g. `5:`).
pub const OPEN_END: i64 = i64::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRange {
    pub start: i64, // 1-based, inclusive; negative counts from end of file (-1 = last line)
    pub end: i64,   // 1-based, inclusive; negative counts from end; OPEN_END = open-ended
}

impl LineRange {
    pub fn parse(s: &str) -> Result<Self, LatError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(LatError::InvalidRange(s.to_string(), "empty range".into()));
        }

        if let Some(colon) = s.find(':') {
            let left = &s[..colon];
            let right = &s[colon + 1..];

            let start = if left.is_empty() {
                1
            } else {
                parse_line_num(left, s)?
            };

            let end = if right.is_empty() {
                OPEN_END
            } else {
                parse_line_num(right, s)?
            };

            // Reversed ranges can only be detected at parse time when both
            // bounds count from the same direction; mixed-sign ranges (e.g.
            // 5:-2) are validated when resolved against a file's line count.
            if (start > 0) == (end > 0) && start > end {
                return Err(LatError::InvalidRange(
                    s.to_string(),
                    format!("start ({start}) is greater than end ({end})"),
                ));
            }

            Ok(LineRange { start, end })
        } else {
            let n = parse_line_num(s, s)?;
            Ok(LineRange { start: n, end: n })
        }
    }

    pub fn contains(&self, line: usize) -> bool {
        debug_assert!(!self.is_relative(), "contains() requires resolved bounds");
        let line = line as i64;
        line >= self.start && line <= self.end
    }

    /// True if either bound counts from the end of the file and must be
    /// resolved against a total line count before filtering.
    pub fn is_relative(&self) -> bool {
        self.start < 0 || self.end < 0
    }

    /// Resolve from-end bounds against a file with `total` lines. A start
    /// before line 1 is clamped to 1 (like `tail -100` on a short file);
    /// returns None when the resolved range is empty.
    pub fn resolve(&self, total: usize) -> Option<LineRange> {
        let total = total as i64;
        let start = if self.start < 0 {
            (total + self.start + 1).max(1)
        } else {
            self.start
        };
        let end = if self.end < 0 {
            total + self.end + 1
        } else {
            self.end
        };
        (end >= 1 && start <= end).then_some(LineRange { start, end })
    }
}

fn parse_line_num(s: &str, original: &str) -> Result<i64, LatError> {
    if s.starts_with('+') {
        return Err(LatError::InvalidRange(
            original.to_string(),
            "explicit '+' is not supported; omit it for an absolute line number".into(),
        ));
    }
    let n: i64 = s.parse().map_err(|_| {
        LatError::InvalidRange(
            original.to_string(),
            format!("'{s}' is not a valid line number"),
        )
    })?;
    if n == 0 {
        return Err(LatError::InvalidRange(
            original.to_string(),
            "line numbers start at 1 (negative counts from the end)".into(),
        ));
    }
    Ok(n)
}

/// Convert a resolved end bound to usize; OPEN_END (and unresolved
/// from-end bounds) map to usize::MAX ("open/unknown").
fn end_as_usize(end: i64) -> usize {
    if end == OPEN_END || end < 0 {
        usize::MAX
    } else {
        end as usize
    }
}

#[derive(Debug, Clone)]
pub struct RangeSet {
    ranges: Vec<LineRange>,
}

#[allow(dead_code)]
impl RangeSet {
    pub fn new(mut ranges: Vec<LineRange>) -> Self {
        // From-end bounds can't be ordered or merged until resolved against
        // a file's line count; keep them as-is (resolve() re-normalizes).
        if ranges.iter().any(LineRange::is_relative) {
            return RangeSet { ranges };
        }
        ranges.sort_by_key(|r| (r.start, r.end));
        // Merge overlapping/adjacent ranges
        let mut merged: Vec<LineRange> = Vec::new();
        for r in ranges {
            if let Some(last) = merged.last_mut() {
                if r.start <= last.end.saturating_add(1) {
                    last.end = last.end.max(r.end);
                    continue;
                }
            }
            merged.push(r);
        }
        RangeSet { ranges: merged }
    }

    pub fn contains(&self, line: usize) -> bool {
        self.ranges.iter().any(|r| r.contains(line))
    }

    /// True if any range has a from-end bound needing resolve().
    pub fn has_relative(&self) -> bool {
        self.ranges.iter().any(LineRange::is_relative)
    }

    /// Resolve all from-end bounds against `total` lines, dropping ranges
    /// that resolve empty. The result is sorted and merged.
    pub fn resolve(&self, total: usize) -> RangeSet {
        RangeSet::new(
            self.ranges
                .iter()
                .filter_map(|r| r.resolve(total))
                .collect(),
        )
    }

    pub fn max_end(&self) -> usize {
        self.ranges.last().map_or(0, |r| end_as_usize(r.end))
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn first_start(&self) -> usize {
        self.ranges.first().map_or(1, |r| r.start.max(1) as usize)
    }

    pub fn last_end(&self) -> usize {
        self.ranges
            .last()
            .map_or(usize::MAX, |r| end_as_usize(r.end))
    }

    /// Count total lines covered by all ranges, capping at `total` if provided.
    /// Returns None if an open-ended range exists and `total` is None.
    pub fn line_count(&self, total: Option<usize>) -> Option<usize> {
        if self.has_relative() {
            // Unresolved from-end bounds: count unknown.
            return None;
        }
        let mut count = 0usize;
        for r in &self.ranges {
            let start = r.start as usize;
            let end = if r.end == OPEN_END {
                total?
            } else {
                match total {
                    Some(t) => (r.end as usize).min(t),
                    None => r.end as usize,
                }
            };
            if end >= start {
                count += end - start + 1;
            }
        }
        Some(count)
    }

    /// Compute the effective (begin, end) for the portion of this RangeSet that intersects
    /// a file with `total` lines (1-based, inclusive). Returns (None, None) if empty.
    pub fn effective_begin_end(&self, total: usize) -> (Option<usize>, Option<usize>) {
        debug_assert!(
            !self.has_relative(),
            "effective_begin_end() requires resolved bounds"
        );
        if total == 0 || self.ranges.is_empty() {
            return (None, None);
        }

        let mut begin: Option<usize> = None;
        let mut end: Option<usize> = None;

        // ranges are sorted+merged by start/end in RangeSet::new()
        for r in &self.ranges {
            let r_start = r.start as usize;
            if r_start > total {
                break;
            }
            let r_end = if r.end == OPEN_END {
                total
            } else {
                (r.end as usize).min(total)
            };
            if r_end < r_start {
                continue;
            }
            if begin.is_none() {
                begin = Some(r_start);
            }
            end = Some(r_end);
        }

        (begin, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_single_line() {
        let r = LineRange::parse("5").unwrap();
        assert_eq!(r, LineRange { start: 5, end: 5 });
    }

    #[test]
    fn parse_range() {
        let r = LineRange::parse("5:10").unwrap();
        assert_eq!(r, LineRange { start: 5, end: 10 });
    }

    #[test]
    fn parse_open_start() {
        let r = LineRange::parse(":10").unwrap();
        assert_eq!(r, LineRange { start: 1, end: 10 });
    }

    #[test]
    fn parse_open_end() {
        let r = LineRange::parse("5:").unwrap();
        assert_eq!(
            r,
            LineRange {
                start: 5,
                end: OPEN_END
            }
        );
    }

    #[test]
    fn parse_invalid_reversed() {
        assert!(LineRange::parse("10:5").is_err());
    }

    #[test]
    fn parse_zero() {
        assert!(LineRange::parse("0").is_err());
        assert!(LineRange::parse("-0").is_err());
    }

    #[test]
    fn parse_explicit_plus_is_rejected() {
        assert!(LineRange::parse("+5").is_err());
        assert!(LineRange::parse("1:+5").is_err());
    }

    #[test]
    fn parse_negative_tail() {
        let r = LineRange::parse("-5:").unwrap();
        assert_eq!(
            r,
            LineRange {
                start: -5,
                end: OPEN_END
            }
        );
        assert!(r.is_relative());
    }

    #[test]
    fn parse_negative_single() {
        let r = LineRange::parse("-3").unwrap();
        assert_eq!(r, LineRange { start: -3, end: -3 });
    }

    #[test]
    fn parse_negative_reversed() {
        // -5 is after -10, so -5:-10 is reversed
        assert!(LineRange::parse("-5:-10").is_err());
        assert!(LineRange::parse("-10:-5").is_ok());
    }

    #[test]
    fn parse_mixed_sign_defers_validation() {
        // Whether 5:-2 is empty depends on file length; not a parse error
        assert!(LineRange::parse("5:-2").is_ok());
        assert!(LineRange::parse(":-3").is_ok());
    }

    #[test]
    fn resolve_tail() {
        let r = LineRange::parse("-3:").unwrap().resolve(10).unwrap();
        assert_eq!(
            r,
            LineRange {
                start: 8,
                end: OPEN_END
            }
        );
    }

    #[test]
    fn resolve_clamps_start_to_1() {
        let r = LineRange::parse("-100:").unwrap().resolve(5).unwrap();
        assert_eq!(
            r,
            LineRange {
                start: 1,
                end: OPEN_END
            }
        );
    }

    #[test]
    fn resolve_negative_end() {
        // :-3 on 10 lines: through the 3rd-from-last line (line 8)
        let r = LineRange::parse(":-3").unwrap().resolve(10).unwrap();
        assert_eq!(r, LineRange { start: 1, end: 8 });
    }

    #[test]
    fn resolve_window() {
        let r = LineRange::parse("-10:-5").unwrap().resolve(20).unwrap();
        assert_eq!(r, LineRange { start: 11, end: 16 });
    }

    #[test]
    fn resolve_mixed_sign() {
        let r = LineRange::parse("5:-2").unwrap().resolve(10).unwrap();
        assert_eq!(r, LineRange { start: 5, end: 9 });
    }

    #[test]
    fn resolve_empty_when_end_before_start() {
        assert!(LineRange::parse("5:-8").unwrap().resolve(10).is_none());
    }

    #[test]
    fn resolve_empty_when_end_before_file() {
        assert!(LineRange::parse(":-100").unwrap().resolve(5).is_none());
    }

    #[test]
    fn rangeset_resolve_merges() {
        let rs = RangeSet::new(vec![
            LineRange::parse("-3:").unwrap(),
            LineRange::parse("7:8").unwrap(),
        ]);
        assert!(rs.has_relative());
        let resolved = rs.resolve(10);
        // -3: → 8:, adjacent/overlapping with 7:8 → merged to 7:
        assert_eq!(resolved.ranges.len(), 1);
        assert!(resolved.contains(7));
        assert!(resolved.contains(10));
        assert!(!resolved.contains(6));
        assert_eq!(resolved.line_count(Some(10)), Some(4));
    }

    #[test]
    fn rangeset_union() {
        let rs = RangeSet::new(vec![
            LineRange::parse("1:3").unwrap(),
            LineRange::parse("7:9").unwrap(),
        ]);
        assert!(rs.contains(1));
        assert!(rs.contains(3));
        assert!(!rs.contains(4));
        assert!(rs.contains(7));
        assert!(!rs.contains(10));
    }

    #[test]
    fn rangeset_merge_overlapping() {
        let rs = RangeSet::new(vec![
            LineRange::parse("1:5").unwrap(),
            LineRange::parse("3:8").unwrap(),
        ]);
        assert_eq!(rs.ranges.len(), 1);
        assert!(rs.contains(1));
        assert!(rs.contains(8));
    }

    #[test]
    fn rangeset_merge_adjacent() {
        let rs = RangeSet::new(vec![
            LineRange::parse("1:5").unwrap(),
            LineRange::parse("6:10").unwrap(),
        ]);
        assert_eq!(rs.ranges.len(), 1);
        assert!(rs.contains(6));
    }

    #[test]
    fn effective_begin_end_ignores_ranges_past_eof() {
        let rs = RangeSet::new(vec![
            LineRange::parse("10:10").unwrap(),
            LineRange::parse("200:300").unwrap(),
        ]);
        assert_eq!(rs.line_count(Some(20)), Some(1));
        assert_eq!(rs.effective_begin_end(20), (Some(10), Some(10)));
    }

    #[test]
    fn effective_begin_end_empty_when_all_ranges_past_eof() {
        let rs = RangeSet::new(vec![LineRange::parse("200:300").unwrap()]);
        assert_eq!(rs.line_count(Some(100)), Some(0));
        assert_eq!(rs.effective_begin_end(100), (None, None));
    }

    #[test]
    fn effective_begin_end_open_ended_clamps_to_total() {
        let rs = RangeSet::new(vec![LineRange::parse("5:").unwrap()]);
        assert_eq!(rs.line_count(Some(10)), Some(6));
        assert_eq!(rs.effective_begin_end(10), (Some(5), Some(10)));
    }
}
