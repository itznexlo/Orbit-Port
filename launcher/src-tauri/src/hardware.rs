use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub vram_bytes: Option<usize>,
    pub vendor_id: Option<u32>,
    pub device_id: Option<u32>,
    pub driver_version: Option<String>,
    pub hags: Option<bool>,
    pub logical_cores: usize,
    pub os: String,
}

#[cfg(windows)]
pub fn detect() -> Hardware {
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::{
            Graphics::Dxgi::{
                CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIFactory6,
            },
            System::SystemInformation::OSVERSIONINFOW,
        },
        core::Interface,
    };

    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // DXGI fills the adapter descriptor and ntdll fills the sized version structure.
    let adapter_result = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .ok()
            .and_then(|factory| {
                let preferred = factory.cast::<IDXGIFactory6>().ok();
                (0..)
                    .map_while(|index| {
                        preferred
                            .as_ref()
                            .map_or_else(
                                || factory.EnumAdapters1(index),
                                |factory| {
                                    factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                                        index,
                                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                                    )
                                },
                            )
                            .ok()
                    })
                    .filter_map(|adapter| adapter.GetDesc1().ok().map(|desc| (adapter, desc)))
                    .find(|(_, desc)| desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            })
    };

    let os = if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        let name = if version.dwBuildNumber >= 22000 {
            "Windows 11"
        } else {
            "Windows"
        };
        format!(
            "{name} · {}.{}.{}",
            version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
        )
    } else {
        "Windows".into()
    };

    if let Some((adapter, desc)) = adapter_result {
        let gpu_name = String::from_utf16_lossy(&desc.Description)
            .trim_end_matches('\0')
            .to_owned();
        let vendor_id = desc.VendorId as u32;
        let device_id = desc.DeviceId as u32;
        let vram_bytes = desc.DedicatedVideoMemory as usize;

        // Get driver version
        let driver_version = if vendor_id == 0x10de {
            // NVIDIA
            unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
                .ok()
                .map(|umd| {
                    let c = ((umd >> 16) & 0xffff) as u32;
                    let d = (umd & 0xffff) as u32;
                    let joined = (c % 10) * 10000 + d;
                    format!("{}.{:02}", joined / 100, joined % 100)
                })
        } else if vendor_id == 0x1002 {
            // AMD
            unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
                .ok()
                .map(|umd| {
                    let c = ((umd >> 16) & 0xffff) as u32;
                    let d = (umd & 0xffff) as u32;
                    let year = (c / 100) + 2000;
                    let month = c % 100;
                    let build = d;
                    format!("{}.{:02}.{}", year, month, build)
                })
        } else {
            None
        };

        // Check HAGS (Hardware-accelerated GPU scheduling)
        let hags = crate::pcsetup::check_hags_status();

        Hardware {
            gpu: Some(gpu_name),
            vram_bytes: Some(vram_bytes as usize),
            vendor_id: Some(vendor_id),
            device_id: Some(device_id),
            driver_version,
            hags: Some(hags),
            logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
            os,
        }
    } else {
        Hardware {
            gpu: None,
            vram_bytes: None,
            vendor_id: None,
            device_id: None,
            driver_version: None,
            hags: None,
            logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
            os,
        }
    }
}

#[cfg(not(windows))]
pub fn detect() -> Hardware {
    Hardware {
        gpu: None,
        vram_bytes: None,
        vendor_id: None,
        device_id: None,
        driver_version: None,
        hags: None,
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
        os: std::env::consts::OS.to_owned(),
    }
}
