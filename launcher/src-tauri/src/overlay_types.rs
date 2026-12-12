//! Shared types for overlay system - used by both host and IPC

use larp_gpu::{GpuStats, VramStats};
use serde::{Deserialize, Serialize};

/// Overlay theme
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum OverlayTheme {
    Dark = 0,
    Light = 1,
    AMD = 2,
    HighContrast = 3,
}

impl Default for OverlayTheme {
    fn default() -> Self {
        OverlayTheme::AMD
    }
}

/// Hotkey configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayHotkeys {
    pub toggle_overlay: HotkeyDef,
    pub toggle_fsr: HotkeyDef,
    pub toggle_afmf: HotkeyDef,
    pub toggle_anti_lag_plus: HotkeyDef,
    pub toggle_boost: HotkeyDef,
    pub toggle_chill: HotkeyDef,
    pub toggle_rsr: HotkeyDef,
    pub show_sam: HotkeyDef,
    pub show_vram: HotkeyDef,
    pub show_perf_graph: HotkeyDef,
    pub show_settings: HotkeyDef,
    pub screenshot: HotkeyDef,
}

impl Default for OverlayHotkeys {
    fn default() -> Self {
        Self {
            toggle_overlay: HotkeyDef { vk: 0x70, modifiers: 0x0004 },       // Shift+F1
            toggle_fsr: HotkeyDef { vk: 0x71, modifiers: 0x0004 },           // Shift+F2
            toggle_afmf: HotkeyDef { vk: 0x72, modifiers: 0x0004 },          // Shift+F3
            toggle_anti_lag_plus: HotkeyDef { vk: 0x73, modifiers: 0x0004 }, // Shift+F4
            toggle_boost: HotkeyDef { vk: 0x74, modifiers: 0x0004 },         // Shift+F5
            toggle_chill: HotkeyDef { vk: 0x75, modifiers: 0x0004 },         // Shift+F6
            toggle_rsr: HotkeyDef { vk: 0x76, modifiers: 0x0004 },           // Shift+F7
            show_sam: HotkeyDef { vk: 0x77, modifiers: 0x0004 },             // Shift+F8
            show_vram: HotkeyDef { vk: 0x78, modifiers: 0x0004 },            // Shift+F9
            show_perf_graph: HotkeyDef { vk: 0x79, modifiers: 0x0004 },      // Shift+F10
            show_settings: HotkeyDef { vk: 0x7A, modifiers: 0x0004 },        // Shift+F11
            screenshot: HotkeyDef { vk: 0x7B, modifiers: 0x0004 },           // Shift+F12
        }
    }
}

/// Individual hotkey definition
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyDef {
    pub vk: u16,
    pub modifiers: u32,
}

/// Per-game profile
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameProfile {
    pub game_name: String,
    pub game_exe: String,
    pub fsr_enabled: bool,
    pub fsr_mode: String,
    pub fsr_sharpness: f32,
    pub afmf_enabled: bool,
    pub afmf_mode: String,
    pub anti_lag_plus_enabled: bool,
    pub anti_lag_plus_mode: String,
    pub boost_enabled: bool,
    pub boost_resolution: u8,
    pub boost_min_fps: u16,
    pub chill_enabled: bool,
    pub chill_min_fps: u16,
    pub chill_max_fps: u16,
    pub rsr_enabled: bool,
    pub rsr_sharpness: f32,
    pub sam_enabled: bool,
    pub gpu_tuning: GpuTuningProfile,
}

impl Default for GameProfile {
    fn default() -> Self {
        Self {
            game_name: String::new(),
            game_exe: String::new(),
            fsr_enabled: false,
            fsr_mode: "Quality".to_string(),
            fsr_sharpness: 0.5,
            afmf_enabled: false,
            afmf_mode: "Quality".to_string(),
            anti_lag_plus_enabled: false,
            anti_lag_plus_mode: "Standard".to_string(),
            boost_enabled: false,
            boost_resolution: 0,
            boost_min_fps: 60,
            chill_enabled: false,
            chill_min_fps: 30,
            chill_max_fps: 144,
            rsr_enabled: false,
            rsr_sharpness: 0.5,
            sam_enabled: false,
            gpu_tuning: GpuTuningProfile::default(),
        }
    }
}

/// GPU tuning profile
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuTuningProfile {
    pub power_limit: u8,
    pub temp_limit: u16,
    pub fan_curve: Vec<FanCurvePoint>,
    pub voltage_offset: i16,
    pub clock_offset: i16,
    pub memory_clock_offset: i16,
}

impl Default for GpuTuningProfile {
    fn default() -> Self {
        Self {
            power_limit: 100,
            temp_limit: 95,
            fan_curve: vec![
                FanCurvePoint { temp: 40, fan_speed: 30 },
                FanCurvePoint { temp: 60, fan_speed: 50 },
                FanCurvePoint { temp: 75, fan_speed: 75 },
                FanCurvePoint { temp: 90, fan_speed: 100 },
            ],
            voltage_offset: 0,
            clock_offset: 0,
            memory_clock_offset: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FanCurvePoint {
    pub temp: u16,
    pub fan_speed: u8,
}

/// AMD feature enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AmdFeature {
    Fsr,
    Afmf,
    AntiLagPlus,
    Boost,
    Chill,
    Rsr,
    Sam,
}

/// Overlay configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayConfig {
    pub enabled: bool,
    pub auto_inject: bool,
    pub show_performance: bool,
    pub show_amd_toggles: bool,
    pub show_vram: bool,
    pub show_clocks: bool,
    pub show_profile_selector: bool,
    pub position_x: f32,
    pub position_y: f32,
    pub scale: f32,
    pub theme: OverlayTheme,
    pub hotkeys: OverlayHotkeys,
    pub profile: GameProfile,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_inject: true,
            show_performance: true,
            show_amd_toggles: true,
            show_vram: true,
            show_clocks: true,
            show_profile_selector: true,
            position_x: 20.0,
            position_y: 20.0,
            scale: 1.0,
            theme: OverlayTheme::AMD,
            hotkeys: OverlayHotkeys::default(),
            profile: GameProfile::default(),
        }
    }
}

/// Mesh shader statistics for RDNA 4
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshShaderStats {
    pub mesh_shader_invocations: u64,
    pub task_shader_invocations: u64,
    pub primitive_count: u64,
    pub workgroup_count: u64,
    pub mesh_shader_active: bool,
}

impl Default for MeshShaderStats {
    fn default() -> Self {
        Self {
            mesh_shader_invocations: 0,
            task_shader_invocations: 0,
            primitive_count: 0,
            workgroup_count: 0,
            mesh_shader_active: false,
        }
    }
}

/// Work graph statistics for RDNA 4
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGraphStats {
    pub work_graph_dispatches: u64,
    pub node_launches: u64,
    pub total_work_items: u64,
    pub work_graph_active: bool,
}

impl Default for WorkGraphStats {
    fn default() -> Self {
        Self {
            work_graph_dispatches: 0,
            node_launches: 0,
            total_work_items: 0,
            work_graph_active: false,
        }
    }
}

/// Overlay message types
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OverlayMessage {
    ConfigUpdate(OverlayConfig),
    ProfileUpdate(GameProfile),
    ToggleFeature(AmdFeature),
    GpuStatsUpdate(GpuStats),
    VramStatsUpdate(VramStats),
    MeshShaderStatsUpdate(MeshShaderStats),
    WorkGraphStatsUpdate(WorkGraphStats),
    Fsr4QualityUpdate(bool),
}

/// Overlay state (received from in-game overlay)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    pub overlay_visible: bool,
    pub current_fps: f32,
    pub frametime_ms: f32,
    pub gpu_usage: f32,
    pub gpu_temp: f32,
    pub gpu_power: f32,
    pub vram_usage: u64,
    pub vram_total: u64,
    pub fsr_active: bool,
    pub afmf_active: bool,
    pub anti_lag_plus_active: bool,
    pub boost_active: bool,
    pub chill_active: bool,
    pub rsr_active: bool,
    pub sam_active: bool,
    pub rdna_generation: Option<u32>,
    pub mesh_shader_active: bool,
    pub work_graph_active: bool,
}