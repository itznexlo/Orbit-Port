//! larp-overlay: In-game overlay DLL for AMD GPU control
//!
//! This crate provides a D3D12 Present hook that renders an ImGui overlay
//! in-game for real-time AMD settings control, performance monitoring, and hotkey management.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod hotkeys;
pub mod ipc;
pub mod render;

use std::{
    ffi::c_void,
    mem,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use imgui::{Context as ImGuiContext, FontSource, FontConfig, TextureId};
use parking_lot::RwLock;
use windows::{
    core::{Interface, HRESULT, PCWSTR},
    Win32::{
        Foundation::{BOOL, FALSE, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM},
        Graphics::Direct3D12::{
            ID3D12CommandQueue, ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource,
            D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE,
            D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE,
        },
        Graphics::Dxgi::{
            IDXGISwapChain, IDXGISwapChain3, IDXGISwapChain4, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC,
            DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH, DXGI_USAGE_RENDER_TARGET_OUTPUT,
        },
        System::Memory::{CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, CloseHandle, FILE_MAP_ALL_ACCESS, PAGE_READWRITE},
        System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
            TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, MSG,
            RegisterHotKey, UnregisterHotKey,
        },
        UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, MOD_SHIFT, MOD_CONTROL, MOD_ALT},
    },
};

use crate::{
    hotkeys::{HotkeyManager, HotkeyId, HotkeyAction},
    ipc::{OverlayIpc, IpcConfig, OverlayMessage, OverlayState},
    render::{OverlayRenderer, RenderConfig},
};

use larp_gpu::{GpuHost, GpuHostBuilder, GpuStats, VramStats, PressureLevel};

/// Global overlay state
static OVERLAY: OnceLock<Overlay> = OnceLock::new();

/// Overlay configuration loaded from shared memory
static OVERLAY_CONFIG: OnceLock<OverlayConfig> = OnceLock::new();

/// Overlay configuration structure
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayConfig {
    pub enabled: bool,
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

/// Overlay theme
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u32)]
pub enum OverlayTheme {
    Dark = 0,
    Light = 1,
    AMD = 2,      // AMD red/black theme
    HighContrast = 3,
}

impl Default for OverlayTheme {
    fn default() -> Self {
        OverlayTheme::AMD
    }
}

/// Hotkey configuration
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
            toggle_overlay: HotkeyDef { vk: VIRTUAL_KEY(0x70), modifiers: MOD_SHIFT },       // Shift+F1
            toggle_fsr: HotkeyDef { vk: VIRTUAL_KEY(0x71), modifiers: MOD_SHIFT },           // Shift+F2
            toggle_afmf: HotkeyDef { vk: VIRTUAL_KEY(0x72), modifiers: MOD_SHIFT },          // Shift+F3
            toggle_anti_lag_plus: HotkeyDef { vk: VIRTUAL_KEY(0x73), modifiers: MOD_SHIFT }, // Shift+F4
            toggle_boost: HotkeyDef { vk: VIRTUAL_KEY(0x74), modifiers: MOD_SHIFT },         // Shift+F5
            toggle_chill: HotkeyDef { vk: VIRTUAL_KEY(0x75), modifiers: MOD_SHIFT },         // Shift+F6
            toggle_rsr: HotkeyDef { vk: VIRTUAL_KEY(0x76), modifiers: MOD_SHIFT },           // Shift+F7
            show_sam: HotkeyDef { vk: VIRTUAL_KEY(0x77), modifiers: MOD_SHIFT },             // Shift+F8
            show_vram: HotkeyDef { vk: VIRTUAL_KEY(0x78), modifiers: MOD_SHIFT },            // Shift+F9
            show_perf_graph: HotkeyDef { vk: VIRTUAL_KEY(0x79), modifiers: MOD_SHIFT },      // Shift+F10
            show_settings: HotkeyDef { vk: VIRTUAL_KEY(0x7A), modifiers: MOD_SHIFT },        // Shift+F11
            screenshot: HotkeyDef { vk: VIRTUAL_KEY(0x7B), modifiers: MOD_SHIFT },           // Shift+F12
        }
    }
}

/// Individual hotkey definition
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyDef {
    pub vk: VIRTUAL_KEY,
    pub modifiers: u32,
}

/// Per-game profile
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FanCurvePoint {
    pub temp: u16,
    pub fan_speed: u8,
}

/// Main overlay struct
pub struct Overlay {
    device: Option<ID3D12Device>,
    command_queue: Option<ID3D12CommandQueue>,
    swap_chain: Option<IDXGISwapChain3>,
    imgui_context: Option<ImGuiContext>,
    renderer: Option<OverlayRenderer>,
    hotkey_manager: Option<HotkeyManager>,
    ipc: Option<OverlayIpc>,
    gpu_host: Option<Arc<Mutex<GpuHost>>>,

    // State
    initialized: AtomicBool,
    visible: AtomicBool,
    should_shutdown: AtomicBool,
    frame_count: AtomicU32,
    last_frame_time: RwLock<Instant>,
    frame_times: RwLock<Vec<f32>>,

    // Performance metrics
    current_fps: RwLock<f32>,
    current_frame_time: RwLock<f32>,
    min_fps: RwLock<f32>,
    max_fps: RwLock<f32>,
    avg_fps: RwLock<f32>,

    // GPU stats
    gpu_stats: RwLock<Option<GpuStats>>,
    vram_stats: RwLock<Option<VramStats>>,

    // AMD feature states
    fsr_enabled: AtomicBool,
    afmf_enabled: AtomicBool,
    anti_lag_plus_enabled: AtomicBool,
    boost_enabled: AtomicBool,
    chill_enabled: AtomicBool,
    rsr_enabled: AtomicBool,
    sam_enabled: AtomicBool,

    // RDNA 4 specific
    is_rdna4: AtomicBool,
    mesh_shader_stats: RwLock<MeshShaderStats>,
    work_graph_stats: RwLock<WorkGraphStats>,
    fsr4_quality: AtomicBool,
}

/// Mesh shader statistics (RDNA 4)
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshShaderStats {
    pub mesh_shader_invocations: u64,
    pub task_shader_invocations: u64,
    pub primitive_count: u64,
    pub workgroup_count: u64,
    pub mesh_shader_active: bool,
}

/// Work graph statistics (RDNA 4)
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGraphStats {
    pub work_graph_dispatches: u64,
    pub node_launches: u64,
    pub total_work_items: u64,
    pub work_graph_active: bool,
}

impl Overlay {
    /// Get the global overlay instance
    pub fn get() -> Option<&'static Overlay> {
        OVERLAY.get()
    }

    /// Initialize the overlay (called on DLL injection)
    pub fn initialize() -> Result<()> {
        let overlay = Self::new()?;
        OVERLAY.set(overlay).map_err(|_| anyhow::anyhow!("Overlay already initialized"))?;
        Ok(())
    }

    fn new() -> Result<Self> {
        // Load configuration from shared memory
        let config = Self::load_config()?;
        OVERLAY_CONFIG.set(config.clone()).ok();

        // Initialize GPU host
        let gpu_host = GpuHostBuilder::new()
            .enable_vram_management(true)
            .build();
        let gpu_host = Arc::new(Mutex::new(gpu_host));

        // Initialize IPC
        let ipc = OverlayIpc::new(IpcConfig {
            shared_memory_name: format!("LARP_Overlay_{}", unsafe { GetCurrentProcessId() }),
            pipe_name: format!(r"\\.\pipe\LARP_Overlay_{}", unsafe { GetCurrentProcessId() }),
            buffer_size: 64 * 1024,
        })?;

        // Initialize hotkey manager
        let hotkey_manager = HotkeyManager::new(config.hotkeys.clone())?;

        Ok(Self {
            device: None,
            command_queue: None,
            swap_chain: None,
            imgui_context: None,
            renderer: None,
            hotkey_manager: Some(hotkey_manager),
            ipc: Some(ipc),
            gpu_host: Some(gpu_host),

            initialized: AtomicBool::new(false),
            visible: AtomicBool::new(config.enabled),
            should_shutdown: AtomicBool::new(false),
            frame_count: AtomicU32::new(0),
            last_frame_time: RwLock::new(Instant::now()),
            frame_times: RwLock::new(Vec::with_capacity(120)),

            current_fps: RwLock::new(0.0),
            current_frame_time: RwLock::new(0.0),
            min_fps: RwLock::new(f32::MAX),
            max_fps: RwLock::new(0.0),
            avg_fps: RwLock::new(0.0),

            gpu_stats: RwLock::new(None),
            vram_stats: RwLock::new(None),

            fsr_enabled: AtomicBool::new(config.profile.fsr_enabled),
            afmf_enabled: AtomicBool::new(config.profile.afmf_enabled),
            anti_lag_plus_enabled: AtomicBool::new(config.profile.anti_lag_plus_enabled),
            boost_enabled: AtomicBool::new(config.profile.boost_enabled),
            chill_enabled: AtomicBool::new(config.profile.chill_enabled),
            rsr_enabled: AtomicBool::new(config.profile.rsr_enabled),
            sam_enabled: AtomicBool::new(config.profile.sam_enabled),

            is_rdna4: AtomicBool::new(false),
            mesh_shader_stats: RwLock::new(MeshShaderStats::default()),
            work_graph_stats: RwLock::new(WorkGraphStats::default()),
            fsr4_quality: AtomicBool::new(false),
        })
    }

    /// Load configuration from shared memory
    fn load_config() -> Result<OverlayConfig> {
        // Try to read from shared memory first
        let ipc = OverlayIpc::new(IpcConfig {
            shared_memory_name: format!("LARP_Overlay_Config"),
            pipe_name: r"\\.\pipe\LARP_Overlay_Config".to_string(),
            buffer_size: 64 * 1024,
        })?;

        if let Ok(data) = ipc.read_shared_memory() {
            if let Ok(config) = serde_json::from_slice(&data) {
                return Ok(config);
            }
        }

        // Default config
        Ok(OverlayConfig::default())
    }

    /// Hook D3D12 Present
    pub unsafe fn hook_present(
        swap_chain: *mut IDXGISwapChain,
        sync_interval: u32,
        flags: u32,
    ) -> HRESULT {
        let overlay = match OVERLAY.get() {
            Some(o) => o,
            None => {
                // Not initialized, call original
                return Self::call_original_present(swap_chain, sync_interval, flags);
            }
        };

        if overlay.should_shutdown.load(Ordering::Relaxed) {
            return Self::call_original_present(swap_chain, sync_interval, flags);
        }

        // Initialize on first present
        if !overlay.initialized.load(Ordering::Acquire) {
            if let Err(e) = overlay.initialize_d3d12(swap_chain) {
                tracing::error!("Failed to initialize D3D12: {}", e);
                return Self::call_original_present(swap_chain, sync_interval, flags);
            }
            overlay.initialized.store(true, Ordering::Release);
        }

        // Update frame timing
        overlay.update_frame_timing();

        // Poll IPC for messages from host
        overlay.poll_ipc();

        // Poll hotkeys
        overlay.poll_hotkeys();

        // Render overlay if visible
        if overlay.visible.load(Ordering::Acquire) {
            if let Err(e) = overlay.render_overlay() {
                tracing::error!("Overlay render error: {}", e);
            }
        }

        // Call original Present
        Self::call_original_present(swap_chain, sync_interval, flags)
    }

    /// Initialize D3D12 resources
    fn initialize_d3d12(&self, swap_chain_ptr: *mut IDXGISwapChain) -> Result<()> {
        let swap_chain = IDXGISwapChain::from_raw(swap_chain_ptr);
        let swap_chain3 = swap_chain.cast::<IDXGISwapChain3>()?;

        // Get device
        let device: ID3D12Device = unsafe {
            swap_chain3.GetDevice(&ID3D12Device::IID)?
        };

        // Get command queue
        let mut desc = DXGI_SWAP_CHAIN_DESC::default();
        unsafe { swap_chain3.GetDesc(&mut desc)?; }

        // Create ImGui context
        let mut imgui = ImGuiContext::create();
        imgui.set_ini_filename(None);

        // Configure ImGui
        let io = imgui.io_mut();
        io.config_flags |= imgui::ConfigFlags::NAV_ENABLE_GAMEPAD;
        io.config_flags |= imgui::ConfigFlags::NAV_ENABLE_KEYBOARD;
        io.display_size = [1920.0, 1080.0]; // Will be updated per frame

        // Load fonts
        let font_config = FontConfig {
            size_pixels: 16.0,
            ..Default::default()
        };
        io.fonts.add_font(&[FontSource::TtfData {
            data: include_bytes!("../assets/fonts/Roboto-Regular.ttf"),
            size_pixels: 16.0,
            config: Some(font_config),
        }]);

        // Create renderer
        let renderer = OverlayRenderer::new(
            &device,
            &swap_chain3,
            RenderConfig {
                theme: self.get_config().theme,
                scale: self.get_config().scale,
            },
        )?;

        // Store references (using unsafe for mutable access to self)
        let overlay_ptr = self as *const Overlay as *mut Overlay;
        unsafe {
            (*overlay_ptr).device = Some(device);
            (*overlay_ptr).swap_chain = Some(swap_chain3);
            (*overlay_ptr).imgui_context = Some(imgui);
            (*overlay_ptr).renderer = Some(renderer);
        }

        // Initialize GPU host with detected device info
        if let Some(gpu_host) = &self.gpu_host {
            let mut host = gpu_host.lock().unwrap();
            // TODO: Detect actual GPU info
        }

        Ok(())
    }

    /// Update frame timing
    fn update_frame_timing(&self) {
        let now = Instant::now();
        let mut last_time = self.last_frame_time.write();
        let frame_time = now.duration_since(*last_time).as_secs_f32() * 1000.0;
        *last_time = now;

        let fps = 1000.0 / frame_time.max(0.001);

        *self.current_frame_time.write() = frame_time;
        *self.current_fps.write() = fps;

        let mut frame_times = self.frame_times.write();
        frame_times.push(frame_time);
        if frame_times.len() > 120 {
            frame_times.remove(0);
        }

        // Update min/max/avg
        let mut min_fps = self.min_fps.write();
        let mut max_fps = self.max_fps.write();
        let mut avg_fps = self.avg_fps.write();

        *min_fps = min_fps.min(fps);
        *max_fps = max_fps.max(fps);
        *avg_fps = frame_times.iter().sum::<f32>() / frame_times.len() as f32;
    }

    /// Poll IPC for messages from host
    fn poll_ipc(&self) {
        if let Some(ipc) = &self.ipc {
            while let Ok(msg) = ipc.try_recv() {
                self.handle_ipc_message(msg);
            }
        }
    }

    /// Handle IPC message from host
    fn handle_ipc_message(&self, msg: OverlayMessage) {
        match msg {
            OverlayMessage::ConfigUpdate(config) => {
                OVERLAY_CONFIG.set(config).ok();
                // Apply hotkey changes
                if let Some(hotkey_mgr) = &self.hotkey_manager {
                    hotkey_mgr.update_hotkeys(config.hotkeys);
                }
            }
            OverlayMessage::ProfileUpdate(profile) => {
                if let Some(config) = OVERLAY_CONFIG.get_mut() {
                    config.profile = profile;
                }
                // Update feature states
                self.fsr_enabled.store(config.profile.fsr_enabled, Ordering::Relaxed);
                self.afmf_enabled.store(config.profile.afmf_enabled, Ordering::Relaxed);
                self.anti_lag_plus_enabled.store(config.profile.anti_lag_plus_enabled, Ordering::Relaxed);
                self.boost_enabled.store(config.profile.boost_enabled, Ordering::Relaxed);
                self.chill_enabled.store(config.profile.chill_enabled, Ordering::Relaxed);
                self.rsr_enabled.store(config.profile.rsr_enabled, Ordering::Relaxed);
                self.sam_enabled.store(config.profile.sam_enabled, Ordering::Relaxed);
            }
            OverlayMessage::ToggleFeature(feature) => {
                self.toggle_feature(feature);
            }
            OverlayMessage::GpuStatsUpdate(stats) => {
                *self.gpu_stats.write() = Some(stats);
                self.is_rdna4.store(stats.rdna_generation == Some(larp_gpu::RdnaGeneration::Rdna4), Ordering::Relaxed);
            }
            OverlayMessage::VramStatsUpdate(stats) => {
                *self.vram_stats.write() = Some(stats);
            }
            OverlayMessage::MeshShaderStatsUpdate(stats) => {
                *self.mesh_shader_stats.write() = stats;
            }
            OverlayMessage::WorkGraphStatsUpdate(stats) => {
                *self.work_graph_stats.write() = stats;
            }
            OverlayMessage::Fsr4QualityUpdate(enabled) => {
                self.fsr4_quality.store(enabled, Ordering::Relaxed);
            }
            OverlayMessage::ShowOverlay => {
                self.visible.store(true, Ordering::Relaxed);
            }
            OverlayMessage::HideOverlay => {
                self.visible.store(false, Ordering::Relaxed);
            }
            OverlayMessage::Shutdown => {
                self.should_shutdown.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Poll global hotkeys
    fn poll_hotkeys(&self) {
        if let Some(hotkey_mgr) = &self.hotkey_manager {
            while let Some(action) = hotkey_mgr.poll() {
                self.handle_hotkey_action(action);
            }
        }
    }

    /// Handle hotkey action
    fn handle_hotkey_action(&self, action: HotkeyAction) {
        match action {
            HotkeyAction::ToggleOverlay => {
                let new_state = !self.visible.load(Ordering::Acquire);
                self.visible.store(new_state, Ordering::Release);
                self.send_state_update();
            }
            HotkeyAction::ToggleFsr => {
                self.toggle_feature(AmdFeature::Fsr);
            }
            HotkeyAction::ToggleAfmf => {
                self.toggle_feature(AmdFeature::Afmf);
            }
            HotkeyAction::ToggleAntiLagPlus => {
                self.toggle_feature(AmdFeature::AntiLagPlus);
            }
            HotkeyAction::ToggleBoost => {
                self.toggle_feature(AmdFeature::Boost);
            }
            HotkeyAction::ToggleChill => {
                self.toggle_feature(AmdFeature::Chill);
            }
            HotkeyAction::ToggleRsr => {
                self.toggle_feature(AmdFeature::Rsr);
            }
            HotkeyAction::ShowSam => {
                self.toggle_feature(AmdFeature::Sam);
            }
            HotkeyAction::ShowVram => {
                let config = self.get_config_mut();
                config.show_vram = !config.show_vram;
            }
            HotkeyAction::ShowPerfGraph => {
                let config = self.get_config_mut();
                config.show_performance = !config.show_performance;
            }
            HotkeyAction::ShowSettings => {
                let config = self.get_config_mut();
                config.show_amd_toggles = !config.show_amd_toggles;
                config.show_profile_selector = !config.show_profile_selector;
            }
            HotkeyAction::Screenshot => {
                self.take_screenshot();
            }
        }
    }

    /// Toggle AMD feature
    fn toggle_feature(&self, feature: AmdFeature) {
        let new_state = match feature {
            AmdFeature::Fsr => !self.fsr_enabled.load(Ordering::Acquire),
            AmdFeature::Afmf => !self.afmf_enabled.load(Ordering::Acquire),
            AmdFeature::AntiLagPlus => !self.anti_lag_plus_enabled.load(Ordering::Acquire),
            AmdFeature::Boost => !self.boost_enabled.load(Ordering::Acquire),
            AmdFeature::Chill => !self.chill_enabled.load(Ordering::Acquire),
            AmdFeature::Rsr => !self.rsr_enabled.load(Ordering::Acquire),
            AmdFeature::Sam => !self.sam_enabled.load(Ordering::Acquire),
        };

        match feature {
            AmdFeature::Fsr => self.fsr_enabled.store(new_state, Ordering::Release),
            AmdFeature::Afmf => self.afmf_enabled.store(new_state, Ordering::Release),
            AmdFeature::AntiLagPlus => self.anti_lag_plus_enabled.store(new_state, Ordering::Release),
            AmdFeature::Boost => self.boost_enabled.store(new_state, Ordering::Release),
            AmdFeature::Chill => self.chill_enabled.store(new_state, Ordering::Release),
            AmdFeature::Rsr => self.rsr_enabled.store(new_state, Ordering::Release),
            AmdFeature::Sam => self.sam_enabled.store(new_state, Ordering::Release),
        }

        // Update profile
        if let Some(config) = OVERLAY_CONFIG.get_mut() {
            match feature {
                AmdFeature::Fsr => config.profile.fsr_enabled = new_state,
                AmdFeature::Afmf => config.profile.afmf_enabled = new_state,
                AmdFeature::AntiLagPlus => config.profile.anti_lag_plus_enabled = new_state,
                AmdFeature::Boost => config.profile.boost_enabled = new_state,
                AmdFeature::Chill => config.profile.chill_enabled = new_state,
                AmdFeature::Rsr => config.profile.rsr_enabled = new_state,
                AmdFeature::Sam => config.profile.sam_enabled = new_state,
            }
        }

        // Send to host
        self.send_state_update();
    }

    /// Render the overlay
    fn render_overlay(&self) -> Result<()> {
        let imgui = self.imgui_context.as_ref().ok_or_else(|| anyhow::anyhow!("ImGui not initialized"))?;
        let renderer = self.renderer.as_ref().ok_or_else(|| anyhow::anyhow!("Renderer not initialized"))?;
        let swap_chain = self.swap_chain.as_ref().ok_or_else(|| anyhow::anyhow!("Swap chain not initialized"))?;
        let device = self.device.as_ref().ok_or_else(|| anyhow::anyhow!("Device not initialized"))?;

        // Get back buffer
        let back_buffer: ID3D12Resource = unsafe {
            swap_chain.GetBuffer(0, &ID3D12Resource::IID)?
        };

        // Get frame size
        let mut rect = RECT::default();
        unsafe {
            let hwnd = swap_chain.GetDesc()?.OutputWindow;
            windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect)?;
        }
        let width = (rect.right - rect.left) as f32;
        let height = (rect.bottom - rect.top) as f32;

        // Update ImGui display size
        let io = imgui.io_mut();
        io.display_size = [width, height];
        io.display_framebuffer_scale = [1.0, 1.0];

        // New frame
        let ui = imgui.new_frame();

        // Render panels
        let config = self.get_config();
        if config.show_performance {
            self.render_performance_panel(&ui);
        }
        if config.show_amd_toggles {
            self.render_amd_toggles_panel(&ui);
        }
        if config.show_vram {
            self.render_vram_panel(&ui);
        }
        if config.show_clocks {
            self.render_clocks_panel(&ui);
        }
        if config.show_profile_selector {
            self.render_profile_selector(&ui);
        }

        // Render with overlay renderer
        renderer.render(&device, &back_buffer, &ui)?;

        Ok(())
    }

    /// Render performance panel (FPS/frametime graph)
    fn render_performance_panel(&self, ui: &imgui::Ui) {
        let config = self.get_config();
        let fps = *self.current_fps.read();
        let frame_time = *self.current_frame_time.read();
        let min_fps = *self.min_fps.read();
        let max_fps = *self.max_fps.read();
        let avg_fps = *self.avg_fps.read();
        let frame_times = self.frame_times.read();

        imgui::Window::new("Performance")
            .position([config.position_x, config.position_y], imgui::Condition::FirstUseEver)
            .size([300.0, 200.0], imgui::Condition::FirstUseEver)
            .build(ui, || {
                ui.text(format!("FPS: {:.1}", fps));
                ui.text(format!("Frame Time: {:.2} ms", frame_time));
                ui.text(format!("Min: {:.1} | Max: {:.1} | Avg: {:.1}", min_fps, max_fps, avg_fps));

                // Frametime graph
                if !frame_times.is_empty() {
                    let values: Vec<f32> = frame_times.iter().map(|&t| t).collect();
                    imgui::PlotLines::new("##frametime")
                        .values(&values)
                        .scale_min(0.0)
                        .scale_max(50.0)
                        .graph_size([280.0, 80.0])
                        .build(ui);
                }
            });
    }

    /// Render AMD Quick Toggles panel
    fn render_amd_toggles_panel(&self, ui: &imgui::Ui) {
        let config = self.get_config();

        imgui::Window::new("AMD Quick Toggles")
            .position([config.position_x + 320.0, config.position_y], imgui::Condition::FirstUseEver)
            .size([280.0, 350.0], imgui::Condition::FirstUseEver)
            .build(ui, || {
                // FSR
                let mut fsr = self.fsr_enabled.load(Ordering::Acquire);
                if ui.checkbox("FSR 4 / FSR 3", &mut fsr) {
                    self.fsr_enabled.store(fsr, Ordering::Release);
                    self.send_state_update();
                }
                if fsr {
                    ui.same_line();
                    ui.text("(Shift+F2)");
                }

                // AFMF
                let mut afmf = self.afmf_enabled.load(Ordering::Acquire);
                if ui.checkbox("AFMF 2 / AFMF", &mut afmf) {
                    self.afmf_enabled.store(afmf, Ordering::Release);
                    self.send_state_update();
                }
                if afmf {
                    ui.same_line();
                    ui.text("(Shift+F3)");
                }

                // Anti-Lag+
                let mut anti_lag = self.anti_lag_plus_enabled.load(Ordering::Acquire);
                if ui.checkbox("Anti-Lag+", &mut anti_lag) {
                    self.anti_lag_plus_enabled.store(anti_lag, Ordering::Release);
                    self.send_state_update();
                }
                if anti_lag {
                    ui.same_line();
                    ui.text("(Shift+F4)");
                }

                // Boost
                let mut boost = self.boost_enabled.load(Ordering::Acquire);
                if ui.checkbox("Radeon Boost", &mut boost) {
                    self.boost_enabled.store(boost, Ordering::Release);
                    self.send_state_update();
                }
                if boost {
                    ui.same_line();
                    ui.text("(Shift+F5)");
                }

                // Chill
                let mut chill = self.chill_enabled.load(Ordering::Acquire);
                if ui.checkbox("Radeon Chill", &mut chill) {
                    self.chill_enabled.store(chill, Ordering::Release);
                    self.send_state_update();
                }
                if chill {
                    ui.same_line();
                    ui.text("(Shift+F6)");
                }

                // RSR
                let mut rsr = self.rsr_enabled.load(Ordering::Acquire);
                if ui.checkbox("Radeon Super Resolution", &mut rsr) {
                    self.rsr_enabled.store(rsr, Ordering::Release);
                    self.send_state_update();
                }
                if rsr {
                    ui.same_line();
                    ui.text("(Shift+F7)");
                }

                // SAM
                let mut sam = self.sam_enabled.load(Ordering::Acquire);
                if ui.checkbox("Smart Access Memory (SAM)", &mut sam) {
                    self.sam_enabled.store(sam, Ordering::Release);
                    self.send_state_update();
                }
                if sam {
                    ui.same_line();
                    ui.text("(Shift+F8)");
                }

                ui.separator();

                // RDNA 4 specific
                if self.is_rdna4.load(Ordering::Acquire) {
                    ui.text_colored([1.0, 0.4, 0.0, 1.0], "RDNA 4 Features:");

                    let fsr4 = self.fsr4_quality.load(Ordering::Acquire);
                    ui.text(format!("FSR 4 Quality: {}", if fsr4 { "Native" } else { "Standard" }));

                    let mesh = self.mesh_shader_stats.read();
                    if mesh.mesh_shader_active {
                        ui.text(format!("Mesh Shaders: {} invocations", mesh.mesh_shader_invocations));
                        ui.text(format!("Task Shaders: {} invocations", mesh.task_shader_invocations));
                    }

                    let wg = self.work_graph_stats.read();
                    if wg.work_graph_active {
                        ui.text(format!("Work Graphs: {} dispatches", wg.work_graph_dispatches));
                    }
                }
            });
    }

    /// Render VRAM panel
    fn render_vram_panel(&self, ui: &imgui::Ui) {
        let config = self.get_config();
        let vram_stats = self.vram_stats.read();

        imgui::Window::new("VRAM Usage")
            .position([config.position_x, config.position_y + 220.0], imgui::Condition::FirstUseEver)
            .size([300.0, 180.0], imgui::Condition::FirstUseEver)
            .build(ui, || {
                if let Some(stats) = vram_stats.as_ref() {
                    let used_gb = stats.used_vram as f32 / (1024.0 * 1024.0 * 1024.0);
                    let total_gb = stats.total_vram as f32 / (1024.0 * 1024.0 * 1024.0);
                    let free_gb = stats.free_vram as f32 / (1024.0 * 1024.0 * 1024.0);

                    ui.text(format!("Used: {:.2} GB / {:.2} GB", used_gb, total_gb));
                    ui.text(format!("Free: {:.2} GB", free_gb));
                    ui.text(format!("Usage: {:.1}%", stats.usage_percent));

                    // Pressure level with color
                    let pressure_color = match stats.pressure_level {
                        PressureLevel::Normal => [0.0, 1.0, 0.0, 1.0],
                        PressureLevel::Warning => [1.0, 1.0, 0.0, 1.0],
                        PressureLevel::Critical => [1.0, 0.5, 0.0, 1.0],
                        PressureLevel::OOM => [1.0, 0.0, 0.0, 1.0],
                    };
                    ui.text_colored(pressure_color, format!("Pressure: {:?}", stats.pressure_level));

                    // VRAM bar
                    let bar_width = 280.0;
                    let usage = stats.usage_percent / 100.0;
                    ui.progress_bar(usage as f32, [bar_width, 20.0], format!("{:.1}%", stats.usage_percent));

                    ui.separator();
                    ui.text(format!("Allocations: {}", stats.allocation_count));
                    ui.text(format!("Largest Free Block: {:.2} MB", stats.largest_free_block as f32 / (1024.0 * 1024.0)));
                    ui.text(format!("Fragmentation: {:.1}%", stats.fragmentation_ratio * 100.0));

                    // By type
                    if !stats.vram_by_type.is_empty() {
                        ui.separator();
                        ui.text("By Type:");
                        for (type_name, bytes) in &stats.vram_by_type {
                            ui.text(format!("  {}: {:.2} MB", type_name, *bytes as f32 / (1024.0 * 1024.0)));
                        }
                    }
                } else {
                    ui.text("VRAM stats not available");
                }
            });
    }

    /// Render GPU clocks/temps panel
    fn render_clocks_panel(&self, ui: &imgui::Ui) {
        let config = self.get_config();
        let gpu_stats = self.gpu_stats.read();

        imgui::Window::new("GPU Clocks & Temps")
            .position([config.position_x + 320.0, config.position_y + 370.0], imgui::Condition::FirstUseEver)
            .size([280.0, 180.0], imgui::Condition::FirstUseEver)
            .build(ui, || {
                if let Some(stats) = gpu_stats.as_ref() {
                    ui.text(format!("GPU: {}", stats.device_name));
                    ui.text(format!("Vendor: {:?}", stats.vendor));
                    if let Some(rdna) = stats.rdna_generation {
                        ui.text(format!("RDNA Gen: {}", rdna as u8));
                    }
                    ui.text(format!("Resizable BAR: {}", if stats.has_resizable_bar { "Yes" } else { "No" }));

                    // Note: Actual clock/temp reading would need ADL/ROCm/NVAPI
                    // For now showing placeholder
                    ui.separator();
                    ui.text_colored([0.7, 0.7, 0.7, 1.0], "Clock/Temp monitoring requires");
                    ui.text_colored([0.7, 0.7, 0.7, 1.0], "ADL/ROCm integration (TODO)");
                } else {
                    ui.text("GPU stats not available");
                }
            });
    }

    /// Render profile selector
    fn render_profile_selector(&self, ui: &imgui::Ui) {
        let config = self.get_config();

        imgui::Window::new("Game Profile")
            .position([config.position_x, config.position_y + 420.0], imgui::Condition::FirstUseEver)
            .size([600.0, 200.0], imgui::Condition::FirstUseEver)
            .build(ui, || {
                let profile = &config.profile;
                ui.text(format!("Game: {}", profile.game_name));
                ui.text(format!("Exe: {}", profile.game_exe));
                ui.separator();

                ui.text("FSR:");
                ui.same_line();
                ui.text(if profile.fsr_enabled { "ON" } else { "OFF" });
                ui.same_line();
                ui.text(format!("Mode: {}", profile.fsr_mode));
                ui.same_line();
                ui.text(format!("Sharpness: {:.1}", profile.fsr_sharpness));

                ui.text("AFMF:");
                ui.same_line();
                ui.text(if profile.afmf_enabled { "ON" } else { "OFF" });
                ui.same_line();
                ui.text(format!("Mode: {}", profile.afmf_mode));

                ui.text("Anti-Lag+:");
                ui.same_line();
                ui.text(if profile.anti_lag_plus_enabled { "ON" } else { "OFF" });
                ui.same_line();
                ui.text(format!("Mode: {}", profile.anti_lag_plus_mode));

                ui.text("Boost:");
                ui.same_line();
                ui.text(if profile.boost_enabled { "ON" } else { "OFF" });

                ui.text("Chill:");
                ui.same_line();
                ui.text(if profile.chill_enabled { "ON" } else { "OFF" });
                ui.same_line();
                ui.text(format!("{} - {} FPS", profile.chill_min_fps, profile.chill_max_fps));

                ui.text("RSR:");
                ui.same_line();
                ui.text(if profile.rsr_enabled { "ON" } else { "OFF" });

                ui.text("SAM:");
                ui.same_line();
                ui.text(if profile.sam_enabled { "ON" } else { "OFF" });

                ui.separator();
                ui.text("GPU Tuning:");
                ui.text(format!("  Power Limit: {}%", profile.gpu_tuning.power_limit));
                ui.text(format!("  Temp Limit: {}°C", profile.gpu_tuning.temp_limit));
                ui.text(format!("  Voltage Offset: {}mV", profile.gpu_tuning.voltage_offset));
                ui.text(format!("  Clock Offset: {}MHz", profile.gpu_tuning.clock_offset));
                ui.text(format!("  Mem Clock Offset: {}MHz", profile.gpu_tuning.memory_clock_offset));
            });
    }

    /// Take screenshot
    fn take_screenshot(&self) {
        // TODO: Implement screenshot capture
        tracing::info!("Screenshot requested");
    }

    /// Send state update to host
    fn send_state_update(&self) {
        if let Some(ipc) = &self.ipc {
            let config = self.get_config();
            let state = OverlayState {
                visible: self.visible.load(Ordering::Acquire),
                fps: *self.current_fps.read(),
                frame_time: *self.current_frame_time.read(),
                fsr_enabled: self.fsr_enabled.load(Ordering::Acquire),
                afmf_enabled: self.afmf_enabled.load(Ordering::Acquire),
                anti_lag_plus_enabled: self.anti_lag_plus_enabled.load(Ordering::Acquire),
                boost_enabled: self.boost_enabled.load(Ordering::Acquire),
                chill_enabled: self.chill_enabled.load(Ordering::Acquire),
                rsr_enabled: self.rsr_enabled.load(Ordering::Acquire),
                sam_enabled: self.sam_enabled.load(Ordering::Acquire),
                profile: config.profile.clone(),
            };
            let _ = ipc.send_state(state);
        }
    }

    /// Get current config (read-only)
    fn get_config(&self) -> OverlayConfig {
        OVERLAY_CONFIG.get().cloned().unwrap_or_default()
    }

    /// Get current config (mutable)
    fn get_config_mut(&self) -> &'static mut OverlayConfig {
        // This is unsafe but we control the access
        OVERLAY_CONFIG.get_mut().expect("Config not initialized")
    }

    /// Call original Present function
    fn call_original_present(
        swap_chain: *mut IDXGISwapChain,
        sync_interval: u32,
        flags: u32,
    ) -> HRESULT {
        // In a real implementation, this would call the original Present
        // via a trampoline or detour. For now, return S_OK.
        HRESULT(0)
    }

    /// Shutdown the overlay
    pub fn shutdown(&self) {
        self.should_shutdown.store(true, Ordering::Relaxed);

        if let Some(hotkey_mgr) = &self.hotkey_manager {
            hotkey_mgr.unregister_all();
        }

        if let Some(ipc) = &self.ipc {
            ipc.close();
        }

        if let Some(gpu_host) = &self.gpu_host {
            let mut host = gpu_host.lock().unwrap();
            host.shutdown();
        }
    }
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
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

/// AMD feature enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmdFeature {
    Fsr,
    Afmf,
    AntiLagPlus,
    Boost,
    Chill,
    Rsr,
    Sam,
}

/// DLL entry point
#[no_mangle]
pub unsafe extern "system" fn DllMain(
    _hinst_dll: windows::Win32::Foundation::HINSTANCE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    match fdw_reason {
        1 => { // DLL_PROCESS_ATTACH
            // Initialize overlay in a separate thread to avoid loader lock
            thread::spawn(|| {
                if let Err(e) = Overlay::initialize() {
                    tracing::error!("Failed to initialize overlay: {}", e);
                }
            });
        }
        0 => { // DLL_PROCESS_DETACH
            if let Some(overlay) = OVERLAY.get() {
                overlay.shutdown();
            }
        }
        _ => {}
    }
    TRUE
}

/// Export for hook injection
#[no_mangle]
pub unsafe extern "system" fn LARP_Overlay_Present(
    swap_chain: *mut IDXGISwapChain,
    sync_interval: u32,
    flags: u32,
) -> HRESULT {
    Overlay::hook_present(swap_chain, sync_interval, flags)
}

/// Get overlay version
#[no_mangle]
pub extern "C" fn LARP_Overlay_Version() -> u32 {
    0x00010000 // 1.0.0
}

/// Check if overlay is initialized
#[no_mangle]
pub extern "C" fn LARP_Overlay_IsInitialized() -> bool {
    OVERLAY.get().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = OverlayConfig::default();
        assert!(config.enabled);
        assert_eq!(config.hotkeys.toggle_overlay.vk.0, 0x70); // F1
        assert_eq!(config.hotkeys.toggle_overlay.modifiers, MOD_SHIFT.0);
    }

    #[test]
    fn test_hotkey_defs() {
        let hotkeys = OverlayHotkeys::default();
        assert_eq!(hotkeys.toggle_fsr.vk.0, 0x71); // F2
        assert_eq!(hotkeys.toggle_afmf.vk.0, 0x72); // F3
        assert_eq!(hotkeys.toggle_anti_lag_plus.vk.0, 0x73); // F4
        assert_eq!(hotkeys.toggle_boost.vk.0, 0x74); // F5
        assert_eq!(hotkeys.toggle_chill.vk.0, 0x75); // F6
        assert_eq!(hotkeys.toggle_rsr.vk.0, 0x76); // F7
        assert_eq!(hotkeys.show_sam.vk.0, 0x77); // F8
        assert_eq!(hotkeys.show_vram.vk.0, 0x78); // F9
        assert_eq!(hotkeys.show_perf_graph.vk.0, 0x79); // F10
        assert_eq!(hotkeys.show_settings.vk.0, 0x7A); // F11
        assert_eq!(hotkeys.screenshot.vk.0, 0x7B); // F12
    }
}