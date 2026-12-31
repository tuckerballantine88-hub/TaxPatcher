//! TaxBench live capture: a real-time ETW consumer for presentation events.
//!
//! On Windows the consumer opens a real-time event-trace session, enables the DXGI and Direct3D 9
//! providers and reads their Present events for one process. The interval between consecutive
//! present completions is the rendered frame interval, so a run recorded here carries
//! `Provenance::Measured`. Nothing is injected into the game and no capture file is produced.
//!
//! The statistics themselves live in [`crate::bench`]; this module only produces intervals.
//!
//! The ETW structures below are written by hand to the documented Windows x64 layout. They have
//! been compiled but not exercised against a live game in the environment this was built in.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Progress written while a live session runs, so a front end can show a counter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveProgress {
    pub pid: u32,
    pub intervals: usize,
    pub elapsed_ms: f64,
    pub state: String,
    pub reason: String,
}

/// Converts presentation timestamps into intervals. Pure logic, testable on any platform.
pub struct PresentSampler {
    target_pid: u32,
    qpc_freq: u64,
    last_ticks: Option<i64>,
    intervals: Vec<f64>,
    accepted: u64,
    ignored: u64,
}

impl PresentSampler {
    pub fn new(target_pid: u32, qpc_freq: u64) -> PresentSampler {
        PresentSampler {
            target_pid,
            qpc_freq: qpc_freq.max(1),
            last_ticks: None,
            intervals: Vec::new(),
            accepted: 0,
            ignored: 0,
        }
    }

    /// Records one present-completion timestamp. Events for other processes, and timestamps that
    /// do not advance, are ignored rather than turned into invented intervals.
    pub fn on_present(&mut self, pid: u32, timestamp_ticks: i64) {
        if pid != self.target_pid {
            self.ignored += 1;
            return;
        }
        if let Some(previous) = self.last_ticks {
            if timestamp_ticks <= previous {
                self.ignored += 1;
                return;
            }
            let delta = (timestamp_ticks - previous) as f64 * 1000.0 / self.qpc_freq as f64;
            if delta.is_finite() && delta > 0.0 {
                self.intervals.push(delta);
                self.accepted += 1;
            }
        }
        self.last_ticks = Some(timestamp_ticks);
    }

    pub fn intervals(&self) -> &[f64] {
        &self.intervals
    }

    pub fn accepted(&self) -> u64 {
        self.accepted
    }

    pub fn ignored(&self) -> u64 {
        self.ignored
    }

    pub fn elapsed_ms(&self) -> f64 {
        self.intervals.iter().sum()
    }
}

pub fn write_progress(path: &Path, progress: &LiveProgress) {
    if let Ok(text) = serde_json::to_string_pretty(progress) {
        let staged = path.with_extension("json.tmp");
        if std::fs::write(&staged, text).is_ok() {
            let _ = std::fs::rename(&staged, path);
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const EVENT_TRACE_CONTROL_STOP: u32 = 1;
    const EVENT_CONTROL_CODE_ENABLE_PROVIDER: u32 = 1;
    const TRACE_LEVEL_VERBOSE: u8 = 5;
    const PROCESS_TRACE_MODE_REAL_TIME: u32 = 0x0000_0100;
    const PROCESS_TRACE_MODE_EVENT_RECORD: u32 = 0x0000_0004;
    const EVENT_TRACE_REAL_TIME_MODE: u32 = 0x0000_0100;
    const WNODE_FLAG_TRACED_GUID: u32 = 0x0002_0000;

    // Microsoft-Windows-DXGI: Present_Stop is event 43.
    const DXGI_PROVIDER: Guid = Guid {
        d1: 0xCA11_C036,
        d2: 0x0102,
        d3: 0x4A2D,
        d4: [0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9],
    };
    const DXGI_PRESENT_STOP: u16 = 43;

    // Microsoft-Windows-D3D9: Present_Stop is event 2.
    const D3D9_PROVIDER: Guid = Guid {
        d1: 0x783A_CA0A,
        d2: 0x790E,
        d3: 0x4D7F,
        d4: [0x84, 0x51, 0xAA, 0x85, 0x05, 0x11, 0xC6, 0xB4],
    };
    const D3D9_PRESENT_STOP: u16 = 2;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        d1: u32,
        d2: u16,
        d3: u16,
        d4: [u8; 8],
    }

    #[repr(C)]
    struct EventDescriptor {
        id: u16,
        version: u8,
        channel: u8,
        level: u8,
        opcode: u8,
        task: u16,
        keyword: u64,
    }

    #[repr(C)]
    struct EventHeader {
        size: u16,
        header_type: u16,
        flags: u16,
        event_property: u16,
        thread_id: u32,
        process_id: u32,
        timestamp: i64,
        provider_id: Guid,
        event_descriptor: EventDescriptor,
        processor_time: u64,
        activity_id: Guid,
    }

    #[repr(C)]
    struct EventRecord {
        event_header: EventHeader,
        buffer_context: u32,
        extended_data_count: u16,
        user_data_length: u16,
        user_data: *const u8,
        user_context: *const c_void,
    }

    /// `EVENT_TRACE_PROPERTIES`: a 48-byte `WNODE_HEADER` followed by a 72-byte body (120 bytes).
    #[repr(C)]
    struct EventTraceProperties {
        buffer_size: u32,
        provider_id: u32,
        historical_context: u64,
        time_stamp: i64,
        guid: Guid,
        client_context: u32,
        flags: u32,
        trace_buffer_size: u32,
        minimum_buffers: u32,
        maximum_buffers: u32,
        maximum_file_size: u32,
        log_file_mode: u32,
        flush_timer: u32,
        enable_flags: u32,
        age_limit: i32,
        number_of_buffers: u32,
        free_buffers: u32,
        events_lost: u32,
        buffers_written: u32,
        log_buffers_lost: u32,
        real_time_buffers_lost: u32,
        logger_thread_id: usize,
        log_file_name_offset: u32,
        logger_name_offset: u32,
    }

    /// `EVENT_TRACE_LOGFILEW` with the two variable-length members held as opaque aligned space.
    #[repr(C)]
    struct EventTraceLogfileW {
        log_file_name: *mut u16,
        logger_name: *mut u16,
        current_time: i64,
        buffers_read: u32,
        process_trace_mode: u32,
        current_event: [u64; 13],
        logfile_header: [u64; 34],
        buffer_callback: *const c_void,
        buffer_size: u32,
        filled: u32,
        events_lost: u32,
        pad: u32,
        event_record_callback: Option<extern "system" fn(*mut EventRecord)>,
        is_kernel_trace: u32,
        pad2: u32,
        context: *mut c_void,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, properties: *mut EventTraceProperties) -> u32;
        fn ControlTraceW(
            session: u64,
            name: *const u16,
            properties: *mut EventTraceProperties,
            control: u32,
        ) -> u32;
        fn EnableTraceEx2(
            session: u64,
            provider: *const Guid,
            control: u32,
            level: u8,
            match_any_keyword: u64,
            match_all_keyword: u64,
            timeout: u32,
            parameters: *const c_void,
        ) -> u32;
        fn OpenTraceW(logfile: *mut EventTraceLogfileW) -> u64;
        fn ProcessTrace(handles: *mut u64, count: u32, start: *const c_void, end: *const c_void) -> u32;
        fn CloseTrace(handle: u64) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    }

    fn qpc_frequency() -> Result<u64, String> {
        let mut freq: i64 = 0;
        let ok = unsafe { QueryPerformanceFrequency(&mut freq) };
        if ok == 0 || freq <= 0 {
            return Err("QueryPerformanceFrequency failed".into());
        }
        Ok(freq as u64)
    }

    fn session_guid(pid: u32) -> Guid {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Guid {
            d1: (now & 0xFFFF_FFFF) as u32,
            d2: (now >> 32) as u16,
            d3: pid as u16,
            d4: [0x54, 0x50, 0x42, 0x45, 0x4E, 0x43, 0x48, 0x31],
        }
    }

    fn session_properties(name: &str, pid: u32, mode: u32) -> Vec<u64> {
        let name_wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let header = std::mem::size_of::<EventTraceProperties>();
        let total = header + name_wide.len() * 2;
        let mut buffer = vec![0u64; total.div_ceil(8)];
        unsafe {
            let props = buffer.as_mut_ptr() as *mut EventTraceProperties;
            (*props).buffer_size = total as u32;
            (*props).guid = session_guid(pid);
            (*props).client_context = 1; // query-performance-counter timestamps
            (*props).flags = WNODE_FLAG_TRACED_GUID;
            (*props).log_file_mode = mode;
            (*props).minimum_buffers = 2;
            (*props).maximum_buffers = 32;
            (*props).log_file_name_offset = 0;
            (*props).logger_name_offset = header as u32;
            let destination = (buffer.as_mut_ptr() as *mut u8).add(header) as *mut u16;
            std::ptr::copy_nonoverlapping(name_wide.as_ptr(), destination, name_wide.len());
        }
        buffer
    }

    fn is_present_stop(provider: &Guid, id: u16) -> bool {
        (provider.d1 == DXGI_PROVIDER.d1 && id == DXGI_PRESENT_STOP)
            || (provider.d1 == D3D9_PROVIDER.d1 && id == D3D9_PRESENT_STOP)
    }

    extern "system" fn on_event(record: *mut EventRecord) {
        if record.is_null() {
            return;
        }
        unsafe {
            let record = &*record;
            let header = &record.event_header;
            if !is_present_stop(&header.provider_id, header.event_descriptor.id) {
                return;
            }
            let context = record.user_context as *const Mutex<PresentSampler>;
            if context.is_null() {
                return;
            }
            if let Ok(mut sampler) = (*context).lock() {
                sampler.on_present(header.process_id, header.timestamp);
            }
        }
    }

    pub fn capture(
        pid: u32,
        seconds: u32,
        progress: Option<&Path>,
        stop_file: Option<&Path>,
    ) -> Result<Vec<f64>, String> {
        if pid == 0 {
            return Err("a live session needs a process id".into());
        }
        let freq = qpc_frequency()?;
        let sampler = Arc::new(Mutex::new(PresentSampler::new(pid, freq)));
        let session_name = format!("TaxPatcherBench-{}", std::process::id());
        let name_wide: Vec<u16> = session_name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut props = session_properties(&session_name, pid, EVENT_TRACE_REAL_TIME_MODE);

        let mut session: u64 = 0;
        let status = unsafe {
            StartTraceW(&mut session, name_wide.as_ptr(), props.as_mut_ptr() as *mut EventTraceProperties)
        };
        if status != 0 {
            return Err(format!("StartTrace failed with code {status}"));
        }

        for provider in [DXGI_PROVIDER, D3D9_PROVIDER] {
            let enabled = unsafe {
                EnableTraceEx2(
                    session,
                    &provider,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                    TRACE_LEVEL_VERBOSE,
                    0,
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            if enabled != 0 {
                let _ = unsafe {
                    ControlTraceW(
                        0,
                        name_wide.as_ptr(),
                        props.as_mut_ptr() as *mut EventTraceProperties,
                        EVENT_TRACE_CONTROL_STOP,
                    )
                };
                return Err(format!("EnableTraceEx2 failed with code {enabled}"));
            }
        }

        let mut logfile = EventTraceLogfileW {
            log_file_name: std::ptr::null_mut(),
            logger_name: name_wide.as_ptr() as *mut u16,
            current_time: 0,
            buffers_read: 0,
            process_trace_mode: PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD,
            current_event: [0; 13],
            logfile_header: [0; 34],
            buffer_callback: std::ptr::null(),
            buffer_size: 0,
            filled: 0,
            events_lost: 0,
            pad: 0,
            event_record_callback: Some(on_event),
            is_kernel_trace: 0,
            pad2: 0,
            context: Arc::as_ptr(&sampler) as *mut c_void,
        };

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle == u64::MAX || trace_handle == 0 {
            let _ = unsafe {
                ControlTraceW(
                    0,
                    name_wide.as_ptr(),
                    props.as_mut_ptr() as *mut EventTraceProperties,
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            return Err("OpenTrace failed".into());
        }

        let handles = Arc::new(Mutex::new(vec![trace_handle]));
        let worker_handles = handles.clone();
        let worker = std::thread::spawn(move || {
            if let Ok(mut guard) = worker_handles.lock() {
                let _ = unsafe {
                    ProcessTrace(guard.as_mut_ptr(), 1, std::ptr::null(), std::ptr::null())
                };
            }
        });

        let started = Instant::now();
        let reason = loop {
            std::thread::sleep(Duration::from_millis(500));
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let (intervals, state) = sampler
                .lock()
                .map(|s| (s.intervals().len(), "capturing"))
                .unwrap_or((0, "capturing"));
            if let Some(path) = progress {
                write_progress(
                    path,
                    &LiveProgress {
                        pid,
                        intervals,
                        elapsed_ms,
                        state: state.to_string(),
                        reason: String::new(),
                    },
                );
            }
            if stop_file.map(|f| f.exists()).unwrap_or(false) {
                break "stop requested";
            }
            if started.elapsed().as_secs() >= seconds as u64 {
                break "duration reached";
            }
        };

        // ControlTraceW with a null handle and the session name stops the named session, which
        // makes the blocking ProcessTrace call return.
        let _ = unsafe {
            ControlTraceW(
                0,
                name_wide.as_ptr(),
                props.as_mut_ptr() as *mut EventTraceProperties,
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        let _ = worker.join();
        let _ = unsafe { CloseTrace(trace_handle) };

        let intervals = sampler
            .lock()
            .map(|s| s.intervals().to_vec())
            .unwrap_or_default();
        if let Some(path) = progress {
            write_progress(
                path,
                &LiveProgress {
                    pid,
                    intervals: intervals.len(),
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                    state: "finished".into(),
                    reason: reason.to_string(),
                },
            );
        }
        Ok(intervals)
    }
}

/// Runs a live capture and returns the recorded frame intervals in milliseconds.
/// On other platforms this reports that the interface is unavailable rather than inventing one.
pub fn capture(
    pid: u32,
    seconds: u32,
    progress: Option<&Path>,
    stop_file: Option<&Path>,
) -> Result<Vec<f64>, String> {
    #[cfg(windows)]
    {
        win::capture(pid, seconds, progress, stop_file)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, seconds, progress, stop_file);
        Err("live ETW capture is only available on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_are_derived_from_present_timestamps() {
        // 10 MHz counter: 100 000 ticks = 10 ms.
        let mut sampler = PresentSampler::new(42, 10_000_000);
        sampler.on_present(42, 1_000_000);
        sampler.on_present(42, 1_100_000);
        sampler.on_present(42, 1_200_000);
        let intervals = sampler.intervals();
        assert_eq!(intervals.len(), 2);
        assert!((intervals[0] - 10.0).abs() < 1e-9);
        assert_eq!(sampler.accepted(), 2);
        assert!((sampler.elapsed_ms() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn other_processes_and_non_advancing_timestamps_are_ignored() {
        let mut sampler = PresentSampler::new(42, 10_000_000);
        sampler.on_present(42, 1_000_000);
        sampler.on_present(7, 1_050_000); // another process
        sampler.on_present(42, 1_000_000); // same instant
        sampler.on_present(42, 900_000); // went backwards
        sampler.on_present(42, 1_200_000);
        assert_eq!(sampler.intervals().len(), 1);
        assert_eq!(sampler.ignored(), 3);
    }
}
