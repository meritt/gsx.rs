use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::Relaxed};

pub struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
static CURRENT: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

fn record(pointer: *mut u8, before: usize, after: usize) {
    if !pointer.is_null() && COUNTING.load(Relaxed) {
        let difference = after as isize - before as isize;
        let now = CURRENT.fetch_add(difference, Relaxed) + difference;
        PEAK.fetch_max(now, Relaxed);
        ALLOCATIONS.fetch_add(1, Relaxed);
    }
}

// SAFETY: every method forwards to `System` under the same contract and only updates counters.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`.
        let pointer = unsafe { System.alloc(layout) };
        record(pointer, 0, layout.size());
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record(pointer, 0, layout.size());
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` was returned by this allocator, which is `System`, for `layout`.
        unsafe { System.dealloc(pointer, layout) };
        if COUNTING.load(Relaxed) {
            CURRENT.fetch_sub(layout.size() as isize, Relaxed);
        }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract for `pointer`, `layout` and `size`.
        let moved = unsafe { System.realloc(pointer, layout, size) };
        record(moved, layout.size(), size);
        moved
    }
}

pub fn measure<T>(operation: impl FnOnce() -> T) -> (T, isize, usize) {
    CURRENT.store(0, Relaxed);
    PEAK.store(0, Relaxed);
    ALLOCATIONS.store(0, Relaxed);
    COUNTING.store(true, Relaxed);
    let result = operation();
    COUNTING.store(false, Relaxed);
    (result, PEAK.load(Relaxed), ALLOCATIONS.load(Relaxed))
}

#[test]
fn realloc_counts_only_successful_calls_and_changes_live_bytes_by_the_difference() {
    use std::ptr;

    let ((), peak, calls) = measure(|| {
        let layout = |size| Layout::from_size_align(size, 1).unwrap();
        // SAFETY: all sizes are nonzero, each pointer is checked before it is reused with its current layout.
        unsafe {
            let pointer = Counting.alloc(layout(64));
            assert!(!pointer.is_null());
            assert_eq!(CURRENT.load(Relaxed), 64);
            let pointer = Counting.realloc(pointer, layout(64), 96);
            assert!(!pointer.is_null());
            assert_eq!(CURRENT.load(Relaxed), 96);
            let pointer = Counting.realloc(pointer, layout(96), 48);
            assert!(!pointer.is_null());
            assert_eq!(CURRENT.load(Relaxed), 48);
            record(ptr::null_mut(), 48, 128);
            assert_eq!(CURRENT.load(Relaxed), 48);
            Counting.dealloc(pointer, layout(48));
            assert_eq!(CURRENT.load(Relaxed), 0);
        }
    });
    assert_eq!((peak, calls), (96, 3));
}
