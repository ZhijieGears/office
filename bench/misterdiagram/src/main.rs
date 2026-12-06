//! Native benchmark of MisterDiagram v0.1.0-beta.9 (crate misterdiagram-vsdx, from its Git tag) on
//! tests/cases/read-vsdx.json for devkit v0.12.0 gearbench (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per
//! sample, "mem <bytes>" when GEARBENCH_MEM=1 and "cases <passed>/<total>". Allocations come from a counting global
//! allocator. Text and shape data come from its ShapeSheet evaluator, which follows master inheritance.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use base64::Engine;
use misterdiagram_model::{Document, Shape};
use misterdiagram_sheet::Value as Cell;
use misterdiagram_vsdx::ReadError;
use misterdiagram_vsdx::evaluate::{Evaluator, Scope};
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

/// The contract's problem for an import failure, from the messages of misterdiagram-vsdx v0.1.0-beta.9; it says one thing for an
/// encrypted and a legacy file, which become `legacy`.
fn problem_of(e: &ReadError) -> &'static str {
    let m = e.to_string();
    if m.contains("legacy binary") {
        "legacy"
    } else if m.contains("not a Visio package") {
        "not_package"
    } else if m.contains("missing document relationship") {
        "kind"
    } else if m.contains("duplicate part name") {
        "part_name"
    } else if m.contains("DOCTYPE") {
        "dtd"
    } else if m.contains("exceeds") || m.contains("limit") {
        "too_large"
    } else {
        "malformed"
    }
}

fn text_of(v: &Cell) -> String {
    match v {
        Cell::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
        Cell::Number(n) => n.to_string(),
        Cell::Text(s) => s.clone(),
        Cell::Bool(b) => {
            if *b {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        }
        _ => String::new(),
    }
}

fn shapes(
    doc: &Document,
    ev: &mut Evaluator,
    page: u32,
    list: &[Shape],
    parent: Option<u32>,
    out: &mut Vec<Value>,
) -> Option<()> {
    for s in list {
        let scope = Scope::PageShape { page, shape: s.id };
        let mut m = Map::new();
        m.insert("id".into(), json!(s.id.to_string()));
        if let Some(p) = parent {
            m.insert("parent".into(), json!(p.to_string()));
        }
        let name = if s.name.is_empty() {
            &s.name_u
        } else {
            &s.name
        };
        m.insert("name".into(), json!(name));
        if let Some(master) = s
            .master
            .and_then(|id| doc.masters.iter().find(|x| x.id == id))
        {
            m.insert("master".into(), json!(master.name));
        }
        m.insert("text".into(), json!(ev.text_body(scope).ok()?.text()));
        let rows: Vec<String> = ev
            .resolved_named_cells(scope)
            .iter()
            .filter_map(|c| {
                c.name
                    .strip_prefix("Prop.")
                    .filter(|n| !n.contains('.'))
                    .map(str::to_string)
            })
            .collect();
        let data: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({"name": r, "label": text_of(&ev.evaluate(scope, &format!("Prop.{r}.Label"))),
                   "value": text_of(&ev.evaluate(scope, &format!("Prop.{r}")))})
            })
            .collect();
        if !data.is_empty() {
            m.insert("data".into(), json!(data));
        }
        out.push(Value::Object(m));
        shapes(doc, ev, page, &s.shapes, Some(s.id), out)?;
    }
    Some(())
}

fn run(case: &Value) -> Value {
    let Ok(data) = base64::engine::general_purpose::STANDARD
        .decode(case["input"].as_str().unwrap_or_default())
    else {
        return invalid("not_package");
    };
    let doc = match misterdiagram_vsdx::import(&data) {
        Ok(d) => d,
        Err(e) => return invalid(problem_of(&e)),
    };
    let Ok(mut ev) = Evaluator::new(&doc) else {
        return invalid("malformed");
    };
    let mut pages = Vec::new();
    for p in &doc.pages {
        let mut list = Vec::new();
        if shapes(&doc, &mut ev, p.id, &p.shapes, None, &mut list).is_none() {
            return invalid("malformed");
        }
        let background = p
            .attributes
            .get("Background")
            .is_some_and(|v| v == "1" || v == "true");
        let connects: Vec<Value> = p
            .connects
            .iter()
            .map(|c| json!({"from": c.from_sheet.to_string(), "to": c.to_sheet.to_string()}))
            .collect();
        pages.push(
            json!({"name": p.name, "background": background, "shapes": list, "connects": connects}),
        );
    }
    json!({"valid": true, "problems": [], "pages": pages})
}

fn want(case: &Value) -> Value {
    let mut m = case.as_object().cloned().unwrap_or_default();
    for k in ["input", "params", "note", "source"] {
        m.remove(k);
    }
    Value::Object(m)
}

fn load() -> Vec<Value> {
    let b = std::fs::read("../../tests/cases/read-vsdx.json").expect("read-vsdx.json");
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
            LIVE.load(Ordering::Relaxed) as i64 - before as i64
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
