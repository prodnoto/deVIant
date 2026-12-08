//! Opt-in release telemetry. The watchdog sampler never takes a renderer lock or calls the GPU driver.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::switch::on("VICTORY_MEMORY_PERF"))
}

pub(crate) fn sized_views() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::switch::on("VICTORY_GP104_BOUNDED_MIRRORS"))
}

#[derive(Clone, Copy, Debug)]
struct Marker {
    operation: &'static str,
    thread: u32,
    since_ms: u64,
    fence: u64,
}

pub(crate) struct Slot(Mutex<Option<Marker>>);

impl Slot {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(crate) fn set(&self, operation: &'static str, fence: u64) {
        if enabled()
            && let Ok(mut slot) = self.0.try_lock()
        {
            *slot = Some(Marker {
                operation,
                thread: crate::host::thread_id(),
                since_ms: crate::host::coarse_ms(),
                fence,
            });
        }
    }

    fn get(&self, now: u64) -> Option<(&'static str, u32, u64, u64)> {
        let Marker {
            operation,
            thread,
            since_ms,
            fence,
        } = (*self.0.try_lock().ok()?)?;
        Some((operation, thread, now.saturating_sub(since_ms), fence))
    }
}

pub(crate) static RENDERER: Slot = Slot::new();
pub(crate) static RELAY: Slot = Slot::new();
pub(crate) static PRESENT: Slot = Slot::new();
static LAST_PRESENT: AtomicU64 = AtomicU64::new(0);
static SUBMITTED: Mutex<(u64, u64)> = Mutex::new((0, 0));
static COMPLETED: AtomicU64 = AtomicU64::new(0);
static FENCE_SAMPLED: AtomicU64 = AtomicU64::new(0);
static DEVICE_MEMORY: Mutex<Option<[u64; 4]>> = Mutex::new(None);

pub(crate) struct Stage {
    slot: &'static Slot,
    span: crate::timeline::Span,
}

impl Stage {
    pub(crate) fn begin(slot: &'static Slot, operation: &'static str) -> Self {
        slot.set(operation, 0);
        Self {
            slot,
            span: crate::timeline::span(operation),
        }
    }

    pub(crate) fn next(&mut self, operation: &'static str) {
        self.slot.set(operation, 0);
        self.span.next(operation);
    }
}

pub(crate) fn submitted(number: u64, fence: u64) {
    if enabled()
        && let Ok(mut point) = SUBMITTED.try_lock()
    {
        *point = (number, fence);
    }
}

pub(crate) fn presented() {
    if !enabled() {
        return;
    }
    PRESENT.set("between presents", 0);
    LAST_PRESENT.store(crate::host::coarse_ms().max(1), Relaxed);
    static INTERVALS: OnceLock<bool> = OnceLock::new();
    if *INTERVALS.get_or_init(|| crate::switch::on("VICTORY_FRAME_INTERVALS")) {
        static CLOCK: OnceLock<Instant> = OnceLock::new();
        static LAST_US: AtomicU64 = AtomicU64::new(0);
        let now = CLOCK.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1;
        let previous = LAST_US.fetch_max(now, Relaxed);
        if previous != 0 && now > previous {
            tracing::info!(frame = crate::frame::current(), interval_us = now - previous, "guest Present interval");
        }
    }
    static START: Once = Once::new();
    START.call_once(|| {
        let Some(host) = crate::host::host() else {
            return;
        };
        for (name, work) in [
            (
                "victory-memory-perf",
                monitor as fn(&'static crate::host::Host),
            ),
            ("victory-gpu-progress", sample_device),
        ] {
            if let Err(error) = std::thread::Builder::new()
                .name(name.into())
                .spawn(move || work(host))
            {
                tracing::warn!(name, %error, "could not start MemoryPerf sampler");
            }
        }
    });
}

/// Intervals between successful DXGI calls on the direct presentation path.
/// This follows renderer output and does not sample the display refresh.
pub(crate) fn native_presented(frame: u64) {
    static INTERVALS: OnceLock<bool> = OnceLock::new();
    if !*INTERVALS.get_or_init(|| crate::switch::on("VICTORY_NATIVE_FRAME_INTERVALS")) {
        return;
    }
    static CLOCK: OnceLock<Instant> = OnceLock::new();
    static LAST_US: AtomicU64 = AtomicU64::new(0);
    let now = CLOCK.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1;
    let previous = LAST_US.swap(now, Relaxed);
    if previous != 0 && now > previous {
        tracing::info!(frame, interval_us = now - previous, "native DXGI Present interval");
    }
}

fn sample_device(host: &'static crate::host::Host) {
    let mut tick = 0;
    loop {
        COMPLETED.store(host.completed_fence(), Relaxed);
        FENCE_SAMPLED.store(crate::host::coarse_ms(), Relaxed);
        if tick % 5 == 0 {
            let sample = host
                .video_memory_groups()
                .map(|[local, shared]| [local[0], local[1], shared[0], shared[1]]);
            if let Ok(mut last) = DEVICE_MEMORY.try_lock() {
                *last = sample;
            }
        }
        if tick == 10 && crate::descriptor_survey::enabled() {
            crate::descriptor_survey::sample(host);
        }
        tick = (tick + 1) % 20;
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn monitor(_: &'static crate::host::Host) {
    let mut last_present = 0;
    let mut report = 0;
    let mut sample_at = 0;
    loop {
        let now = crate::host::coarse_ms();
        let present = LAST_PRESENT.load(Relaxed);
        if present != last_present {
            last_present = present;
            report = 0;
        }
        let quiet_ms = now.saturating_sub(present);
        if stall_due(quiet_ms, report) {
            report += 1;
            let (started, landed) = crate::host::submissions();
            let sent = SUBMITTED.try_lock().ok().map(|point| *point);
            tracing::warn!(
                no_present_ms = quiet_ms, frame = crate::frame::current(),
                submission_started = started, last_landed_submission = landed,
                last_signalled_submission_and_fence = ?sent, observed_completed_fence = COMPLETED.load(Relaxed),
                fence_sample_age_ms = now.saturating_sub(FENCE_SAMPLED.load(Relaxed)),
                renderer = ?RENDERER.get(now), relay = ?RELAY.get(now), present = ?PRESENT.get(now),
                "renderer stall (operation, thread, age ms, wait fence)"
            );
        }
        if now >= sample_at {
            memory_sample();
            crate::descriptor_survey::counters();
            sample_at = now.saturating_add(5_000);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn stall_due(quiet_ms: u64, reports: usize) -> bool {
    [5_000, 15_000, 25_000]
        .get(reports)
        .is_some_and(|&threshold| quiet_ms >= threshold)
}

fn memory_sample() {
    let Some(physical) = crate::residency::memory_status() else {
        return;
    };
    let mut process = PROCESS_MEMORY_COUNTERS_EX::default();
    process.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut system = PERFORMANCE_INFORMATION::default();
    system.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
    // SAFETY: both calls write to the correctly sized structures for this process and system.
    if unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut process).cast(), process.cb)
    } == 0
        || unsafe { K32GetPerformanceInfo(&mut system, system.cb) } == 0
    {
        return;
    }
    let [mirrors, mirror_bytes] = crate::shadow::live_mirrors();
    let [staging_blocks, staging_idle] = crate::pool::staging_pool_sample();
    let gpu = DEVICE_MEMORY
        .try_lock()
        .ok()
        .and_then(|sample| *sample)
        .map(|values| values.map(|bytes| bytes >> 20));
    tracing::info!(
        frame = crate::frame::current(), physical_free_mib = physical.ullAvailPhys >> 20,
        physical_total_mib = physical.ullTotalPhys >> 20, working_set_mib = process.WorkingSetSize >> 20,
        private_commit_mib = process.PrivateUsage >> 20,
        system_commit_mib = (system.CommitTotal * system.PageSize) >> 20,
        system_commit_limit_mib = (system.CommitLimit * system.PageSize) >> 20,
        mirrors, mirror_span_mib = mirror_bytes >> 20, exact_window_lookups = crate::shadow::exact_without_window_count(),
        idle_snapshot_mib = crate::shadow::idle_snapshot_bytes() >> 20,
        live_texture_staging_mib = crate::texture::live_staging_bytes() >> 20,
        staging_pool_sample_mib = staging_blocks >> 20, staging_pool_idle_sample_mib = staging_idle >> 20,
        gpu_budget_used_and_shared_budget_used_mib = ?gpu,
        "MemoryPerf sample"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stall_reports_are_bounded_and_precede_the_guest_timeout() {
        for (reports, threshold) in [5_000, 15_000, 25_000].into_iter().enumerate() {
            assert!(!stall_due(threshold - 1, reports));
            assert!(stall_due(threshold, reports));
        }
        assert!(!stall_due(90_000, 3));
    }
}
