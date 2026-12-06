// The C ABI stetdoc.wasm exports to bench/adapt/stetdoc (wasm32-wasip1 reactor, stetdoc-core 0.9.6): sd_alloc and
// sd_free manage buffers in linear memory; sd_accept opens a package, accepts every tracked change with the batch
// operation `accept all` (docs/reference/operations.md of stetdoc 0.9.6) and saves it. It returns 0 with the saved
// package at sd_out_ptr/sd_out_len and the count at sd_accepted, or the code of the problem, as the native bench
// (bench/stetdoc/src/main.rs) maps stetdoc's open errors.
use stetdoc_core::{Batch, Document, Edit, ErrorCode, Limits, OpenOptions, RevisionFilter, Stamp, StetError};

static mut OUT: Vec<u8> = Vec::new();
static mut ACCEPTED: u32 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn sd_alloc(len: u32) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len as usize);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[unsafe(no_mangle)]
pub extern "C" fn sd_free(p: *mut u8, len: u32) {
    drop(unsafe { Vec::from_raw_parts(p, 0, len as usize) });
}

#[unsafe(no_mangle)]
pub extern "C" fn sd_out_ptr() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(OUT)).as_ptr() }
}

#[unsafe(no_mangle)]
pub extern "C" fn sd_out_len() -> u32 {
    unsafe { (*std::ptr::addr_of!(OUT)).len() as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn sd_accepted() -> u32 {
    unsafe { ACCEPTED }
}

fn problem_of(e: &StetError) -> u32 {
    let m = e.to_string();
    match e.code() {
        ErrorCode::LimitExceeded => 2,
        ErrorCode::Unsupported if m.contains("OLE compound file") => 3,
        _ if m.contains("not a ZIP package") => 4,
        _ if m.contains("the main part needs") => 5,
        _ if m.contains("path component") || m.contains("duplicate entry name") => 6,
        _ if m.contains("DOCTYPE") => 7,
        _ => 1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sd_accept(p: *const u8, len: u32) -> u32 {
    let data = unsafe { std::slice::from_raw_parts(p, len as usize) }.to_vec();
    unsafe {
        *std::ptr::addr_of_mut!(OUT) = Vec::new();
        ACCEPTED = 0;
    }
    let mut doc = match Document::open(data, &OpenOptions::default()) {
        Ok(d) => d,
        Err(e) => return problem_of(&e),
    };
    let accepted = doc.revisions(&RevisionFilter::default()).map(|r| r.len()).unwrap_or(0);
    let Ok(batch) = Batch::parse(&format!("base: {}\n---\n@accept\nall: true\n", doc.base()), &Limits::default()) else {
        return 1;
    };
    if accepted > 0 && doc.edit(Edit::ops(batch, Stamp::new("bench", "2026-01-01T00:00:00"))).is_err() {
        return 1;
    }
    let Ok(saved) = doc.save() else { return 1 };
    unsafe {
        *std::ptr::addr_of_mut!(OUT) = saved.bytes;
        ACCEPTED = accepted as u32;
    }
    0
}
