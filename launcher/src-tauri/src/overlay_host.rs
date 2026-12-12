//! Overlay host integration for Tauri
//!
//! Manages communication with the in-game overlay DLL via shared memory IPC

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::overlay_ipc::HostIpc;
use crate::overlay_types::{
    OverlayConfig, GameProfile, AmdFeature, OverlayState, OverlayTheme, OverlayHotkeys,
    HotkeyDef, GpuTuningProfile, FanCurvePoint, MeshShaderStats, WorkGraphStats, OverlayMessage,
};
use larp_gpu::{GpuHost, GpuStats, VramStats, RdnaGeneration};

/// Overlay manager state
pub struct OverlayManager {
    config: Arc<RwLock<OverlayConfig>>,
    ipc: Arc<Mutex<Option<HostIpc>>>,
    gpu_host: Arc<Mutex<GpuHost>>,
    process_id: Arc<RwLock<Option<u32>>>,
    running: Arc<AtomicBool>,
    stats_thread: Mutex<Option<thread::JoinHandle<()>>>,
    last_state: Arc<RwLock<Option<OverlayState>>>,
    profiles: Arc<RwLock<HashMap<String, GameProfile>>>,
    current_profile: Arc<RwLock<Option<String>>>,
}

impl OverlayManager {
    /// Create new overlay manager
    pub fn new(gpu_host: Arc<Mutex<GpuHost>>) -> Self {
        Self {
            config: Arc::new(RwLock::new(OverlayConfig::default())),
            ipc: Arc::new(Mutex::new(None)),
            gpu_host,
            process_id: Arc::new(RwLock::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            stats_thread: Mutex::new(None),
            last_state: Arc::new(RwLock::new(None)),
            profiles: Arc::new(RwLock::new(HashMap::new())),
            current_profile: Arc::new(RwLock::new(None)),
        }
    }

    /// Initialize overlay for a game process
    pub fn initialize(&self, process_id: u32, game_exe: &str) -> Result<()> {
        *self.process_id.write().unwrap() = Some(process_id);

        // Load or create profile for this game
        self.load_profile(game_exe);

        // Connect IPC
        let mut ipc = HostIpc::new(process_id)?;
        ipc.connect()?;
        *self.ipc.lock().unwrap() = Some(ipc);

        // Send initial config
        self.send_config()?;
        self.send_profile()?;

        // Start stats collection thread
        self.start_stats_thread();

        self.running.store(true, Ordering::Release);

        Ok(())
    }

    /// Shutdown overlay
    pub fn shutdown(&self) {
        self.running.store(false, Ordering::Release);

        // Send shutdown message
        if let Some(ipc) = self.ipc.lock().unwrap().as_ref() {
            let _ = ipc.send_toggle(AmdFeature::Fsr); // Any message to wake up
        }

        // Stop stats thread
        if let Some(handle) = self.stats_thread.lock().unwrap().take() {
            let _ = handle.join();
        }

        // Disconnect IPC
        if let Some(mut ipc) = self.ipc.lock().unwrap().take() {
            ipc.disconnect();
        }

        *self.process_id.write().unwrap() = None;
    }

    /// Start stats collection thread
    fn start_stats_thread(&self) {
        let gpu_host = self.gpu_host.clone();
        let ipc = self.ipc.clone();
        let running = self.running.clone();
        let last_state = self.last_state.clone();

        let handle = thread::spawn(move || {
            let mut interval = Duration::from_millis(100); // 10 Hz update rate

            while running.load(Ordering::Acquire) {
                thread::sleep(interval);

                let ipc_guard = ipc.lock().unwrap();
                if let Some(ipc_ref) = ipc_guard.as_ref() {
                    // Get GPU stats
                    if let Ok(host) = gpu_host.lock() {
                        let gpu_stats = host.get_gpu_stats();
                        let _ = ipc_ref.send_gpu_stats(&gpu_stats);

                        // Get VRAM stats
                        if let Some(vram_stats) = host.get_vram_stats() {
                            let _ = ipc_ref.send_vram_stats(&vram_stats);
                        }

                        // Check for RDNA 4 features
                        if gpu_stats.rdna_generation == Some(RdnaGeneration::Rdna4) {
                            let mesh_stats = MeshShaderStats {
                                mesh_shader_invocations: 0, // Would come from GPU query
                                task_shader_invocations: 0,
                                primitive_count: 0,
                                workgroup_count: 0,
                                mesh_shader_active: true,
                            };
                            let _ = ipc_ref.send_mesh_shader_stats(&mesh_stats);

                            let wg_stats = WorkGraphStats {
                                work_graph_dispatches: 0,
                                node_launches: 0,
                                total_work_items: 0,
                                work_graph_active: true,
                            };
                            let _ = ipc_ref.send_work_graph_stats(&wg_stats);

                            let _ = ipc_ref.send_fsr4_quality(true);
                        }
                    }

                    // Try to read overlay state
                    if let Ok(state) = ipc_ref.read_state() {
                        *last_state.write().unwrap() = Some(state.clone());

                        // Emit state to frontend
                        // This would be done via Tauri events
                    }
                }
            }
        });

        *self.stats_thread.lock().unwrap() = Some(handle);
    }

    /// Send config to overlay
    pub fn send_config(&self) -> Result<()> {
        if let Some(ipc) = self.ipc.lock().unwrap().as_ref() {
            let config = self.config.read().unwrap().clone();
            ipc.send_config(&config)?;
        }
        Ok(())
    }

    /// Send profile to overlay
    pub fn send_profile(&self) -> Result<()> {
        if let Some(ipc) = self.ipc.lock().unwrap().as_ref() {
            let config = self.config.read().unwrap().clone();
            ipc.send_profile(&config.profile)?;
        }
        Ok(())
    }

    /// Toggle AMD feature
    pub fn toggle_feature(&self, feature: AmdFeature) -> Result<()> {
        // Update local config
        {
            let mut config = self.config.write().unwrap();
            match feature {
                AmdFeature::Fsr => config.profile.fsr_enabled = !config.profile.fsr_enabled,
                AmdFeature::Afmf => config.profile.afmf_enabled = !config.profile.afmf_enabled,
                AmdFeature::AntiLagPlus => config.profile.anti_lag_plus_enabled = !config.profile.anti_lag_plus_enabled,
                AmdFeature::Boost => config.profile.boost_enabled = !config.profile.boost_enabled,
                AmdFeature::Chill => config.profile.chill_enabled = !config.profile.chill_enabled,
                AmdFeature::Rsr => config.profile.rsr_enabled = !config.profile.rsr_enabled,
                AmdFeature::Sam => config.profile.sam_enabled = !config.profile.sam_enabled,
            }
        }

        // Send to overlay
        if let Some(ipc) = self.ipc.lock().unwrap().as_ref() {
            ipc.send_toggle(feature)?;
        }

        Ok(())
    }

    /// Update config
    pub fn update_config(&self, config: OverlayConfig) -> Result<()> {
        *self.config.write().unwrap() = config.clone();
        self.send_config()
    }

    /// Update profile
    pub fn update_profile(&self, profile: GameProfile) -> Result<()> {
        {
            let mut config = self.config.write().unwrap();
            config.profile = profile.clone();
        }
        self.send_profile()
    }

    /// Save profile for current game
    pub fn save_profile(&self, game_exe: &str) -> Result<()> {
        let config = self.config.read().unwrap().clone();
        let mut profiles = self.profiles.write().unwrap();
        profiles.insert(game_exe.to_string(), config.profile);
        *self.current_profile.write().unwrap() = Some(game_exe.to_string());

        // Persist to disk
        self.persist_profiles()
    }

    /// Load profile for game
    pub fn load_profile(&self, game_exe: &str) {
        let profiles = self.profiles.read().unwrap();
        if let Some(profile) = profiles.get(game_exe) {
            let mut config = self.config.write().unwrap();
            config.profile = profile.clone();
            *self.current_profile.write().unwrap() = Some(game_exe.to_string());
        }
    }

    /// Get current overlay state
    pub fn get_state(&self) -> Option<OverlayState> {
        self.last_state.read().unwrap().clone()
    }

    /// Get current config
    pub fn get_config(&self) -> OverlayConfig {
        self.config.read().unwrap().clone()
    }

    /// Get available profiles
    pub fn get_profiles(&self) -> Vec<(String, GameProfile)> {
        self.profiles.read().unwrap().iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Persist profiles to disk
    fn persist_profiles(&self) -> Result<()> {
        let profiles = self.profiles.read().unwrap();
        let data = serde_json::to_vec_pretty(&*profiles)?;
        let path = Self::profiles_path()?;
        std::fs::write(path, data)?;
        Ok(())
    }

    /// Load profiles from disk
    pub fn load_profiles(&self) -> Result<()> {
        let path = Self::profiles_path()?;
        if path.exists() {
            let data = std::fs::read(path)?;
            let profiles: HashMap<String, GameProfile> = serde_json::from_slice(&data)?;
            *self.profiles.write().unwrap() = profiles;
        }
        Ok(())
    }

    fn profiles_path() -> Result<PathBuf> {
        let config_dir = dirs::config_dir()
            .context("Could not find config directory")?;
        Ok(config_dir.join("orbit").join("overlay_profiles.json"))
    }

    /// Check if overlay is running
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Get current process ID
    pub fn get_process_id(&self) -> Option<u32> {
        *self.process_id.read().unwrap()
    }
}

// Tauri commands for overlay management

#[tauri::command]
async fn overlay_initialize(
    state: State<'_, OverlayManager>,
    process_id: u32,
    game_exe: String,
) -> Result<(), String> {
    state.initialize(process_id, &game_exe).map_err(|e| e.to_string())
}

#[tauri::command]
async fn overlay_shutdown(state: State<'_, OverlayManager>) -> Result<(), String> {
    state.shutdown();
    Ok(())
}

#[tauri::command]
async fn overlay_get_state(state: State<'_, OverlayManager>) -> Result<Option<OverlayState>, String> {
    Ok(state.get_state())
}

#[tauri::command]
async fn overlay_get_config(state: State<'_, OverlayManager>) -> Result<OverlayConfig, String> {
    Ok(state.get_config())
}

#[tauri::command]
async fn overlay_update_config(
    state: State<'_, OverlayManager>,
    config: OverlayConfig,
) -> Result<(), String> {
    state.update_config(config).map_err(|e| e.to_string())
}

#[tauri::command]
async fn overlay_toggle_feature(
    state: State<'_, OverlayManager>,
    feature: AmdFeature,
) -> Result<(), String> {
    state.toggle_feature(feature).map_err(|e| e.to_string())
}

#[tauri::command]
async fn overlay_update_profile(
    state: State<'_, OverlayManager>,
    profile: GameProfile,
) -> Result<(), String> {
    state.update_profile(profile).map_err(|e| e.to_string())
}

#[tauri::command]
async fn overlay_save_profile(
    state: State<'_, OverlayManager>,
    game_exe: String,
) -> Result<(), String> {
    state.save_profile(&game_exe).map_err(|e| e.to_string())
}

#[tauri::command]
async fn overlay_load_profile(
    state: State<'_, OverlayManager>,
    game_exe: String,
) -> Result<(), String> {
    state.load_profile(&game_exe);
    Ok(())
}

#[tauri::command]
async fn overlay_get_profiles(state: State<'_, OverlayManager>) -> Result<Vec<(String, GameProfile)>, String> {
    Ok(state.get_profiles())
}

#[tauri::command]
async fn overlay_is_running(state: State<'_, OverlayManager>) -> Result<bool, String> {
    Ok(state.is_running())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = OverlayConfig::default();
        assert!(config.enabled);
        assert_eq!(config.hotkeys.toggle_overlay.vk, 0x70);
        assert_eq!(config.hotkeys.toggle_overlay.modifiers, 0x0004); // MOD_SHIFT
    }

    #[test]
    fn test_hotkey_defs() {
        let hotkeys = OverlayHotkeys::default();
        assert_eq!(hotkeys.toggle_fsr.vk, 0x71);
        assert_eq!(hotkeys.toggle_afmf.vk, 0x72);
        assert_eq!(hotkeys.toggle_anti_lag_plus.vk, 0x73);
        assert_eq!(hotkeys.toggle_boost.vk, 0x74);
        assert_eq!(hotkeys.toggle_chill.vk, 0x75);
        assert_eq!(hotkeys.toggle_rsr.vk, 0x76);
        assert_eq!(hotkeys.show_sam.vk, 0x77);
        assert_eq!(hotkeys.show_vram.vk, 0x78);
        assert_eq!(hotkeys.show_perf_graph.vk, 0x79);
        assert_eq!(hotkeys.show_settings.vk, 0x7A);
        assert_eq!(hotkeys.screenshot.vk, 0x7B);
    }
}