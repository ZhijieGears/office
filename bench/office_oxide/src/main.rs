//! Native benchmark of office_oxide 0.1.17 (its xlsx module) on tests/cases/read-xlsx.json for devkit v0.12.0
//! gearbench (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per sample, "mem <bytes>" when GEARBENCH_MEM=1 and
//! "cases <passed>/<total>". Allocations come from a counting global allocator.
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use base64::Engine;
use office_oxide::ir::SheetKind;
use office_oxide::xlsx::date::is_date_cell;
use office_oxide::xlsx::{CellRef, CellValue, DateTimeValue, SheetState, XlsxDocument, XlsxError};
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
    let mut ts = libc_timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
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

fn number(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
fn days(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The stored serial of a date that office_oxide gives as calendar fields only, against the workbook's epoch
/// (ECMA-376 Part 1, 18.17.4.1: 1899-12-30 for the 1900 system, 1904-01-01 for 1904).
fn serial(t: &DateTimeValue, date1904: bool) -> f64 {
    let epoch = if date1904 {
        days(1904, 1, 1)
    } else {
        days(1899, 12, 30)
    };
    (days(t.year, t.month, t.day) - epoch) as f64
        + f64::from(t.hour * 3600 + t.minute * 60 + t.second) / 86_400.0
}

/// A date as ISO 8601 (contract/openapi.yaml XlsxCell.date): a time alone below one day, a date alone at midnight, else both.
fn shown(t: &DateTimeValue, serial: f64) -> String {
    let timed = t.hour + t.minute + t.second > 0;
    if serial < 1.0 && timed {
        format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
    } else if !timed {
        format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
    } else {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        )
    }
}

fn problem_of(e: &XlsxError) -> &'static str {
    let m = e.to_string();
    if m.contains("ZIP error") {
        "not_package"
    } else if m.contains("encrypted") || m.contains("password") {
        "encrypted"
    } else if m.contains("format mismatch") {
        "kind"
    } else if m.contains("invalid part name") || m.contains("duplicate part name") {
        "part_name"
    } else if m.contains("DOCTYPE") || m.contains("DTD") {
        "dtd"
    } else if m.contains("decompression limit") || m.contains("package limit") {
        "too_large"
    } else {
        "malformed"
    }
}

fn run(case: &Value) -> Value {
    let Some(input) = case["input"].as_str() else {
        return invalid("not_package");
    };
    let Ok(data) = base64::engine::general_purpose::STANDARD.decode(input) else {
        return invalid("not_package");
    };
    let mut doc = match XlsxDocument::from_reader(Cursor::new(data)) {
        Ok(d) => d,
        Err(e) => return invalid(problem_of(&e)),
    };
    doc.ensure_styles();
    let params = &case["params"];
    let formulas = params["formulas"].as_bool().unwrap_or(true);
    let first = params["rows"]["first"].as_u64().unwrap_or(1) as u32;
    let count = params["rows"]["count"].as_u64().unwrap_or(0) as u32;
    let last = if count > 0 {
        first + count - 1
    } else {
        u32::MAX
    };
    let only: Option<Vec<&str>> = params["sheets"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect());
    let date1904 = doc.workbook.date1904;
    let mut sheets = Vec::new();
    for (i, info) in doc.workbook.sheets.iter().enumerate() {
        if only
            .as_ref()
            .is_some_and(|o| !o.contains(&info.name.as_str()))
        {
            continue;
        }
        let state = match info.state {
            SheetState::Visible => "visible",
            SheetState::Hidden => "hidden",
            SheetState::VeryHidden => "very_hidden",
        };
        let ws = doc
            .worksheets
            .iter()
            .find(|w| w.name == info.name)
            .or_else(|| doc.worksheets.get(i));
        let kind = match ws.map(|w| &w.kind) {
            Some(SheetKind::Chart) => "chartsheet",
            Some(SheetKind::Macro) => "xlMacrosheet",
            Some(SheetKind::Dialog) => "dialogsheet",
            _ => "worksheet",
        };
        let mut sh = Map::new();
        sh.insert("name".into(), json!(info.name));
        sh.insert("state".into(), json!(state));
        sh.insert("kind".into(), json!(kind));
        let (mut rows, mut more) = (Vec::new(), false);
        match ws.filter(|_| kind != "chartsheet") {
            Some(ws) => {
                if let Some(d) = &ws.dimension {
                    sh.insert("dimension".into(), json!(d));
                }
                sh.insert("merged".into(), json!(ws.merged_cells));
                for r in &ws.rows {
                    if r.index < first {
                        continue;
                    }
                    if r.index > last {
                        more = true;
                        break;
                    }
                    let mut cells = Vec::new();
                    for c in &r.cells {
                        let f = c.formula().filter(|f| formulas && !f.is_empty());
                        let mut o = Map::new();
                        o.insert(
                            "ref".into(),
                            json!(format!("{}{}", CellRef::col_name(c.reference.col), r.index)),
                        );
                        let (t, v, d) = match &c.value {
                            CellValue::Empty if f.is_none() => continue,
                            CellValue::Empty => ("empty", None, None),
                            CellValue::Number(n)
                                if is_date_cell(c.style_index, doc.styles.as_ref()) =>
                            {
                                let shown =
                                    DateTimeValue::from_serial(*n, date1904).map(|t| shown(&t, *n));
                                ("number", Some(number(*n)), shown)
                            }
                            CellValue::Number(n) => ("number", Some(number(*n)), None),
                            CellValue::String(s) => ("string", Some(s.clone()), None),
                            CellValue::SharedString(k) => (
                                "string",
                                doc.shared_strings.get(*k).map(str::to_string),
                                None,
                            ),
                            CellValue::Boolean(b) => (
                                "boolean",
                                Some(if *b { "1" } else { "0" }.to_string()),
                                None,
                            ),
                            CellValue::Error(e) => ("error", Some(e.clone()), None),
                            CellValue::Date(t) => {
                                let n = serial(t, date1904);
                                ("number", Some(number(n)), Some(shown(t, n)))
                            }
                        };
                        o.insert("type".into(), json!(t));
                        if let Some(v) = v {
                            o.insert("value".into(), json!(v));
                        }
                        if let Some(f) = f {
                            o.insert("formula".into(), json!(f));
                        }
                        if let Some(d) = d {
                            o.insert("date".into(), json!(d));
                        }
                        cells.push(Value::Object(o));
                    }
                    if !cells.is_empty() {
                        rows.push(json!({"row": r.index, "cells": cells}));
                    }
                }
            }
            None => {
                sh.insert("merged".into(), json!([]));
            }
        }
        sh.insert("rows".into(), rows.into());
        sh.insert("more".into(), more.into());
        sheets.push(Value::Object(sh));
    }
    let names: Vec<Value> = doc
        .workbook
        .defined_names
        .iter()
        .map(|n| {
            let mut m = Map::new();
            m.insert("name".into(), json!(n.name));
            if let Some(s) = n
                .local_sheet_id
                .and_then(|i| doc.workbook.sheets.get(i as usize))
            {
                m.insert("sheet".into(), json!(s.name));
            }
            if n.hidden {
                m.insert("hidden".into(), json!(true));
            }
            m.insert("value".into(), json!(n.value));
            Value::Object(m)
        })
        .collect();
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
        println!(
            "mem {}",
            LIVE.load(Ordering::Relaxed).saturating_sub(before)
        );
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
    let count: usize = std::env::var("GEARBENCH_COUNT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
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
        println!(
            "value {:.0} {:.0} {per:.0}",
            wall as f64 / n as f64,
            cpu as f64 / n as f64,
        );
    }
}
