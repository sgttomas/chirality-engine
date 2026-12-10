//! A global counting allocator: every allocation on every thread is priced
//! at its class (the next power of two of at least 16 bytes), old and new
//! together while a buffer grows, unless the thread is the host's at the
//! time. What the host makes and hands to the session (a frame) is the
//! session's from when it takes it. Each scenario counts from zero.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};

const SLOTS: usize = 1 << 18;
const EMPTY: usize = 0;
const GONE: usize = usize::MAX;
static KEYS: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(EMPTY) }; SLOTS];
static PRICES: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static MEASURED: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static RAW: AtomicU64 = AtomicU64::new(0);
static RAW_PEAK: AtomicU64 = AtomicU64::new(0);

std::thread_local! {
    static HOST: Cell<bool> = const { Cell::new(false) };
}

/// An allocation's price: max(16, the next power of two), 0 for 0.
pub fn price(size: usize) -> u64 {
    if size == 0 { 0 } else { (size as u64).next_power_of_two().max(16) }
}

fn slot(ptr: usize) -> usize {
    ((ptr >> 4).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - 18)) % SLOTS
}

fn track(ptr: usize, size: usize) {
    let start = slot(ptr);
    for at in 0..SLOTS {
        let i = (start + at) % SLOTS;
        let key = KEYS[i].load(SeqCst);
        if (key == EMPTY || key == GONE) && KEYS[i].compare_exchange(key, ptr, SeqCst, SeqCst).is_ok() {
            PRICES[i].store(size, SeqCst);
            let live = LIVE.fetch_add(price(size), SeqCst) + price(size);
            PEAK.fetch_max(live, SeqCst);
            let raw = RAW.fetch_add(size as u64, SeqCst) + size as u64;
            RAW_PEAK.fetch_max(raw, SeqCst);
            return;
        }
    }
    std::process::abort();
}

fn untrack(ptr: usize) {
    let start = slot(ptr);
    for at in 0..SLOTS {
        let i = (start + at) % SLOTS;
        match KEYS[i].load(SeqCst) {
            EMPTY => return,
            key if key == ptr => {
                let size = PRICES[i].load(SeqCst);
                if KEYS[i].compare_exchange(ptr, GONE, SeqCst, SeqCst).is_ok() {
                    LIVE.fetch_sub(price(size), SeqCst);
                    RAW.fetch_sub(size as u64, SeqCst);
                }
                return;
            }
            _ => {}
        }
    }
}

fn is_host() -> bool {
    HOST.try_with(Cell::get).unwrap_or(true)
}

pub struct Counting;

// SAFETY: every call is passed to `System`; the bookkeeping allocates nothing.
// `realloc` is the provided one (allocate, copy, free), so a growing buffer's
// old and new blocks are live together.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout is passed through as `GlobalAlloc::alloc` requires.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && MEASURED.load(SeqCst) && !is_host() {
            track(ptr as usize, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if MEASURED.load(SeqCst) {
            untrack(ptr as usize);
        }
        // SAFETY: `ptr` came from `alloc` above with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Runs `f` as the host: nothing it allocates on this thread is counted.
pub fn host<T>(f: impl FnOnce() -> T) -> T {
    let was = HOST.with(|h| h.replace(true));
    let out = f();
    HOST.with(|h| h.set(was));
    out
}

/// Marks this thread as the host's for good.
pub fn host_thread() {
    HOST.with(|h| h.set(true));
}

/// The session owns this allocation, made as the host, from now on.
pub fn adopt(ptr: *const u8, capacity: usize) {
    if MEASURED.load(SeqCst) && capacity > 0 {
        track(ptr as usize, capacity);
    }
}

pub fn measured() -> bool {
    MEASURED.load(SeqCst)
}

pub fn set_measured(on: bool) {
    MEASURED.store(on, SeqCst);
}

/// Starts a scenario's count from zero.
pub fn reset() {
    for key in &KEYS {
        key.store(EMPTY, SeqCst);
    }
    for counter in [&LIVE, &PEAK, &RAW, &RAW_PEAK] {
        counter.store(0, SeqCst);
    }
}

/// Bytes counted live now, at their classes.
pub fn live() -> u64 {
    LIVE.load(SeqCst)
}

/// The most counted at once since [`reset`], at classes and as allocated.
pub fn peaks() -> (u64, u64) {
    (PEAK.load(SeqCst), RAW_PEAK.load(SeqCst))
}

/// Live bytes once they stop changing: a finished task's last bytes go when
/// the runtime next looks at it.
pub async fn settled() -> u64 {
    let mut last = live();
    let mut steady = 0;
    for _ in 0..200 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let now = live();
        steady = if now == last { steady + 1 } else { 0 };
        last = now;
        if steady == 8 {
            break;
        }
    }
    last
}

/// Runs `f` as the session, on a thread that is otherwise the host's.
pub fn session<T>(f: impl FnOnce() -> T) -> T {
    let was = HOST.with(|h| h.replace(false));
    let out = f();
    HOST.with(|h| h.set(was));
    out
}

/// The sizes of what is still counted, for a scenario that leaves something.
pub fn left_sizes() -> Vec<usize> {
    let mut sizes = Vec::new();
    for (key, size) in KEYS.iter().zip(&PRICES) {
        let key = key.load(SeqCst);
        if key != EMPTY && key != GONE {
            sizes.push(size.load(SeqCst));
        }
    }
    sizes
}
