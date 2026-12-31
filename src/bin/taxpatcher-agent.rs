//! `taxpatcher-agent` — the lightweight per-user background component.
//!
//! It sits in the notification area, watches for a known game starting (by comparing process
//! image paths with discovered install directories), shows battery/AC state, and reports its own
//! measured idle budget. It never applies a saved patch: a launch produces a notification only.
//!
//! Everything here is optional and reversible: startup is one value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, removed by `--startup remove`.

#![cfg_attr(not(windows), allow(dead_code))]

use taxpatcher_core::agent::{self, IdleBudget, Watch};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    {
        std::process::exit(win::run(&args));
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        println!("taxpatcher-agent: the background agent runs on Windows only");
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use taxpatcher_core::games;
    use taxpatcher_core::model::{now_unix, PowerSource};

    use std::ffi::c_void;
    use std::path::PathBuf;

    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const REG_SZ: u32 = 1;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_VALUE: &str = "TaxPatcherAgent";

    const NIM_ADD: u32 = 0;
    const NIM_MODIFY: u32 = 1;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;
    const NIF_INFO: u32 = 0x0000_0010;
    const NIIF_INFO: u32 = 0x0000_0001;
    const CALLBACK_MESSAGE: u32 = 0x8001;

    const WM_DESTROY: u32 = 0x0002;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_APP: u32 = 0x8000;

    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_RETURNCMD: u32 = 0x0100;

    const POLL_INTERVAL_MS: u32 = 10_000;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: isize,
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: isize,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
        fn ShellExecuteW(
            hwnd: isize,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(class: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut c_void,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, message: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(message: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(message: *const Msg) -> i32;
        fn DispatchMessageW(message: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn SetTimer(hwnd: isize, id: usize, elapse: u32, proc: *const c_void) -> usize;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(menu: isize, flags: u32, id: usize, item: *const u16) -> i32;
        fn TrackPopupMenu(
            menu: isize,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: isize,
            rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(menu: isize) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn LoadIconW(instance: isize, name: *const u16) -> isize;
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetCurrentProcess() -> isize;
        fn GetCurrentProcessId() -> u32;
        fn CloseHandle(handle: isize) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(
            process: isize,
            flags: u32,
            buffer: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn K32GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
        fn GetProcessTimes(
            process: isize,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetTickCount64() -> u64;
        fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn RegSetKeyValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            kind: u32,
            data: *const c_void,
            size: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(hkey: isize, subkey: *const u16, value: *const u16) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn to_wide_fixed(text: &str, buffer: &mut [u16]) {
        let encoded: Vec<u16> = text.encode_utf16().collect();
        let count = encoded.len().min(buffer.len().saturating_sub(1));
        buffer[..count].copy_from_slice(&encoded[..count]);
        buffer[count] = 0;
    }

    fn from_wide(buffer: &[u16]) -> String {
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..end])
    }

    // ---- startup entry ---------------------------------------------------------------------

    fn startup_installed() -> bool {
        let subkey = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let mut buffer = [0u16; 512];
        let mut size = (buffer.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };
        status == 0 && agent::parse_startup_command(&from_wide(&buffer)).is_some()
    }

    fn startup_install() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = agent::startup_command(&exe.to_string_lossy());
        let subkey = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let data = wide(&command);
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                data.as_ptr() as *const c_void,
                (data.len() * 2) as u32,
            )
        };
        if status != 0 {
            return Err(format!("registry write failed with code {status}"));
        }
        Ok(command)
    }

    fn startup_remove() -> Result<(), String> {
        let subkey = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, subkey.as_ptr(), value.as_ptr()) };
        if status != 0 && status != 2 {
            return Err(format!("registry delete failed with code {status}"));
        }
        Ok(())
    }

    // ---- measurement -----------------------------------------------------------------------

    fn idle_budget() -> IdleBudget {
        let process = unsafe { GetCurrentProcess() };
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        unsafe { K32GetProcessMemoryInfo(process, &mut counters, counters.cb) };
        let mut creation = FileTime { low: 0, high: 0 };
        let mut exit = FileTime { low: 0, high: 0 };
        let mut kernel = FileTime { low: 0, high: 0 };
        let mut user = FileTime { low: 0, high: 0 };
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
        let ticks = |t: &FileTime| ((t.high as u64) << 32) | t.low as u64;
        let cpu_ms = (ticks(&kernel) + ticks(&user)) / 10_000;
        IdleBudget {
            working_set_kb: (counters.working_set_size / 1024) as u64,
            cpu_time_ms: cpu_ms,
            uptime_s: unsafe { GetTickCount64() } / 1000,
            poll_interval_s: POLL_INTERVAL_MS / 1000,
            note: "measured on this agent process".into(),
        }
    }

    fn power_line() -> String {
        let mut status = SystemPowerStatus {
            ac_line_status: 255,
            battery_flag: 128,
            battery_life_percent: 255,
            system_status_flag: 0,
            battery_life_time: 0,
            battery_full_life_time: 0,
        };
        unsafe { GetSystemPowerStatus(&mut status) };
        match status.ac_line_status {
            1 => "AC".to_string(),
            0 => {
                let source = PowerSource::Battery;
                if status.battery_life_percent <= 100 {
                    format!("{:?} {}%", source, status.battery_life_percent)
                } else {
                    format!("{source:?}")
                }
            }
            _ => "power source unknown".to_string(),
        }
    }

    // ---- processes -------------------------------------------------------------------------

    fn process_image(pid: u32) -> Option<String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle == 0 {
            return None;
        }
        let mut buffer = [0u16; 512];
        let mut size = buffer.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            None
        } else {
            Some(String::from_utf16_lossy(&buffer[..size as usize]))
        }
    }

    fn running_images() -> Vec<String> {
        let mut images = Vec::new();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == -1 || snapshot == 0 {
            return images;
        }
        let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while more {
            if let Some(path) = process_image(entry.th32_process_id) {
                images.push(path);
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        unsafe { CloseHandle(snapshot) };
        images
    }

    // ---- tray ------------------------------------------------------------------------------

    struct Tray {
        hwnd: isize,
        watches: Vec<Watch>,
        reported: Vec<String>,
        budget_text: String,
        ticks: u32,
    }

    extern "system" fn window_proc(hwnd: isize, message: u32, w_param: usize, l_param: isize) -> isize {
        match message {
            WM_TIMER => 0,
            CALLBACK_MESSAGE => {
                if l_param as u32 == WM_RBUTTONUP {
                    show_menu(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, w_param, l_param) },
        }
    }

    fn show_menu(hwnd: isize) {
        let menu = unsafe { CreatePopupMenu() };
        if menu == 0 {
            return;
        }
        let items: [(&str, usize); 4] = [
            ("Open TaxPatcher", 1),
            ("Idle budget…", 2),
            ("Start with Windows", 3),
            ("Exit", 4),
        ];
        for (label, id) in items {
            let text = wide(label);
            unsafe { AppendMenuW(menu, 0, id, text.as_ptr()) };
        }
        let mut point = Point { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut point) };
        unsafe { SetForegroundWindow(hwnd) };
        let choice = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD,
                point.x,
                point.y,
                0,
                hwnd,
                std::ptr::null(),
            )
        };
        unsafe { DestroyMenu(menu) };
        match choice {
            1 => {
                if let Ok(exe) = std::env::current_exe() {
                    let target = exe.with_file_name("TaxPatcher.exe");
                    let operation = wide("open");
                    let file = wide(&target.to_string_lossy());
                    unsafe {
                        ShellExecuteW(
                            0,
                            operation.as_ptr(),
                            file.as_ptr(),
                            std::ptr::null(),
                            std::ptr::null(),
                            1,
                        )
                    };
                }
            }
            2 => {
                let budget = idle_budget();
                let text = wide(&format!(
                    "{}\n\nThis is the measured cost of the agent process itself.",
                    budget.render()
                ));
                let caption = wide("TaxPatcher background agent");
                unsafe { MessageBoxW(hwnd, text.as_ptr(), caption.as_ptr(), 0x40) };
            }
            3 => {
                let done = if startup_installed() {
                    startup_remove().map(|_| "Startup entry removed.")
                } else {
                    startup_install().map(|_| "Started with Windows.")
                };
                if let Ok(message) = done {
                    let text = wide(message);
                    let caption = wide("TaxPatcher background agent");
                    unsafe { MessageBoxW(hwnd, text.as_ptr(), caption.as_ptr(), 0x40) };
                }
            }
            _ => unsafe { PostQuitMessage(0) },
        }
    }

    fn ballon(hwnd: isize, icon_data: &mut NotifyIconDataW, title: &str, body: &str) {
        to_wide_fixed(title, &mut icon_data.sz_info_title);
        to_wide_fixed(body, &mut icon_data.sz_info);
        icon_data.u_flags = NIF_INFO;
        icon_data.dw_info_flags = NIIF_INFO;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, icon_data) };
        icon_data.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        let _ = hwnd;
    }

    pub fn run(args: &[String]) -> i32 {
        match args.first().map(|s| s.as_str()) {
            Some("--startup") => match args.get(1).map(|s| s.as_str()) {
                Some("install") => match startup_install() {
                    Ok(cmd) => {
                        println!("startup entry written: {cmd}");
                        0
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        2
                    }
                },
                Some("remove") => match startup_remove() {
                    Ok(()) => {
                        println!("startup entry removed");
                        0
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        2
                    }
                },
                _ => {
                    println!("usage: taxpatcher-agent --startup install|remove");
                    2
                }
            },
            Some("--report") => {
                let budget = idle_budget();
                println!("{}", serde_json::to_string_pretty(&budget).unwrap_or_default());
                println!("{} · {}\n{}", budget.render(), power_line(), now_unix());
                0
            }
            Some("--once") => {
                let discovery = games::discover(None);
                let watches = agent::watches_from(&discovery);
                let images = running_images();
                let mut matches = Vec::new();
                let mut seen: Vec<String> = Vec::new();
                for image in &images {
                    for watch in &watches {
                        if agent::match_launched(std::slice::from_ref(watch), image, &seen).is_some() {
                            seen.push(watch.game_id.clone());
                            matches.push(serde_json::json!({
                                "game": watch.game_id,
                                "title": watch.title,
                                "image": image,
                            }));
                        }
                    }
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "watches": watches.len(),
                        "processes": images.len(),
                        "matches": matches,
                        "power": power_line(),
                    }))
                    .unwrap_or_default()
                );
                0
            }
            Some("--help") | Some("-h") => {
                println!("taxpatcher-agent [--background] | --startup install|remove | --report | --once");
                0
            }
            _ => run_tray(),
        }
    }

    fn run_tray() -> i32 {
        let discovery = games::discover(None);
        let watches = agent::watches_from(&discovery);
        let class_name = wide("TaxPatcherAgentWindow");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(window_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: 0,
        };
        unsafe { RegisterClassExW(&class) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                instance,
                std::ptr::null_mut(),
            )
        };
        if hwnd == 0 {
            eprintln!("could not create the agent window");
            return 2;
        }

        let mut icon_data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: CALLBACK_MESSAGE,
            h_icon: unsafe { LoadIconW(0, 32512 as *const u16) },
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: [0; 16],
            h_balloon_icon: 0,
        };
        to_wide_fixed(&format!("TaxPatcher agent · {}", power_line()), &mut icon_data.sz_tip);
        unsafe { Shell_NotifyIconW(NIM_ADD, &mut icon_data) };
        unsafe { SetTimer(hwnd, 1, POLL_INTERVAL_MS, std::ptr::null()) };

        let mut tray = Tray {
            hwnd,
            watches,
            reported: Vec::new(),
            budget_text: String::new(),
            ticks: 0,
        };

        let mut message: Msg = unsafe { std::mem::zeroed() };
        loop {
            let received = unsafe { GetMessageW(&mut message, 0, 0, 0) };
            if received <= 0 {
                break;
            }
            if message.message == WM_TIMER {
                tray.ticks = tray.ticks.wrapping_add(1);
                if tray.ticks % 60 == 0 {
                    tray.watches = agent::watches_from(&games::discover(None));
                }
                let images = running_images();
                for image in &images {
                    if let Some(watch) = agent::match_launched(&tray.watches, image, &tray.reported) {
                        tray.reported.push(watch.game_id.clone());
                        let title = format!("{} detected", watch.title);
                        let body = "Open TaxPatcher to review saved profiles. Nothing is applied automatically.";
                        ballon(tray.hwnd, &mut icon_data, &title, body);
                    }
                }
                to_wide_fixed(
                    &format!("TaxPatcher agent · {} · {} games watched", power_line(), tray.watches.len()),
                    &mut icon_data.sz_tip,
                );
                icon_data.u_flags = NIF_TIP;
                unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut icon_data) };
                continue;
            }
            unsafe { TranslateMessage(&message) };
            unsafe { DispatchMessageW(&message) };
        }
        unsafe { Shell_NotifyIconW(NIM_DELETE, &mut icon_data) };
        0
    }

    // Keeps the unused-import lint quiet on builds where a helper is not reached.
    #[allow(dead_code)]
    fn unused(_: PathBuf, _: u32) {
        let _ = WM_COMMAND;
        let _ = WM_APP;
        let _ = unsafe { GetCurrentProcessId() };
    }
}
