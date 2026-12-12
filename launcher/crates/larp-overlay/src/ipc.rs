//! Shared memory IPC for overlay-host communication

use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use anyhow::{Context, Result};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HANDLE, FALSE, TRUE},
        System::Memory::{
            CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, CloseHandle,
            FILE_MAP_ALL_ACCESS, FILE_MAP_READ, FILE_MAP_WRITE, PAGE_READWRITE,
        },
        System::Pipes::{
            CreateNamedPipeW, ConnectNamedPipe, DisconnectNamedPipe, ReadFile, WriteFile,
            PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, PIPE_READMODE_BYTE, PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES, PIPE_REJECT_REMOTE_CLIENTS,
        },
        System::Threading::{WaitForSingleObject, INFINITE, WAIT_OBJECT_0},
        System::IO::{OVERLAPPED, GetOverlappedResult},
    },
    core::PCWSTR,
};

/// IPC configuration
#[derive(Debug, Clone)]
pub struct IpcConfig {
    pub shared_memory_name: String,
    pub pipe_name: String,
    pub buffer_size: usize,
}

/// Overlay message from host to overlay
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OverlayMessage {
    ConfigUpdate(crate::OverlayConfig),
    ProfileUpdate(crate::GameProfile),
    ToggleFeature(crate::AmdFeature),
    GpuStatsUpdate(crate::GpuStats),
    VramStatsUpdate(crate::VramStats),
    MeshShaderStatsUpdate(crate::MeshShaderStats),
    WorkGraphStatsUpdate(crate::WorkGraphStats),
    Fsr4QualityUpdate(bool),
    ShowOverlay,
    HideOverlay,
    Shutdown,
}

/// Overlay state sent to host
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    pub visible: bool,
    pub fps: f32,
    pub frame_time: f32,
    pub fsr_enabled: bool,
    pub afmf_enabled: bool,
    pub anti_lag_plus_enabled: bool,
    pub boost_enabled: bool,
    pub chill_enabled: bool,
    pub rsr_enabled: bool,
    pub sam_enabled: bool,
    pub profile: crate::GameProfile,
}

/// Shared memory header
#[repr(C)]
struct SharedMemoryHeader {
    version: u32,
    write_index: AtomicU32,
    read_index: AtomicU32,
    message_count: AtomicU32,
    buffer_size: u32,
    reserved: [u8; 48], // Padding to 64 bytes
}

/// Shared memory IPC
pub struct OverlayIpc {
    config: IpcConfig,
    shared_memory_handle: Mutex<Option<HANDLE>>,
    shared_memory_view: Mutex<Option<*mut c_void>>,
    pipe_handle: Mutex<Option<HANDLE>>,
    connected: AtomicBool,
    message_queue: Mutex<Vec<OverlayMessage>>,
}

impl OverlayIpc {
    /// Create new IPC
    pub fn new(config: IpcConfig) -> Result<Self> {
        let ipc = Self {
            config,
            shared_memory_handle: Mutex::new(None),
            shared_memory_view: Mutex::new(None),
            pipe_handle: Mutex::new(None),
            connected: AtomicBool::new(false),
            message_queue: Mutex::new(Vec::new()),
        };

        // Try to open existing shared memory
        ipc.open_shared_memory()?;

        // Try to connect to named pipe
        ipc.connect_pipe()?;

        Ok(ipc)
    }

    /// Open shared memory
    fn open_shared_memory(&self) -> Result<()> {
        let name_wide: Vec<u16> = self.config.shared_memory_name.encode_utf16().chain(Some(0)).collect();

        // Try to open existing
        let handle = unsafe {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, PCWSTR(name_wide.as_ptr()))
        };

        if handle.0.is_null() {
            // Create new
            let handle = unsafe {
                CreateFileMappingW(
                    HANDLE(-1isize as *mut c_void), // INVALID_HANDLE_VALUE
                    None,
                    PAGE_READWRITE,
                    0,
                    self.config.buffer_size as u32,
                    PCWSTR(name_wide.as_ptr()),
                )
            }?;

            *self.shared_memory_handle.lock().unwrap() = Some(handle);
        } else {
            *self.shared_memory_handle.lock().unwrap() = Some(handle);
        }

        // Map view
        let handle = self.shared_memory_handle.lock().unwrap().unwrap();
        let view = unsafe {
            MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, self.config.buffer_size)
        };

        if view.is_null() {
            return Err(anyhow::anyhow!("Failed to map view of file"));
        }

        *self.shared_memory_view.lock().unwrap() = Some(view);

        // Initialize header
        let header = view as *mut SharedMemoryHeader;
        unsafe {
            (*header).version = 1;
            (*header).buffer_size = self.config.buffer_size as u32;
        }

        self.connected.store(true, Ordering::Release);

        Ok(())
    }

    /// Connect to named pipe
    fn connect_pipe(&self) -> Result<()> {
        let name_wide: Vec<u16> = self.config.pipe_name.encode_utf16().chain(Some(0)).collect();

        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(name_wide.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                self.config.buffer_size as u32,
                self.config.buffer_size as u32,
                0,
                None,
            )
        }?;

        *self.pipe_handle.lock().unwrap() = Some(handle);

        Ok(())
    }

    /// Wait for pipe client connection
    pub fn wait_for_connection(&self) -> Result<()> {
        let handle = self.pipe_handle.lock().unwrap().unwrap();
        let result = unsafe { ConnectNamedPipe(handle, None) };

        if !result.as_bool() {
            let error = windows::Win32::Foundation::GetLastError();
            if error.0 != 535 { // ERROR_PIPE_CONNECTED
                return Err(anyhow::anyhow!("Failed to connect pipe: {:?}", error));
            }
        }

        Ok(())
    }

    /// Send message to host via shared memory
    pub fn send_message(&self, msg: &OverlayMessage) -> Result<()> {
        let data = serde_json::to_vec(msg)?;
        self.write_shared_memory(&data)
    }

    /// Send state to host
    pub fn send_state(&self, state: &OverlayState) -> Result<()> {
        let data = serde_json::to_vec(state)?;
        self.write_shared_memory(&data)
    }

    /// Write to shared memory
    fn write_shared_memory(&self, data: &[u8]) -> Result<()> {
        let view = self.shared_memory_view.lock().unwrap().ok_or_else(|| anyhow::anyhow!("Shared memory not mapped"))?;
        let header = view as *mut SharedMemoryHeader;

        let buffer_start = unsafe { view.add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.config.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = (*header).write_index.load(Ordering::Acquire) as usize;
        let read_index = (*header).read_index.load(Ordering::Acquire) as usize;

        // Check space
        let data_len = data.len();
        let header_size = 4; // Length prefix
        let required = header_size + data_len;

        let available = if write_index >= read_index {
            buffer_size - write_index + read_index
        } else {
            read_index - write_index
        };

        if available < required {
            // Buffer full, drop oldest or return error
            return Err(anyhow::anyhow!("Shared memory buffer full"));
        }

        // Write length
        let len_bytes = (data_len as u32).to_le_bytes();
        unsafe {
            ptr::copy_nonoverlapping(len_bytes.as_ptr(), buffer_start.add(write_index), 4);
        }

        let mut offset = (write_index + 4) % buffer_size;
        let remaining = data_len;

        if offset + remaining <= buffer_size {
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), buffer_start.add(offset), remaining);
            }
        } else {
            // Wrap around
            let first_part = buffer_size - offset;
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), buffer_start.add(offset), first_part);
                ptr::copy_nonoverlapping(data.as_ptr().add(first_part), buffer_start, remaining - first_part);
            }
        }

        // Update write index
        let new_write_index = (write_index + required) % buffer_size;
        (*header).write_index.store(new_write_index as u32, Ordering::Release);
        (*header).message_count.fetch_add(1, Ordering::Relaxed);

        Ok(())
    }

    /// Read from shared memory
    pub fn read_shared_memory(&self) -> Result<Vec<u8>> {
        let view = self.shared_memory_view.lock().unwrap().ok_or_else(|| anyhow::anyhow!("Shared memory not mapped"))?;
        let header = view as *mut SharedMemoryHeader;

        let buffer_start = unsafe { view.add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.config.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = (*header).write_index.load(Ordering::Acquire) as usize;
        let read_index = (*header).read_index.load(Ordering::Acquire) as usize;

        if write_index == read_index {
            return Err(anyhow::anyhow!("No data available"));
        }

        // Read length
        let mut len_bytes = [0u8; 4];
        unsafe {
            ptr::copy_nonoverlapping(buffer_start.add(read_index), len_bytes.as_mut_ptr(), 4);
        }
        let data_len = u32::from_le_bytes(len_bytes) as usize;

        let mut offset = (read_index + 4) % buffer_size;
        let mut data = Vec::with_capacity(data_len);

        if offset + data_len <= buffer_size {
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start.add(offset), data_len) });
        } else {
            // Wrap around
            let first_part = buffer_size - offset;
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start.add(offset), first_part) });
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start, data_len - first_part) });
        }

        // Update read index
        let required = 4 + data_len;
        let new_read_index = (read_index + required) % buffer_size;
        (*header).read_index.store(new_read_index as u32, Ordering::Release);

        Ok(data)
    }

    /// Try to receive message (non-blocking)
    pub fn try_recv(&self) -> Result<OverlayMessage> {
        let data = self.read_shared_memory()?;
        let msg = serde_json::from_slice(&data)?;
        Ok(msg)
    }

    /// Check if connected
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Close IPC
    pub fn close(&self) {
        // Unmap view
        if let Some(view) = self.shared_memory_view.lock().unwrap().take() {
            unsafe { UnmapViewOfFile(view) };
        }

        // Close handles
        if let Some(handle) = self.shared_memory_handle.lock().unwrap().take() {
            unsafe { CloseHandle(handle) };
        }

        if let Some(handle) = self.pipe_handle.lock().unwrap().take() {
            unsafe { DisconnectNamedPipe(handle) };
            unsafe { CloseHandle(handle) };
        }

        self.connected.store(false, Ordering::Release);
    }
}

impl Drop for OverlayIpc {
    fn drop(&mut self) {
        self.close();
    }
}

/// Host-side IPC (for Tauri)
pub struct HostIpc {
    shared_memory_name: String,
    pipe_name: String,
    buffer_size: usize,
    handle: Mutex<Option<HANDLE>>,
    view: Mutex<Option<*mut c_void>>,
}

impl HostIpc {
    /// Create host IPC
    pub fn new(process_id: u32) -> Result<Self> {
        Ok(Self {
            shared_memory_name: format!("LARP_Overlay_{}", process_id),
            pipe_name: format!(r"\\.\pipe\LARP_Overlay_{}", process_id),
            buffer_size: 64 * 1024,
            handle: Mutex::new(None),
            view: Mutex::new(None),
        })
    }

    /// Open connection to overlay
    pub fn connect(&self) -> Result<()> {
        let name_wide: Vec<u16> = self.shared_memory_name.encode_utf16().chain(Some(0)).collect();

        let handle = unsafe {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, PCWSTR(name_wide.as_ptr()))
        }?;

        let view = unsafe {
            MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, self.buffer_size)
        };

        if view.is_null() {
            unsafe { CloseHandle(handle) };
            return Err(anyhow::anyhow!("Failed to map view"));
        }

        *self.handle.lock().unwrap() = Some(handle);
        *self.view.lock().unwrap() = Some(view);

        Ok(())
    }

    /// Read overlay state
    pub fn read_state(&self) -> Result<OverlayState> {
        let view = self.view.lock().unwrap().ok_or_else(|| anyhow::anyhow!("Not connected"))?;
        let header = view as *mut SharedMemoryHeader;

        let buffer_start = unsafe { view.add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = (*header).write_index.load(Ordering::Acquire) as usize;
        let read_index = (*header).read_index.load(Ordering::Acquire) as usize;

        if write_index == read_index {
            return Err(anyhow::anyhow!("No data"));
        }

        // Read length
        let mut len_bytes = [0u8; 4];
        unsafe {
            ptr::copy_nonoverlapping(buffer_start.add(read_index), len_bytes.as_mut_ptr(), 4);
        }
        let data_len = u32::from_le_bytes(len_bytes) as usize;

        let mut offset = (read_index + 4) % buffer_size;
        let mut data = Vec::with_capacity(data_len);

        if offset + data_len <= buffer_size {
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start.add(offset), data_len) });
        } else {
            let first_part = buffer_size - offset;
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start.add(offset), first_part) });
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(buffer_start, data_len - first_part) });
        }

        // Update read index
        let required = 4 + data_len;
        let new_read_index = (read_index + required) % buffer_size;
        (*header).read_index.store(new_read_index as u32, Ordering::Release);

        let state = serde_json::from_slice(&data)?;
        Ok(state)
    }

    /// Send config update to overlay
    pub fn send_config(&self, config: &crate::OverlayConfig) -> Result<()> {
        let msg = OverlayMessage::ConfigUpdate(config.clone());
        let data = serde_json::to_vec(&msg)?;
        self.write_data(&data)
    }

    /// Send profile update
    pub fn send_profile(&self, profile: &crate::GameProfile) -> Result<()> {
        let msg = OverlayMessage::ProfileUpdate(profile.clone());
        let data = serde_json::to_vec(&msg)?;
        self.write_data(&data)
    }

    /// Send feature toggle
    pub fn send_toggle(&self, feature: crate::AmdFeature) -> Result<()> {
        let msg = OverlayMessage::ToggleFeature(feature);
        let data = serde_json::to_vec(&msg)?;
        self.write_data(&data)
    }

    /// Write data to shared memory
    fn write_data(&self, data: &[u8]) -> Result<()> {
        let view = self.view.lock().unwrap().ok_or_else(|| anyhow::anyhow!("Not connected"))?;
        let header = view as *mut SharedMemoryHeader;

        let buffer_start = unsafe { view.add(std::mem::size_of::<SharedMemoryHeader>()) };
        let buffer_size = self.buffer_size - std::mem::size_of::<SharedMemoryHeader>();

        let write_index = (*header).write_index.load(Ordering::Acquire) as usize;
        let read_index = (*header).read_index.load(Ordering::Acquire) as usize;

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
        (*header).write_index.store(new_write_index as u32, Ordering::Release);
        (*header).message_count.fetch_add(1, Ordering::Relaxed);

        Ok(())
    }

    /// Disconnect
    pub fn disconnect(&self) {
        if let Some(view) = self.view.lock().unwrap().take() {
            unsafe { UnmapViewOfFile(view) };
        }
        if let Some(handle) = self.handle.lock().unwrap().take() {
            unsafe { CloseHandle(handle) };
        }
    }
}

impl Drop for HostIpc {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc_config() {
        let config = IpcConfig {
            shared_memory_name: "TestMemory".to_string(),
            pipe_name: r"\\.\pipe\TestPipe".to_string(),
            buffer_size: 64 * 1024,
        };
        assert_eq!(config.buffer_size, 64 * 1024);
    }

    #[test]
    fn test_message_serialization() {
        let msg = OverlayMessage::ShowOverlay;
        let data = serde_json::to_vec(&msg).unwrap();
        let decoded: OverlayMessage = serde_json::from_slice(&data).unwrap();
        assert!(matches!(decoded, OverlayMessage::ShowOverlay));
    }
}