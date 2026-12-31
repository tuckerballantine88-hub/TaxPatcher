//! Minimal, bounded INI reader/writer that preserves the user's formatting.
//!
//! Games commonly ship documented `.ini`/`.cfg` files. Editing them must not reformat comments,
//! ordering, spacing or line endings, and must not invent keys a game may not recognise: a
//! missing key is reported, never appended.

use std::fmt;

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_LINES: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IniError {
    TooLarge,
    TooManyLines,
    KeyNotFound { section: String, key: String },
    KeyAmbiguous { section: String, key: String },
    InvalidValue,
}

impl fmt::Display for IniError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IniError::TooLarge => write!(f, "file exceeds the {MAX_BYTES} byte limit"),
            IniError::TooManyLines => write!(f, "file exceeds the {MAX_LINES} line limit"),
            IniError::KeyNotFound { section, key } => {
                write!(f, "[{section}] has no '{key}' entry; TaxPatcher does not add undocumented keys")
            }
            IniError::KeyAmbiguous { section, key } => {
                write!(f, "[{section}] declares '{key}' more than once; refusing to guess")
            }
            IniError::InvalidValue => write!(f, "value contains a control character"),
        }
    }
}

impl std::error::Error for IniError {}

/// A document held as its original lines, each retaining its own line terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniDocument {
    bom: bool,
    lines: Vec<String>,
    /// Section active at the start of each line (`None` before the first header).
    sections: Vec<Option<String>>,
}

impl IniDocument {
    pub fn parse(text: &str) -> Result<IniDocument, IniError> {
        if text.len() > MAX_BYTES {
            return Err(IniError::TooLarge);
        }
        let bom = text.starts_with('\u{feff}');
        let body = if bom { &text[3..] } else { text };
        let mut lines: Vec<String> = body.split_inclusive('\n').map(|s| s.to_string()).collect();
        if body.is_empty() {
            lines.clear();
        }
        if lines.len() > MAX_LINES {
            return Err(IniError::TooManyLines);
        }

        let mut sections = Vec::with_capacity(lines.len());
        let mut current: Option<String> = None;
        for line in &lines {
            if let Some(name) = section_header(line) {
                current = Some(name);
            }
            sections.push(current.clone());
        }
        Ok(IniDocument { bom, lines, sections })
    }

    pub fn render(&self) -> String {
        let mut out = String::with_capacity(self.lines.iter().map(|l| l.len()).sum::<usize>() + 3);
        if self.bom {
            out.push('\u{feff}');
        }
        for l in &self.lines {
            out.push_str(l);
        }
        out
    }

    /// Current textual value of `key` inside `section`, trimmed of surrounding whitespace.
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let mut found: Option<String> = None;
        let mut count = 0usize;
        for (i, line) in self.lines.iter().enumerate() {
            if !self.sections[i].as_deref().is_some_and(|s| s.eq_ignore_ascii_case(section)) {
                continue;
            }
            if let Some((k, v)) = key_value(line) {
                if k.eq_ignore_ascii_case(key) {
                    count += 1;
                    found = Some(v);
                }
            }
        }
        match count {
            0 => None,
            1 => found,
            _ => found, // ambiguity detected in `set`, where it matters
        }
    }

    fn occurrences(&self, section: &str, key: &str) -> Vec<usize> {
        let mut hits = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            if !self.sections[i].as_deref().is_some_and(|s| s.eq_ignore_ascii_case(section)) {
                continue;
            }
            if let Some((k, _)) = key_value(line) {
                if k.eq_ignore_ascii_case(key) {
                    hits.push(i);
                }
            }
        }
        hits
    }

    /// Replace the value of an existing key, preserving indentation, spacing, inline comment and
    /// line ending. Returns the previous value text.
    pub fn set(&mut self, section: &str, key: &str, value: &str) -> Result<String, IniError> {
        if value.chars().any(|c| c.is_control()) {
            return Err(IniError::InvalidValue);
        }
        let hits = self.occurrences(section, key);
        let index = match hits.len() {
            0 => {
                return Err(IniError::KeyNotFound {
                    section: section.to_string(),
                    key: key.to_string(),
                })
            }
            1 => hits[0],
            _ => {
                return Err(IniError::KeyAmbiguous {
                    section: section.to_string(),
                    key: key.to_string(),
                })
            }
        };

        let original = self.lines[index].clone();
        let (body, eol) = split_terminator(&original);
        let eq = body.find('=').expect("occurrence was parsed from a key/value line");
        let key_part = &body[..eq];
        let after_eq = &body[eq + 1..];
        let value_start_offset = after_eq.len() - after_eq.trim_start().len();
        let value_region = &after_eq[value_start_offset..];

        let (old_value, tail) = split_inline_comment(value_region);

        let mut rebuilt = String::with_capacity(original.len() + value.len());
        rebuilt.push_str(key_part);
        rebuilt.push('=');
        rebuilt.push_str(&after_eq[..value_start_offset]);
        rebuilt.push_str(value);
        rebuilt.push_str(tail);
        rebuilt.push_str(eol);

        self.lines[index] = rebuilt;
        Ok(old_value.trim().to_string())
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

fn split_terminator(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}

fn section_header(line: &str) -> Option<String> {
    let (body, _) = split_terminator(line);
    let body = body.trim();
    if !body.starts_with('[') {
        return None;
    }
    let end = body.find(']')?;
    let name = body[1..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn key_value(line: &str) -> Option<(&str, String)> {
    let (body, _) = split_terminator(line);
    let trimmed = body.trim_start();
    if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') || trimmed.starts_with('[')
    {
        return None;
    }
    let eq = body.find('=')?;
    let key = body[..eq].trim();
    if key.is_empty() {
        return None;
    }
    let raw = &body[eq + 1..];
    let (value, _tail) = split_inline_comment(raw);
    Some((key, value.trim().to_string()))
}

/// Splits a value region into the value and the inline comment that follows it, keeping the
/// whitespace between them. A `;` or `#` only starts a comment at the start of the region or
/// after whitespace, so values such as `dx#1` are left intact.
fn split_inline_comment(region: &str) -> (&str, &str) {
    let bytes = region.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if (b == b';' || b == b'#') && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let trimmed_end = region[..i].trim_end().len();
            return (&region[..trimmed_end], &region[trimmed_end..]);
        }
        i += 1;
    }
    (region.trim_end(), &region[region.trim_end().len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[Graphics]\r\n; keep me\r\nShadowQuality=3 ; high\r\nTextureQuality = 2\r\n\r\n[Audio]\r\nVolume=80\r\n";

    #[test]
    fn round_trips_unchanged() {
        let raw = "[Graphics]\nShadows=2\n";
        let doc = IniDocument::parse(raw).unwrap();
        assert_eq!(doc.render(), raw);
    }

    #[test]
    fn reads_value_ignoring_inline_comment() {
        let doc = IniDocument::parse(SAMPLE).unwrap();
        assert_eq!(doc.get("graphics", "ShadowQuality").as_deref(), Some("3"));
    }

    #[test]
    fn set_preserves_crlf_spacing_and_comment() {
        let mut doc = IniDocument::parse(SAMPLE).unwrap();
        let old = doc.set("Graphics", "ShadowQuality", "1").unwrap();
        assert_eq!(old, "3");
        let rendered = doc.render();
        assert!(rendered.contains("ShadowQuality=1 ; high\r\n"));
        assert!(rendered.contains("; keep me\r\n"));
        assert!(rendered.contains("TextureQuality = 2\r\n"));
        assert!(rendered.contains("[Audio]\r\nVolume=80\r\n"));
        // Seven line endings in, seven out: every original terminator survives.
        assert_eq!(rendered.matches("\r\n").count(), 7);
    }

    #[test]
    fn missing_key_is_reported_not_added() {
        let mut doc = IniDocument::parse(SAMPLE).unwrap();
        let err = doc.set("Graphics", "NotThere", "1").unwrap_err();
        assert!(matches!(err, IniError::KeyNotFound { .. }));
        assert!(!doc.render().contains("NotThere"));
    }

    #[test]
    fn key_in_other_section_is_not_touched() {
        let mut doc = IniDocument::parse(SAMPLE).unwrap();
        let err = doc.set("Audio", "ShadowQuality", "0").unwrap_err();
        assert!(matches!(err, IniError::KeyNotFound { .. }));
    }

    #[test]
    fn duplicate_keys_are_refused() {
        let raw = "[A]\nK=1\nK=2\n";
        let mut doc = IniDocument::parse(raw).unwrap();
        assert!(matches!(
            doc.set("A", "K", "3").unwrap_err(),
            IniError::KeyAmbiguous { .. }
        ));
    }

    #[test]
    fn control_characters_in_values_are_refused() {
        let mut doc = IniDocument::parse(SAMPLE).unwrap();
        assert_eq!(doc.set("Graphics", "ShadowQuality", "1\n[evil]").unwrap_err(), IniError::InvalidValue);
    }

    #[test]
    fn bom_is_preserved() {
        let raw = "\u{feff}[A]\nK=1\n";
        let doc = IniDocument::parse(raw).unwrap();
        assert_eq!(doc.render(), raw);
    }

    #[test]
    fn hash_inside_value_is_not_a_comment() {
        let raw = "[A]\nName=dx#1 ; note\n";
        let mut doc = IniDocument::parse(raw).unwrap();
        assert_eq!(doc.get("A", "Name").as_deref(), Some("dx#1"));
        doc.set("A", "Name", "dx#2").unwrap();
        assert_eq!(doc.render(), "[A]\nName=dx#2 ; note\n");
    }
}
