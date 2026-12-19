/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Heap cost of compiled DNR rulesets. Point `REN_RULESETS` at a comma-separated list of
//! ruleset JSON files and run `cargo test -p ren-ext-core --release --test memory -- --ignored
//! --nocapture`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use ren_ext_core::dnr::Engine;

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, layout, size) };
        if !q.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            LIVE.fetch_add(size, Ordering::Relaxed);
        }
        q
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn mb(n: usize) -> f64 {
    n as f64 / 1_048_576.0
}

#[test]
#[ignore = "needs REN_RULESETS"]
fn ruleset_memory() {
    let Ok(files) = std::env::var("REN_RULESETS") else {
        return;
    };
    let mut engine = Engine::new();
    let start = LIVE.load(Ordering::Relaxed);
    let mut peak = 0;
    for path in files.split(',') {
        let before = LIVE.load(Ordering::Relaxed);
        let text = std::fs::read_to_string(path).unwrap();
        let (rules, errors) = Engine::parse_rules(&text);
        peak = peak.max(LIVE.load(Ordering::Relaxed) - start);
        drop(text);
        let count = rules.len();
        let parsed = LIVE.load(Ordering::Relaxed) - before;
        let compile = engine.set_static_ruleset("ext", path, rules, true);
        peak = peak.max(LIVE.load(Ordering::Relaxed) - start);
        let kept = LIVE.load(Ordering::Relaxed) - before;
        println!(
            "{path}: {count} rules ({} errors), parsed {:.1} MB, compiled {:.1} MB",
            errors.len() + compile.len(),
            mb(parsed),
            mb(kept)
        );
    }
    println!(
        "total {:.1} MB, peak {:.1} MB",
        mb(LIVE.load(Ordering::Relaxed) - start),
        mb(peak)
    );
}
