use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

static ACTIVE_GUARD_THREADS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct GuardState {
    armed: bool,
    allocs: usize,
    deallocs: usize,
    reallocs: usize,
}

impl GuardState {
    const fn new() -> Self {
        Self {
            armed: false,
            allocs: 0,
            deallocs: 0,
            reallocs: 0,
        }
    }
}

thread_local! {
    static GUARD_STATE: Cell<GuardState> = const { Cell::new(GuardState::new()) };
}

pub struct CountingAllocator;

#[global_allocator]
static GLOBAL_ALLOCATOR: CountingAllocator = CountingAllocator;

impl CountingAllocator {
    #[inline]
    fn record_alloc() {
        if ACTIVE_GUARD_THREADS.load(Ordering::Relaxed) != 0 {
            let _ = GUARD_STATE.try_with(|cell| {
                let mut state = cell.get();
                if state.armed {
                    state.allocs += 1;
                    cell.set(state);
                }
            });
        }
    }

    #[inline]
    fn record_dealloc() {
        if ACTIVE_GUARD_THREADS.load(Ordering::Relaxed) != 0 {
            let _ = GUARD_STATE.try_with(|cell| {
                let mut state = cell.get();
                if state.armed {
                    state.deallocs += 1;
                    cell.set(state);
                }
            });
        }
    }

    #[inline]
    fn record_realloc() {
        if ACTIVE_GUARD_THREADS.load(Ordering::Relaxed) != 0 {
            let _ = GUARD_STATE.try_with(|cell| {
                let mut state = cell.get();
                if state.armed {
                    state.reallocs += 1;
                    cell.set(state);
                }
            });
        }
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::record_alloc();
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        Self::record_dealloc();
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        Self::record_realloc();
        System.realloc(ptr, layout, new_size)
    }
}

struct ScopeGuard;

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        GUARD_STATE.with(|cell| {
            let mut state = cell.get();
            state.armed = false;
            cell.set(state);
        });
        ACTIVE_GUARD_THREADS.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AllocStats {
    pub allocs: usize,
    pub deallocs: usize,
    pub reallocs: usize,
}

/// Runs `f` with thread-scoped global-allocator counting enabled and asserts zero heap ops.
pub fn assert_zero_allocs<R>(label: &str, f: impl FnOnce() -> R) -> R {
    // Ensure TLS slot is initialized prior to arming.
    GUARD_STATE.with(|cell| cell.set(GuardState::new()));
    ACTIVE_GUARD_THREADS.fetch_add(1, Ordering::SeqCst);
    let _guard = ScopeGuard;

    GUARD_STATE.with(|cell| {
        cell.set(GuardState {
            armed: true,
            allocs: 0,
            deallocs: 0,
            reallocs: 0,
        });
    });

    let result = f();

    let stats = GUARD_STATE.with(|cell| {
        let mut state = cell.get();
        state.armed = false;
        cell.set(state);
        AllocStats {
            allocs: state.allocs,
            deallocs: state.deallocs,
            reallocs: state.reallocs,
        }
    });

    assert_eq!(
        stats.allocs + stats.deallocs + stats.reallocs,
        0,
        "heap activity detected inside real-time section '{label}': {stats:?}"
    );

    result
}
