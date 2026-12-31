//! Windows hardware detection provider.
//!
//! Interfaces used, all documented and unprivileged:
//! * `GlobalMemoryStatusEx` — physical memory.
//! * `GetSystemPowerStatus` — AC/battery state.
//! * `GetSystemMetrics` — primary display extent.
//! * `EnumDisplayDevicesW` — display adapter description strings.
//! * `CreateDXGIFactory1` / `IDXGIFactory1` / `IDXGIAdapter1` — adapter identity, vendor id and
//!   dedicated video memory (see [`super::dxgi`]).
//!
//! CPU identity comes from the `PROCESSOR_IDENTIFIER` environment string and instruction-set
//! features from the standard library's runtime detection; neither requires elevation.
//!
//! This module has not been executed on physical Windows hardware in this repository, so it
//! records only what each call returned and reports failures as unknowns.

use super::{Detection, dxgi};
use crate::model::{
    Arch, DeviceClass, DisplayInfo, GpuInfo, GpuVendor, HardwareProfile, PowerSource, now_unix,
};

#[repr(C)]
#[allow(dead_code)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[repr(C)]
#[allow(dead_code)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[repr(C)]
#[allow(dead_code)]
struct DisplayDeviceW {
    cb: u32,
    device_name: [u16; 32],
    device_string: [u16; 128],
    state_flags: u32,
    device_id: [u16; 128],
    device_key: [u16; 128],
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn EnumDisplayDevicesW(device: *const u16, index: u32, display_device: *mut DisplayDeviceW, flags: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
}

const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;

pub fn detect() -> Detection {
    let mut methods = Vec::new();
    let mut warnings = Vec::new();

    // --- processor ---------------------------------------------------------------------
    let arch = match std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_default().to_ascii_uppercase().as_str() {
        "AMD64" => Arch::X86_64,
        "ARM64" => Arch::Aarch64,
        "X86" => Arch::X86,
        _ => Arch::Unknown,
    };
    if arch == Arch::Unknown {
        warnings.push("processor architecture could not be established".into());
    }
    let cpu_name = std::env::var("PROCESSOR_IDENTIFIER")
        .unwrap_or_else(|_| "unknown processor".to_string());
    methods.push("PROCESSOR_ARCHITECTURE / PROCESSOR_IDENTIFIER (environment)".into());

    let logical_cores = std::num::NonZeroUsize::new(
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
    )
    .map(|n| n.get() as u16)
    .unwrap_or(0);
    let physical_cores = if logical_cores >= 2 { logical_cores / 2 } else { logical_cores };
    methods.push("std::thread::available_parallelism (logical processors), physical count inferred".into());
    if physical_cores != logical_cores {
        warnings.push(
            "the physical core count is inferred from logical processors; simultaneous-multithreading layouts may differ"
                .into(),
        );
    }

    let mut cpu_features = Vec::new();
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        for (name, present) in [
            ("sse2", is_x86_feature_detected!("sse2")),
            ("sse4.1", is_x86_feature_detected!("sse4.1")),
            ("avx", is_x86_feature_detected!("avx")),
            ("avx2", is_x86_feature_detected!("avx2")),
            ("fma", is_x86_feature_detected!("fma")),
        ] {
            if present {
                cpu_features.push(name.to_string());
            }
        }
        methods.push("is_x86_feature_detected (runtime CPU feature detection)".into());
    }
    #[cfg(target_arch = "aarch64")]
    {
        cpu_features.push("aarch64".to_string());
        methods.push("target architecture (aarch64)".into());
    }

    // --- memory ---------------------------------------------------------------------
    let mut memory = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    let mut system_ram_mb = 0u64;
    // SAFETY: `memory` is a correctly laid out, zeroed, properly sized buffer and the call
    // writes only within it.
    unsafe {
        if GlobalMemoryStatusEx(&mut memory) != 0 {
            system_ram_mb = memory.total_phys / (1024 * 1024);
            methods.push("GlobalMemoryStatusEx (physical memory)".into());
        } else {
            warnings.push("physical memory could not be read".into());
        }
    }

    // --- power ---------------------------------------------------------------------
    let mut status = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: u32::MAX,
        battery_full_life_time: u32::MAX,
    };
    let mut power_source = PowerSource::Unknown;
    let mut battery_percent = None;
    let mut has_battery = false;
    // SAFETY: as above; the structure is fully initialised before the call.
    unsafe {
        if GetSystemPowerStatus(&mut status) != 0 {
            has_battery = status.battery_flag != 128 && status.battery_flag != 255;
            power_source = match status.ac_line_status {
                1 => PowerSource::Ac,
                0 => PowerSource::Battery,
                _ => PowerSource::Unknown,
            };
            if status.battery_life_percent <= 100 {
                battery_percent = Some(status.battery_life_percent);
            }
            methods.push("GetSystemPowerStatus (AC/battery state)".into());
        } else {
            warnings.push("power source could not be read".into());
        }
    }

    // --- display ---------------------------------------------------------------------
    let mut display = None;
    // SAFETY: two scalar queries with no pointer arguments.
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        if w > 0 && h > 0 {
            display = Some(DisplayInfo {
                width: w as u32,
                height: h as u32,
                // The refresh rate needs a display-mode query that this provider does not
                // perform yet; 0 records "not established" rather than a guessed 60.
                refresh_hz: 0,
            });
            methods.push("GetSystemMetrics (primary display extent); refresh rate not queried".into());
            warnings.push("display refresh rate was not established".into());
        } else {
            warnings.push("primary display extent could not be read".into());
        }
    }

    // --- graphics adapters ---------------------------------------------------------------
    let mut adapters: Vec<String> = Vec::new();
    // SAFETY: the buffer is initialised with a valid cb and passed by pointer; the API writes
    // within it and returns 0 when the index is past the last adapter.
    unsafe {
        let mut index = 0u32;
        loop {
            let mut device = DisplayDeviceW {
                cb: std::mem::size_of::<DisplayDeviceW>() as u32,
                device_name: [0; 32],
                device_string: [0; 128],
                state_flags: 0,
                device_id: [0; 128],
                device_key: [0; 128],
            };
            if EnumDisplayDevicesW(std::ptr::null(), index, &mut device, 0) == 0 {
                break;
            }
            let name = wide_to_string(&device.device_string);
            if !name.is_empty() {
                adapters.push(name);
            }
            index += 1;
            if index > 16 {
                break;
            }
        }
        if !adapters.is_empty() {
            methods.push("EnumDisplayDevicesW (display adapter descriptions)".into());
        }
    }

    let (gpus, gpu_warnings) = match dxgi::enumerate_adapters() {
        Ok(list) if !list.is_empty() => {
            methods.push("DXGI IDXGIFactory1::EnumAdapters1 / IDXGIAdapter1::GetDesc1 (adapters, VRAM)".into());
            (list, Vec::new())
        }
        Ok(_) => {
            // No DXGI adapters: fall back to names only, with memory explicitly unknown.
            if adapters.is_empty() {
                warnings.push("no graphics adapter could be identified".into());
            }
            (
                adapters
                    .into_iter()
                    .map(|name| GpuInfo {
                        vendor: vendor_from_name(&name),
                        name,
                        dedicated_vram_mb: 0,
                        integrated: false,
                        driver_version: None,
                        feature_level: None,
                    })
                    .collect::<Vec<_>>(),
                vec!["graphics adapters were identified by description only; dedicated memory is unknown".to_string()],
            )
        }
        Err(e) => {
            warnings.push(format!("DXGI enumeration failed: {e}"));
            (
                adapters
                    .into_iter()
                    .map(|name| GpuInfo {
                        vendor: vendor_from_name(&name),
                        name,
                        dedicated_vram_mb: 0,
                        integrated: false,
                        driver_version: None,
                        feature_level: None,
                    })
                    .collect::<Vec<_>>(),
                vec![],
            )
        }
    };
    warnings.extend(gpu_warnings);
    if !gpus.is_empty() && gpus.iter().all(|g| g.dedicated_vram_mb == 0) {
        warnings.push(
            "dedicated video memory is reported as unknown; VRAM-specific reasoning will be withheld".into(),
        );
    }

    let device_class = classify(has_battery, &gpus, system_ram_mb);

    let hardware = HardwareProfile {
        captured_at_unix: now_unix(),
        os_name: std::env::var("OS").unwrap_or_else(|_| "Windows".into()),
        os_version: std::env::var("OS").unwrap_or_else(|_| "unknown".into()),
        os_build: os_build(),
        arch,
        cpu_name,
        physical_cores,
        logical_cores,
        cpu_features,
        gpus,
        system_ram_mb,
        display,
        device_class,
        power_source,
        battery_percent,
        // No supported monitoring interface is wired up yet; reporting none is the honest answer.
        sensors: Vec::new(),
        provenance: methods.clone(),
    };

    warnings.push(
        "temperature, power and utilisation sensors are not read by this provider; readings are reported as unavailable"
            .into(),
    );

    Detection { hardware, methods, warnings }
}

fn os_build() -> String {
    std::env::var("OS").unwrap_or_else(|_| "unknown".into())
}

fn classify(has_battery: bool, gpus: &[GpuInfo], ram_mb: u64) -> DeviceClass {
    let discrete = gpus
        .iter()
        .filter(|g| !g.integrated)
        .max_by_key(|g| g.dedicated_vram_mb);
    match (has_battery, discrete) {
        (true, Some(g)) if g.dedicated_vram_mb >= 4096 => DeviceClass::GamingLaptop,
        (true, _) => DeviceClass::BudgetLaptop,
        (false, Some(_)) if ram_mb >= 16_384 => DeviceClass::GamingDesktop,
        (false, Some(_)) => DeviceClass::LowEndDesktop,
        (false, None) if gpus.iter().any(|g| g.integrated) => DeviceClass::IntegratedGraphics,
        _ => DeviceClass::Unknown,
    }
}

fn vendor_from_name(name: &str) -> GpuVendor {
    let n = name.to_ascii_lowercase();
    if n.contains("nvidia") || n.contains("geforce") || n.contains("quadro") {
        GpuVendor::Nvidia
    } else if n.contains("amd") || n.contains("radeon") || n.contains("ati ") {
        GpuVendor::Amd
    } else if n.contains("intel") {
        GpuVendor::Intel
    } else if n.contains("qualcomm") || n.contains("adreno") {
        GpuVendor::Qualcomm
    } else if n.contains("microsoft") {
        GpuVendor::Microsoft
    } else {
        GpuVendor::Unknown
    }
}

fn wide_to_string(chars: &[u16]) -> String {
    let end = chars.iter().position(|c| *c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}
