use crate::error::LatError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRange {
    pub start: usize, // 1-based, inclusive
    pub end: usize,   // 1-based, inclusive; usize::MAX = open-ended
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
                usize::MAX
            } else {
                parse_line_num(right, s)?
            };

            if start > end {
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
        line >= self.start && line <= self.end
    }
}

fn parse_line_num(s: &str, original: &str) -> Result<usize, LatError> {
    let n: usize = s.parse().map_err(|_| {
        LatError::InvalidRange(
            original.to_string(),
            format!("'{s}' is not a valid line number"),
        )
    })?;
    if n == 0 {
        return Err(LatError::InvalidRange(
            original.to_string(),
            "line numbers start at 1".into(),
        ));
    }
    Ok(n)
}

#[derive(Debug, Clone)]
pub struct RangeSet {
    ranges: Vec<LineRange>,
}

#[allow(dead_code)]
impl RangeSet {
    pub fn new(mut ranges: Vec<LineRange>) -> Self {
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

    pub fn max_end(&self) -> usize {
        self.ranges.last().map_or(0, |r| r.end)
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn first_start(&self) -> usize {
        self.ranges.first().map_or(1, |r| r.start)
    }

    pub fn last_end(&self) -> usize {
        self.ranges.last().map_or(usize::MAX, |r| r.end)
    }

    /// Count total lines covered by all ranges, capping at `total` if provided.
    /// Returns None if an open-ended range exists and `total` is None.
    pub fn line_count(&self, total: Option<usize>) -> Option<usize> {
        let mut count = 0usize;
        for r in &self.ranges {
            let end = if r.end == usize::MAX {
                total?
            } else {
                match total {
                    Some(t) => r.end.min(t),
                    None => r.end,
                }
            };
            if end >= r.start {
                count += end - r.start + 1;
            }
        }
        Some(count)
    }

    /// Compute the effective (begin, end) for the portion of this RangeSet that intersects
    /// a file with `total` lines (1-based, inclusive). Returns (None, None) if empty.
    pub fn effective_begin_end(&self, total: usize) -> (Option<usize>, Option<usize>) {
        if total == 0 || self.ranges.is_empty() {
            return (None, None);
        }

        let mut begin: Option<usize> = None;
        let mut end: Option<usize> = None;

        // ranges are sorted+merged by start/end in RangeSet::new()
        for r in &self.ranges {
            if r.start > total {
                break;
            }
            let r_end = if r.end == usize::MAX {
                total
            } else {
                r.end.min(total)
            };
            if r_end < r.start {
                continue;
            }
            if begin.is_none() {
                begin = Some(r.start);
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
                end: usize::MAX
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
