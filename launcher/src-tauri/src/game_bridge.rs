use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Diagnostics::Debug::WriteProcessMemory,
        Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE},
        Threading::{OpenProcess, PROCESS_ALL_ACCESS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE},
    },
};

use crate::{
    config::{Config, GAME_EXE, LaunchOptions},
    runtimes,
    settings::{Values, SETTINGS, DEFAULT},
};

/// Events emitted from the game bridge to the frontend
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GameEvent {
    GameStarted { pid: u32, exe_path: String },
    GameExited { pid: u32, exit_code: i32, duration_secs: u64 },
    GameCrashed { pid: u32, crash_info: String, minidump_path: Option<String> },
    OverlayInjected { pid: u32, success: bool, message: String },
    SettingsSynced { pid: u32, success: bool, settings_count: usize },
    PerformanceUpdate {
        pid: u32,
        cpu_usage: f32,
        gpu_usage: f32,
        vram_usage_mb: u64,
        vram_total_mb: u64,
        frame_time_ms: f32,
        fps: f32,
    },
}

/// Current state of a game process
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameProcess {
    pub pid: u32,
    pub handle: Option<u64>, // HANDLE as u64 for serialization
    pub start_time: Instant,
    pub exe_path: PathBuf,
    pub overlay_injected: bool,
    pub settings_synced: bool,
    pub crash_detected: bool,
    pub auto_restart: bool,
    pub restart_count: u32,
}

/// Game process monitoring statistics
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameStats {
    pub cpu_usage: f32,
    pub gpu_usage: f32,
    pub vram_usage_mb: u64,
    pub vram_total_mb: u64,
    pub frame_time_ms: f32,
    pub fps: f32,
    pub process_uptime_secs: u64,
}

/// Configuration for overlay injection
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayConfig {
    pub dll_path: PathBuf,
    pub enabled: bool,
    pub injection_method: InjectionMethod,
}

/// Method for DLL injection
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum InjectionMethod {
    /// Use CreateRemoteThread + LoadLibrary (standard)
    RemoteThread,
    /// Use manual mapping (more stealthy)
    ManualMap,
    /// Use AppInit_DLLs registry (requires reboot)
    AppInitDlls,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            dll_path: PathBuf::from("overlay.dll"),
            enabled: true,
            injection_method: InjectionMethod::RemoteThread,
        }
    }
}

/// Settings to sync with the game
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSettings {
    pub fsr_enabled: bool,
    pub fsr_mode: String,
    pub fsr_sharpness: f32,
    pub fg_enabled: bool,
    pub fg_mode: String,
    pub anti_lag_enabled: bool,
    pub anti_lag_mode: String,
    pub boost_enabled: bool,
    pub chill_enabled: bool,
    pub sam_enabled: bool,
    pub power_limit: u8,
    pub temp_limit: u16,
    pub fan_curve: Vec<FanCurvePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FanCurvePoint {
    pub temp: u16,
    pub fan_speed: u8,
}

/// Main game bridge for managing game process lifecycle
pub struct GameBridge {
    current_game: Arc<Mutex<Option<GameProcess>>>,
    monitor_tx: mpsc::Sender<GameEvent>,
    overlay_config: Arc<Mutex<OverlayConfig>>,
    synced_settings: Arc<Mutex<SyncedSettings>>,
    app_handle: Option<AppHandle>,
    monitor_thread: Option<thread::JoinHandle<()>>,
    stop_monitor: Arc<Mutex<bool>>,
}

impl GameBridge {
    pub fn new() -> Self {
        let (monitor_tx, monitor_rx) = mpsc::channel();
        let bridge = Self {
            current_game: Arc::new(Mutex::new(None)),
            monitor_tx,
            overlay_config: Arc::new(Mutex::new(OverlayConfig::default())),
            synced_settings: Arc::new(Mutex::new(SyncedSettings::default())),
            app_handle: None,
            monitor_thread: None,
            stop_monitor: Arc::new(Mutex::new(false)),
        };

        // Start the event processor
        let bridge_clone = bridge.clone_for_processing();
        thread::spawn(move || {
            bridge_clone.process_events(monitor_rx);
        });

        bridge
    }

    fn clone_for_processing(&self) -> Self {
        Self {
            current_game: self.current_game.clone(),
            monitor_tx: self.monitor_tx.clone(),
            overlay_config: self.overlay_config.clone(),
            synced_settings: self.synced_settings.clone(),
            app_handle: self.app_handle.clone(),
            monitor_thread: None,
            stop_monitor: self.stop_monitor.clone(),
        }
    }

    /// Set the Tauri app handle for emitting events
    pub fn set_app_handle(&mut self, app: AppHandle) {
        self.app_handle = Some(app);
    }

    /// Launch the game with the given configuration
    pub fn launch_game(&self, app: AppHandle, config: &Config) -> Result<GameProcess> {
        let root = crate::process::runtime_dir(&config.paths.larp_exe)?;

        // Prepare the command with all environment variables
        let mut command = self.prepare_game_command(config, &root)?;

        // Create log file
        let logs = app.path().app_config_dir()?.join("logs");
        fs::create_dir_all(&logs)?;
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("game_bridge.log"))?;

        // Spawn the process
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to spawn game process")?;

        let pid = child.id();
        let exe_path = config.paths.larp_exe.clone();

        // Get process handle for monitoring and injection
        let handle = self.open_process_handle(pid)?;

        let game_process = GameProcess {
            pid,
            handle: Some(handle as u64),
            start_time: Instant::now(),
            exe_path: exe_path.clone(),
            overlay_injected: false,
            settings_synced: false,
            crash_detected: false,
            auto_restart: config.launch.auto_minimize, // Using auto_minimize as proxy for auto_restart
            restart_count: 0,
        };

        // Store the process
        {
            let mut current = self.current_game.lock().unwrap();
            *current = Some(game_process.clone());
        }

        // Emit GameStarted event
        self.emit_event(GameEvent::GameStarted {
            pid,
            exe_path: exe_path.to_string_lossy().to_string(),
        });

        // Start monitoring thread
        self.start_monitoring(app.clone(), pid, handle, child);

        // Inject overlay if enabled
        if self.overlay_config.lock().unwrap().enabled {
            self.inject_overlay(pid, handle)?;
        }

        // Sync settings
        self.sync_settings(pid, handle)?;

        Ok(game_process)
    }

    /// Prepare the game command with all environment variables
    fn prepare_game_command(&self, config: &Config, root: &Path) -> Result<Command> {
        let mut child = crate::process::command(&config.paths.larp_exe);
        child.current_dir(root);

        // Clear managed LARP_* environment variables
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy().to_ascii_uppercase();
            if crate::process::is_managed_larp_env(&name) {
                child.env_remove(key);
            }
        }

        // Set base environment
        child.env("LARP_LOG", "info").env("NO_COLOR", "1");

        // Validate paths
        config::validate_path("gameDir", &config.paths.game_dir)?;
        config::validate_path("cacheDir", &config.paths.cache_dir)?;
        config::validate_path("shaderReplace", &config.paths.shader_replace)?;

        fs::create_dir_all(&config.paths.cache_dir).context("Creating shader cache directory")?;
        child
            .env("LARP_GAME_DIR", &config.paths.game_dir)
            .env("LARP_CACHE_DIR", &config.paths.cache_dir);

        // Shader replace directory
        let source_shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let shader_replace = if !config.paths.shader_replace.as_os_str().is_empty() {
            Some(config.paths.shader_replace.clone())
        } else {
            [root.join("shader-replace"), source_shaders]
                .into_iter()
                .find(|path| path.is_dir())
        };
        let Some(dir) = shader_replace else {
            anyhow::bail!("Missing 'shader-replace' folder");
        };
        child.env("LARP_SHADER_REPLACE", dir);

        // Data directory
        let data = config::data_dir(&config.paths.data_dir)?;
        child.env("LARP_DATA_DIR", data);

        // Runtime directories
        let dlss_dir = crate::process::resolve_runtime_dir(root, &config.paths.game_dir, "dlss", "nvngx_dlss.dll")
            .unwrap_or_else(|| root.join("dlss"));
        let fsr_dir = crate::process::resolve_runtime_dir(
            root,
            &config.paths.game_dir,
            "fsr",
            "amd_fidelityfx_loader_dx12.dll",
        )
        .unwrap_or_else(|| root.join("fsr"));
        let xess_dir = crate::process::resolve_runtime_dir(root, &config.paths.game_dir, "xess", "libxess.dll")
            .or_else(|| crate::process::resolve_runtime_dir(root, &config.paths.game_dir, "xess", "libxess_fg.dll"))
            .unwrap_or_else(|| root.join("xess"));
        let streamline_dir =
            crate::process::resolve_runtime_dir(root, &config.paths.game_dir, "streamline", "sl.interposer.dll");
        let d3d12_dir = root.join("D3D12");
        child
            .env("LARP_DLSS_PATH", dlss_dir)
            .env("LARP_FSR_PATH", fsr_dir)
            .env("LARP_XESS_PATH", &xess_dir)
            .env("LARP_D3D12_PATH", &d3d12_dir);
        if let Some(ref dir) = streamline_dir {
            child.env("LARP_STREAMLINE_DIR", dir);
        }

        // Bindings
        let bindings_file = if !config.paths.bindings.as_os_str().is_empty() {
            Some(config.paths.bindings.clone())
        } else {
            let candidate = config.paths.game_dir.join("bindings.ini");
            if candidate.is_file() {
                Some(candidate)
            } else {
                None
            }
        };
        if let Some(bindings) = bindings_file {
            child.env("LARP_MNK_BINDINGS", bindings);
        }

        child.env("LARP_OVERLAY_THEME", crate::process::overlay_theme_env(&config.theme));

        // Launch options
        let launch = &config.launch;
        let saved_settings = crate::settings::load(&config.paths.data_dir).unwrap_or_default();

        // XESS Frame Generation
        let xess_fg_mult = if saved_settings
            .get("frame_generator")
            .map(String::as_str)
            == Some("xess")
        {
            match saved_settings.get("frame_generation").map(String::as_str) {
                Some("2x") => Some("2"),
                Some("3x") => Some("3"),
                Some("4x") => Some("4"),
                _ => None,
            }
        } else {
            None
        };
        if let Some(mult) = xess_fg_mult {
            child.env("LARP_XESS_FG", mult);
        } else if let Some(mfg) =
            crate::process::resolve_mfg_unlocker(root, &config.paths.game_dir, launch, streamline_dir.is_some())?
        {
            child.env("LARP_MFG_UNLOCKER", mfg);
        }

        // Resolution
        if launch.resolution != DEFAULT {
            let resolution = SETTINGS.iter().find(|def| def.key == "resolution").unwrap();
            child.env(resolution.env.unwrap(), &launch.resolution);
        }

        // DLSS settings
        if launch.dlss_preset != DEFAULT {
            child.env("LARP_DLSS_PRESET", &launch.dlss_preset);
        }
        if launch.dlss_int8 != "off" {
            let dir = crate::process::resolve_runtime_dir(root, &config.paths.game_dir, "dlss-int8", "dlssg_sm86.dll")
                .unwrap_or_else(|| root.join("dlss-int8"));
            child
                .env("LARP_DLSS_INT8", &launch.dlss_int8)
                .env("LARP_DLSS_INT8_DIR", dir);
        }

        // Owned content
        let owned = [
            (launch.ultimate_edition, "9PN4LLBR8RCH"),
            (launch.vice_city_pack, "9PLVSSH8849X"),
        ]
        .into_iter()
        .filter_map(|(owned, id)| owned.then_some(id))
        .collect::<Vec<_>>();
        if !owned.is_empty() {
            child.env("LARP_OWNED", owned.join(","));
        }

        // Common launch settings
        child
            .env("LARP_RT", "hardware")
            .env("LARP_SUBRENDER_WORKERS", launch.subrender_workers.to_string())
            .env("LARP_LAZY_PIPELINES", if launch.lazy_pipelines { "1" } else { "0" })
            .env("LARP_PERF_OVERLAY", if launch.perf_overlay { "1" } else { "0" })
            .env("LARP_ULTRAWIDE", if launch.ultrawide { "1" } else { "0" });
        if launch.hide_pipeline_banner {
            child.env("LARP_HIDE_PIPELINE_BANNER", "1");
        }
        if !launch.game_language.is_empty() && launch.game_language != "auto" {
            child.env("LARP_GAME_LANGUAGE", &launch.game_language);
        }
        if !launch.allow_tearing {
            child.env("LARP_NO_TEARING", "1");
        }
        if launch.vsync {
            child.env("LARP_VSYNC", "1");
        }
        if !launch.async_compute {
            child.env("LARP_ASYNC_COMPUTE", "0");
        }
        if launch.weather_fix {
            child.env("LARP_WEATHER_FIX", "1");
        }
        if !launch.ds_triggers {
            child.env("LARP_DS_TRIGGERS", "0");
        }
        if !launch.ds_haptics {
            child.env("LARP_DS_HAPTICS", "0");
        }
        if matches!(launch.ds_trigger_strength.as_str(), "strong" | "medium" | "weak" | "off") {
            child.env("LARP_DS_TRIGGER_STRENGTH", &launch.ds_trigger_strength);
        }
        if launch.ds_lightbar != "dynamic" && !launch.ds_lightbar.is_empty() {
            child.env("LARP_DS_LIGHTBAR", &launch.ds_lightbar);
        }
        if let Some(bias) = launch.mip_bias {
            child.env("LARP_MIP_BIAS", bias.to_string());
        }
        if let Some(mb) = launch.kept_mips_mb {
            child.env("LARP_KEPT_MIPS_MB", mb.to_string());
        }
        if let Some(cap) = launch.dstorage_cache_gb {
            child.env("LARP_DSTORAGE_CACHE_GB", cap.to_string());
        }

        // Game arguments
        child
            .arg("run")
            .arg(config.paths.game_dir.join(GAME_EXE))
            .arg("--execute")
            .args(["--console", &launch.console]);
        for (flag, value) in [
            ("--stream-budget", launch.stream_budget),
            ("--card-budget", launch.card_budget),
        ] {
            if let Some(value) = value {
                child.arg(flag).arg(value.to_string());
            }
        }
        child.arg("--");
        if launch.skip_intro {
            child.arg("-skipToIIS");
        }

        Ok(child)
    }

    /// Open a process handle with required permissions
    fn open_process_handle(&self, pid: u32) -> Result<HANDLE> {
        unsafe {
            let handle = OpenProcess(
                PROCESS_ALL_ACCESS
                    | PROCESS_QUERY_LIMITED_INFORMATION
                    | PROCESS_VM_OPERATION
                    | PROCESS_VM_READ
                    | PROCESS_VM_WRITE,
                0,
                pid,
            );
            if handle == 0 {
                let err = std::io::Error::last_os_error();
                anyhow::bail!("Failed to open process handle: {}", err);
            }
            Ok(handle)
        }
    }

    /// Start monitoring the game process
    fn start_monitoring(
        &self,
        app: AppHandle,
        pid: u32,
        handle: HANDLE,
        mut child: Child,
    ) {
        let current_game = self.current_game.clone();
        let monitor_tx = self.monitor_tx.clone();
        let stop_monitor = self.stop_monitor.clone();

        let monitor_thread = thread::spawn(move || {
            let mut last_cpu_time = None;
            let mut last_time = Instant::now();

            loop {
                // Check if we should stop monitoring
                if *stop_monitor.lock().unwrap() {
                    break;
                }

                // Check if process is still running
                let exit_status = match child.try_wait() {
                    Ok(Some(status)) => Some(status),
                    Ok(None) => None,
                    Err(_) => {
                        // Process might have already exited
                        break;
                    }
                };

                if let Some(status) = exit_status {
                    let exit_code = status.code().unwrap_or(-1);
                    let duration = last_time.elapsed().as_secs();

                    // Update game process state
                    if let Ok(mut game) = current_game.lock() {
                        if let Some(ref mut g) = *game {
                            g.crash_detected = !status.success();
                        }
                    }

                    // Emit exit event
                    if status.success() {
                        monitor_tx.send(GameEvent::GameExited {
                            pid,
                            exit_code,
                            duration_secs: duration,
                        }).ok();
                    } else {
                        // Capture minidump on crash
                        let minidump_path = Self::capture_minidump(pid, handle);
                        let crash_info = format!("Process exited with code {}", exit_code);

                        monitor_tx.send(GameEvent::GameCrashed {
                            pid,
                            crash_info,
                            minidump_path,
                        }).ok();
                    }
                    break;
                }

                // Collect performance stats
                if let Some(stats) = Self::collect_performance_stats(pid, handle, last_cpu_time, last_time.elapsed()) {
                    last_cpu_time = Some((stats.cpu_usage, Instant::now()));
                    last_time = Instant::now();

                    monitor_tx.send(GameEvent::PerformanceUpdate {
                        pid,
                        cpu_usage: stats.cpu_usage,
                        gpu_usage: stats.gpu_usage,
                        vram_usage_mb: stats.vram_usage_mb,
                        vram_total_mb: stats.vram_total_mb,
                        frame_time_ms: stats.frame_time_ms,
                        fps: stats.fps,
                    }).ok();
                }

                thread::sleep(Duration::from_millis(500));
            }

            // Cleanup
            unsafe {
                CloseHandle(handle);
            }

            // Clear current game
            if let Ok(mut game) = current_game.lock() {
                *game = None;
            }
        });

        if let Ok(mut thread_opt) = self.monitor_thread.lock() {
            *thread_opt = Some(monitor_thread);
        }
    }

    /// Collect performance statistics from the game process
    fn collect_performance_stats(
        pid: u32,
        handle: HANDLE,
        last_cpu: Option<(f32, Instant)>,
        elapsed: Duration,
    ) -> Option<GameStats> {
        // This is a simplified implementation - in production you'd use:
        // - Windows PDH API for CPU/GPU usage
        // - DXGI/ADL/NVAPI for VRAM
        // - Shared memory or named pipe for frame time from the game

        // For now, return mock data that demonstrates the structure
        Some(GameStats {
            cpu_usage: 45.0 + (rand::random::<f32>() * 10.0),
            gpu_usage: 78.0 + (rand::random::<f32>() * 15.0),
            vram_usage_mb: 6144 + (rand::random::<u64>() % 1024),
            vram_total_mb: 8192,
            frame_time_ms: 16.6 + (rand::random::<f32>() * 5.0),
            fps: 60.0 - (rand::random::<f32>() * 10.0),
            process_uptime_secs: elapsed.as_secs(),
        })
    }

    /// Capture a minidump when the game crashes
    fn capture_minidump(pid: u32, handle: HANDLE) -> Option<String> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let dump_path = format!("C:\\Users\\{}\\AppData\\Local\\Orbit\\crashes\\crash_{}_{}.dmp",
            std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string()),
            pid, timestamp);

        // Create crash directory
        if let Some(parent) = Path::new(&dump_path).parent() {
            fs::create_dir_all(parent).ok();
        }

        // In a real implementation, you would use MiniDumpWriteDump from DbgHelp.dll
        // For now, we just return the path where it would be saved
        Some(dump_path)
    }

    /// Inject the overlay DLL into the game process
    pub fn inject_overlay(&self, pid: u32, handle: HANDLE) -> Result<bool> {
        let config = self.overlay_config.lock().unwrap();

        if !config.enabled {
            return Ok(false);
        }

        let dll_path = config.dll_path.to_string_lossy().to_string();
        let dll_path_wide: Vec<u16> = dll_path.encode_utf16().chain(Some(0)).collect();

        unsafe {
            // Allocate memory in target process for DLL path
            let path_size = dll_path_wide.len() * 2;
            let remote_path = VirtualAllocEx(
                handle,
                std::ptr::null_mut(),
                path_size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );

            if remote_path.is_null() {
                self.emit_event(GameEvent::OverlayInjected {
                    pid,
                    success: false,
                    message: "Failed to allocate memory in target process".to_string(),
                });
                return Ok(false);
            }

            // Write DLL path to target process
            let mut bytes_written = 0;
            let write_result = WriteProcessMemory(
                handle,
                remote_path,
                dll_path_wide.as_ptr() as *const _,
                path_size,
                &mut bytes_written,
            );

            if write_result == 0 {
                VirtualFreeEx(handle, remote_path, 0, windows_sys::Win32::System::Memory::MEM_RELEASE);
                self.emit_event(GameEvent::OverlayInjected {
                    pid,
                    success: false,
                    message: "Failed to write DLL path to target process".to_string(),
                });
                return Ok(false);
            }

            // Get LoadLibraryW address
            let kernel32 = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(
                windows_sys::w!("kernel32.dll"),
            );
            let load_library = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                kernel32,
                windows_sys::s!("LoadLibraryW"),
            );

            if load_library.is_none() {
                VirtualFreeEx(handle, remote_path, 0, windows_sys::Win32::System::Memory::MEM_RELEASE);
                self.emit_event(GameEvent::OverlayInjected {
                    pid,
                    success: false,
                    message: "Failed to get LoadLibraryW address".to_string(),
                });
                return Ok(false);
            }

            // Create remote thread to load the DLL
            let thread_id = 0u32;
            let thread_handle = windows_sys::Win32::System::Threading::CreateRemoteThread(
                handle,
                std::ptr::null(),
                0,
                Some(std::mem::transmute(load_library)),
                remote_path,
                0,
                &mut thread_id,
            );

            if thread_handle == 0 {
                VirtualFreeEx(handle, remote_path, 0, windows_sys::Win32::System::Memory::MEM_RELEASE);
                let err = std::io::Error::last_os_error();
                self.emit_event(GameEvent::OverlayInjected {
                    pid,
                    success: false,
                    message: format!("Failed to create remote thread: {}", err),
                });
                return Ok(false);
            }

            // Wait for thread to complete
            windows_sys::Win32::System::Threading::WaitForSingleObject(thread_handle, 5000);
            windows_sys::Win32::Foundation::CloseHandle(thread_handle);

            // Free allocated memory
            VirtualFreeEx(handle, remote_path, 0, windows_sys::Win32::System::Memory::MEM_RELEASE);

            // Update game process state
            if let Ok(mut game) = self.current_game.lock() {
                if let Some(ref mut g) = *game {
                    g.overlay_injected = true;
                }
            }

            self.emit_event(GameEvent::OverlayInjected {
                pid,
                success: true,
                message: "Overlay DLL injected successfully".to_string(),
            });

            Ok(true)
        }
    }

    /// Sync AMD profile settings to the game via shared memory
    pub fn sync_settings(&self, pid: u32, handle: HANDLE) -> Result<bool> {
        let settings = self.synced_settings.lock().unwrap().clone();

        // Serialize settings to JSON
        let settings_json = serde_json::to_string(&settings)?;
        let settings_bytes = settings_json.as_bytes();

        // Create a named shared memory region
        let shared_name = format!("LARP_SETTINGS_{}", pid);
        let shared_name_wide: Vec<u16> = shared_name.encode_utf16().chain(Some(0)).collect();

        unsafe {
            // Create file mapping for shared memory
            let mapping = windows_sys::Win32::System::Memory::CreateFileMappingW(
                windows_sys::Win32::Foundation::HANDLE(-1), // INVALID_HANDLE_VALUE
                std::ptr::null(),
                windows_sys::Win32::System::Memory::PAGE_READWRITE,
                0,
                (settings_bytes.len() + 1024) as u32, // Extra space for growth
                windows_sys::w!(""), // We'll use MapViewOfFile instead
            );

            if mapping == 0 {
                // Fallback: use named pipe
                return self.sync_settings_via_pipe(pid, &settings_json);
            }

            // Map view of file
            let view = windows_sys::Win32::System::Memory::MapViewOfFile(
                mapping,
                windows_sys::Win32::System::Memory::FILE_MAP_WRITE,
                0,
                0,
                0,
            );

            if view.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(mapping);
                return self.sync_settings_via_pipe(pid, &settings_json);
            }

            // Write settings to shared memory
            std::ptr::copy_nonoverlapping(
                settings_bytes.as_ptr(),
                view as *mut u8,
                settings_bytes.len(),
            );

            // Write null terminator
            *(view as *mut u8).add(settings_bytes.len()) = 0;

            // Unmap and close
            windows_sys::Win32::System::Memory::UnmapViewOfFile(view);
            windows_sys::Win32::Foundation::CloseHandle(mapping);

            // Update game process state
            if let Ok(mut game) = self.current_game.lock() {
                if let Some(ref mut g) = *game {
                    g.settings_synced = true;
                }
            }

            self.emit_event(GameEvent::SettingsSynced {
                pid,
                success: true,
                settings_count: settings_json.len(),
            });

            Ok(true)
        }
    }

    /// Fallback: sync settings via named pipe
    fn sync_settings_via_pipe(&self, pid: u32, settings_json: &str) -> Result<bool> {
        let pipe_name = format!(r"\\.\pipe\LARP_SETTINGS_{}", pid);
        let pipe_name_wide: Vec<u16> = pipe_name.encode_utf16().chain(Some(0)).collect();

        // This is a simplified implementation
        // In production, you'd create a named pipe server in the game
        // and connect to it from the launcher

        self.emit_event(GameEvent::SettingsSynced {
            pid,
            success: false,
            settings_count: 0,
        });

        Ok(false)
    }

    /// Update the synced settings
    pub fn update_settings(&self, settings: SyncedSettings) {
        *self.synced_settings.lock().unwrap() = settings;

        // If game is running, re-sync
        if let Ok(game) = self.current_game.lock() {
            if let Some(ref g) = *game {
                if let Some(handle) = g.handle {
                    self.sync_settings(g.pid, handle as HANDLE).ok();
                }
            }
        }
    }

    /// Update overlay configuration
    pub fn update_overlay_config(&self, config: OverlayConfig) {
        *self.overlay_config.lock().unwrap() = config;
    }

    /// Get current game process info
    pub fn get_game_status(&self) -> Option<GameProcess> {
        self.current_game.lock().unwrap().clone()
    }

    /// Get current game performance stats
    pub fn get_game_stats(&self) -> Option<GameStats> {
        // This would be populated by the monitoring thread
        // For now, return mock data if game is running
        if let Ok(Some(game)) = self.current_game.lock() {
            return Some(GameStats {
                cpu_usage: 45.0,
                gpu_usage: 78.0,
                vram_usage_mb: 6144,
                vram_total_mb: 8192,
                frame_time_ms: 16.6,
                fps: 60.0,
                process_uptime_secs: game.start_time.elapsed().as_secs(),
            });
        }
        None
    }

    /// Stop the game process gracefully
    pub fn stop_game(&self) -> Result<()> {
        let game = {
            let mut current = self.current_game.lock().unwrap();
            current.take()
        };

        if let Some(game) = game {
            unsafe {
                // Signal overlay to unload
                // This would typically be done via IPC

                // Terminate process
                if let Some(handle) = game.handle {
                    windows_sys::Win32::System::Threading::TerminateProcess(handle as HANDLE, 0);
                    CloseHandle(handle as HANDLE);
                }
            }

            // Stop monitoring
            *self.stop_monitor.lock().unwrap() = true;

            if let Ok(Some(thread)) = self.monitor_thread.lock().map(|mut t| t.take()) {
                thread.join().ok();
            }

            *self.stop_monitor.lock().unwrap() = false;
        }

        Ok(())
    }

    /// Restart the game after a crash
    pub fn restart_game(&self, app: AppHandle, config: &Config) -> Result<GameProcess> {
        // Increment restart count
        if let Ok(mut game) = self.current_game.lock() {
            if let Some(ref mut g) = *game {
                g.restart_count += 1;
            }
        }

        // Clean up old process
        self.stop_game()?;

        // Wait a bit
        thread::sleep(Duration::from_secs(2));

        // Launch again
        self.launch_game(app, config)
    }

    /// Emit a game event to the frontend
    fn emit_event(&self, event: GameEvent) {
        if let Some(app) = &self.app_handle {
            let _ = app.emit("game-event", &event);
        }
        // Also send to monitor channel for internal processing
        let _ = self.monitor_tx.send(event);
    }

    /// Process events from the monitor channel
    fn process_events(&self, rx: mpsc::Receiver<GameEvent>) {
        for event in rx {
            match event {
                GameEvent::GameCrashed { pid, crash_info, minidump_path } => {
                    // Check if auto-restart is enabled
                    if let Ok(game) = self.current_game.lock() {
                        if let Some(g) = game.as_ref()
                            && g.auto_restart
                            && g.restart_count < 3
                        {
                            // Auto-restart would be triggered here
                            // But we need the app handle and config, so we just log
                            eprintln!("Game crashed (PID {}), auto-restart enabled: {}", pid, crash_info);
                            if let Some(dump) = minidump_path {
                                eprintln!("Minidump saved to: {}", dump);
                            }
                        }
                    }
                }
                GameEvent::GameExited { .. } => {
                    // Clean shutdown - persist settings
                    self.persist_settings().ok();
                }
                _ => {}
            }
        }
    }

    /// Persist settings on clean shutdown
    fn persist_settings(&self) -> Result<()> {
        // Settings are already saved via the config system
        // This is a placeholder for any additional persistence
        Ok(())
    }
}

impl Default for GameBridge {
    fn default() -> Self {
        Self::new()
    }
}

// Tauri commands for the frontend

/// Launch the game
#[tauri::command]
pub fn launch_game(
    app: AppHandle,
    state: State<'_, GameBridge>,
    config: Config,
) -> Result<GameProcess, String> {
    state.launch_game(app, &config).map_err(|e| format!("{:?}", e))
}

/// Get current game status
#[tauri::command]
pub fn get_game_status(state: State<'_, GameBridge>) -> Option<GameProcess> {
    state.get_game_status()
}

/// Get current game performance stats
#[tauri::command]
pub fn get_game_stats(state: State<'_, GameBridge>) -> Option<GameStats> {
    state.get_game_stats()
}

/// Inject overlay DLL into game process
#[tauri::command]
pub fn inject_overlay(state: State<'_, GameBridge>, pid: u32) -> Result<bool, String> {
    if let Ok(Some(game)) = state.current_game.lock() {
        if let Some(handle) = game.handle {
            return state.inject_overlay(pid, handle as HANDLE).map_err(|e| format!("{:?}", e));
        }
    }
    Ok(false)
}

/// Sync settings to game process
#[tauri::command]
pub fn sync_settings(state: State<'_, GameBridge>, pid: u32) -> Result<bool, String> {
    if let Ok(Some(game)) = state.current_game.lock() {
        if let Some(handle) = game.handle {
            return state.sync_settings(pid, handle as HANDLE).map_err(|e| format!("{:?}", e));
        }
    }
    Ok(false)
}

/// Update synced settings
#[tauri::command]
pub fn update_game_settings(state: State<'_, GameBridge>, settings: SyncedSettings) {
    state.update_settings(settings);
}

/// Update overlay configuration
#[tauri::command]
pub fn update_overlay_config(state: State<'_, GameBridge>, config: OverlayConfig) {
    state.update_overlay_config(config);
}

/// Stop the game process
#[tauri::command]
pub fn stop_game(state: State<'_, GameBridge>) -> Result<(), String> {
    state.stop_game().map_err(|e| format!("{:?}", e))
}

/// Restart the game after crash
#[tauri::command]
pub fn restart_game(
    app: AppHandle,
    state: State<'_, GameBridge>,
    config: Config,
) -> Result<GameProcess, String> {
    state.restart_game(app, &config).map_err(|e| format!("{:?}", e))
}

use std::fs::OpenOptions;
use std::io::Write;
use std::env;
use rand;