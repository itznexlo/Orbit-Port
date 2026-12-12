//! larp-gpu: GPU Resource Management for LARP
//!
//! This crate provides GPU resource management including:
//! - VRAM allocation and defragmentation
//! - Memory pressure monitoring
//! - Smart eviction policies
//! - Shader cache management
//! - RDNA 4 optimizations (64KB pages, SAM/Resizable BAR)
//! - Performance statistics for overlay

pub mod vram;
pub mod host;

// Re-exports
pub use vram::{
    VramManager,
    VramManagerBuilder,
    VramConfig,
    VramStats,
    AllocationId,
    AllocationType,
    PressureLevel,
    Allocation,
    DefragResult,
};

pub use host::{
    GpuHost,
    GpuHostBuilder,
    HostConfig,
    GpuDeviceInfo,
    GpuVendor,
    RdnaGeneration,
    ShaderCacheEntry,
    ShaderCacheStats,
    GpuStats,
};

/// Version of the larp-gpu crate
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Initialize the GPU subsystem with default configuration
pub fn init_default() -> anyhow::Result<GpuHost> {
    let host = GpuHostBuilder::new().build();
    Ok(host)
}

/// Initialize the GPU subsystem with custom configuration
pub fn init_with_config(config: HostConfig) -> anyhow::Result<GpuHost> {
    let host = GpuHostBuilder::new()
        .enable_vram_management(config.enable_vram_management)
        .vram_config(config.vram_config)
        .preferred_gpu_vendor(config.preferred_gpu_vendor.unwrap_or(crate::host::GpuVendor::Amd))
        .enable_shader_cache(config.enable_shader_cache)
        .shader_cache_size(config.shader_cache_size)
        .build();
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn test_init_default() {
        let host = init_default().unwrap();
        assert!(!host.is_initialized());
    }
}