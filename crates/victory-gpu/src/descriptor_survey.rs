//! Opt-in measurement of descriptor pressure and resource ownership.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_DESCRIPTOR_SURVEY"))
}

pub(crate) fn best_fit() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_DESCRIPTOR_BEST_FIT"))
}

pub(crate) fn reclaim_retired() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_DESCRIPTOR_RECLAIM"))
}

static FRAGMENTED: AtomicU64 = AtomicU64::new(0);
static EXHAUSTED: AtomicU64 = AtomicU64::new(0);
static RETRIES: AtomicU64 = AtomicU64::new(0);
static RECOVERED: AtomicU64 = AtomicU64::new(0);
static RETRY_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static LAST_FAILURE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn refused(request: usize, free: u32, scanned_max: Option<usize>) {
    if !enabled() {
        return;
    }
    let fragmented = free as usize >= request;
    if fragmented { &FRAGMENTED } else { &EXHAUSTED }.fetch_add(1, Relaxed);
    let now = crate::host::coarse_ms();
    let last = LAST_FAILURE.load(Relaxed);
    if (last == 0 || now.saturating_sub(last) >= 1_000)
        && LAST_FAILURE
            .compare_exchange(last, now.max(1), Relaxed, Relaxed)
            .is_ok()
    {
        tracing::info!(
            frame = crate::frame::current(),
            thread = crate::host::thread_id(),
            request,
            free,
            fragmented,
            ?scanned_max,
            "dynamic descriptor allocation refused"
        );
    }
}

pub(crate) fn retried(request: u32, elapsed: Duration, recovered: bool) {
    RETRIES.fetch_add(1, Relaxed);
    RECOVERED.fetch_add(u64::from(recovered), Relaxed);
    let us = elapsed.as_micros() as u64;
    RETRY_US.fetch_add(us, Relaxed);
    let previous = LONGEST_US.fetch_max(us, Relaxed);
    if us >= 10_000 && us > previous {
        tracing::info!(
            frame = crate::frame::current(),
            thread = crate::host::thread_id(),
            request,
            recovered,
            wait_us = us,
            "longest descriptor settle and retry this interval"
        );
    }
}

pub(crate) fn counters() {
    if !enabled() {
        return;
    }
    let (resident, mapped) = crate::host::residency_counts();
    tracing::info!(
        frame = crate::frame::current(),
        retries = RETRIES.swap(0, Relaxed),
        retry_success = RECOVERED.swap(0, Relaxed),
        retry_us = RETRY_US.swap(0, Relaxed),
        retry_max_us = LONGEST_US.swap(0, Relaxed),
        fragmented_attempts = FRAGMENTED.swap(0, Relaxed),
        exhausted_attempts = EXHAUSTED.swap(0, Relaxed),
        resident_calls = resident[0],
        resident_total_us = resident[1],
        resident_max_us = resident[2],
        mapped_calls = mapped[0],
        mapped_total_us = mapped[1],
        mapped_max_us = mapped[2],
        "descriptor survey retries"
    );
}

pub(crate) fn sample(host: &crate::host::Host) {
    for (heap, snapshot) in crate::descriptor::survey_view_heaps() {
        let mut only_free = 0;
        let mut one_other = 0;
        let mut bytes = 0u64;
        let mut only_free_bytes = 0u64;
        let mut one_other_bytes = 0u64;
        let mut unknown_sizes = 0;
        let mut retired_resources = 0;
        let mut retired_bytes = 0u64;
        for (resource, others, retired) in &snapshot.resources {
            only_free += usize::from(*others == 0);
            one_other += usize::from(*others == 1);
            if *retired {
                retired_resources += 1;
                // Keep one reference through the normal retirement lag after nulling the slots.
                crate::host::retire_resource(resource.clone());
            }
            // SAFETY: the snapshot holds the resource alive, and the query receives its exact description.
            let size = unsafe {
                host.device
                    .GetResourceAllocationInfo(0, &[resource.GetDesc()])
            }
            .SizeInBytes;
            if size == u64::MAX {
                unknown_sizes += 1;
                continue;
            }
            bytes = bytes.saturating_add(size);
            if *retired {
                retired_bytes = retired_bytes.saturating_add(size);
            }
            if *others == 0 {
                only_free_bytes = only_free_bytes.saturating_add(size);
            }
            if *others == 1 {
                one_other_bytes = one_other_bytes.saturating_add(size);
            }
        }
        tracing::info!(
            frame = crate::frame::current(),
            heap = format_args!("{heap:#x}"),
            capacity = snapshot.capacity,
            free = snapshot.free,
            largest_free_run = snapshot.largest,
            free_with_resource = snapshot.occupied_refs,
            skipped = snapshot.skipped,
            snapshot_lock_us = snapshot.lock_us,
            unique = snapshot.resources.len(),
            unique_bytes = bytes,
            only_free,
            only_free_bytes,
            one_other,
            one_other_bytes,
            unknown_sizes,
            retired_resources,
            retired_bytes,
            "descriptor survey free-slot resources"
        );
    }
}
