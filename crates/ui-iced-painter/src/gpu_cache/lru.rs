//! Bounded LRU cache for inactive tab [`CachedGpuDocument`] instances (`L6`).

use super::CachedGpuDocument;

/// Keep up to 3 inactive documents cached alongside the 1 active document (4 total).
pub(crate) const MAX_INACTIVE_DOCS: usize = 3;
/// Soft combined RAM cap (active + inactive) for cached RGBA flat/checker/mip buffers (384 MiB).
pub(crate) const MAX_TOTAL_CACHE_BYTES: usize = 384 * 1024 * 1024;

/// Estimates the primary CPU-side RGBA footprint of a cached GPU document.
pub(crate) fn cached_doc_bytes(doc: &CachedGpuDocument) -> usize {
    let mip_bytes: usize =
        doc.mip_levels.as_ref().map_or(0, |levels| levels.iter().map(|m| m.rgba8.len()).sum::<usize>());
    doc.flat_rgba.len().saturating_add(doc.checker_rgba.len()).saturating_add(mip_bytes)
}

/// Small LRU store holding recently visited inactive tab GPU caches (MRU at back).
pub(crate) struct InactiveGpuCache {
    max_docs: usize,
    max_bytes: usize,
    entries: Vec<CachedGpuDocument>,
}

impl Default for InactiveGpuCache {
    fn default() -> Self {
        Self::with_limits(MAX_INACTIVE_DOCS, MAX_TOTAL_CACHE_BYTES)
    }
}

impl InactiveGpuCache {
    pub(crate) fn with_limits(max_docs: usize, max_bytes: usize) -> Self {
        Self { max_docs, max_bytes, entries: Vec::new() }
    }

    /// Inserts (or refreshes) an inactive document and evicts the least-recently-used entries beyond limits.
    pub(crate) fn insert(&mut self, doc: CachedGpuDocument, active_bytes: usize) {
        self.entries.retain(|e| e.doc_id != doc.doc_id);
        self.entries.push(doc);
        self.evict_for_active(active_bytes);
    }

    /// Removes and returns the cached document for `doc_id` if present.
    pub(crate) fn take(&mut self, doc_id: u64) -> Option<CachedGpuDocument> {
        let idx = self.entries.iter().position(|e| e.doc_id == doc_id)?;
        Some(self.entries.remove(idx))
    }

    /// Drops any cached document whose `doc_id` is no longer in `live_ids`.
    pub(crate) fn retain_live(&mut self, live_ids: &[u64]) {
        self.entries.retain(|e| live_ids.contains(&e.doc_id));
    }

    /// Evicts oldest inactive entries until count and total byte footprint fit within configured limits.
    pub(crate) fn evict_for_active(&mut self, active_bytes: usize) {
        while self.entries.len() > self.max_docs {
            self.entries.remove(0);
        }
        while !self.entries.is_empty() && self.total_bytes().saturating_add(active_bytes) > self.max_bytes {
            self.entries.remove(0);
        }
    }

    pub(crate) fn total_bytes(&self) -> usize {
        self.entries.iter().map(cached_doc_bytes).sum()
    }

    #[cfg(test)]
    pub(crate) fn ids(&self) -> Vec<u64> {
        self.entries.iter().map(|e| e.doc_id).collect()
    }
}

#[cfg(test)]
mod tests {
    use photon_painter_engine::{CommandInvocation, EngineError, PainterDocumentSlot, Session};
    use serde_json::json;

    use super::*;
    use crate::gpu_cache::build_cached_gpu_doc;

    fn make_cached(id: u64, side: u32) -> Result<CachedGpuDocument, EngineError> {
        let mut s = Session::painter();
        s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": side, "height": side })))?;
        let slot = s.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let mut cached = build_cached_gpu_doc(doc, false);
        cached.doc_id = id;
        Ok(cached)
    }

    #[test]
    fn lru_cache_hits_evicts_oldest_and_drops_closed_tabs() -> Result<(), EngineError> {
        let mut lru = InactiveGpuCache::with_limits(2, 64 * 1024 * 1024);
        lru.insert(make_cached(1, 8)?, 0);
        lru.insert(make_cached(2, 8)?, 0);
        lru.insert(make_cached(3, 8)?, 0);
        assert_eq!(lru.ids(), vec![2, 3], "doc 1 must be evicted when exceeding max_docs=2");

        // Taking doc 2 and re-inserting refreshes it as MRU; doc 3 is dropped on retain_live.
        let taken = lru.take(2);
        assert!(taken.is_some());
        if let Some(d) = taken {
            lru.insert(d, 0);
        }
        assert_eq!(lru.ids(), vec![3, 2]);
        lru.retain_live(&[2]);
        assert_eq!(lru.ids(), vec![2]);

        // Byte cap evicts inactive entries when active_bytes fills the budget.
        lru.evict_for_active(64 * 1024 * 1024);
        assert!(lru.ids().is_empty());
        Ok(())
    }
}
