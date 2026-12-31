//! DXGI adapter enumeration.
//!
//! DXGI is the documented source for adapter identity, vendor id and dedicated video memory,
//! and it needs no elevation. The interfaces are consumed directly here rather than through a
//! generated binding: the vtable order of `IDXGIFactory1` and `IDXGIAdapter1` is fixed by the
//! public headers, and each call below states the slot it uses.
//!
//! This code has not been executed on physical Windows hardware in this repository.

use crate::model::{GpuInfo, GpuVendor};
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

/// `{770aae78-f26f-4dba-a829-253c83d1b387}` — `IDXGIFactory1`.
const IID_IDXGIFACTORY1: Guid = Guid {
    d1: 0x770a_ae78,
    d2: 0xf26f,
    d3: 0x4dba,
    d4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
};

/// `{29038f61-3839-4626-91fd-08f08605279d}` — `IDXGIAdapter1`.
const IID_IDXGIADAPTER1: Guid = Guid {
    d1: 0x2903_8f61,
    d2: 0x3839,
    d3: 0x4626,
    d4: [0x91, 0xfd, 0x08, 0xf0, 0x86, 0x05, 0x27, 0x9d],
};

/// `DXGI_ADAPTER_DESC1`, as declared by `dxgi.h`.
#[repr(C)]
#[allow(dead_code)]
struct AdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    sub_sys_id: u32,
    sub_vendor_id: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    luid_low_part: u32,
    luid_high_part: u32,
    flags: u32,
}

const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

// vtable slots, counting from QueryInterface at 0.
const SLOT_RELEASE: usize = 2;
const SLOT_ENUM_ADAPTERS1: usize = 12; // IDXGIFactory1
const SLOT_GET_DESC1: usize = 10; // IDXGIAdapter1

type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut AdapterDesc1) -> i32;

#[link(name = "dxgi")]
extern "system" {
    fn CreateDXGIFactory1(riid: *const Guid, factory: *mut *mut c_void) -> i32;
}

pub fn enumerate_adapters() -> Result<Vec<GpuInfo>, String> {
    let mut factory: *mut c_void = std::ptr::null_mut();
    // SAFETY: the interface identifier and out-pointer are valid; on failure nothing is written.
    unsafe {
        if CreateDXGIFactory1(&IID_IDXGIFACTORY1, &mut factory) != 0 || factory.is_null() {
            return Err("CreateDXGIFactory1 failed".into());
        }
    }

    let mut adapters = Vec::new();
    // SAFETY: every call below uses the slot for the method named, on interfaces DXGI returned
    // for those identifiers, and every acquired interface is released exactly once.
    unsafe {
        let factory_vtbl = *(factory as *const *const usize);
        let enum_adapters1: EnumAdapters1Fn = std::mem::transmute(*factory_vtbl.add(SLOT_ENUM_ADAPTERS1));
        let release_factory: ReleaseFn = std::mem::transmute(*factory_vtbl.add(SLOT_RELEASE));

        let mut index: u32 = 0;
        loop {
            let mut adapter: *mut c_void = std::ptr::null_mut();
            if enum_adapters1(factory, index, &mut adapter) != 0 || adapter.is_null() {
                break;
            }
            let adapter_vtbl = *(adapter as *const *const usize);
            let get_desc1: GetDesc1Fn = std::mem::transmute(*adapter_vtbl.add(SLOT_GET_DESC1));
            let release_adapter: ReleaseFn = std::mem::transmute(*adapter_vtbl.add(SLOT_RELEASE));

            let mut desc: AdapterDesc1 = std::mem::zeroed();
            if get_desc1(adapter, &mut desc) == 0 {
                if desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE == 0 {
                    let name = wide_to_string(&desc.description);
                    if !name.is_empty() {
                        let dedicated_mb = (desc.dedicated_video_memory / (1024 * 1024)) as u64;
                        adapters.push(GpuInfo {
                            name,
                            vendor: vendor_of(desc.vendor_id),
                            dedicated_vram_mb: dedicated_mb,
                            // A universal-memory adapter reports no dedicated video memory.
                            integrated: dedicated_mb == 0,
                            driver_version: None,
                            feature_level: None,
                        });
                    }
                }
            }
            release_adapter(adapter);
            index += 1;
            if index > 16 {
                break;
            }
        }
        release_factory(factory);
    }

    Ok(adapters)
}

fn vendor_of(vendor_id: u32) -> GpuVendor {
    match vendor_id {
        0x10DE => GpuVendor::Nvidia,
        0x1002 | 0x1022 => GpuVendor::Amd,
        0x8086 => GpuVendor::Intel,
        0x1414 => GpuVendor::Microsoft,
        0x5143 => GpuVendor::Qualcomm,
        _ => GpuVendor::Other,
    }
}

fn wide_to_string(chars: &[u16]) -> String {
    let end = chars.iter().position(|c| *c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}

#[allow(dead_code)]
fn _assert_iid_sizes() {
    // `IDXGIAdapter1` is requested by identifier only; the constant exists so the intent is
    // explicit for anyone extending this module to query adapters by interface.
    let _ = IID_IDXGIADAPTER1;
}
