// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A warm `Buffer` makes no large allocation: converting a document again, through each of its
//! methods, reuses the block arrays and the output that its first conversion allocated, where
//! `to_html_with_options` allocates them each time. A test binary of its own, with one test, as it
//! counts every allocation of the process through its global allocator while it counts.

use base_markdown::{render_events, to_html_with_options, Buffer, Document, Options};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// An allocation, or a growth to, at least this many bytes is large: the block arrays and the
/// output of the document below are hundreds of kilobytes, while the parser's other scratch, which
/// it allocates for each paragraph, stays far under it.
const LARGE: usize = 64 * 1024;

static COUNTING: AtomicBool = AtomicBool::new(false);
static LARGE_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

/// Count an allocation of `size` bytes, while it counts.
fn count(size: usize) {
    if size >= LARGE && COUNTING.load(Relaxed) {
        LARGE_ALLOCATIONS.fetch_add(1, Relaxed);
    }
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if size > layout.size() {
            count(size);
        }
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How many large allocations and growths the process makes while `work` runs.
fn large_allocations(work: impl FnOnce()) -> usize {
    LARGE_ALLOCATIONS.store(0, Relaxed);
    COUNTING.store(true, Relaxed);
    work();
    COUNTING.store(false, Relaxed);
    LARGE_ALLOCATIONS.load(Relaxed)
}

#[test]
fn a_warm_buffer_makes_no_large_allocation() {
    // About 900 KB of headings, lists, quotes, inline code, links and code blocks, with no
    // definition, whose arrays a buffer does not keep.
    let source = "# h\n\n- a *b* `c` [d](/u)\n  > e\n\n```\nf\n```\n\n".repeat(20_000);
    let options = Options::default();
    let document = Document::parse(source.as_str(), &options.parse).unwrap();
    let html = to_html_with_options(&source, &options);
    // A conversion of its own allocates the block arrays and the output afresh.
    let fresh = large_allocations(|| {
        to_html_with_options(&source, &options);
    });
    assert!(fresh >= 3, "{} large allocations", fresh);

    let mut buffer = Buffer::new();
    assert_eq!(buffer.to_html(&source, &options), html);
    buffer.render_html(&document, &options.compile);
    assert_eq!(
        large_allocations(|| {
            buffer.to_html(&source, &options);
        }),
        0
    );
    assert_eq!(
        large_allocations(|| {
            buffer.render_html(&document, &options.compile);
        }),
        0
    );
    // A pipeline of its own writes to an output of its own, which has the room it needs, so that
    // only the block arrays, the buffer's, are counted.
    let mut output = String::with_capacity(html.len());
    let reused = large_allocations(|| {
        render_events(
            &source,
            buffer.events(&source, &options.parse),
            &options.compile,
            &mut output,
        )
        .unwrap();
    });
    assert_eq!(output, html);
    assert_eq!(reused, 0);
}
