#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bindings;
mod config;
mod controller;
mod hardware;
mod overlay_host;
mod overlay_ipc;
mod overlay_types;
mod pcsetup;
mod process;
mod runtimes;
mod settings;
mod updater;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use parking_lot::RwLock;

use anyhow::{Context, ensure, Error as AnyhowError, Result as AnyhowResult};
use config::{Config, LaunchOptions, validate_path};
use larp_gpu::{GpuHost, GpuHostBuilder, GpuStats, VramStats, RdnaGeneration};
use overlay_host::OverlayManager;
use overlay_types::{OverlayConfig, GameProfile, AmdFeature, OverlayState};
use serde::{Deserialize, Serialize};
use settings::Values;
use tauri::{AppHandle, Manager, State, WindowEvent, async_runtime};

#[derive(Clone)]
struct Launcher {
    base: PathBuf,
    operations: Arc<Mutex<()>>,
    settings_io: Arc<Mutex<()>>,
    runner: process::Runner,
    gpu_host: Arc<parking_lot::RwLock<Option<GpuHost>>>,
}

type Reply<T> = std::result::Result<T, String>;

fn reply<T, E: std::fmt::Display>(result: std::result::Result<T, E>) -> Reply<T> {
    result.map_err(|error| format!("{error:#}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    app_version: String,
    config: Config,
    config_path: PathBuf,
    default_launch: LaunchOptions,
    definitions: Vec<settings::Definition>,
    notice: Option<String>,
}

#[tauri::command]
fn bootstrap(state: State<'_, Launcher>) -> Bootstrap {
    let (config, notice) = match Config::load(&state.base) {
        Ok(config) => (config, None),
        Err(error) => (Config::initial(&state.base), Some(format!("{error:#}"))),
    };
    Bootstrap {
        app_version: updater::CURRENT_VERSION.to_owned(),
        config,
        config_path: state.base.join("orbit-config.json"),
        default_launch: LaunchOptions::default(),
        definitions: settings::definitions(),
        notice,
    }
}

#[tauri::command]
fn hardware_info() -> hardware::Hardware {
    hardware::detect()
}

#[tauri::command]
fn check_path(key: String, path: PathBuf) -> Reply<()> {
    reply(validate_path(&key, &path))
}

#[tauri::command]
fn save_config(state: State<'_, Launcher>, config: Config) -> Reply<()> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config.save(&state.base))
}

#[tauri::command]
fn load_settings(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::load(&dir)))
}

#[tauri::command]
fn save_settings(state: State<'_, Launcher>, data_dir: PathBuf, changes: Values) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::save(&dir, &changes)))
}

#[tauri::command]
fn load_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::load(&target))
}

#[tauri::command]
fn save_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
    bindings: bindings::Bindings,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings))
}

#[tauri::command]
fn reset_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings::Bindings::default()))
}

#[tauri::command]
fn start_process(
    app: AppHandle,
    state: State<'_, Launcher>,
    config: Config,
    kind: process::Kind,
    changes: Values,
) -> Reply<()> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| "Runtime installation is in progress".to_owned())?;
    let _settings = state.settings_io.lock().unwrap();
    reply(state.runner.start(app, &state.base, config, kind, changes))
}

#[tauri::command]
fn stop_process(state: State<'_, Launcher>) -> Reply<()> {
    reply(state.runner.stop())
}

#[tauri::command]
async fn runtime_status(larp_exe: PathBuf) -> Reply<Vec<runtimes::Status>> {
    async_runtime::spawn_blocking(move || {
        let root = process::runtime_dir(&larp_exe).ok();
        runtimes::list(root.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

fn runtime_operation(
    state: &Launcher,
    exe: &Path,
    action: impl FnOnce(&Path) -> AnyhowResult<()>,
) -> AnyhowResult<Vec<runtimes::Status>> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| anyhow::anyhow!("An installation is already in progress"))?;
    ensure!(
        !state.runner.busy(),
        "Stop the current LARP operation before installing runtimes"
    );
    let root = process::runtime_dir(exe)?;
    action(&root)?;
    Ok(runtimes::list(Some(&root)))
}

#[tauri::command]
async fn install_runtimes(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: Option<String>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::install(&app, root, id.as_deref())
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn import_runtime(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: String,
    files: Vec<PathBuf>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::import(&app, root, &id, &files)
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn check_update() -> Reply<updater::UpdateInfo> {
    async_runtime::spawn_blocking(|| reply(updater::check()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
) -> Reply<updater::UpdateInfo> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply::<updater::UpdateInfo, anyhow::Error>((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another installation or update is already in progress"))?;
            ensure!(
                !state.runner.busy(),
                "Stop Orbit before installing an update"
            );
            updater::install_and_restart(&app, &state.base, &larp_exe)
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Community links the launcher may open. Only these fixed URLs are accepted.
const COMMUNITY_LINKS: &[(&str, &str)] = &[
    ("fluxer", "https://fluxer.gg/KWtkSeP9"),
    ("kofi", "https://ko-fi.com/skuza"),
    ("larpcity-releases", "https://github.com/larpcity/larp/releases"),
    ("nvidia-driver", "https://www.nvidia.com/en-us/geforce/drivers/"),
];

/// The folder `orbit.exe` runs from (its runtimes, the MFG ini), or the
/// launcher's own folder when orbit.exe is not chosen yet.
fn runtime_root(state: &Launcher, config: &Config) -> PathBuf {
    process::runtime_dir(&config.paths.larp_exe).unwrap_or_else(|_| state.base.clone())
}

#[tauri::command]
async fn pc_checks(state: State<'_, Launcher>, config: Config, console: String, texture: String) -> Reply<Vec<pcsetup::Check>> {
    let root = runtime_root(&state, &config);
    async_runtime::spawn_blocking(move || pcsetup::run_checks(&config, &root, &console, &texture))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn pc_fix(app: AppHandle, state: State<'_, Launcher>, config: Config, id: String) -> Reply<String> {
    let root = runtime_root(&state, &config);
    let result = async_runtime::spawn_blocking(move || pcsetup::apply(&id, &config, &root, Some(&app)))
        .await
        .map_err(|error| error.to_string())?;
    reply(result)
}

#[tauri::command]
fn find_saves(data_dir: PathBuf, extra: Option<PathBuf>) -> Vec<pcsetup::SaveSource> {
    pcsetup::find_saves(&data_dir, extra.as_deref())
}

#[tauri::command]
fn import_saves(state: State<'_, Launcher>, source: PathBuf, data_dir: PathBuf) -> Reply<String> {
    let _settings = state.settings_io.lock().unwrap();
    reply(pcsetup::import_saves(&source, &data_dir))
}

#[tauri::command]
fn open_link(name: String) -> Reply<()> {
    reply::<(), anyhow::Error>((|| {
        let url = COMMUNITY_LINKS
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, url)| *url)
            .context("Unknown link")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(url)
            .spawn()
            .context("Opening the link in your browser")?;
        Ok(())
    })())
}

#[tauri::command]
fn open_logs(state: State<'_, Launcher>) -> Reply<()> {
    reply::<(), anyhow::Error>((|| {
        let logs = state.base.join("logs");
        fs::create_dir_all(&logs).context("Creating the logs folder")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(logs)
            .spawn()
            .context("Opening the logs folder")?;
        Ok(())
    })())
}

/// AMD GPU detection and settings commands
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RDNAInfo {
    is_rdna4: bool,
    rdna_gen: u8,
    gpu_name: String,
    vram_gb: u32,
    compute_units: u32,
    max_boost_clock: u32,
    game_clock: u32,
    fsr4_supported: bool,
    afmf2_supported: bool,
    anti_lag_plus_supported: bool,
}

#[tauri::command]
fn detect_rdna_info() -> RDNAInfo {
    use hardware::detect;
    let hw = detect();

    let gpu_name = hw.gpu.clone().unwrap_or_else(|| "Unknown GPU".to_string());
    let vram_gb = hw.vram_bytes.map(|b| (b / 1024 / 1024 / 1024) as u32).unwrap_or(0);

    // Detect RDNA generation from GPU name
    let gpu_lower = gpu_name.to_lowercase();
    let (rdna_gen, is_rdna4, is_amd) = if gpu_lower.contains("rx 9") || gpu_lower.contains("radeon rx 9") {
        (4, true, true)
    } else if gpu_lower.contains("rx 7") || gpu_lower.contains("radeon rx 7") {
        (3, false, true)
    } else if gpu_lower.contains("rx 6") || gpu_lower.contains("radeon rx 6") {
        (2, false, true)
    } else if gpu_lower.contains("rx 5") || gpu_lower.contains("radeon rx 5") {
        (1, false, true)
    } else if gpu_lower.contains("amd") || gpu_lower.contains("radeon") || gpu_lower.contains("ryzen") {
        (0, false, true)
    } else {
        (0, false, false)
    };

    // Estimate compute units and clocks based on generation
    let (compute_units, max_boost_clock, game_clock) = match rdna_gen {
        4 => (84, 3100, 2400), // RX 9070 XT class
        3 => (84, 2600, 2100), // RX 7900 XTX class
        2 => (72, 2400, 1900), // RX 6900 XT class
        1 => (64, 2000, 1600), // RX 5700 XT class
        _ => (0, 0, 0),
    };

    // If not AMD, return empty info
    if !is_amd {
        return RDNAInfo {
            is_rdna4: false,
            rdna_gen: 0,
            gpu_name,
            vram_gb,
            compute_units: 0,
            max_boost_clock: 0,
            game_clock: 0,
            fsr4_supported: false,
            afmf2_supported: false,
            anti_lag_plus_supported: false,
        };
    }

    RDNAInfo {
        is_rdna4,
        rdna_gen,
        gpu_name,
        vram_gb,
        compute_units,
        max_boost_clock,
        game_clock,
        fsr4_supported: is_rdna4,
        afmf2_supported: rdna_gen >= 3,
        anti_lag_plus_supported: rdna_gen >= 3,
    }
}

#[derive(Deserialize)]
struct AMDSettingsPayload {
    fsr_enabled: bool,
    fsr_mode: String,
    fsr_sharpness: f32,
    fsr_version: String,
    fg_enabled: bool,
    fg_mode: String,
    fg_generator: String,
    anti_lag_enabled: bool,
    anti_lag_mode: String,
    rsr_enabled: bool,
    rsr_sharpness: f32,
    boost_enabled: bool,
    boost_resolution: u8,
    boost_min_fps: u16,
    afmf_enabled: bool,
    afmf_mode: String,
    afmf_quality: String,
    chill_enabled: bool,
    chill_min_fps: u16,
    chill_max_fps: u16,
    sam_enabled: bool,
    sam_supported: bool,
    gpu_tuning_enabled: bool,
    power_limit: u8,
    temp_limit: u16,
    fan_curve: Vec<FanCurvePoint>,
    driver_version: String,
    driver_date: String,
}

#[derive(Deserialize)]
struct FanCurvePoint {
    temp: u16,
    fan_speed: u8,
}

#[tauri::command]
fn save_amd_settings(_settings: AMDSettingsPayload) -> Reply<()> {
    // Save to local storage or config file
    // For now, just return success
    reply::<(), anyhow::Error>(Ok(()))
}

#[tauri::command]
fn check_amd_driver_update() -> Reply<()> {
    // In a real implementation, this would check AMD's driver update API
    // For now, just open the AMD driver download page
    reply::<(), anyhow::Error>((|| {
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg("https://www.amd.com/en/support/download/drivers.html")
            .spawn()
            .context("Opening AMD driver download page")?;
        Ok(())
    })())
}

#[tauri::command]
fn open_adrenalin_software() -> Reply<()> {
    reply::<(), anyhow::Error>((|| {
        // Try to open AMD Adrenalin software
        let adrenalin_paths = [
            r"C:\Program Files\AMD\CNext\CNext\RadeonSoftware.exe",
            r"C:\Program Files (x86)\AMD\CNext\CNext\RadeonSoftware.exe",
        ];

        for path in &adrenalin_paths {
            if Path::new(path).exists() {
                process::command(path).spawn().context("Launching AMD Adrenalin")?;
                return Ok(());
            }
        }

        // Fallback: open AMD website
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg("https://www.amd.com/en/technologies/radeon-software")
            .spawn()
            .context("Opening AMD Adrenalin page")?;
        Ok(())
    })())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PerformanceData {
    fps: f32,
    frame_time: f32,
    cpu_usage: f32,
    gpu_usage: f32,
    vram_usage: u64,
    vram_total: u64,
    cpu_temp: f32,
    gpu_temp: f32,
    cpu_power: f32,
    gpu_power: f32,
}

#[tauri::command]
fn get_performance_data() -> PerformanceData {
    // Return mock data for now - in production this would use ADL/ROCm/NVAPI
    PerformanceData {
        fps: 0.0,
        frame_time: 0.0,
        cpu_usage: 0.0,
        gpu_usage: 0.0,
        vram_usage: 0,
        vram_total: 0,
        cpu_temp: 0.0,
        gpu_temp: 0.0,
        cpu_power: 0.0,
        gpu_power: 0.0,
    }
}

#[tauri::command]
fn get_vram_stats(state: State<'_, Launcher>) -> Reply<GpuStats> {
    let gpu_host_guard = state.gpu_host.read();
    if let Some(gpu_host) = gpu_host_guard.as_ref() {
        reply::<GpuStats, anyhow::Error>(Ok(gpu_host.get_gpu_stats()))
    } else {
        // Return empty stats if GPU host not initialized
        reply::<GpuStats, anyhow::Error>(Ok(GpuStats {
            device_name: "Unknown".to_string(),
            vendor: larp_gpu::GpuVendor::Unknown,
            vram: None,
            shader_cache: larp_gpu::ShaderCacheStats {
                total_entries: 0,
                total_size: 0,
                max_size: 0,
                usage_percent: 0.0,
            },
            rdna_generation: None,
            has_resizable_bar: false,
        }))
    }
}

#[tauri::command]
fn schedule_vram_defrag(state: State<'_, Launcher>) -> Reply<()> {
    let gpu_host_guard = state.gpu_host.read();
    if let Some(gpu_host) = gpu_host_guard.as_ref() {
        gpu_host.schedule_defrag();
        reply::<(), anyhow::Error>(Ok(()))
    } else {
        reply::<(), anyhow::Error>(Err(anyhow::anyhow!("GPU host not initialized")))
    }
}

#[tauri::command]
fn run_vram_defrag(state: State<'_, Launcher>) -> Reply<larp_gpu::DefragResult> {
    let gpu_host_guard = state.gpu_host.read();
    if let Some(gpu_host) = gpu_host_guard.as_ref() {
        reply(gpu_host.defrag().map_err(|e| format!("{:?}", e)))
    } else {
        reply::<larp_gpu::DefragResult, anyhow::Error>(Err(anyhow::anyhow!("GPU host not initialized")))
    }
}

#[tauri::command]
fn register_global_hotkeys() -> Reply<()> {
    // In a real implementation, this would register global hotkeys
    // For now, return success
    reply::<(), anyhow::Error>(Ok(()))
}

#[tauri::command]
fn frontend_event(_event: String, _data: serde_json::Value) -> Reply<()> {
    // Forward event to frontend via Tauri event system
    // This would be used for overlay communication
    reply::<(), anyhow::Error>(Ok(()))
}

/// The build's identity (`build.rs`), kept in the executable as
/// `ORBIT-BUILD-ID:<id>;` for scripts/build-release.ps1 to check.
#[used]
static BUILD_ID: &str = concat!("ORBIT-BUILD-ID:", env!("ORBIT_BUILD_ID"), ";");

fn main() {
    std::hint::black_box(BUILD_ID);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            updater::cleanup_old_launcher();
            let user_data = Path::new("F:/UserData");
            let portable = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_owned))
                .filter(|dir| dir.join("orbit-config.json").is_file());
            let base = if let Some(dir) = portable {
                dir
            } else if user_data.is_dir() {
                user_data.join("orbit")
            } else {
                app.path().app_config_dir()?
            };
            let webview_data = base.join("webview");
            fs::create_dir_all(&webview_data)?;
            let gpu_host = Arc::new(RwLock::new(None::<GpuHost>));

            // Initialize GPU host with detected hardware
            let hw = hardware::detect();
            if let (Some(gpu_name), Some(vram_bytes)) = (hw.gpu.clone(), hw.vram_bytes) {
                let vendor_id = hw.vendor_id.unwrap_or(0);
                let vendor = larp_gpu::GpuVendor::from(vendor_id as u32);

                // Detect RDNA generation
                let gpu_lower = gpu_name.to_lowercase();
                let rdna_gen = if gpu_lower.contains("rx 9") || gpu_lower.contains("radeon rx 9") || gpu_lower.contains("gfx12") {
                    Some(larp_gpu::RdnaGeneration::Rdna4)
                } else if gpu_lower.contains("rx 7") || gpu_lower.contains("radeon rx 7") || gpu_lower.contains("gfx11") {
                    Some(larp_gpu::RdnaGeneration::Rdna3)
                } else if gpu_lower.contains("rx 6") || gpu_lower.contains("radeon rx 6") || gpu_lower.contains("gfx10.3") {
                    Some(larp_gpu::RdnaGeneration::Rdna2)
                } else if gpu_lower.contains("rx 5") || gpu_lower.contains("radeon rx 5") || gpu_lower.contains("gfx10") {
                    Some(larp_gpu::RdnaGeneration::Rdna1)
                } else {
                    None
                };

                let has_resizable_bar = hw.hags.unwrap_or(false); // HAGS enabled implies Resizable BAR support

                let mut host = GpuHostBuilder::new()
                    .enable_vram_management(true)
                    .enable_shader_cache(true)
                    .shader_cache_size(2 * 1024 * 1024 * 1024) // 2 GB
                    .build();

                let device_info = larp_gpu::GpuDeviceInfo {
                    name: gpu_name,
                    vendor,
                    vendor_id: vendor_id as u32,
                    device_id: hw.device_id.unwrap_or(0) as u32,
                    vram_bytes: vram_bytes as u64,
                    rdna_generation: rdna_gen,
                    has_resizable_bar,
                    driver_version: hw.driver_version,
                };

                if let Err(e) = host.initialize(device_info) {
                    tracing::warn!("Failed to initialize GPU host: {:?}", e);
                } else {
                    *gpu_host.write() = Some(host);
                }
            }

            app.manage(Launcher {
                base,
                operations: Arc::default(),
                settings_io: Arc::default(),
                runner: process::Runner::default(),
                gpu_host,
            });
            let window = &app.config().app.windows[0];
            tauri::WebviewWindowBuilder::from_config(app, window)?
                .data_directory(webview_data)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::CloseRequested { .. }) {
                let _ = window.state::<Launcher>().runner.stop();
            }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            hardware_info,
            check_path,
            save_config,
            load_settings,
            save_settings,
            load_bindings,
            save_bindings,
            reset_bindings,
            start_process,
            stop_process,
            runtime_status,
            install_runtimes,
            import_runtime,
            check_update,
            install_update,
            open_logs,
            open_link,
            pc_checks,
            pc_fix,
            find_saves,
            import_saves,
            // AMD & Performance commands
            detect_rdna_info,
            save_amd_settings,
            check_amd_driver_update,
            open_adrenalin_software,
            get_performance_data,
            // VRAM Management commands
            get_vram_stats,
            schedule_vram_defrag,
            run_vram_defrag,
            register_global_hotkeys,
            frontend_event,
            // Controller commands
            controller::get_controllers_command,
            controller::get_controller_state_command,
            controller::set_rumble_command,
            controller::get_battery_command,
            controller::stop_rumble_command,
        ])
        .run(tauri::generate_context!())
        .expect("LARP Launcher failed to start");
}
