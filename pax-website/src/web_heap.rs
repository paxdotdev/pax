use core::alloc::{GlobalAlloc, Layout};
use core::arch::wasm32::unreachable;
use core::cell::RefCell;
use dlmalloc::Dlmalloc;

struct WebHeap;

#[global_allocator]
static ALLOCATOR: WebHeap = WebHeap;

// The loader and application share one single-threaded Wasm memory. Batch
// growth during cold mounting to avoid repeatedly detaching JS buffer views.
thread_local! {
    static HEAP: RefCell<Dlmalloc> = const {
        let mut heap = Dlmalloc::new();
        assert!(heap.set_granularity(1024 * 1024));
        RefCell::new(heap)
    };
}

fn with_heap<T>(operation: impl FnOnce(&mut Dlmalloc) -> T) -> T {
    HEAP.try_with(|heap| {
        // Trap on reentry without allocating or unwinding through GlobalAlloc.
        let mut heap = heap.try_borrow_mut().unwrap_or_else(|_| unreachable());
        operation(&mut heap)
    })
    .unwrap_or_else(|_| unreachable())
}

fn allocate(mut request: impl FnMut(&mut Dlmalloc) -> *mut u8) -> *mut u8 {
    with_heap(|heap| {
        let ptr = request(heap);
        // Near the memory limit a single Wasm page may still fit. Keep the
        // smaller increment on this heap. Failed realloc leaves its input live.
        if ptr.is_null() && heap.set_granularity(64 * 1024) {
            request(heap)
        } else {
            ptr
        }
    })
}

// SAFETY: All operations borrow the same allocator exclusively. Each passes
// the caller's pointer, size and alignment through unchanged to dlmalloc.
unsafe impl GlobalAlloc for WebHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocate(|heap| unsafe { heap.malloc(layout.size(), layout.align()) })
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        allocate(|heap| unsafe { heap.calloc(layout.size(), layout.align()) })
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        with_heap(|heap| unsafe { heap.free(ptr, layout.size(), layout.align()) });
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        allocate(|heap| unsafe { heap.realloc(ptr, layout.size(), layout.align(), new_size) })
    }
}
