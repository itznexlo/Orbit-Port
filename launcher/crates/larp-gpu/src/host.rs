//! GPU Host abstraction for VRAM management integration

use std::{
    sync::{Arc, Mutex},
    collections::HashMap,
};

use anyhow::{Context, Result};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::vram::{VramManager, VramConfig, VramStats, AllocationId, AllocationType, DefragResult, VramManagerBuilder};

/// GPU vendor IDs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum GpuVendor {
    Amd = 0x1002,
    Nvidia = 0x10de,
    Intel = 0x8086,
    Unknown = 0,
}

impl From<u32> for GpuVendor {
    fn from(vendor_id: u32) -> Self {
        match vendor_id {
            0x1002 => GpuVendor::Amd,
            0x10de => GpuVendor::Nvidia,
            0x8086 => GpuVendor::Intel,
            _ => GpuVendor::Unknown,
        }
    }
}

/// RDNA generation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RdnaGeneration {
    PreRdna = 0,
    Rdna1 = 1,
    Rdna2 = 2,
    Rdna3 = 3,
    Rdna4 = 4,
}

/// GPU device information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDeviceInfo {
    pub name: String,
    pub vendor: GpuVendor,
    pub vendor_id: u32,
    pub device_id: u32,
    pub vram_bytes: u64,
    pub rdna_generation: Option<RdnaGeneration>,
    pub has_resizable_bar: bool,
    pub driver_version: Option<String>,
}

/// Host configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    pub enable_vram_management: bool,
    pub vram_config: VramConfig,
    pub preferred_gpu_vendor: Option<GpuVendor>,
    pub enable_shader_cache: bool,
    pub shader_cache_size: u64,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            enable_vram_management: true,
            vram_config: VramConfig::default(),
            preferred_gpu_vendor: Some(GpuVendor::Amd),
            enable_shader_cache: true,
            shader_cache_size: 2 * 1024 * 1024 * 1024, // 2 GB
        }
    }
}

/// Shader cache entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderCacheEntry {
    pub key: String,
    pub pipeline_hash: u64,
    pub vram_allocation: Option<AllocationId>,
    pub size: u64,
    pub last_used: u64, // Timestamp
    pub use_count: u64,
}

/// GPU Host - manages GPU resources including VRAM
pub struct GpuHost {
    config: HostConfig,
    device_info: Option<GpuDeviceInfo>,
    vram_manager: Option<Arc<RwLock<VramManager>>>,
    shader_cache: Arc<Mutex<HashMap<String, ShaderCacheEntry>>>,
    shader_cache_order: Arc<Mutex<Vec<String>>>, // LRU order
    initialized: bool,
}

impl GpuHost {
    /// Create a new GPU host
    pub fn new(config: HostConfig) -> Self {
        Self {
            config,
            device_info: None,
            vram_manager: None,
            shader_cache: Arc::new(Mutex::new(HashMap::new())),
            shader_cache_order: Arc::new(Mutex::new(Vec::new())),
            initialized: false,
        }
    }

    /// Initialize the GPU host with detected device info
    pub fn initialize(&mut self, device_info: GpuDeviceInfo) -> Result<()> {
        info!("Initializing GPU Host for: {}", device_info.name);

        self.device_info = Some(device_info.clone());

        // Configure VRAM manager with actual VRAM size
        if self.config.enable_vram_management {
            let mut vram_config = self.config.vram_config.clone();
            vram_config.total_vram = device_info.vram_bytes;

            // Enable RDNA 4 features if applicable
            if device_info.rdna_generation == Some(RdnaGeneration::Rdna4) {
                vram_config.enable_64kb_pages = true;
                vram_config.enable_resizable_bar = device_info.has_resizable_bar;
            }

            let builder = VramManagerBuilder::new()
                .total_vram(vram_config.total_vram)
                .min_allocation_size(vram_config.min_allocation_size)
                .enable_defrag(vram_config.enable_defrag)
                .defrag_interval_secs(vram_config.defrag_interval_secs)
                .enable_64kb_pages(vram_config.enable_64kb_pages)
                .enable_resizable_bar(vram_config.enable_resizable_bar);

            let vram_manager = builder.build()
                .context("Failed to create VRAM manager")?;

            // Configure for RDNA 4
            vram_manager.configure_rdna4(
                device_info.rdna_generation == Some(RdnaGeneration::Rdna4),
                device_info.has_resizable_bar,
            );

            self.vram_manager = Some(Arc::new(RwLock::new(vram_manager)));
        }

        self.initialized = true;
        info!("GPU Host initialized successfully");
        Ok(())
    }

    /// Get the VRAM manager
    pub fn vram_manager(&self) -> Option<Arc<RwLock<VramManager>>> {
        self.vram_manager.clone()
    }

    /// Allocate VRAM for a shader
    pub fn allocate_shader(&self, size: u64, name: &str) -> Result<AllocationId> {
        let vram = self.vram_manager.as_ref()
            .context("VRAM manager not initialized")?;

        vram.write().allocate(
            size,
            AllocationType::Shader,
            name,
            true, // Shaders are pinned
            false,
        )
    }

    /// Allocate VRAM for a texture
    pub fn allocate_texture(&self, size: u64, name: &str, cpu_visible: bool) -> Result<AllocationId> {
        let vram = self.vram_manager.as_ref()
            .context("VRAM manager not initialized")?;

        vram.write().allocate(
            size,
            AllocationType::Texture,
            name,
            false,
            cpu_visible,
        )
    }

    /// Allocate VRAM for a buffer
    pub fn allocate_buffer(&self, size: u64, name: &str, cpu_visible: bool) -> Result<AllocationId> {
        let vram = self.vram_manager.as_ref()
            .context("VRAM manager not initialized")?;

        vram.write().allocate(
            size,
            AllocationType::Buffer,
            name,
            false,
            cpu_visible,
        )
    }

    /// Free a VRAM allocation
    pub fn free_allocation(&self, id: AllocationId) -> Result<()> {
        let vram = self.vram_manager.as_ref()
            .context("VRAM manager not initialized")?;

        vram.write().free(id)
    }

    /// Get VRAM statistics
    pub fn get_vram_stats(&self) -> Option<VramStats> {
        self.vram_manager.as_ref().map(|vram| vram.read().get_stats())
    }

    /// Run defragmentation
    pub fn defrag(&self) -> Result<DefragResult> {
        let vram = self.vram_manager.as_ref()
            .context("VRAM manager not initialized")?;

        vram.write().defrag()
    }

    /// Schedule defragmentation
    pub fn schedule_defrag(&self) {
        if let Some(vram) = &self.vram_manager {
            vram.read().schedule_defrag();
        }
    }

    /// Add shader to cache
    pub fn cache_shader(&self, key: String, pipeline_hash: u64, size: u64) -> Result<()> {
        if !self.config.enable_shader_cache {
            return Ok(());
        }

        let mut cache = self.shader_cache.lock().unwrap();
        let mut order = self.shader_cache_order.lock().unwrap();

        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();

        // Check cache size limit
        let current_size: u64 = cache.values().map(|e| e.size).sum();
        if current_size + size > self.config.shader_cache_size {
            // Evict oldest entries
            self.evict_shader_cache(current_size + size - self.config.shader_cache_size, &mut cache, &mut order)?;
        }

        let entry = ShaderCacheEntry {
            key: key.clone(),
            pipeline_hash,
            vram_allocation: None, // Will be set when allocated
            size,
            last_used: timestamp,
            use_count: 1,
        };

        cache.insert(key.clone(), entry);
        order.push(key);

        Ok(())
    }

    /// Get shader from cache
    pub fn get_cached_shader(&self, key: &str) -> Option<ShaderCacheEntry> {
        let mut cache = self.shader_cache.lock().unwrap();
        let mut order = self.shader_cache_order.lock().unwrap();

        if let Some(entry) = cache.get_mut(key) {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();

            entry.last_used = timestamp;
            entry.use_count += 1;

            // Move to end (most recently used)
            order.retain(|k| k != key);
            order.push(key.to_string());

            Some(entry.clone())
        } else {
            None
        }
    }

    /// Evict shader cache entries to make space
    fn evict_shader_cache(&self, needed: u64, cache: &mut HashMap<String, ShaderCacheEntry>, order: &mut Vec<String>) -> Result<()> {
        let mut freed = 0u64;

        for key in order.iter() {
            if freed >= needed {
                break;
            }

            if let Some(entry) = cache.remove(key) {
                freed += entry.size;

                // Free VRAM allocation if exists
                if let Some(allocation_id) = entry.vram_allocation {
                    if let Some(vram) = &self.vram_manager {
                        let _ = vram.write().free(allocation_id);
                    }
                }

                debug!("Evicted shader cache entry: {} ({} bytes)", key, entry.size);
            }
        }

        // Rebuild order
        order.retain(|k| cache.contains_key(k));

        Ok(())
    }

    /// Get shader cache statistics
    pub fn get_shader_cache_stats(&self) -> ShaderCacheStats {
        let cache = self.shader_cache.lock().unwrap();
        let total_size: u64 = cache.values().map(|e| e.size).sum();
        let total_entries = cache.len() as u64;

        ShaderCacheStats {
            total_entries,
            total_size,
            max_size: self.config.shader_cache_size,
            usage_percent: if self.config.shader_cache_size > 0 {
                (total_size as f32 / self.config.shader_cache_size as f32) * 100.0
            } else {
                0.0
            },
        }
    }

    /// Get device info
    pub fn device_info(&self) -> Option<&GpuDeviceInfo> {
        self.device_info.as_ref()
    }

    /// Check if initialized
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Shutdown the host
    pub fn shutdown(&mut self) {
        if let Some(vram) = &self.vram_manager {
            vram.write().shutdown();
        }
        self.initialized = false;
        info!("GPU Host shut down");
    }
}

/// Shader cache statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderCacheStats {
    pub total_entries: u64,
    pub total_size: u64,
    pub max_size: u64,
    pub usage_percent: f32,
}

/// Combined GPU statistics for performance overlay
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuStats {
    pub device_name: String,
    pub vendor: GpuVendor,
    pub vram: Option<VramStats>,
    pub shader_cache: ShaderCacheStats,
    pub rdna_generation: Option<RdnaGeneration>,
    pub has_resizable_bar: bool,
}

impl GpuHost {
    /// Get combined GPU statistics
    pub fn get_gpu_stats(&self) -> GpuStats {
        let device_info = self.device_info.clone().unwrap_or(GpuDeviceInfo {
            name: "Unknown".to_string(),
            vendor: GpuVendor::Unknown,
            vendor_id: 0,
            device_id: 0,
            vram_bytes: 0,
            rdna_generation: None,
            has_resizable_bar: false,
            driver_version: None,
        });

        GpuStats {
            device_name: device_info.name,
            vendor: device_info.vendor,
            vram: self.get_vram_stats(),
            shader_cache: self.get_shader_cache_stats(),
            rdna_generation: device_info.rdna_generation,
            has_resizable_bar: device_info.has_resizable_bar,
        }
    }
}

/// Builder for GpuHost
pub struct GpuHostBuilder {
    config: HostConfig,
}

impl GpuHostBuilder {
    pub fn new() -> Self {
        Self { config: HostConfig::default() }
    }

    pub fn enable_vram_management(mut self, enable: bool) -> Self {
        self.config.enable_vram_management = enable;
        self
    }

    pub fn vram_config(mut self, config: VramConfig) -> Self {
        self.config.vram_config = config;
        self
    }

    pub fn preferred_gpu_vendor(mut self, vendor: GpuVendor) -> Self {
        self.config.preferred_gpu_vendor = Some(vendor);
        self
    }

    pub fn enable_shader_cache(mut self, enable: bool) -> Self {
        self.config.enable_shader_cache = enable;
        self
    }

    pub fn shader_cache_size(mut self, size: u64) -> Self {
        self.config.shader_cache_size = size;
        self
    }

    pub fn build(self) -> GpuHost {
        GpuHost::new(self.config)
    }
}

impl Default for GpuHostBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_host_builder() {
        let host = GpuHostBuilder::new()
            .enable_vram_management(true)
            .shader_cache_size(1024 * 1024 * 1024)
            .build();

        assert!(!host.is_initialized());
    }

    #[test]
    fn test_device_info() {
        let device = GpuDeviceInfo {
            name: "AMD Radeon RX 7900 XTX".to_string(),
            vendor: GpuVendor::Amd,
            vendor_id: 0x1002,
            device_id: 0x744C,
            vram_bytes: 24 * 1024 * 1024 * 1024,
            rdna_generation: Some(RdnaGeneration::Rdna3),
            has_resizable_bar: true,
            driver_version: Some("24.12.1".to_string()),
        };

        let mut host = GpuHostBuilder::new().build();
        host.initialize(device.clone()).unwrap();

        assert!(host.is_initialized());
        assert_eq!(host.device_info().unwrap().name, "AMD Radeon RX 7900 XTX");
    }
}