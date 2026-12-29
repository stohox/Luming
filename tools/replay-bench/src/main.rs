//! Offline replay benchmark for 鹿鸣 Luming's candidate ranking.
//!
//! Replays the shipped dictionary's own `(word, pinyin, weight)` corpus through
//! the real decoder and reports top-1 / top-5 hit rate and decode latency.
//! Also injects common mispronunciations and local context associations so the
//! effects of fuzzy Pinyin and the context model can be measured A/B style.
//!
//! 100% offline: reads only local files, never touches the network.

use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::Instant;

use ime_engine::{
    decode_with_config, ContextModel, DecodeConfig, Dictionary, InputScheme, UserDict,
};

#[derive(Clone)]
struct Sample {
    word: String,
    /// Space-separated canonical pinyin syllables.
    pinyin: String,
    /// What the user actually types (syllables concatenated).
    raw: String,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut dict_path = PathBuf::from("data/base.dict");
    let mut corpora: Vec<PathBuf> = vec![PathBuf::from("data/raw/base.dict.yaml")];
    let mut sample_cap = 3000usize;
    let mut no_fuzzy = false;
    let mut with_context = false;
    let mut probe: Option<String> = None;
    let mut user_dict_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dict" => { i += 1; dict_path = PathBuf::from(&args[i]); }
            "--corpus" => { i += 1; corpora = vec![PathBuf::from(&args[i])]; }
            "--add-corpus" => { i += 1; corpora.push(PathBuf::from(&args[i])); }
            "--sample" => { i += 1; sample_cap = args[i].parse().unwrap_or(3000); }
            "--no-fuzzy" => no_fuzzy = true,
            "--context" => with_context = true,
            "--probe" => { i += 1; probe = Some(args[i].clone()); }
            "--user-dict" => { i += 1; user_dict_path = Some(PathBuf::from(&args[i])); }
            other => eprintln!("unknown arg: {other}"),
        }
        i += 1;
    }

    let dict = match Dictionary::load_file(&dict_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cannot load {}: {e}; using built-in fallback dict", dict_path.display());
            Dictionary::built_in_fallback()
        }
    };
    // Diagnostic mode: dump the real candidate ranking for one input code.
    if let Some(code) = probe {
        let user = user_dict_path
            .map(UserDict::load_or_create)
            .unwrap_or_else(UserDict::in_memory);
        let res = decode_with_config(&code, InputScheme::FullPinyin, &dict, &user, 50,
            &ContextModel::default(), DecodeConfig::default());
        println!("=== 候选诊断: {code} ({} 条) ===", res.candidates.len());
        for (idx, c) in res.candidates.iter().enumerate() {
            println!("  {:2}. {} [{}]", idx + 1, c.text, c.pinyin_key);
        }
        return;
    }

    println!("=== 鹿鸣 Luming 离线回放评测 ===");
    println!("词典: {} ({} 词条 / {} 拼音 key)", dict_path.display(), dict.entry_count(), dict.key_count());

    let mut samples = Vec::new();
    for path in &corpora {
        let loaded = load_corpus(path);
        println!("语料: {} ({} 条)", path.display(), loaded.len());
        samples.extend(loaded);
    }
    if samples.is_empty() {
        eprintln!("no corpus samples found; pass --corpus <path>");
        return;
    }
    let samples = sample_evenly(&samples, sample_cap);
    println!("抽样: {} 条 | 配置: fuzzy={} context={}",
        samples.len(),
        if no_fuzzy { "off" } else { "on" },
        if with_context { "on" } else { "off" });
    println!();

    let user = UserDict::in_memory();
    let config = DecodeConfig { fuzzy: !no_fuzzy };
    let baseline_config = DecodeConfig { fuzzy: false };

    // 1. Normal (correctly spelled) input — regression baseline.
    let normal = measure(&dict, &user, &samples, |s| s.raw.clone(), &ContextModel::default(), config);
    report("正常拼音    ", &normal);

    // 2. Injected common mispronunciations — B1 gain A/B.
    let typo_samples: Vec<(Sample, String)> = samples
        .iter()
        .filter_map(|s| inject_typo(s).map(|raw| (s.clone(), raw)))
        .collect();
    let typo = measure_pairs(&dict, &user, &typo_samples, &ContextModel::default(), config);
    let typo_off = measure_pairs(&dict, &user, &typo_samples, &ContextModel::default(), baseline_config);
    report("注入错拼    ", &typo);
    report("注入错拼·无模糊", &typo_off);
    println!("  -> 模糊拼音 top5 收益: {:+.2} 个百分点", typo.top5 - typo_off.top5);

    // 3. Context association replay (mechanism check, not real user collocations).
    if with_context {
        let context_gain = measure_context(&dict, &user, &samples, config);
        println!();
        println!("上下文回放  : 无上下文 top1={:.2}% -> 有上下文 top1={:.2}% ({:+.2} 个百分点, n={})",
            context_gain.0, context_gain.1, context_gain.1 - context_gain.0, context_gain.2);
        println!("  (用同一语料的相邻词构造接续对，仅验证机制与回归，不代表真实用户搭配)");
        let pref = measure_preference(&dict, &user, &samples, config);
        println!("模拟偏好学习: 同一上文重复选非首选词后 top1: {:.2}% -> {:.2}% (n={})",
            pref.1, pref.2, pref.0);
    }
}

#[derive(Default)]
struct Metrics {
    n: usize,
    top1: f64,
    top5: f64,
    p50_ms: f64,
    p95_ms: f64,
}

fn measure<F>(
    dict: &Dictionary,
    user: &UserDict,
    samples: &[Sample],
    raw_of: F,
    context: &ContextModel,
    config: DecodeConfig,
) -> Metrics
where
    F: Fn(&Sample) -> String,
{
    let pairs: Vec<(Sample, String)> = samples.iter().map(|s| (s.clone(), raw_of(s))).collect();
    measure_pairs(dict, user, &pairs, context, config)
}

fn measure_pairs(
    dict: &Dictionary,
    user: &UserDict,
    pairs: &[(Sample, String)],
    context: &ContextModel,
    config: DecodeConfig,
) -> Metrics {
    let mut hit1 = 0usize;
    let mut hit5 = 0usize;
    let mut times: Vec<f64> = Vec::with_capacity(pairs.len());
    for (sample, raw) in pairs {
        let t0 = Instant::now();
        let res = decode_with_config(raw, InputScheme::FullPinyin, dict, user, 9, context, config);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if res.candidates.first().is_some_and(|c| c.text == sample.word) {
            hit1 += 1;
        }
        if res.candidates.iter().take(5).any(|c| c.text == sample.word) {
            hit5 += 1;
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |x: usize| -> f64 { 100.0 * x as f64 / pairs.len().max(1) as f64 };
    Metrics {
        n: pairs.len(),
        top1: pct(hit1),
        top5: pct(hit5),
        p50_ms: percentile(&times, 0.50),
        p95_ms: percentile(&times, 0.95),
    }
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[idx]
}

fn report(label: &str, m: &Metrics) {
    println!("{label}: top1={:.2}% top5={:.2}%  p50={:.3}ms p95={:.3}ms (n={})",
        m.top1, m.top5, m.p50_ms, m.p95_ms, m.n);
}

/// Deterministically replace one syllable with a common confusion of it.
fn inject_typo(s: &Sample) -> Option<String> {
    let syllables: Vec<&str> = s.pinyin.split(' ').collect();
    for (idx, syl) in syllables.iter().enumerate() {
        let variants = ime_engine::syllable::fuzzy_syllable_variants(syl);
        if let Some(&first) = variants.first() {
            let mut out = syllables.clone();
            out[idx] = first;
            let pinyin = out.join(" ");
            return Some(pinyin.replace(' ', ""));
        }
    }
    None
}

/// Learn (previous word -> this word) pairs from the first half of the corpus,
/// then replay the second half with that context attached.
fn measure_context(
    dict: &Dictionary,
    user: &UserDict,
    samples: &[Sample],
    config: DecodeConfig,
) -> (f64, f64, usize) {
    let mid = samples.len() / 2;
    let mut ctx = ContextModel::default();
    for pair in samples[..mid].windows(2) {
        ctx.observe(&pair[0].word);
        ctx.observe(&pair[1].word);
    }
    let test: Vec<(Sample, String)> = samples[mid..]
        .iter()
        .map(|s| (s.clone(), s.raw.clone()))
        .collect();
    // Baseline: no context at all.
    let base = measure_pairs(dict, user, &test, &ContextModel::default(), config);
    // With context: replay the same word flow so `recent` matches learned pairs.
    let mut hit1 = 0usize;
    for (s, raw) in &test {
        ctx.observe(&s.word);
        let res = decode_with_config(raw, InputScheme::FullPinyin, dict, user, 9, &ctx, config);
        if res.candidates.first().is_some_and(|c| c.text == s.word) {
            hit1 += 1;
        }
    }
    let with_ctx = 100.0 * hit1 as f64 / test.len().max(1) as f64;
    (base.top1, with_ctx, test.len())
}

/// Simulate a user who repeatedly picks a non-default candidate after the same
/// preceding word, then measure whether the context model learns the preference.
fn measure_preference(
    dict: &Dictionary,
    user: &UserDict,
    samples: &[Sample],
    config: DecodeConfig,
) -> (usize, f64, f64) {
    let mut ctx = ContextModel::default();
    let mut learned = 0usize;
    let mut n = 0usize;
    for s in samples {
        let base = decode_with_config(&s.raw, InputScheme::FullPinyin, dict, user, 9,
            &ContextModel::default(), config);
        let is_non_default = base.candidates.first().is_some_and(|c| c.text != s.word)
            && base.candidates.iter().take(5).any(|c| c.text == s.word);
        if !is_non_default {
            continue;
        }
        // User writes 鹿鸣, then picks this candidate, several times.
        for _ in 0..6 {
            ctx.observe("鹿鸣");
            ctx.observe(&s.word);
        }
        ctx.observe("鹿鸣");
        let after = decode_with_config(&s.raw, InputScheme::FullPinyin, dict, user, 9, &ctx, config);
        if after.candidates.first().is_some_and(|c| c.text == s.word) {
            learned += 1;
        }
        n += 1;
        if n >= 200 {
            break;
        }
    }
    // By construction the baseline top-1 for these samples is 0%.
    (n, 0.0, 100.0 * learned as f64 / n.max(1) as f64)
}

fn load_corpus(path: &PathBuf) -> Vec<Sample> {
    let Ok(file) = File::open(path) else {
        eprintln!("cannot open corpus {}", path.display());
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t == "---" || t == "..." {
            continue;
        }
        let mut parts = t.split('\t');
        let (Some(word), Some(pinyin)) = (parts.next(), parts.next()) else {
            continue;
        };
        let pinyin = pinyin.trim().to_ascii_lowercase();
        if word.is_empty()
            || pinyin.is_empty()
            || !pinyin.bytes().all(|b| b.is_ascii_lowercase() || b == b' ')
        {
            continue;
        }
        out.push(Sample {
            word: word.trim().to_string(),
            raw: pinyin.replace(' ', ""),
            pinyin,
        });
    }
    out
}

fn sample_evenly(all: &[Sample], cap: usize) -> Vec<Sample> {
    if all.len() <= cap {
        return all.to_vec();
    }
    let step = all.len() as f64 / cap as f64;
    (0..cap)
        .map(|i| all[(i as f64 * step) as usize].clone())
        .collect()
}
