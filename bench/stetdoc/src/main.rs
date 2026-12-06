//! Native benchmark of stetdoc-core 0.9.6 on tests/cases/accept-revisions.json for devkit v0.12.0 gearbench
//! (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per sample, "mem <bytes>" when GEARBENCH_MEM=1 and
//! "cases <passed>/<total>". Allocations come from a counting global allocator. The revisions are accepted with the
//! batch operation `accept all` (docs/reference/operations.md of stetdoc 0.9.6); the written file is read back, only to
//! check and outside the timed calls, through stetdoc's own surfaces: the body view for blocks and `inspect("styles")`
//! for style ids.
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use base64::Engine;
use serde_json::{Map, Value, json};
use stetdoc_core::{
    Batch, Budget, Document, Edit, ErrorCode, Limits, Mode, OpenOptions, RevisionFilter, Stamp,
    StetError, ViewSpec,
};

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

/// The contract's problem for an open failure. stetdoc 0.9.6 reports codes coarser than the contract's, so the
/// message decides; it says one thing for an encrypted and a legacy file, which become `legacy`.
fn problem_of(e: &StetError) -> &'static str {
    let m = e.to_string();
    match e.code() {
        ErrorCode::LimitExceeded => "too_large",
        ErrorCode::Unsupported if m.contains("OLE compound file") => "legacy",
        _ if m.contains("not a ZIP package") => "not_package",
        _ if m.contains("the main part needs") => "kind",
        _ if m.contains("path component") || m.contains("duplicate entry name") => "part_name",
        _ if m.contains("DOCTYPE") => "dtd",
        _ => "malformed",
    }
}

/// Style ids by name, from lines such as `heading 1 (Heading1): paragraph, ...` or `Normal: paragraph, ...`.
fn style_ids(doc: &Document) -> HashMap<String, String> {
    let mut ids = HashMap::new();
    if let Ok(i) = doc.inspect("styles") {
        for it in i.items.iter().filter(|it| it.label == "style") {
            let head = it.value.split(": ").next().unwrap_or_default();
            match head.rsplit_once(" (") {
                Some((name, id)) => {
                    ids.insert(name.to_string(), id.trim_end_matches(')').to_string())
                }
                None => ids.insert(head.to_string(), head.to_string()),
            };
        }
    }
    ids
}

/// Leading `{...}` tags of a view line, and the text after them with the view's escapes undone.
fn tags_and_text(s: &str) -> (Vec<String>, String) {
    let mut tags = Vec::new();
    let mut rest = s.trim_start();
    while rest.starts_with('{') {
        let mut quoted = false;
        let mut end = None;
        for (i, ch) in rest.char_indices() {
            match ch {
                '"' => quoted = !quoted,
                '}' if !quoted => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(e) = end else { break };
        tags.push(rest[1..e].to_string());
        rest = rest[e + 1..].trim_start();
    }
    let mut text = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => text.push('\t'),
                Some(o) => text.push(o),
                None => {}
            }
        } else {
            text.push(c);
        }
    }
    (tags, text)
}

fn paragraph(tags: &[String], text: String, common: &str, ids: &HashMap<String, String>) -> Value {
    let name = tags.iter().find_map(|t| {
        t.strip_prefix("style \"")
            .map(|s| s.trim_end_matches('"').to_string())
    });
    let name = name.unwrap_or_else(|| common.to_string());
    let mut p = Map::new();
    p.insert("type".into(), json!("paragraph"));
    p.insert("text".into(), json!(text));
    p.insert(
        "style".into(),
        json!(ids.get(&name).cloned().unwrap_or(name.clone())),
    );
    // Heading level from the built-in style names "heading 1" to "heading 9" (ECMA-376 Part 1, 17.7.4.9).
    if let Some(n) = name
        .to_ascii_lowercase()
        .strip_prefix("heading ")
        .and_then(|n| n.parse::<u32>().ok())
    {
        p.insert("heading".into(), json!(n));
    }
    Value::Object(p)
}

/// The body as the contract's blocks, from the Final view of stetdoc 0.9.6 (docs/reference/cli.md, stetdoc view): `pN` lines are paragraphs, `tN {table}` to `{/table}` a
/// table whose `rN {row}` lines start rows; a paragraph starts a new cell unless tagged `{+}`.
fn body(doc: &Document) -> Option<Vec<Value>> {
    let spec = ViewSpec {
        mode: Mode::Final,
        budget: Budget(u32::MAX),
        ..ViewSpec::default()
    };
    let view = doc.view(&spec).ok()?;
    let ids = style_ids(doc);
    let common = view
        .text
        .lines()
        .next()?
        .split("common-style=\"")
        .nth(1)?
        .split('"')
        .next()?
        .to_string();
    let (mut blocks, mut rows): (Vec<Value>, Option<Vec<Vec<(Vec<Value>, u64)>>>) =
        (Vec::new(), None);
    for line in view.text.lines() {
        if line.starts_with("{/table}") {
            let rows: Vec<Value> = rows.take().unwrap_or_default().into_iter().map(|cells| {
                json!({"cells": cells.into_iter().map(|(b, span)| json!({"blocks": b, "col_span": span})).collect::<Vec<_>>()})
            }).collect();
            blocks.push(json!({"type": "table", "rows": rows}));
            continue;
        }
        let Some((r, rest)) = line.split_once(' ') else {
            continue;
        };
        let kind = r.chars().next().unwrap_or(' ');
        if r.len() < 2 || !r[1..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        match kind {
            't' => rows = Some(Vec::new()),
            'r' => rows.get_or_insert_with(Vec::new).push(Vec::new()),
            'p' => {
                let (tags, text) = tags_and_text(rest);
                let p = paragraph(&tags, text, &common, &ids);
                match rows.as_mut().and_then(|r| r.last_mut()) {
                    Some(cells) => {
                        if tags.iter().any(|t| t == "+") && !cells.is_empty() {
                            cells.last_mut()?.0.push(p);
                        } else {
                            let span = tags
                                .iter()
                                .find_map(|t| t.strip_prefix("span ").and_then(|n| n.parse().ok()));
                            cells.push((vec![p], span.unwrap_or(1)));
                        }
                    }
                    None => blocks.push(p),
                }
            }
            _ => {}
        }
    }
    Some(blocks)
}

enum Outcome {
    Done(Value),
    Saved(usize, Vec<u8>),
}

fn run(case: &Value) -> Outcome {
    match accept(case) {
        Ok(saved) => saved,
        Err(problem) => Outcome::Done(invalid(problem)),
    }
}

fn accept(case: &Value) -> Result<Outcome, &'static str> {
    let Ok(data) = base64::engine::general_purpose::STANDARD
        .decode(case["input"].as_str().unwrap_or_default())
    else {
        return Err("not_package");
    };
    let mut doc = Document::open(data, &OpenOptions::default()).map_err(|e| problem_of(&e))?;
    let accepted = doc
        .revisions(&RevisionFilter::default())
        .map(|r| r.len())
        .unwrap_or(0);
    let batch = Batch::parse(
        &format!("base: {}\n---\n@accept\nall: true\n", doc.base()),
        &Limits::default(),
    )
    .map_err(|_| "malformed")?;
    if accepted > 0
        && doc
            .edit(Edit::ops(batch, Stamp::new("bench", "2026-01-01T00:00:00")))
            .is_err()
    {
        return Err("malformed");
    }
    let saved = doc.save().map_err(|_| "malformed")?;
    Ok(Outcome::Saved(accepted, saved.bytes))
}

/// The outcome as the cases hold it: the written file becomes its sorted part names and what reading it gives.
fn described(outcome: Outcome) -> Value {
    let (accepted, bytes) = match outcome {
        Outcome::Done(v) => return v,
        Outcome::Saved(accepted, bytes) => (accepted, bytes),
    };
    let mut parts: Vec<String> = match zip::ZipArchive::new(Cursor::new(&bytes)) {
        Ok(z) => z.file_names().map(|n| format!("/{n}")).collect(),
        Err(_) => return invalid("malformed"),
    };
    parts.sort();
    let Ok(out) = Document::open(bytes, &OpenOptions::default()) else {
        return invalid("malformed");
    };
    let read = json!({"valid": true, "problems": [], "body": body(&out).unwrap_or_default(), "headers": [], "footers": [],
        "footnotes": [], "endnotes": [], "comments": [], "revisions": [], "images": []});
    json!({"valid": true, "problems": [], "accepted": accepted, "file": {"parts": parts, "read": read}})
}

fn want(case: &Value) -> Value {
    let mut m = case.as_object().cloned().unwrap_or_default();
    for k in ["input", "params", "note", "source"] {
        m.remove(k);
    }
    Value::Object(m)
}

fn load() -> Vec<Value> {
    let b =
        std::fs::read("../../tests/cases/accept-revisions.json").expect("accept-revisions.json");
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
    let passed: Vec<usize> = (0..all.len()).filter(|&i| described(run(&all[i])) == want(&all[i])).collect();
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
