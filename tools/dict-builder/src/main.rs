//! Compiles Rime YAML dictionaries (`8105.dict.yaml` + `base.dict.yaml`
//! + `idioms.dict.yaml`) into ZenIME's compact binary `base.dict`.

use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::Instant;

use ime_engine::{compile_dictionary_bytes, Dictionary};

fn parse_rime_yaml(path: &PathBuf, min_weight: u32, is_char_table: bool, out: &mut Vec<(String, String, u32)>) {
    let file = File::open(path).unwrap_or_else(|e| panic!("failed to open {}: {e}", path.display()));
    let reader = BufReader::new(file);

    let mut in_body = false;
    let mut saw_header = false;
    let mut added = 0usize;

    for line in reader.lines() {
        let Ok(line) = line else { continue };
        let trimmed = line.trim();
        if !in_body {
            if trimmed == "---" {
                saw_header = true;
                continue;
            }
            if trimmed == "..." {
                in_body = true;
                continue;
            }
            if !saw_header && trimmed.contains('\t') && !trimmed.starts_with('#') {
                in_body = true;
            } else {
                continue;
            }
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(word) = parts.next() else { continue };
        let Some(py_raw) = parts.next() else { continue };
        let weight = parts
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(100);

        let word = word.trim();
        let py = py_raw
            .split_whitespace()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ");

        if word.is_empty() || py.is_empty() {
            continue;
        }
        // Only keep lowercase ASCII pinyin keys.
        if !py.bytes().all(|b| b.is_ascii_lowercase() || b == b' ') {
            continue;
        }

        let char_count = word.chars().count();
        if !is_char_table {
            if char_count > 8 {
                continue;
            }
            if weight < min_weight {
                continue;
            }
        }

        out.push((word.to_string(), py, weight.max(1)));
        added += 1;
    }

    println!("Parsed {:>7} entries from {}", added, path.display());
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let raw_dir = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("data/raw"));
    let out_path = PathBuf::from(args.get(2).map(String::as_str).unwrap_or("data/base.dict"));
    let min_weight: u32 = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(50);

    let t0 = Instant::now();
    let mut rows: Vec<(String, String, u32)> = Vec::with_capacity(250_000);

    let chars_file = raw_dir.join("8105.dict.yaml");
    if chars_file.exists() {
        parse_rime_yaml(&chars_file, 0, true, &mut rows);
    } else {
        eprintln!("Warning: {} not found", chars_file.display());
    }

    let base_file = raw_dir.join("base.dict.yaml");
    if base_file.exists() {
        parse_rime_yaml(&base_file, min_weight, false, &mut rows);
    } else {
        eprintln!("Warning: {} not found", base_file.display());
    }

    // Dedicated idiom table. Weight 600 clears the abbreviation-index threshold
    // (weight >= 500) so idioms are reachable by initials too; it is added last
    // with min_weight = 0 because base.dict.yaml drops many rare idioms at 50.
    let idioms_file = raw_dir.join("idioms.dict.yaml");
    if idioms_file.exists() {
        parse_rime_yaml(&idioms_file, 0, false, &mut rows);
    } else {
        eprintln!("Warning: {} not found", idioms_file.display());
    }

    println!("Compiling {} raw entries...", rows.len());
    let bytes = compile_dictionary_bytes(rows);
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).expect("create output dir");
    }
    fs::write(&out_path, &bytes).expect("write base.dict");
    println!(
        "Wrote {} ({:.2} MB) in {:.2?}",
        out_path.display(),
        bytes.len() as f64 / (1024.0 * 1024.0),
        t0.elapsed()
    );

    // Benchmark load + smoke-test lookups
    let t1 = Instant::now();
    let dict = Dictionary::load_file(&out_path).expect("verify load base.dict");
    println!(
        "Verified load: {} keys, {} entries in {:.2?}",
        dict.key_count(),
        dict.entry_count(),
        t1.elapsed()
    );

    for probe in ["ni hao", "zhong guo", "shu ru fa", "shuang pin", "xi an", "de"] {
        let top: Vec<&str> = dict
            .lookup_exact(probe, 5)
            .into_iter()
            .map(|e| e.word)
            .collect();
        println!("  exact[{probe}] => {top:?}");
    }
    for abbr in ["zg", "nh", "srf", "jttq"] {
        let top: Vec<&str> = dict
            .lookup_abbr(abbr, 5)
            .into_iter()
            .map(|(w, _, _)| w)
            .collect();
        println!("  abbr[{abbr}]  => {top:?}");
    }
}
