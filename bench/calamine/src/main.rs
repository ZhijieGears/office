//! Native benchmark of calamine 0.39.0 on tests/cases/read-xlsx.json for devkit v0.12.0 gearbench
//! (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per sample, "mem <bytes>" when GEARBENCH_MEM=1 and
//! "cases <passed>/<total>". Allocations come from a counting global allocator.
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use base64::Engine;
use calamine::{Data, Reader, SheetType, SheetVisible, Xlsx};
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
    let mut s = Vec::new();
    c += 1;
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

fn cell(d: &Data, date1904: bool) -> Option<Map<String, Value>> {
    let mut m = Map::new();
    let (t, v): (&str, Option<String>) = match d {
        Data::Empty => return None,
        Data::Int(i) => ("number", Some(i.to_string())),
        Data::Float(f) => ("number", Some(number(*f))),
        Data::String(s) => ("string", Some(s.clone())),
        Data::Bool(b) => ("boolean", Some(if *b { "1" } else { "0" }.into())),
        Data::Error(e) => ("error", Some(e.to_string())),
        Data::DateTime(dt) => {
            let f = dt.as_f64();
            if let Some(t) = dt.as_datetime() {
                let s = if f < 1.0 && dt.is_datetime() {
                    t.format("%H:%M:%S").to_string()
                } else if f.fract() == 0.0 {
                    t.format("%Y-%m-%d").to_string()
                } else {
                    t.format("%Y-%m-%dT%H:%M:%S").to_string()
                };
                m.insert("date".into(), Value::String(s));
            }
            let _ = date1904;
            ("number", Some(number(f)))
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => ("string", Some(s.clone())),
    };
    m.insert("type".into(), t.into());
    if let Some(v) = v {
        m.insert("value".into(), v.into());
    }
    Some(m)
}

fn run(case: &Value) -> Value {
    let Some(input) = case["input"].as_str() else { return invalid("not_package") };
    let Ok(data) = base64::engine::general_purpose::STANDARD.decode(input) else { return invalid("not_package") };
    let mut wb: Xlsx<_> = match Xlsx::new(Cursor::new(data)) {
        Ok(w) => w,
        Err(calamine::XlsxError::Zip(_)) => return invalid("not_package"),
        Err(_) => return invalid("malformed"),
    };
    let params = &case["params"];
    let formulas = params["formulas"].as_bool().unwrap_or(true);
    let first = params["rows"]["first"].as_u64().unwrap_or(1) as u32;
    let count = params["rows"]["count"].as_u64().unwrap_or(0) as u32;
    let only: Option<Vec<&str>> = params["sheets"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect());
    let date1904 = false;
    let mut sheets = Vec::new();
    for meta in wb.sheets_metadata().to_vec() {
        if let Some(o) = &only {
            if !o.contains(&meta.name.as_str()) {
                continue;
            }
        }
        let state = match meta.visible {
            SheetVisible::Visible => "visible",
            SheetVisible::Hidden => "hidden",
            SheetVisible::VeryHidden => "very_hidden",
        };
        let kind = match meta.typ {
            SheetType::WorkSheet => "worksheet",
            SheetType::ChartSheet => "chartsheet",
            SheetType::MacroSheet => "xlMacrosheet",
            SheetType::DialogSheet => "dialogsheet",
            SheetType::Vba => "vba",
        };
        let mut sh = Map::new();
        sh.insert("name".into(), meta.name.clone().into());
        sh.insert("state".into(), state.into());
        sh.insert("kind".into(), kind.into());
        let mut rows = Vec::new();
        let mut more = false;
        if kind != "chartsheet" {
            let Ok(range) = wb.worksheet_range(&meta.name) else { return invalid("malformed") };
            let fr = if formulas { wb.worksheet_formula(&meta.name).ok() } else { None };
            if let (Some(s), Some(e)) = (range.start(), range.end()) {
                sh.insert("dimension".into(), format!("{}{}:{}{}", col_name(s.1), s.0 + 1, col_name(e.1), e.0 + 1).into());
            }
            let Ok(regions) = wb.merge_cells_by_sheet_name(&meta.name) else { return invalid("malformed") };
            let merged: Vec<Value> = regions
                .iter()
                .map(|d| Value::String(format!("{}{}:{}{}", col_name(d.start.1), d.start.0 + 1, col_name(d.end.1), d.end.0 + 1)))
                .collect();
            sh.insert("merged".into(), merged.into());
            let last = if count > 0 { first + count - 1 } else { u32::MAX };
            if let Some((r0, c0)) = range.start() {
                for (i, r) in range.rows().enumerate() {
                    let rn = r0 + i as u32 + 1;
                    if rn < first {
                        continue;
                    }
                    if rn > last {
                        more = true;
                        break;
                    }
                    let mut cells = Vec::new();
                    for (j, d) in r.iter().enumerate() {
                        let cn = c0 + j as u32;
                        let f = fr.as_ref().and_then(|f| f.get_value((rn - 1, cn))).filter(|s| !s.is_empty());
                        let mut m = match cell(d, date1904) {
                            Some(m) => m,
                            None if f.is_some() => Map::from_iter([("type".to_string(), Value::from("empty"))]),
                            None => continue,
                        };
                        m.insert("ref".into(), format!("{}{}", col_name(cn), rn).into());
                        if let Some(f) = f {
                            m.insert("formula".into(), f.clone().into());
                        }
                        let mut o = Map::new();
                        for k in ["ref", "type", "value", "formula", "date"] {
                            if let Some(v) = m.remove(k) {
                                o.insert(k.into(), v);
                            }
                        }
                        cells.push(Value::Object(o));
                    }
                    if !cells.is_empty() {
                        rows.push(json!({"row": rn, "cells": cells}));
                    }
                }
            }
        } else {
            sh.insert("merged".into(), json!([]));
        }
        sh.insert("rows".into(), rows.into());
        sh.insert("more".into(), more.into());
        sheets.push(Value::Object(sh));
    }
    let names: Vec<Value> = wb.defined_names().iter().map(|(n, v)| json!({"name": n, "value": v})).collect();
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
        println!("mem {}", LIVE.load(Ordering::Relaxed) as i64 - before as i64);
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
