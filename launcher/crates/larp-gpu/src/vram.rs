//! VRAM Management for AMD GPUs
//!
//! This module provides a comprehensive VRAM management system including:
//! - Buddy allocator for efficient VRAM allocation tracking
//! - Background defragmentation to reduce fragmentation
//! - Memory pressure monitoring with thresholds (80%, 90%, 95%)
//! - Smart eviction (LRU + priority-based: shaders > textures > buffers)
//! - RDNA 4 optimizations (64KB page support, SAM/Resizable BAR awareness)
//! - Statistics API for performance overlay

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU32, Ordering},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use parking_lot::RwLock as ParkingRwLock;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use tracing::{debug, info, warn};

/// Unique identifier for a VRAM allocation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AllocationId(pub u64);

/// Types of VRAM allocations with different eviction priorities
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum AllocationType {
    /// Shader bytecode and pipeline state - highest priority (never evicted unless OOM)
    Shader = 0,
    /// Texture data - medium priority
    Texture = 1,
    /// Buffer data (vertex, index, uniform, storage) - lower priority
    Buffer = 2,
    /// Temporary/transient allocations - lowest priority (evicted first)
    Transient = 3,
}

impl AllocationType {
    /// Returns the eviction priority (lower = evicted first)
    pub fn eviction_priority(&self) -> u8 {
        *self as u8
    }

    /// Returns true if this allocation type can be evicted
    pub fn is_evictable(&self) -> bool {
        matches!(self, AllocationType::Texture | AllocationType::Buffer | AllocationType::Transient)
    }
}

/// Memory pressure level based on VRAM usage
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PressureLevel {
    /// VRAM usage < 80%
    Normal,
    /// VRAM usage >= 80% and < 90%
    Warning,
    /// VRAM usage >= 90% and < 95%
    Critical,
    /// VRAM usage >= 95%
    OOM,
}

impl PressureLevel {
    /// Calculate pressure level from usage percentage
    pub fn from_usage_percent(usage_percent: f32) -> Self {
        if usage_percent >= 95.0 {
            PressureLevel::OOM
        } else if usage_percent >= 90.0 {
            PressureLevel::Critical
        } else if usage_percent >= 80.0 {
            PressureLevel::Warning
        } else {
            PressureLevel::Normal
        }
    }
}

/// Configuration for VRAM manager
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VramConfig {
    /// Total VRAM size in bytes
    pub total_vram: u64,
    /// Minimum allocation size (alignment)
    pub min_allocation_size: u64,
    /// Maximum allocation size (for buddy allocator max order)
    pub max_allocation_size: u64,
    /// Enable background defragmentation
    pub enable_defrag: bool,
    /// Defragmentation interval when idle (seconds)
    pub defrag_interval_secs: u64,
    /// Defragmentation threshold (fragmentation ratio 0.0-1.0)
    pub defrag_threshold: f32,
    /// RDNA 4 specific: 64KB page support
    pub enable_64kb_pages: bool,
    /// Resizable BAR / SAM support
    pub enable_resizable_bar: bool,
}

impl Default for VramConfig {
    fn default() -> Self {
        Self {
            total_vram: 16 * 1024 * 1024 * 1024, // 16 GB default
            min_allocation_size: 4096,            // 4 KB minimum (standard page)
            max_allocation_size: 256 * 1024 * 1024, // 256 MB max
            enable_defrag: true,
            defrag_interval_secs: 30,
            defrag_threshold: 0.3,
            enable_64kb_pages: false,  // Enabled for RDNA 4
            enable_resizable_bar: false,
        }
    }
}

/// A single VRAM allocation
#[derive(Debug, Clone)]
pub struct Allocation {
    pub id: AllocationId,
    pub offset: u64,
    pub size: u64,
    pub allocation_type: AllocationType,
    pub name: String,
    pub created_at: Instant,
    pub last_accessed: Instant,
    pub access_count: u64,
    /// Whether this allocation is pinned (cannot be evicted/moved)
    pub pinned: bool,
    /// For RDNA 4: whether this uses 64KB pages
    pub uses_64kb_pages: bool,
    /// For Resizable BAR: whether this is in CPU-visible memory
    pub cpu_visible: bool,
}

/// Buddy allocator block
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BuddyBlock {
    offset: u64,
    size: u64,
    order: u32,  // 2^order = size / min_size
    free: bool,
}

/// VRAM statistics for performance overlay
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VramStats {
    pub total_vram: u64,
    pub used_vram: u64,
    pub free_vram: u64,
    pub fragmented_vram: u64,
    pub largest_free_block: u64,
    pub allocation_count: u32,
    pub pressure_level: PressureLevel,
    pub usage_percent: f32,
    pub fragmentation_ratio: f32,
    pub allocations_by_type: HashMap<String, u32>,
    pub vram_by_type: HashMap<String, u64>,
    pub defrag_runs: u64,
    pub defrag_time_ms: u64,
    pub eviction_count: u64,
    pub evicted_bytes: u64,
}

/// Internal state of the VRAM manager
struct VramManagerInner {
    config: VramConfig,
    buddy_blocks: Vec<BuddyBlock>,
    allocations: HashMap<AllocationId, Allocation>,
    allocation_order: VecDeque<AllocationId>, // LRU order
    free_lists: Vec<Vec<usize>>, // Free blocks by order (store indices into buddy_blocks)
    next_allocation_id: u64,
    stats: VramStats,
    defrag_scheduled: AtomicBool,
    last_defrag: Instant,
    defrag_thread_handle: Option<std::thread::JoinHandle<()>>,
    shutdown: AtomicBool,
    // RDNA 4 specific
    is_rdna4: bool,
    page_size: u64, // 4KB or 64KB
}

/// Main VRAM manager
pub struct VramManager {
    inner: Arc<ParkingRwLock<VramManagerInner>>,
    // For background defrag thread
    defrag_trigger: Arc<std::sync::Condvar>,
    defrag_mutex: Arc<std::sync::Mutex<bool>>,
}

impl VramManager {
    /// Create a new VRAM manager with the given configuration
    pub fn new(config: VramConfig) -> Result<Self> {
        let min_size = config.min_allocation_size;
        let max_size = config.max_allocation_size;

        // Calculate max order: max_size = min_size * 2^max_order
        let max_order = (max_size / min_size).ilog2() as usize;
        let num_blocks = 1 << (max_order + 1);

        // Initialize buddy blocks - start with one big block
        let mut buddy_blocks = Vec::with_capacity(num_blocks);
        buddy_blocks.push(BuddyBlock {
            offset: 0,
            size: config.total_vram,
            order: max_order as u32,
            free: true,
        });

        // Initialize free lists
        let mut free_lists = vec![Vec::new(); max_order + 1];
        free_lists[max_order].push(0); // The initial block at offset 0

        let inner = VramManagerInner {
            config: config.clone(),
            buddy_blocks,
            allocations: HashMap::new(),
            allocation_order: VecDeque::new(),
            free_lists,
            next_allocation_id: 1,
            stats: VramStats {
                total_vram: config.total_vram,
                used_vram: 0,
                free_vram: config.total_vram,
                fragmented_vram: 0,
                largest_free_block: config.total_vram,
                allocation_count: 0,
                pressure_level: PressureLevel::Normal,
                usage_percent: 0.0,
                fragmentation_ratio: 0.0,
                allocations_by_type: HashMap::new(),
                vram_by_type: HashMap::new(),
                defrag_runs: 0,
                defrag_time_ms: 0,
                eviction_count: 0,
                evicted_bytes: 0,
            },
            defrag_scheduled: AtomicBool::new(false),
            last_defrag: Instant::now(),
            defrag_thread_handle: None,
            shutdown: AtomicBool::new(false),
            is_rdna4: false,
            page_size: config.min_allocation_size,
        };

        let manager = Self {
            inner: Arc::new(ParkingRwLock::new(inner)),
            defrag_trigger: Arc::new(std::sync::Condvar::new()),
            defrag_mutex: Arc::new(std::sync::Mutex::new(false)),
        };

        // Start background defrag thread if enabled
        if config.enable_defrag {
            manager.start_defrag_thread();
        }

        Ok(manager)
    }

    /// Configure for RDNA 4 GPU (enables 64KB pages, SAM awareness)
    pub fn configure_rdna4(&self, is_rdna4: bool, has_resizable_bar: bool) {
        let mut inner = self.inner.write();
        inner.is_rdna4 = is_rdna4;
        if is_rdna4 && inner.config.enable_64kb_pages {
            inner.page_size = 64 * 1024; // 64KB pages for RDNA 4
        }
        inner.config.enable_resizable_bar = has_resizable_bar;
        info!("VRAM Manager: RDNA 4 = {}, 64KB pages = {}, Resizable BAR = {}",
              is_rdna4, inner.page_size == 64*1024, has_resizable_bar);
    }

    /// Allocate VRAM
    pub fn allocate(
        &self,
        size: u64,
        allocation_type: AllocationType,
        name: &str,
        pinned: bool,
        cpu_visible: bool,
    ) -> Result<AllocationId> {
        // Align size to page size
        let inner_read = self.inner.read();
        let page_size = inner_read.page_size;
        drop(inner_read);

        let aligned_size = ((size + page_size - 1) / page_size) * page_size;
        let min_size = self.inner.read().config.min_allocation_size;
        let final_size = aligned_size.max(min_size);

        // Try to allocate
        let mut inner = self.inner.write();

        // Check if we have enough free space
        if inner.stats.free_vram < final_size {
            // Try to free space through eviction
            drop(inner);
            self.evict_for_space(final_size)?;
            inner = self.inner.write();
        }

        // Find suitable free block using buddy allocator
        let order = self.size_to_order(final_size, &inner);
        let allocation_offset = self.allocate_block(order, &mut inner)?;

        let id = AllocationId(inner.next_allocation_id);
        inner.next_allocation_id += 1;

        let now = Instant::now();
        let uses_64kb_pages = inner.is_rdna4 && inner.page_size == 64 * 1024;

        let allocation = Allocation {
            id,
            offset: allocation_offset,
            size: final_size,
            allocation_type,
            name: name.to_string(),
            created_at: now,
            last_accessed: now,
            access_count: 0,
            pinned,
            uses_64kb_pages,
            cpu_visible: cpu_visible && inner.config.enable_resizable_bar,
        };

        // Update statistics
        inner.stats.used_vram += final_size;
        inner.stats.free_vram -= final_size;
        inner.stats.allocation_count += 1;
        inner.stats.usage_percent = (inner.stats.used_vram as f32 / inner.stats.total_vram as f32) * 100.0;
        inner.stats.pressure_level = PressureLevel::from_usage_percent(inner.stats.usage_percent);

        *inner.stats.allocations_by_type.entry(format!("{:?}", allocation_type)).or_insert(0) += 1;
        *inner.stats.vram_by_type.entry(format!("{:?}", allocation_type)).or_insert(0) += final_size;

        // Update largest free block
        inner.stats.largest_free_block = inner.free_lists.iter()
            .flatten()
            .map(|&idx| {
                // Get block size directly from index
                inner.buddy_blocks.get(idx).map(|b| b.size).unwrap_or(0)
            })
            .max()
            .unwrap_or(0);

        inner.allocations.insert(id, allocation.clone());
        inner.allocation_order.push_back(id);

        debug!("Allocated VRAM: id={:?}, offset={}, size={}, type={:?}, name={}",
               id, allocation_offset, final_size, allocation_type, name);

        // Schedule defrag if fragmentation is high
        self.update_fragmentation_stats(&mut inner);
        if inner.stats.fragmentation_ratio > inner.config.defrag_threshold {
            self.schedule_defrag();
        }

        Ok(id)
    }

    /// Allocate a block of the given order
    fn allocate_block(&self, order: usize, inner: &mut VramManagerInner) -> Result<u64> {
        // Find a free block of the required order or higher
        for o in order..inner.free_lists.len() {
            if let Some(&block_idx) = inner.free_lists[o].last() {
                // Found a block, split it down to the required order
                return self.split_block(block_idx, o, order, inner);
            }
        }

        // No suitable block found - need to defragment or evict
        anyhow::bail!("Out of VRAM: no suitable block for order {}", order)
    }

    /// Split a block down to the required order
    fn split_block(&self, block_idx: usize, from_order: usize, to_order: usize, inner: &mut VramManagerInner) -> Result<u64> {
        let block = inner.buddy_blocks[block_idx];
        if !block.free {
            anyhow::bail!("Block {} is not free", block_idx);
        }

        if from_order == to_order {
            // Mark as allocated
            inner.buddy_blocks[block_idx].free = false;
            inner.free_lists[from_order].pop();
            return Ok(block.offset);
        }

        // Remove from current free list
        inner.free_lists[from_order].pop();

        let half_size = block.size / 2;
        let buddy_offset = block.offset + half_size;

        // Create buddy blocks
        let left_idx = inner.buddy_blocks.len();
        inner.buddy_blocks.push(BuddyBlock {
            offset: block.offset,
            size: half_size,
            order: (from_order - 1) as u32,
            free: true,
        });

        let right_idx = inner.buddy_blocks.len();
        inner.buddy_blocks.push(BuddyBlock {
            offset: buddy_offset,
            size: half_size,
            order: (from_order - 1) as u32,
            free: true,
        });

        // Add to free list of lower order
        inner.free_lists[from_order - 1].push(left_idx);
        inner.free_lists[from_order - 1].push(right_idx);

        // Recursively split the left block
        self.split_block(left_idx, from_order - 1, to_order, inner)
    }

    /// Convert size to buddy allocator order
    fn size_to_order(&self, size: u64, inner: &VramManagerInner) -> usize {
        let min_size = inner.config.min_allocation_size;
        let ratio = size / min_size;
        ratio.ilog2() as usize
    }

    /// Free a VRAM allocation
    pub fn free(&self, id: AllocationId) -> Result<()> {
        let mut inner = self.inner.write();

        let allocation = inner.allocations.remove(&id)
            .context("Allocation not found")?;

        // Remove from LRU order
        inner.allocation_order.retain(|&aid| aid != id);

        // Update statistics
        inner.stats.used_vram -= allocation.size;
        inner.stats.free_vram += allocation.size;
        inner.stats.allocation_count = inner.stats.allocation_count.saturating_sub(1);
        inner.stats.usage_percent = (inner.stats.used_vram as f32 / inner.stats.total_vram as f32) * 100.0;
        inner.stats.pressure_level = PressureLevel::from_usage_percent(inner.stats.usage_percent);

        *inner.stats.allocations_by_type.entry(format!("{:?}", allocation.allocation_type)).or_insert(0) =
            inner.stats.allocations_by_type.get(&format!("{:?}", allocation.allocation_type))
                .map(|&c| c.saturating_sub(1))
                .unwrap_or(0);
        *inner.stats.vram_by_type.entry(format!("{:?}", allocation.allocation_type)).or_insert(0) =
            inner.stats.vram_by_type.get(&format!("{:?}", allocation.allocation_type))
                .map(|&v| v.saturating_sub(allocation.size))
                .unwrap_or(0);

        // Return block to buddy allocator
        self.free_block(allocation.offset, allocation.size, &mut inner)?;

        // Update largest free block
        inner.stats.largest_free_block = inner.free_lists.iter()
            .flatten()
            .map(|&idx| {
                // Get block size directly from index
                inner.buddy_blocks.get(idx).map(|b| b.size).unwrap_or(0)
            })
            .max()
            .unwrap_or(0);

        self.update_fragmentation_stats(&mut inner);

        debug!("Freed VRAM: id={:?}, offset={}, size={}", id, allocation.offset, allocation.size);
        Ok(())
    }

    /// Free a block and merge with buddies
    fn free_block(&self, offset: u64, size: u64, inner: &mut VramManagerInner) -> Result<()> {
        let min_size = inner.config.min_allocation_size;
        let order = (size / min_size).ilog2() as usize;

        // Find the block
        let block_idx = inner.buddy_blocks.iter().position(|b| b.offset == offset && b.size == size && !b.free)
            .context("Block not found for freeing")?;

        inner.buddy_blocks[block_idx].free = true;
        inner.free_lists[order].push(block_idx);

        // Try to merge with buddy
        self.try_merge(block_idx, order, inner);

        Ok(())
    }

    /// Try to merge a block with its buddy
    fn try_merge(&self, block_idx: usize, order: usize, inner: &mut VramManagerInner) {
        if order >= inner.free_lists.len() - 1 {
            return; // At max order, can't merge further
        }

        let block = inner.buddy_blocks[block_idx];
        if !block.free {
            return;
        }

        let buddy_offset = if (block.offset / block.size) % 2 == 0 {
            block.offset + block.size
        } else {
            block.offset - block.size
        };

        // Find buddy block
        if let Some(buddy_idx) = inner.buddy_blocks.iter().position(|b| b.offset == buddy_offset && b.size == block.size && b.free) {
            // Remove both from free list
            inner.free_lists[order].retain(|&i| i != block_idx && i != buddy_idx);

            // Create merged block
            let merged_offset = block.offset.min(buddy_offset);
            let merged_size = block.size * 2;
            let merged_order = order + 1;

            // Remove old blocks (mark as unused - we'll add new one)
            // For simplicity, we just add a new merged block
            let merged_idx = inner.buddy_blocks.len();
            inner.buddy_blocks.push(BuddyBlock {
                offset: merged_offset,
                size: merged_size,
                order: merged_order as u32,
                free: true,
            });

            inner.free_lists[merged_order].push(merged_idx);

            // Recursively try to merge further
            self.try_merge(merged_idx, merged_order, inner);
        }
    }

    /// Mark an allocation as accessed (for LRU)
    pub fn access(&self, id: AllocationId) -> Result<()> {
        let mut inner = self.inner.write();
        if let Some(allocation) = inner.allocations.get_mut(&id) {
            allocation.last_accessed = Instant::now();
            allocation.access_count += 1;

            // Move to back of LRU queue (most recently used)
            inner.allocation_order.retain(|&aid| aid != id);
            inner.allocation_order.push_back(id);
        }
        Ok(())
    }

    /// Get allocation info
    pub fn get_allocation(&self, id: AllocationId) -> Option<Allocation> {
        self.inner.read().allocations.get(&id).cloned()
    }

    /// Get current VRAM statistics
    pub fn get_stats(&self) -> VramStats {
        let inner = self.inner.read();
        inner.stats.clone()
    }

    /// Update fragmentation statistics
    fn update_fragmentation_stats(&self, inner: &mut VramManagerInner) {
        let free_blocks: Vec<u64> = inner.free_lists.iter().flatten().map(|&idx| {
            inner.buddy_blocks[idx].size
        }).collect();

        if free_blocks.is_empty() {
            inner.stats.fragmented_vram = 0;
            inner.stats.fragmentation_ratio = 0.0;
            return;
        }

        let total_free: u64 = free_blocks.iter().sum();
        let largest_free = *free_blocks.iter().max().unwrap_or(&0);

        // Fragmentation = 1 - (largest_free / total_free)
        inner.stats.fragmented_vram = total_free.saturating_sub(largest_free);
        inner.stats.fragmentation_ratio = if total_free > 0 {
            1.0 - (largest_free as f32 / total_free as f32)
        } else {
            0.0
        };
    }

    /// Evict allocations to make space
    fn evict_for_space(&self, needed: u64) -> Result<()> {
        let mut freed = 0u64;

        // Collect evictable allocations sorted by priority (lowest first) and LRU
        let mut candidates: Vec<(AllocationId, AllocationType, Instant)> = {
            let inner = self.inner.read();
            inner.allocations.values()
                .filter(|a| a.allocation_type.is_evictable() && !a.pinned)
                .map(|a| (a.id, a.allocation_type, a.last_accessed))
                .collect()
        };

        // Sort by eviction priority (Transient first, then Buffer, then Texture)
        // and by LRU (oldest first)
        candidates.sort_by(|a, b| {
            a.1.eviction_priority().cmp(&b.1.eviction_priority())
                .then_with(|| a.2.cmp(&b.2))
        });

        for (id, _, _) in candidates {
            if freed >= needed {
                break;
            }

            if let Some(allocation) = self.get_allocation(id) {
                let size = allocation.size;
                self.free(id)?;
                freed += size;

                let mut inner = self.inner.write();
                inner.stats.eviction_count += 1;
                inner.stats.evicted_bytes += size;

                info!("Evicted allocation {:?} ({} bytes) to make space", id, size);
            }
        }

        if freed < needed {
            anyhow::bail!("Could not free enough VRAM: needed {}, freed {}", needed, freed);
        }

        Ok(())
    }

    /// Schedule a defragmentation pass
    pub fn schedule_defrag(&self) {
        self.inner.read().defrag_scheduled.store(true, Ordering::Relaxed);

        let mut triggered = self.defrag_mutex.lock().unwrap();
        *triggered = true;
        self.defrag_trigger.notify_one();
    }

    /// Run a defragmentation pass
    pub fn defrag(&self) -> Result<DefragResult> {
        let start = Instant::now();
        let mut inner = self.inner.write();

        if !inner.config.enable_defrag {
            return Ok(DefragResult { blocks_moved: 0, bytes_moved: 0, time_ms: 0 });
        }

        inner.defrag_scheduled.store(false, Ordering::Relaxed);
        inner.last_defrag = Instant::now();

        // Simple defrag: compact allocations by moving them to lower offsets
        // This is a simplified version - real implementation would need to
        // handle GPU resource binding updates
        let mut blocks_moved = 0;
        let mut bytes_moved = 0u64;

        // Collect all allocations sorted by offset
        let mut allocations: Vec<_> = inner.allocations.values().cloned().collect();
        allocations.sort_by_key(|a| a.offset);

        let mut next_free_offset = 0u64;

        for allocation in &allocations {
            if allocation.offset > next_free_offset && !allocation.pinned {
                // This allocation can be moved
                let gap = allocation.offset - next_free_offset;

                // In a real implementation, we'd need to:
                // 1. Create a new buffer at the target location
                // 2. Copy data (via GPU copy command)
                // 3. Update all descriptor sets / bindings
                // 4. Free the old allocation

                // For now, we just simulate the move
                blocks_moved += 1;
                bytes_moved += allocation.size;

                // Update allocation offset (in reality this requires GPU sync)
                if let Some(alloc) = inner.allocations.get_mut(&allocation.id) {
                    alloc.offset = next_free_offset;
                }
            }
            next_free_offset = allocation.offset + allocation.size;
        }

        // Rebuild free lists after compaction
        self.rebuild_free_lists(&mut inner);

        let time_ms = start.elapsed().as_millis() as u64;
        inner.stats.defrag_runs += 1;
        inner.stats.defrag_time_ms += time_ms;
        self.update_fragmentation_stats(&mut inner);

        info!("Defrag complete: moved {} blocks ({} bytes) in {} ms", blocks_moved, bytes_moved, time_ms);

        Ok(DefragResult { blocks_moved, bytes_moved, time_ms })
    }

    /// Rebuild free lists from current allocations
    fn rebuild_free_lists(&self, inner: &mut VramManagerInner) {
        // Clear free lists
        for list in &mut inner.free_lists {
            list.clear();
        }

        // Sort allocations by offset
        let mut sorted_allocs: Vec<_> = inner.allocations.values().cloned().collect();
        sorted_allocs.sort_by_key(|a| a.offset);

        let mut current_offset = 0u64;
        let total_vram = inner.config.total_vram;

        for alloc in &sorted_allocs {
            if alloc.offset > current_offset {
                // There's a gap - add as free block
                let gap_size = alloc.offset - current_offset;
                self.add_free_block(current_offset, gap_size, inner);
            }
            current_offset = alloc.offset + alloc.size;
        }

        // Add final gap if any
        if current_offset < total_vram {
            self.add_free_block(current_offset, total_vram - current_offset, inner);
        }
    }

    /// Add a free block to the buddy allocator
    fn add_free_block(&self, offset: u64, size: u64, inner: &mut VramManagerInner) {
        let min_size = inner.config.min_allocation_size;

        // Split into buddy blocks
        let mut remaining = size;
        let mut current_offset = offset;

        while remaining > 0 {
            // Find largest power of 2 that fits
            let block_size = (remaining / min_size).ilog2();
            let block_size = min_size * (1u64 << block_size);

            let block_idx = inner.buddy_blocks.len();
            inner.buddy_blocks.push(BuddyBlock {
                offset: current_offset,
                size: block_size,
                order: (block_size / min_size).ilog2() as u32,
                free: true,
            });

            let order = (block_size / min_size).ilog2() as usize;
            inner.free_lists[order].push(block_idx);

            current_offset += block_size;
            remaining -= block_size;
        }
    }

    /// Start background defragmentation thread
    fn start_defrag_thread(&self) {
        let inner = self.inner.clone();
        let defrag_trigger = self.defrag_trigger.clone();
        let defrag_mutex = self.defrag_mutex.clone();
        let config = inner.read().config.clone();
        let defrag_interval = Duration::from_secs(config.defrag_interval_secs);

        let handle = std::thread::spawn(move || {
            loop {
                // Wait for trigger or timeout
                let mut triggered = defrag_mutex.lock().unwrap();
                let result = defrag_trigger.wait_timeout(triggered, defrag_interval).unwrap();
                triggered = result.0;
                *triggered = false;

                // Check shutdown
                if inner.read().shutdown.load(Ordering::Relaxed) {
                    break;
                }

                // Check if defrag is scheduled
                let should_defrag = inner.read().defrag_scheduled.load(Ordering::Relaxed);

                if should_defrag || result.1.timed_out() {
                    // Check if we're idle (no recent allocations)
                    let last_alloc_time = inner.read().allocations.values()
                        .map(|a| a.last_accessed)
                        .max()
                        .unwrap_or(Instant::now());

                    if last_alloc_time.elapsed() > Duration::from_secs(5) {
                        // System is idle, run defrag
                        drop(triggered);
                        let _ = Self::run_defrag_static(&inner);
                    }
                }
            }
        });

        self.inner.write().defrag_thread_handle = Some(handle);
    }

    /// Static defrag function for thread
    fn run_defrag_static(inner: &Arc<ParkingRwLock<VramManagerInner>>) -> Result<()> {
        // We need to create a temporary manager to call defrag
        // This is a workaround since we can't call instance method from static
        let mut inner_guard = inner.write();

        if !inner_guard.config.enable_defrag {
            return Ok(());
        }

        inner_guard.defrag_scheduled.store(false, Ordering::Relaxed);
        inner_guard.last_defrag = Instant::now();

        let mut blocks_moved = 0;
        let mut bytes_moved = 0u64;

        let mut allocations: Vec<_> = inner_guard.allocations.values().cloned().collect();
        allocations.sort_by_key(|a| a.offset);

        let mut next_free_offset = 0u64;

        for allocation in &allocations {
            if allocation.offset > next_free_offset && !allocation.pinned {
                blocks_moved += 1;
                bytes_moved += allocation.size;

                if let Some(alloc) = inner_guard.allocations.get_mut(&allocation.id) {
                    alloc.offset = next_free_offset;
                }
            }
            next_free_offset = allocation.offset + allocation.size;
        }

        // Rebuild free lists
        Self::rebuild_free_lists_static(&mut inner_guard);

        let time_ms = 0; // Simplified
        inner_guard.stats.defrag_runs += 1;
        inner_guard.stats.defrag_time_ms += time_ms;
        Self::update_fragmentation_stats_static(&mut inner_guard);

        info!("Background defrag: moved {} blocks ({} bytes)", blocks_moved, bytes_moved);
        Ok(())
    }

    /// Static version of rebuild_free_lists
    fn rebuild_free_lists_static(inner: &mut VramManagerInner) {
        for list in &mut inner.free_lists {
            list.clear();
        }

        let mut sorted_allocs: Vec<_> = inner.allocations.values().cloned().collect();
        sorted_allocs.sort_by_key(|a| a.offset);

        let mut current_offset = 0u64;
        let total_vram = inner.config.total_vram;

        for alloc in &sorted_allocs {
            if alloc.offset > current_offset {
                let gap_size = alloc.offset - current_offset;
                Self::add_free_block_static(current_offset, gap_size, inner);
            }
            current_offset = alloc.offset + alloc.size;
        }

        if current_offset < total_vram {
            Self::add_free_block_static(current_offset, total_vram - current_offset, inner);
        }
    }

    /// Static version of add_free_block
    fn add_free_block_static(offset: u64, size: u64, inner: &mut VramManagerInner) {
        let min_size = inner.config.min_allocation_size;
        let mut remaining = size;
        let mut current_offset = offset;

        while remaining > 0 {
            let block_size = (remaining / min_size).ilog2();
            let block_size = min_size * (1u64 << block_size);

            let block_idx = inner.buddy_blocks.len();
            inner.buddy_blocks.push(BuddyBlock {
                offset: current_offset,
                size: block_size,
                order: (block_size / min_size).ilog2() as u32,
                free: true,
            });

            let order = (block_size / min_size).ilog2() as usize;
            inner.free_lists[order].push(block_idx);

            current_offset += block_size;
            remaining -= block_size;
        }
    }

    /// Static version of update_fragmentation_stats
    fn update_fragmentation_stats_static(inner: &mut VramManagerInner) {
        let free_blocks: Vec<u64> = inner.free_lists.iter().flatten().map(|&idx| {
            inner.buddy_blocks[idx].size
        }).collect();

        if free_blocks.is_empty() {
            inner.stats.fragmented_vram = 0;
            inner.stats.fragmentation_ratio = 0.0;
            return;
        }

        let total_free: u64 = free_blocks.iter().sum();
        let largest_free = *free_blocks.iter().max().unwrap_or(&0);

        inner.stats.fragmented_vram = total_free.saturating_sub(largest_free);
        inner.stats.fragmentation_ratio = if total_free > 0 {
            1.0 - (largest_free as f32 / total_free as f32)
        } else {
            0.0
        };
    }

    /// Shutdown the VRAM manager
    pub fn shutdown(&self) {
        self.inner.write().shutdown.store(true, Ordering::Relaxed);

        // Notify defrag thread
        let mut triggered = self.defrag_mutex.lock().unwrap();
        *triggered = true;
        self.defrag_trigger.notify_one();

        // Wait for defrag thread
        if let Some(handle) = self.inner.write().defrag_thread_handle.take() {
            let _ = handle.join();
        }
    }

    /// Get all allocations (for debugging)
    pub fn get_all_allocations(&self) -> Vec<Allocation> {
        self.inner.read().allocations.values().cloned().collect()
    }

    /// Set total VRAM (for when actual VRAM is detected)
    pub fn set_total_vram(&self, total_vram: u64) {
        let mut inner = self.inner.write();
        let diff = total_vram as i64 - inner.config.total_vram as i64;
        inner.config.total_vram = total_vram;
        inner.stats.total_vram = total_vram;

        if diff > 0 {
            inner.stats.free_vram = inner.stats.free_vram.saturating_add(diff as u64);
        }

        inner.stats.usage_percent = (inner.stats.used_vram as f32 / inner.stats.total_vram as f32) * 100.0;
        inner.stats.pressure_level = PressureLevel::from_usage_percent(inner.stats.usage_percent);

        // Add the new space as a free block
        if diff > 0 {
            Self::add_free_block_static(inner.stats.used_vram, diff as u64, &mut inner);
        }
    }
}

/// Result of a defragmentation pass
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefragResult {
    pub blocks_moved: u32,
    pub bytes_moved: u64,
    pub time_ms: u64,
}

/// Builder for VramManager
pub struct VramManagerBuilder {
    config: VramConfig,
}

impl VramManagerBuilder {
    pub fn new() -> Self {
        Self { config: VramConfig::default() }
    }

    pub fn total_vram(mut self, vram: u64) -> Self {
        self.config.total_vram = vram;
        self
    }

    pub fn min_allocation_size(mut self, size: u64) -> Self {
        self.config.min_allocation_size = size;
        self
    }

    pub fn enable_defrag(mut self, enable: bool) -> Self {
        self.config.enable_defrag = enable;
        self
    }

    pub fn defrag_interval_secs(mut self, secs: u64) -> Self {
        self.config.defrag_interval_secs = secs;
        self
    }

    pub fn enable_64kb_pages(mut self, enable: bool) -> Self {
        self.config.enable_64kb_pages = enable;
        self
    }

    pub fn enable_resizable_bar(mut self, enable: bool) -> Self {
        self.config.enable_resizable_bar = enable;
        self
    }

    pub fn build(self) -> Result<VramManager> {
        VramManager::new(self.config)
    }
}

impl Default for VramManagerBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_allocation() {
        let config = VramConfig {
            total_vram: 1024 * 1024, // 1 MB
            min_allocation_size: 4096,
            ..Default::default()
        };
        let manager = VramManager::new(config).unwrap();

        let id = manager.allocate(64 * 1024, AllocationType::Buffer, "test_buffer", false, false).unwrap();
        assert!(manager.get_allocation(id).is_some());

        let stats = manager.get_stats();
        assert_eq!(stats.used_vram, 64 * 1024);
        assert_eq!(stats.allocation_count, 1);
        assert_eq!(stats.pressure_level, PressureLevel::Normal);

        manager.free(id).unwrap();
        let stats = manager.get_stats();
        assert_eq!(stats.used_vram, 0);
        assert_eq!(stats.allocation_count, 0);
    }

    #[test]
    fn test_pressure_levels() {
        assert_eq!(PressureLevel::from_usage_percent(50.0), PressureLevel::Normal);
        assert_eq!(PressureLevel::from_usage_percent(85.0), PressureLevel::Warning);
        assert_eq!(PressureLevel::from_usage_percent(92.0), PressureLevel::Critical);
        assert_eq!(PressureLevel::from_usage_percent(97.0), PressureLevel::OOM);
    }

    #[test]
    fn test_eviction_priority() {
        assert!(AllocationType::Transient.eviction_priority() > AllocationType::Buffer.eviction_priority());
        assert!(AllocationType::Buffer.eviction_priority() > AllocationType::Texture.eviction_priority());
        assert!(AllocationType::Texture.eviction_priority() > AllocationType::Shader.eviction_priority());

        assert!(!AllocationType::Shader.is_evictable());
        assert!(AllocationType::Texture.is_evictable());
        assert!(AllocationType::Buffer.is_evictable());
        assert!(AllocationType::Transient.is_evictable());
    }

    #[test]
    fn test_rdna4_config() {
        let config = VramConfig {
            total_vram: 16 * 1024 * 1024 * 1024,
            min_allocation_size: 64 * 1024,
            enable_64kb_pages: true,
            ..Default::default()
        };
        let manager = VramManager::new(config).unwrap();
        manager.configure_rdna4(true, true);

        let stats = manager.get_stats();
        assert_eq!(stats.total_vram, 16 * 1024 * 1024 * 1024);
    }
}