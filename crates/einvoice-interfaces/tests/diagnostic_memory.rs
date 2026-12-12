//! Diagnostics stay within the server's memory reservation (#89).
//!
//! The server reserves `KRAB_MEM_BLOWUP` (default 6) times a body's length
//! before reading it. Empty repeated elements used to make the diagnostics
//! alone outgrow that: 14 `REQUIRED_MISSING` per empty UBL invoice line, five
//! heap strings each. [`Engine::new`] collapses them per diagnostic site, so
//! the peak heap of a transform is measured here by a counting allocator.
//!
//! One test function: the allocator counts every thread of this binary.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use einvoice_interfaces::{Engine, Spoke};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// The server's default `KRAB_MEM_BLOWUP`, with the fuzzing target's slack.
fn bound(body: usize) -> usize {
    6 * body + 64 * 1024
}

#[test]
fn test_empty_lines_stay_within_the_reservation_and_full_mode_keeps_every_one() {
    let sample = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testfiles/en16931-full-ubl.xml"
    ))
    .expect("UBL sample");
    let at = sample.find("<cac:InvoiceLine>").expect("an invoice line");
    let input = format!(
        "{}{}{}",
        &sample[..at],
        "<cac:InvoiceLine/>".repeat(200),
        &sample[at..]
    )
    .into_bytes();

    for &to in Spoke::ALL {
        let start = CURRENT.load(Ordering::Relaxed);
        PEAK.store(start, Ordering::Relaxed);
        let summary = Engine::new()
            .transform_owned(Spoke::UblInvoice, to, input.clone())
            .expect("well-formed");
        let peak = PEAK.load(Ordering::Relaxed) - start;
        assert!(
            peak <= bound(input.len()),
            "UBL -> {}: peak {peak} B for a {} B body",
            to.name(),
            input.len()
        );

        let full = Engine::with_full_diagnostics()
            .transform_owned(Spoke::UblInvoice, to, input.clone())
            .expect("well-formed");
        let missing = |d: &[einvoice_transformator::MappingDiagnostic]| -> usize {
            d.iter()
                .filter(|d| d.code == "REQUIRED_MISSING")
                .map(|d| d.count)
                .sum()
        };
        assert!(
            missing(&full.diagnostics) >= 200,
            "UBL -> {}: every empty line is reported",
            to.name()
        );
        assert_eq!(
            missing(&summary.diagnostics),
            missing(&full.diagnostics),
            "UBL -> {}: the summary counts every occurrence",
            to.name()
        );
        assert!(summary.diagnostics.len() < 100, "UBL -> {}", to.name());
    }
}
