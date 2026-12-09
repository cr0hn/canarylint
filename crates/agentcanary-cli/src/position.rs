//! Position utilities: byte offsets to 1-based line and column.
//!
//! Columns count UTF-8 scalar values (UTF-32 columns), not bytes, so
//! positions stay correct for non-ASCII text. Line breaks follow the
//! universal-newlines convention shared with the parser: `\n`, `\r\n`
//! and a lone `\r`.
//!
//! The conversion uses `ruff_source_file`'s [`LineIndex`], the same
//! implementation and semantics the `agentcanary-python` parser relies on.

use ruff_source_file::LineIndex;

/// One-based position inside one source text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    /// Converts a byte offset to a 1-based line and scalar-value column.
    /// Offsets past the end of `text` clamp to the end. An offset falling
    /// inside one multi-byte scalar resolves to the first column covering
    /// that scalar.
    #[must_use]
    pub fn at_byte(text: &str, offset: usize) -> Position {
        let mut limit = offset.min(text.len());
        // An offset inside a multi-byte scalar resolves to that scalar's
        // first column, so fall back to the scalar's start.
        while limit > 0 && !text.is_char_boundary(limit) {
            limit -= 1;
        }
        let size = u32::try_from(limit).unwrap_or(u32::MAX);
        let index = LineIndex::from_source_text(text);
        let location = index.line_column(ruff_text_size::TextSize::new(size), text);
        Position {
            line: location.line.get(),
            column: location.column.get(),
        }
    }
}

/// The display path of a source in the model; empty when unknown.
#[must_use]
pub fn source_path(
    model: &agentcanary_core::ir::Model,
    source: agentcanary_core::SourceId,
) -> &str {
    model
        .source(source)
        .map_or("", |source| source.path.as_str())
}

/// The text of a source in the model; empty when unknown.
#[must_use]
pub fn source_text(
    model: &agentcanary_core::ir::Model,
    source: agentcanary_core::SourceId,
) -> &str {
    model
        .source(source)
        .map_or("", |source| source.text.as_str())
}

#[cfg(test)]
mod tests {
    use super::Position;

    #[test]
    fn simple_lines() {
        let text = "a\nb\nc";
        assert_eq!(Position::at_byte(text, 0), Position { line: 1, column: 1 });
        assert_eq!(Position::at_byte(text, 1), Position { line: 1, column: 2 });
        assert_eq!(Position::at_byte(text, 2), Position { line: 2, column: 1 });
        assert_eq!(Position::at_byte(text, 3), Position { line: 2, column: 2 });
        assert_eq!(Position::at_byte(text, 4), Position { line: 3, column: 1 });
        assert_eq!(Position::at_byte(text, 5), Position { line: 3, column: 2 });
    }

    #[test]
    fn crlf_counts_one_terminator() {
        let text = "a\r\nb";
        assert_eq!(Position::at_byte(text, 1), Position { line: 1, column: 2 });
        assert_eq!(Position::at_byte(text, 3), Position { line: 2, column: 1 });
        assert_eq!(Position::at_byte(text, 4), Position { line: 2, column: 2 });
    }

    #[test]
    fn lone_cr_is_a_terminator() {
        let text = "a\rb";
        assert_eq!(Position::at_byte(text, 2), Position { line: 2, column: 1 });
        assert_eq!(Position::at_byte(text, 3), Position { line: 2, column: 2 });
    }

    #[test]
    fn column_counts_scalar_values() {
        // "é" is two bytes, "中" three.
        let text = "é中x";
        assert_eq!(Position::at_byte(text, 0), Position { line: 1, column: 1 });
        assert_eq!(Position::at_byte(text, 2), Position { line: 1, column: 2 });
        assert_eq!(Position::at_byte(text, 5), Position { line: 1, column: 3 });
        assert_eq!(Position::at_byte(text, 6), Position { line: 1, column: 4 });
    }

    #[test]
    fn offset_inside_scalar_clamps_forward() {
        let text = "éx";
        assert_eq!(Position::at_byte(text, 1), Position { line: 1, column: 1 });
    }

    #[test]
    fn offsets_past_end_clamp() {
        let text = "ab";
        assert_eq!(Position::at_byte(text, 99), Position { line: 1, column: 3 });
    }

    #[test]
    fn empty_text() {
        assert_eq!(Position::at_byte("", 0), Position { line: 1, column: 1 });
    }
}
