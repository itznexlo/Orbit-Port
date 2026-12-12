//! Overlay IPC module for host-side communication with in-game overlay

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::ptr;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Memory::{
            OpenFileMappingW, MapViewOfFile, UnmapViewOfFile,
            FILE_MAP, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS,
        },
    },
    core::PCWSTR,
};

use crate::overlay_types::{
    OverlayConfig, GameProfile, AmdFeature, OverlayState, OverlayMessage,
    MeshShaderStats, WorkGraphStats,
};
use larp_gpu::{GpuStats, VramStats};

#[repr(C)]
struct SharedMemoryHeader {
    version: u32,
    write_index: u32,
    read_index: u32,
    message_count: u32,
    buffer_size: u32,
    reserved: [u8; 48],
}

// Wrapper to make MEMORY_MAPPED_VIEW_ADDRESS Send + Sync
struct MappedView(MEMORY_MAPPED_VIEW_ADDRESS);
unsafe impl Send for MappedView {}
unsafe impl Sync for MappedView {}

// Wrapper to make HANDLE Send + Sync
struct RawHandle(HANDLE);
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

pub struct HostIpc {
    shared_memory_name: String,
    pipe_name: String,
    buffer_size: usize,
    handle: Option<RawHandle>,
    view: Option<MappedView>,
}

impl HostIpc {
    pub fn new(process_id: u32) -> Result<Self> {
        Ok(Self {
            shared_memory_name: format!("LARP_Overlay_{}", process_id),
            pipe_name: format!(r"\\.\pipe\LARP_Overlay_{}", process_id),
            buffer_size: 64 * 1024,
            handle: None,
            view: None,
        })
    }

    pub fn connect(&mut self) -> Result<()> {
        let name_wide: Vec<u16> = self.shared_memory_name.encode_utf16().chain(Some(0)).collect();

        let handle = unsafe {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(name_wide.as_ptr()))
        }?;

        let view = unsafe {
            MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, self.buffer_size)
        };

        if view.Value.is_null() {
            unsafe { CloseHandle(handle) };
            return Err(anyhow::anyhow!("Failed to map view"));
        }

        self.handle = Some(RawHandle(handle));
        self.view = Some(MappedView(view));

        Ok(())
    }

    pub fn send_config(&self, config: &OverlayConfig) -> Result<()> {
        let msg = OverlayMessage::ConfigUpdate(config.clone());
        self.write_message(&msg)
    }

    pub fn send_profile(&self, profile: &GameProfile) -> Result<()> {
        let msg = OverlayMessage::ProfileUpdate(profile.clone());
        self.write_message(&msg)
    }

    pub fn send_toggle(&self, feature: AmdFeature) -> Result<()> {
        let msg = OverlayMessage::ToggleFeature(feature);
        self.write_message(&msg)
    }

    pub fn send_gpu_stats(&self, stats: &GpuStats) -> Result<()> {
        let msg = OverlayMessage::GpuStatsUpdate(stats.clone());
        self.write_message(&msg)
    }

    pub fn send_vram_stats(&self, stats: &VramStats) -> Result<()> {
        let msg = OverlayMessage::VramStatsUpdate(stats.clone());
        self.write_message(&msg)
    }

    pub fn send_mesh_shader_stats(&self, stats: &MeshShaderStats) -> Result<()> {
        let msg = OverlayMessage::MeshShaderStatsUpdate(*stats);
        self.write_message(&msg)
    }

    pub fn send_work_graph_stats(&self, stats: &WorkGraphStats) -> Result<()> {
        let msg = OverlayMessage::WorkGraphStatsUpdate(*stats);
        self.write_message(&msg)
    }

    pub fn send_fsr4_quality(&self, enabled: bool) -> Result<()> {
        let msg = OverlayMessage::Fsr4QualityUpdate(enabled);
        self.write_message(&msg)
    }

    fn write_message(&self, msg: &OverlayMessage) -> Result<()> {
        let data = serde_json::to_vec(msg)?;
        self.write_data(&data)
    }

    fn write_data(&self, data: &[u8]) -> Result<()> {
        let view = self.view.as_ref().ok_or_else(|| anyhow::anyhow!("Not connected"))?;
        let view_inner = view.0;
        let header = view_inner.Value as *mut SharedMemoryHeader;

        let buffer_start = unsafe { (view_inner.Value as *mut u8).add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = unsafe { (*header).write_index } as usize;
        let read_index = unsafe { (*header).read_index } as usize;

        let data_len = data.len();
        let header_size = 4;
        let required = header_size + data_len;

        let available = if write_index >= read_index {
            buffer_size - write_index + read_index
        } else {
            read_index - write_index
        };

        if available < required {
            return Err(anyhow::anyhow!("Buffer full"));
        }

        let len_bytes = (data_len as u32).to_le_bytes();
        unsafe {
            ptr::copy_nonoverlapping(len_bytes.as_ptr(), buffer_start.add(write_index), 4);
        }

        let mut offset = (write_index + 4) % buffer_size;

        if offset + data_len <= buffer_size {
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), buffer_start.add(offset), data_len);
            }
        } else {
            let first_part = buffer_size - offset;
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), buffer_start.add(offset), first_part);
                ptr::copy_nonoverlapping(data.as_ptr().add(first_part), buffer_start, data_len - first_part);
            }
        }

        let new_write_index = (write_index + required) % buffer_size;
        unsafe {
            (*header).write_index = new_write_index as u32;
            (*header).message_count += 1;
        }

        Ok(())
    }

    pub fn read_state(&self) -> Result<OverlayState> {
        let view = self.view.as_ref().ok_or_else(|| anyhow::anyhow!("Not connected"))?;
        let view_inner = view.0;
        let header = view_inner.Value as *mut SharedMemoryHeader;

        let buffer_start = unsafe { (view_inner.Value as *mut u8).add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = unsafe { (*header).write_index } as usize;
        let read_index = unsafe { (*header).read_index } as usize;

        if write_index == read_index {
            return Err(anyhow::anyhow!("No data"));
        }

        let mut len_bytes = [0u8; 4];
        unsafe {
            ptr::copy_nonoverlapping(buffer_start.add(read_index), len_bytes.as_mut_ptr(), 4);
        }
        let data_len = u32::from_le_bytes(len_bytes) as usize;

        let mut offset = (read_index + 4) % buffer_size;
        let mut data = Vec::with_capacity(data_len);

        if offset + data_len <= buffer_size {
            unsafe {
                data.extend_from_slice(std::slice::from_raw_parts(buffer_start.add(offset), data_len));
            }
        } else {
            let first_part = buffer_size - offset;
            unsafe {
                data.extend_from_slice(std::slice::from_raw_parts(buffer_start.add(offset), first_part));
                data.extend_from_slice(std::slice::from_raw_parts(buffer_start, data_len - first_part));
            }
        }

        let required = 4 + data_len;
        let new_read_index = (read_index + required) % buffer_size;
        unsafe {
            (*header).read_index = new_read_index as u32;
        }

        let state = serde_json::from_slice(&data)?;
        Ok(state)
    }

    pub fn disconnect(&mut self) {
        if let Some(view) = self.view.take() {
            unsafe { UnmapViewOfFile(view.0) };
        }
        if let Some(handle) = self.handle.take() {
            unsafe { CloseHandle(handle.0) };
        }
    }
}

impl Drop for HostIpc {
    fn drop(&mut self) {
        self.disconnect();
    }
}