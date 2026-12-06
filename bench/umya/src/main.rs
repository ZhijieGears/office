//! Native benchmark of umya-spreadsheet 3.1.1 on tests/cases/read-xlsx.json for devkit v0.12.0 gearbench
//! (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per sample, "mem <bytes>" when GEARBENCH_MEM=1 and
//! "cases <passed>/<total>". Allocations come from a counting global allocator.
#![allow(deprecated)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use base64::Engine;
use umya_spreadsheet::{CellRawValue, Worksheet, reader::xlsx};
use serde_json::{Map, Value, json};

struct Counting;
static ALLOCATED: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCATED.fetch_add(l.size(), Ordering::Relaxed);
        LIVE.fetch_add(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn cpu_ns() -> u128 {
    let mut ts = libc_timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { clock_gettime(2, &mut ts) };
    ts.tv_sec as u128 * 1_000_000_000 + ts.tv_nsec as u128
}

#[repr(C)]
struct libc_timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

unsafe extern "C" {
    fn clock_gettime(clock: i32, ts: *mut libc_timespec) -> i32;
}

fn invalid(p: &str) -> Value {
    json!({"valid": false, "problems": [p]})
}

fn col_name(mut c: u32) -> String {
    // c is 1-based, as Coordinate::get_col_num is in umya-spreadsheet 3.1.1 (structs/coordinate.rs).
    let mut s = Vec::new();
    while c > 0 {
        c -= 1;
        s.push(b'A' + (c % 26) as u8);
        c /= 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

fn number(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

// A format code is a date or time when it has y, m, d, h or s outside quotes and brackets (ECMA-376 Part 1, 18.8.31).
fn date_format(code: &str) -> bool {
    let (mut quoted, mut bracket) = (false, false);
    for ch in code.chars() {
        match ch {
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            'y' | 'm' | 'd' | 'h' | 's' | 'Y' | 'M' | 'D' | 'H' | 'S' if !quoted && !bracket => return true,
            _ => {}
        }
    }
    false
}

fn serial_date(f: f64, date1904: bool) -> String {
    let base = if date1904 { 24107.0 } else { 25569.0 };
    let secs = ((f - base) * 86400.0).round() as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's days_from_civil inverse).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let t = format!("{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60);
    if f < 1.0 {
        t
    } else if f.fract() == 0.0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02}T{t}")
    }
}

fn sheet(ws: &Worksheet, formulas: bool, first: u32, count: u32, date1904: bool) -> Value {
    let mut sh = Map::new();
    sh.insert("name".into(), ws.name().into());
    let state = match ws.sheet_state() {
        "hidden" => "hidden",
        "veryHidden" => "very_hidden",
        _ => "visible",
    };
    sh.insert("state".into(), state.into());
    sh.insert("kind".into(), "worksheet".into());
    sh.insert("dimension".into(), ws.calculate_worksheet_dimension().into());
    let merged: Vec<Value> = ws.merge_cells().iter().map(|r| Value::String(r.get_range())).collect();
    sh.insert("merged".into(), merged.into());
    // umya-spreadsheet 3.1.1 keeps one Column per column (structs/columns.rs); adjacent hidden ones are joined into ranges.
    let mut hidden: Vec<u32> = ws.get_column_dimensions().iter().filter(|c| c.hidden()).map(|c| c.col_num()).collect();
    hidden.sort_unstable();
    let mut spans: Vec<(u32, u32)> = Vec::new();
    for c in hidden {
        match spans.last_mut() {
            Some((_, e)) if *e + 1 == c => *e = c,
            _ => spans.push((c, c)),
        }
    }
    let hidden_cols: Vec<Value> =
        spans.iter().map(|(a, b)| Value::String(format!("{}:{}", col_name(*a), col_name(*b)))).collect();
    if !hidden_cols.is_empty() {
        sh.insert("hidden_columns".into(), hidden_cols.into());
    }
    let hidden_rows: std::collections::HashSet<u32> =
        ws.get_row_dimensions().iter().filter(|r| r.hidden()).map(|r| r.row_num()).collect();
    let mut cells: Vec<_> = ws.get_collection_to_hashmap().values().collect();
    cells.sort_by_key(|c| (c.coordinate().get_row_num(), c.coordinate().get_col_num()));
    let last = if count > 0 { first + count - 1 } else { u32::MAX };
    let mut rows: Vec<Value> = Vec::new();
    let mut cur: Option<(u32, Vec<Value>)> = None;
    let mut more = false;
    for c in cells {
        let (rn, cn) = (c.coordinate().get_row_num(), c.coordinate().get_col_num());
        if rn < first {
            continue;
        }
        if rn > last {
            more = true;
            break;
        }
        let v = c.cell_value();
        let f = if formulas && v.is_formula() { Some(v.formula().to_string()) } else { None };
        let (t, val): (&str, Option<String>) = match v.raw_value() {
            CellRawValue::String(s) => ("string", Some(s.to_string())),
            CellRawValue::RichText(r) => ("string", Some(r.text().to_string())),
            CellRawValue::Lazy(s) => ("string", Some(s.to_string())),
            CellRawValue::Numeric(n) => ("number", Some(number(*n))),
            CellRawValue::Bool(b) => ("boolean", Some(if *b { "1" } else { "0" }.into())),
            CellRawValue::Error(e) => ("error", Some(e.to_string())),
            CellRawValue::Empty if f.is_some() => ("empty", None),
            CellRawValue::Empty => continue,
        };
        let mut o = Map::new();
        o.insert("ref".into(), format!("{}{}", col_name(cn), rn).into());
        o.insert("type".into(), t.into());
        if let Some(val) = val {
            o.insert("value".into(), val.into());
        }
        if let Some(f) = f {
            o.insert("formula".into(), f.into());
        }
        if let CellRawValue::Numeric(n) = v.raw_value() {
            if c.style().number_format().is_some_and(|nf| date_format(nf.format_code())) {
                o.insert("date".into(), serial_date(*n, date1904).into());
            }
        }
        match &mut cur {
            Some((r, cs)) if *r == rn => cs.push(Value::Object(o)),
            _ => {
                if let Some((r, cs)) = cur.take() {
                    rows.push(row(r, cs, &hidden_rows));
                }
                cur = Some((rn, vec![Value::Object(o)]));
            }
        }
    }
    if let Some((r, cs)) = cur.take() {
        rows.push(row(r, cs, &hidden_rows));
    }
    sh.insert("rows".into(), rows.into());
    sh.insert("more".into(), more.into());
    Value::Object(sh)
}

fn row(r: u32, cells: Vec<Value>, hidden: &std::collections::HashSet<u32>) -> Value {
    if hidden.contains(&r) { json!({"row": r, "hidden": true, "cells": cells}) } else { json!({"row": r, "cells": cells}) }
}

fn run(case: &Value) -> Value {
    let Some(input) = case["input"].as_str() else { return invalid("not_package") };
    let Ok(data) = base64::engine::general_purpose::STANDARD.decode(input) else { return invalid("not_package") };
    let wb = match xlsx::read_reader(Cursor::new(data), true) {
        Ok(w) => w,
        Err(umya_spreadsheet::XlsxError::Zip(_)) => return invalid("not_package"),
        Err(_) => return invalid("malformed"),
    };
    let params = &case["params"];
    let formulas = params["formulas"].as_bool().unwrap_or(true);
    let first = params["rows"]["first"].as_u64().unwrap_or(1) as u32;
    let count = params["rows"]["count"].as_u64().unwrap_or(0) as u32;
    let only: Option<Vec<&str>> = params["sheets"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect());
    let date1904 = wb.date1904();
    let sheets: Vec<Value> = wb
        .sheet_collection()
        .iter()
        .filter(|ws| only.as_ref().is_none_or(|o| o.contains(&ws.name())))
        .map(|ws| sheet(ws, formulas, first, count, date1904))
        .collect();
    // umya-spreadsheet 3.1.1 moves names onto the sheet they are local to or point at (reader/xlsx/workbook.rs).
    let mut names: Vec<Value> = Vec::new();
    for ws in wb.sheet_collection() {
        for n in ws.defined_names() {
            let mut o = Map::new();
            if n.hidden() {
                o.insert("hidden".into(), true.into());
            }
            o.insert("name".into(), n.name().into());
            if n.has_local_sheet_id() {
                let local = wb.sheet_collection().get(n.local_sheet_id() as usize).map_or(ws.name(), |w| w.name());
                o.insert("sheet".into(), local.into());
            }
            o.insert("value".into(), n.address().into());
            names.push(Value::Object(o));
        }
    }
    names.extend(wb.get_defined_names().iter().map(|n| json!({"name": n.name(), "value": n.address()})));
    json!({"valid": true, "problems": [], "date1904": date1904, "sheets": sheets, "defined_names": names})
}

fn want(case: &Value) -> Value {
    let mut m = case.as_object().cloned().unwrap_or_default();
    for k in ["input", "params", "note", "source"] {
        m.remove(k);
    }
    Value::Object(m)
}

fn load() -> Vec<Value> {
    let b = std::fs::read("../../tests/cases/read-xlsx.json").expect("read-xlsx.json");
    let v: Value = serde_json::from_slice(&b).expect("json");
    v["cases"].as_array().cloned().unwrap_or_default()
}

fn main() {
    let mem = std::env::var("GEARBENCH_MEM").as_deref() == Ok("1");
    if mem {
        let before = LIVE.load(Ordering::Relaxed);
        let cases = load();
        for _ in 0..100 {
            for c in &cases {
                std::hint::black_box(run(c));
            }
        }
        drop(cases);
        println!("mem {}", LIVE.load(Ordering::Relaxed).saturating_sub(before));
    }
    let all = load();
    let passed: Vec<usize> = (0..all.len()).filter(|&i| run(&all[i]) == want(&all[i])).collect();
    let cases: Vec<Value> = passed.iter().map(|&i| all[i].clone()).collect();
    println!("cases {}/{}", cases.len(), all.len());
    eprintln!("passed {}", passed.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    // Timed over the cases passed, as gearbench's same-case readings are (devkit v0.12.2 README); all when none pass.
    let cases = if cases.is_empty() { all } else { cases };
    let a0 = ALLOCATED.load(Ordering::Relaxed);
    for c in &cases {
        std::hint::black_box(run(c));
    }
    let per = (ALLOCATED.load(Ordering::Relaxed) - a0) as f64 / cases.len() as f64;
    let count: usize = std::env::var("GEARBENCH_COUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    for _ in 0..count {
        let (w0, c0) = (Instant::now(), cpu_ns());
        let mut n = 0usize;
        while w0.elapsed().as_secs() < 1 {
            for c in &cases {
                std::hint::black_box(run(c));
            }
            n += cases.len();
        }
        let (wall, cpu) = (w0.elapsed().as_nanos(), cpu_ns() - c0);
        println!("value {:.0} {:.0} {per:.0}", wall as f64 / n as f64, cpu as f64 / n as f64, );
    }
}
