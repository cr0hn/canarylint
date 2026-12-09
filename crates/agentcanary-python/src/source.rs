//! Registry of source texts analysed in one run.

use std::collections::HashMap;

use agentcanary_core::model::SourceId;

/// Keeps the text of every analysed file so spans stay resolvable for the
/// whole run. Within one [`SourceManager`] a [`SourceId`] is its
/// registration index: the first file added gets [`SourceId`]`(0)`, the
/// second [`SourceId`]`(1)`, and so on; each manager keeps its own counter,
/// so two engines in one process never share handles.
#[derive(Debug, Default)]
pub struct SourceManager {
    /// Per-source text and path, in registration order.
    sources: Vec<SourceEntry>,
    /// Fast lookup of a source slot by its handle value.
    index: HashMap<u32, usize>,
}

#[derive(Debug)]
struct SourceEntry {
    path: String,
    text: String,
}

/// Reports an unknown handle. The panic below is a programming error (a
/// `SourceId` from another manager), not an input condition, so failing
/// fast is the right behavior; the lint is silenced for that reason only.
#[cold]
#[inline(never)]
#[allow(clippy::panic)]
fn missing_source(source: SourceId) -> ! {
    panic!("unknown source handle {source:?} for this manager")
}

impl SourceManager {
    /// Registers a source text under `path` and returns its stable handle:
    /// its registration index, starting at zero per manager.
    pub fn add(&mut self, path: &str, text: &str) -> SourceId {
        let id = SourceId(u32::try_from(self.sources.len()).unwrap_or(u32::MAX));
        self.index.insert(id.0, self.sources.len());
        self.sources.push(SourceEntry {
            path: path.to_owned(),
            text: text.to_owned(),
        });
        id
    }

    /// The text registered for `source`.
    ///
    /// # Panics
    ///
    /// Panics if `source` was not produced by this manager.
    #[must_use]
    pub fn text(&self, source: SourceId) -> &str {
        &self.entry(source).text
    }

    /// The path registered for `source`.
    ///
    /// # Panics
    ///
    /// Panics if `source` was not produced by this manager.
    #[must_use]
    pub fn path(&self, source: SourceId) -> &str {
        &self.entry(source).path
    }

    /// The substring of the registered text covered by `span`.
    #[must_use]
    pub fn slice(&self, source: SourceId, span: agentcanary_core::model::Span) -> Option<&str> {
        self.sources
            .get(*self.index.get(&source.0)?)
            .map(|entry| &entry.text[span.start..span.end])
    }

    /// Total number of registered sources.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// True when no sources are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    fn entry(&self, source: SourceId) -> &SourceEntry {
        let slot = self
            .index
            .get(&source.0)
            .copied()
            .unwrap_or_else(|| missing_source(source));
        &self.sources[slot]
    }
}
