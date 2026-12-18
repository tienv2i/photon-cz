//! Undo history RAM management & compressed tile spill store (`L2`, zero GUI).
//!
//! Compresses inactive `256x256` tiles with zlib (`flate2`) and spills oldest resident
//! tiles to a temporary scratch directory whenever compressed RAM exceeds `max_ram_bytes`.
//! Also exposes engine command handlers `painter.memory.stats` and `painter.memory.purgeHistory`.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use photon_painter_engine_core::{Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::surface::{TILE_BYTES, TILE_SIZE};

/// Default RAM budget for compressed history tiles before spilling to temp disk (256 MiB).
pub const DEFAULT_MAX_RAM_BYTES: usize = 256 * 1024 * 1024;

const MASK_TILE_BYTES: usize = TILE_SIZE * TILE_SIZE;

static NEXT_STORE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Opaque identifier for a tile stored in [`TileSpillStore`].
pub type SpillTileId = u64;

/// Summary of compressed/spilled tiles managed by [`TileSpillStore`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpillStats {
    pub total_tiles: usize,
    pub resident_tiles: usize,
    pub resident_bytes: usize,
    pub disk_tiles: usize,
    pub disk_bytes: usize,
    pub uncompressed_bytes: usize,
    pub max_ram_bytes: usize,
}

/// Full painter memory & undo history report returned by `painter.memory.stats`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub active_tile_count: usize,
    pub active_ram_bytes: usize,
    pub resident_compressed_tiles: usize,
    pub resident_compressed_bytes: usize,
    pub spilled_disk_tiles: usize,
    pub spilled_disk_bytes: usize,
    pub max_ram_bytes: usize,
    pub history_depth: usize,
    pub undo_depth: usize,
    pub redo_depth: usize,
}

enum TileBacking {
    CompressedRam(Vec<u8>),
    DiskSpill { path: PathBuf, compressed_bytes: usize },
}

struct StoredTile {
    uncompressed_len: usize,
    backing: TileBacking,
}

/// Lossless zlib-compressed tile store with automatic temp-disk spill over `max_ram_bytes`.
pub struct TileSpillStore {
    max_ram_bytes: usize,
    spill_dir: PathBuf,
    next_id: SpillTileId,
    entries: BTreeMap<SpillTileId, StoredTile>,
    lru_order: VecDeque<SpillTileId>,
    arc_dedup: BTreeMap<usize, (Weak<Vec<u8>>, SpillTileId)>,
    resident_bytes: usize,
    disk_bytes: usize,
    disk_tiles: usize,
    uncompressed_bytes: usize,
}

impl Default for TileSpillStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_RAM_BYTES)
    }
}

impl TileSpillStore {
    /// Creates a new spill store with the given RAM budget and an isolated temp directory.
    ///
    /// On Linux, avoids RAM-backed `tmpfs` `/tmp` mounts by falling back to `/var/tmp` when
    /// available (matching PhotoCraft `#17144`), so spilled tiles truly free system RAM.
    pub fn new(max_ram_bytes: usize) -> Self {
        let seq = NEXT_STORE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = resolve_scratch_base_dir().join(format!("photon-painter-spill-{}-{seq}", std::process::id()));
        Self::with_dir(max_ram_bytes, dir)
    }

    /// Creates a new spill store backed by an explicit scratch directory.
    pub fn with_dir(max_ram_bytes: usize, spill_dir: PathBuf) -> Self {
        Self {
            max_ram_bytes,
            spill_dir,
            next_id: 1,
            entries: BTreeMap::new(),
            lru_order: VecDeque::new(),
            arc_dedup: BTreeMap::new(),
            resident_bytes: 0,
            disk_bytes: 0,
            disk_tiles: 0,
            uncompressed_bytes: 0,
        }
    }

    pub const fn max_ram_bytes(&self) -> usize {
        self.max_ram_bytes
    }

    pub fn spill_dir(&self) -> &Path {
        &self.spill_dir
    }

    /// Adjusts the RAM budget and immediately spills excess resident tiles to disk.
    pub fn set_max_ram_bytes(&mut self, max_ram_bytes: usize) -> io::Result<()> {
        self.max_ram_bytes = max_ram_bytes;
        self.evict_to_budget()
    }

    /// Stores a COW `Arc<Vec<u8>>` tile, deduplicating live unchanged `Arc` instances in O(1)
    /// before compressing & spilling newly modified tiles.
    pub fn store_arc(&mut self, tile: &Arc<Vec<u8>>) -> io::Result<SpillTileId> {
        let ptr = Arc::as_ptr(tile) as usize;
        if let Some((weak, id)) = self.arc_dedup.get(&ptr)
            && weak.upgrade().is_some_and(|strong| Arc::ptr_eq(&strong, tile))
            && self.entries.contains_key(id)
        {
            return Ok(*id);
        }
        let id = self.store(tile.as_slice())?;
        if self.arc_dedup.len() > self.entries.len().saturating_mul(2).saturating_add(64) {
            self.arc_dedup.retain(|_, (w, id)| w.strong_count() > 0 && self.entries.contains_key(id));
        }
        self.arc_dedup.insert(ptr, (Arc::downgrade(tile), id));
        Ok(id)
    }

    /// Compresses `raw_tile` losslessly and stores it, spilling oldest tiles to disk if over budget.
    pub fn store(&mut self, raw_tile: &[u8]) -> io::Result<SpillTileId> {
        let compressed = compress_zlib(raw_tile)?;
        let comp_len = compressed.len();
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);

        self.entries.insert(
            id,
            StoredTile { uncompressed_len: raw_tile.len(), backing: TileBacking::CompressedRam(compressed) },
        );
        self.lru_order.push_back(id);
        self.resident_bytes = self.resident_bytes.saturating_add(comp_len);
        self.uncompressed_bytes = self.uncompressed_bytes.saturating_add(raw_tile.len());

        self.evict_to_budget()?;
        Ok(id)
    }

    /// Restores a previously stored tile losslessly from RAM or disk spill.
    pub fn load(&self, id: SpillTileId) -> io::Result<Option<Vec<u8>>> {
        let Some(entry) = self.entries.get(&id) else {
            return Ok(None);
        };
        let raw = match &entry.backing {
            TileBacking::CompressedRam(buf) => decompress_zlib(buf, entry.uncompressed_len)?,
            TileBacking::DiskSpill { path, .. } => {
                let bytes = fs::read(path)?;
                decompress_zlib(&bytes, entry.uncompressed_len)?
            }
        };
        Ok(Some(raw))
    }

    /// Removes a single tile from RAM or disk spill.
    pub fn remove(&mut self, id: SpillTileId) -> bool {
        let Some(entry) = self.entries.remove(&id) else {
            return false;
        };
        self.uncompressed_bytes = self.uncompressed_bytes.saturating_sub(entry.uncompressed_len);
        match entry.backing {
            TileBacking::CompressedRam(buf) => {
                self.resident_bytes = self.resident_bytes.saturating_sub(buf.len());
            }
            TileBacking::DiskSpill { path, compressed_bytes } => {
                self.disk_bytes = self.disk_bytes.saturating_sub(compressed_bytes);
                self.disk_tiles = self.disk_tiles.saturating_sub(1);
                let _ = fs::remove_file(path);
            }
        }
        true
    }

    /// Drops every stored tile and deletes all spilled files on disk.
    pub fn purge(&mut self) -> usize {
        let count = self.entries.len();
        for entry in self.entries.values() {
            if let TileBacking::DiskSpill { path, .. } = &entry.backing {
                let _ = fs::remove_file(path);
            }
        }
        self.entries.clear();
        self.lru_order.clear();
        self.arc_dedup.clear();
        self.resident_bytes = 0;
        self.disk_bytes = 0;
        self.disk_tiles = 0;
        self.uncompressed_bytes = 0;
        let _ = fs::remove_dir(&self.spill_dir);
        count
    }

    /// Reports current resident & spilled tile counts and byte totals.
    pub fn stats(&self) -> SpillStats {
        let total = self.entries.len();
        SpillStats {
            total_tiles: total,
            resident_tiles: total.saturating_sub(self.disk_tiles),
            resident_bytes: self.resident_bytes,
            disk_tiles: self.disk_tiles,
            disk_bytes: self.disk_bytes,
            uncompressed_bytes: self.uncompressed_bytes,
            max_ram_bytes: self.max_ram_bytes,
        }
    }

    fn evict_to_budget(&mut self) -> io::Result<()> {
        while self.resident_bytes > self.max_ram_bytes {
            let Some(id) = self.lru_order.pop_front() else {
                break;
            };
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let TileBacking::CompressedRam(ref bytes) = entry.backing else {
                continue;
            };
            fs::create_dir_all(&self.spill_dir)?;
            let path = self.spill_dir.join(format!("tile_{id}.z"));
            fs::write(&path, bytes)?;
            let comp_len = bytes.len();
            entry.backing = TileBacking::DiskSpill { path, compressed_bytes: comp_len };
            self.resident_bytes = self.resident_bytes.saturating_sub(comp_len);
            self.disk_bytes = self.disk_bytes.saturating_add(comp_len);
            self.disk_tiles = self.disk_tiles.saturating_add(1);
        }
        Ok(())
    }
}

impl Drop for TileSpillStore {
    fn drop(&mut self) {
        let _ = self.purge();
    }
}

fn compress_zlib(raw: &[u8]) -> io::Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(raw)?;
    enc.finish()
}

fn decompress_zlib(compressed: &[u8], expected_len: usize) -> io::Result<Vec<u8>> {
    let mut dec = ZlibDecoder::new(compressed);
    let mut out = Vec::with_capacity(expected_len);
    dec.read_to_end(&mut out)?;
    Ok(out)
}

fn count_layers_tiles(layers: &[LayerNode]) -> (usize, usize) {
    let mut tiles = 0usize;
    let mut bytes = 0usize;
    for layer in layers {
        match &layer.kind {
            LayerKind::Raster(surface) => {
                let n = surface.tile_count();
                tiles = tiles.saturating_add(n);
                bytes = bytes.saturating_add(n.saturating_mul(TILE_BYTES));
            }
            LayerKind::Group { children, .. } => {
                let (ct, cb) = count_layers_tiles(children);
                tiles = tiles.saturating_add(ct);
                bytes = bytes.saturating_add(cb);
            }
            LayerKind::SolidFill { .. }
            | LayerKind::GradientFill(_)
            | LayerKind::Vector(_)
            | LayerKind::Blend(_)
            | LayerKind::Text(_)
            | LayerKind::Adjustment(_)
            | LayerKind::Clone { .. }
            | LayerKind::File(_) => {}
        }
        if let Some(mask) = &layer.mask {
            let mn = mask.tiles.len();
            tiles = tiles.saturating_add(mn);
            bytes = bytes.saturating_add(mn.saturating_mul(MASK_TILE_BYTES));
        }
    }
    (tiles, bytes)
}

/// History snapshot of [`PainterDocumentSlot`] whose raster and mask tiles are offloaded into [`TileSpillStore`].
pub struct SpilledDocumentSlot {
    slot: PainterDocumentSlot,
    raster_tiles: Vec<BTreeMap<(i32, i32), SpillTileId>>,
    mask_tiles: Vec<BTreeMap<(i32, i32), SpillTileId>>,
}

fn spill_layers_rec(
    layers: &mut [LayerNode],
    spill: &mut TileSpillStore,
    raster_tiles: &mut Vec<BTreeMap<(i32, i32), SpillTileId>>,
    mask_tiles: &mut Vec<BTreeMap<(i32, i32), SpillTileId>>,
) {
    for layer in layers {
        match &mut layer.kind {
            LayerKind::Raster(surf) => {
                let mut map = BTreeMap::new();
                for (&coord, tile) in surf.tiles() {
                    if let Ok(id) = spill.store_arc(tile) {
                        map.insert(coord, id);
                    }
                }
                if map.len() == surf.tile_count() {
                    *surf = crate::surface::TiledSurface::empty();
                }
                raster_tiles.push(map);
            }
            LayerKind::Group { children, .. } => {
                spill_layers_rec(children, spill, raster_tiles, mask_tiles);
            }
            LayerKind::Blend(blend) => {
                spill_layers_rec(&mut blend.keys, spill, raster_tiles, mask_tiles);
            }
            LayerKind::SolidFill { .. }
            | LayerKind::GradientFill(_)
            | LayerKind::Vector(_)
            | LayerKind::Text(_)
            | LayerKind::Adjustment(_)
            | LayerKind::Clone { .. }
            | LayerKind::File(_) => {}
        }
        if let Some(mask) = &mut layer.mask {
            let mut map = BTreeMap::new();
            for (&coord, tile) in &mask.tiles {
                if let Ok(id) = spill.store_arc(tile) {
                    map.insert(coord, id);
                }
            }
            if map.len() == mask.tiles.len() {
                mask.tiles.clear();
            }
            mask_tiles.push(map);
        }
    }
}

fn restore_layers_rec(
    layers: &mut [LayerNode],
    spill: &TileSpillStore,
    raster_iter: &mut std::slice::Iter<'_, BTreeMap<(i32, i32), SpillTileId>>,
    mask_iter: &mut std::slice::Iter<'_, BTreeMap<(i32, i32), SpillTileId>>,
) {
    for layer in layers {
        match &mut layer.kind {
            LayerKind::Raster(surf) => {
                if let Some(map) = raster_iter.next()
                    && surf.is_empty()
                    && !map.is_empty()
                {
                    for (&(tx, ty), &id) in map {
                        if let Ok(Some(raw)) = spill.load(id) {
                            surf.set_tile(tx, ty, Some(Arc::new(raw)));
                        }
                    }
                }
            }
            LayerKind::Group { children, .. } => {
                restore_layers_rec(children, spill, raster_iter, mask_iter);
            }
            LayerKind::Blend(blend) => {
                restore_layers_rec(&mut blend.keys, spill, raster_iter, mask_iter);
            }
            LayerKind::SolidFill { .. }
            | LayerKind::GradientFill(_)
            | LayerKind::Vector(_)
            | LayerKind::Text(_)
            | LayerKind::Adjustment(_)
            | LayerKind::Clone { .. }
            | LayerKind::File(_) => {}
        }
        if let Some(mask) = &mut layer.mask
            && let Some(map) = mask_iter.next()
            && mask.tiles.is_empty()
            && !map.is_empty()
        {
            for (&coord, &id) in map {
                if let Ok(Some(raw)) = spill.load(id) {
                    mask.tiles.insert(coord, Arc::new(raw));
                }
            }
        }
    }
}

pub(crate) fn capture_history_spilled(live: &PainterDocumentSlot, spill: &mut TileSpillStore) -> SpilledDocumentSlot {
    let mut slot = live.clone();
    let mut raster_tiles = Vec::new();
    let mut mask_tiles = Vec::new();
    for doc in &mut slot.documents {
        spill_layers_rec(&mut doc.layers, spill, &mut raster_tiles, &mut mask_tiles);
    }
    SpilledDocumentSlot { slot, raster_tiles, mask_tiles }
}

pub(crate) fn restore_history_spilled(
    live: &mut PainterDocumentSlot,
    snap: &SpilledDocumentSlot,
    spill: &TileSpillStore,
) {
    let mut rehydrated = snap.slot.clone();
    let mut raster_iter = snap.raster_tiles.iter();
    let mut mask_iter = snap.mask_tiles.iter();
    for doc in &mut rehydrated.documents {
        restore_layers_rec(&mut doc.layers, spill, &mut raster_iter, &mut mask_iter);
    }
    PainterDocumentSlot::restore_history(live, &rehydrated);
}

/// Counts live raster & mask tiles and their uncompressed RAM footprint for `doc`.
pub fn count_document_tiles(doc: &PainterDocument) -> (usize, usize) {
    count_layers_tiles(&doc.layers)
}

/// Collects combined active document, spill store, and undo history memory metrics.
pub fn collect_memory_stats(session: &Session) -> Result<MemoryStats> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let mut active_tile_count = 0usize;
    let mut active_ram_bytes = 0usize;
    for doc in &docs.documents {
        let (t, b) = count_document_tiles(doc);
        active_tile_count = active_tile_count.saturating_add(t);
        active_ram_bytes = active_ram_bytes.saturating_add(b);
    }

    let spill = session.slot::<TileSpillStore>()?.stats();
    let (undo_depth, redo_depth) = session.history_depth();
    let history_depth = undo_depth.saturating_add(redo_depth).saturating_add(1);

    Ok(MemoryStats {
        active_tile_count,
        active_ram_bytes,
        resident_compressed_tiles: spill.resident_tiles,
        resident_compressed_bytes: spill.resident_bytes,
        spilled_disk_tiles: spill.disk_tiles,
        spilled_disk_bytes: spill.disk_bytes,
        max_ram_bytes: spill.max_ram_bytes,
        history_depth,
        undo_depth,
        redo_depth,
    })
}

/// Handler for `painter.memory.stats`.
pub fn handle_memory_stats(session: &mut Session, _args: &Value) -> Result<Value> {
    let stats = collect_memory_stats(session)?;
    Ok(serde_json::to_value(stats).unwrap_or(Value::Null))
}

/// Handler for `painter.memory.purgeHistory`.
pub fn handle_memory_purge_history(session: &mut Session, _args: &Value) -> Result<Value> {
    let cleared_history = session.clear_history();
    let purged_spill_tiles = session.slot_mut::<TileSpillStore>()?.purge();
    let (undo_depth, redo_depth) = session.history_depth();
    Ok(json!({
        "cleared_history": cleared_history,
        "purged_spill_tiles": purged_spill_tiles,
        "history_depth": undo_depth.saturating_add(redo_depth).saturating_add(1),
        "undo_depth": undo_depth,
        "redo_depth": redo_depth,
        "can_undo": session.can_undo(),
        "can_redo": session.can_redo(),
    }))
}

/// Resolves a disk-backed scratch base directory, avoiding RAM-backed `tmpfs` `/tmp` on Linux
/// when `/var/tmp` is available on disk (PhotoCraft `#17144`).
pub(crate) fn resolve_scratch_base_dir() -> PathBuf {
    let default_tmp = std::env::temp_dir();
    #[cfg(target_os = "linux")]
    {
        if let Ok(mounts) = fs::read_to_string("/proc/mounts")
            && is_path_on_tmpfs_from_mounts(&default_tmp, &mounts)
        {
            let var_tmp = PathBuf::from("/var/tmp");
            if var_tmp.is_dir() && !is_path_on_tmpfs_from_mounts(&var_tmp, &mounts) {
                return var_tmp;
            }
        }
    }
    default_tmp
}

#[cfg(any(target_os = "linux", test))]
fn is_path_on_tmpfs_from_mounts(path: &Path, proc_mounts: &str) -> bool {
    let path_str = path.to_string_lossy();
    let mut best_len = 0usize;
    let mut best_fs = "";
    for line in proc_mounts.lines() {
        let mut cols = line.split_whitespace();
        let Some(_dev) = cols.next() else { continue };
        let Some(mount_point) = cols.next() else { continue };
        let Some(fs_type) = cols.next() else { continue };
        let matches = if mount_point == "/" {
            path_str.starts_with('/')
        } else {
            path_str == mount_point
                || (path_str.starts_with(mount_point) && path_str.as_bytes().get(mount_point.len()) == Some(&b'/'))
        };
        if matches && mount_point.len() >= best_len {
            best_len = mount_point.len();
            best_fs = fs_type;
        }
    }
    matches!(best_fs, "tmpfs" | "ramfs")
}

#[cfg(test)]
mod scratch_tests {
    use std::path::Path;

    use super::is_path_on_tmpfs_from_mounts;

    #[test]
    fn detects_tmpfs_mount_and_keeps_disk_var_tmp() {
        let mounts = "\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
tmpfs /tmp tmpfs rw,nosuid,nodev 0 0
";
        assert!(is_path_on_tmpfs_from_mounts(Path::new("/tmp"), mounts));
        assert!(is_path_on_tmpfs_from_mounts(Path::new("/tmp/photon-cz"), mounts));
        assert!(!is_path_on_tmpfs_from_mounts(Path::new("/var/tmp"), mounts));
        assert!(!is_path_on_tmpfs_from_mounts(Path::new("/tmp2"), mounts));
    }
}
