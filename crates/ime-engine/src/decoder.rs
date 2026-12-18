//! Viterbi whole-sentence Pinyin decoder combining exact phrases, prefix spans,
//! abbreviated initials (`简拼`), and local user frequency boosts.

use std::collections::HashSet;

use crate::dict::Dictionary;
use crate::scheme::InputScheme;
use crate::syllable::{build_syllable_dag, SyllableEdge};
use crate::user_dict::UserDict;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    /// Bytes consumed from the session's `raw_remaining` input when selected.
    pub consumed_raw: usize,
    /// Space-separated canonical pinyin key (for user dictionary learning).
    pub pinyin_key: String,
}

#[derive(Debug, Clone)]
pub struct DecodeResult {
    pub preedit_display: String,
    pub candidates: Vec<Candidate>,
}

/// Decode `raw` input under `scheme` using `dict` and `user_dict`.
pub fn decode(
    raw: &str,
    scheme: InputScheme,
    dict: &Dictionary,
    user_dict: &UserDict,
    max_candidates: usize,
) -> DecodeResult {
    if raw.is_empty() {
        return DecodeResult {
            preedit_display: String::new(),
            candidates: Vec::new(),
        };
    }

    let expanded = scheme.expand(raw);
    let pinyin = expanded.pinyin.as_str();
    let preedit_display = crate::syllable::segment_for_display(pinyin);

    let dag = build_syllable_dag(pinyin);
    let n = pinyin.len();
    let mut start = 0;
    while start < n && pinyin.as_bytes()[start] == b'\'' {
        start += 1;
    }
    if start >= n {
        return DecodeResult {
            preedit_display,
            candidates: Vec::new(),
        };
    }

    // Collect candidate spans up to 6 syllables starting at each position in the DAG.
    // We first enumerate syllable chains from `start` for full-sentence Viterbi DP.
    let viterbi_best = run_viterbi(pinyin, start, &dag, dict, user_dict);

    let mut ranked: Vec<(f64, Candidate)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_cand = |score: f64, text: String, exp_end: usize, py_key: String| {
        if text.is_empty() || !seen.insert(text.clone()) {
            return;
        }
        let consumed_raw = expanded.raw_offset_for(exp_end).max(1).min(raw.len());
        ranked.push((
            score,
            Candidate {
                text,
                consumed_raw,
                pinyin_key: py_key,
            },
        ));
    };

    // 1. Collect all multi-syllable spans starting from `start` (up to 6 syllables).
    let spans_from_start = collect_spans_from(start, &dag, 6);

    // 1a. Full-span exact dictionary & user-dict matches (highest priority!).
    for span in spans_from_start.iter().filter(|s| s.end == n && !s.has_prefix) {
        for uw in user_dict.lookup(&span.key) {
            let bonus = 100.0 + (uw.count as f64 + 1.0).ln() * 6.0 + (span.syl_count as f64) * 5.0;
            push_cand(bonus, uw.word.clone(), n, span.key.clone());
        }
        for e in dict.lookup_exact(&span.key, 15) {
            let uboost = user_boost(user_dict, &span.key, e.word);
            let score = 80.0
                + (e.weight as f64 + 1.0).ln()
                + (span.syl_count as f64) * 4.0
                + uboost;
            push_cand(score, e.word.to_string(), n, span.key.clone());
        }
    }

    // 1b. Whole-sentence Viterbi winner (for sentences longer than a single dictionary entry).
    if let Some((v_text, v_key, v_end, v_score, v_used_prefix)) = viterbi_best {
        // Real full-syllable Viterbi sentences rank right alongside full-span matches;
        // paths using incomplete trailing prefixes rank below real abbreviation matches (`简拼`).
        // Normalize negative log-prob into comparable ranking band.
        let base = if v_used_prefix { 52.0 } else { 88.0 };
        let norm = (v_score / 4.0).clamp(-15.0, 15.0);
        push_cand(base + norm, v_text, v_end, v_key);
    }

    // 1c. Trailing incomplete prefix full-span matches (e.g., typing `nih` or `zhon`).
    for span in spans_from_start.iter().filter(|s| s.end == n && s.has_prefix) {
        for (full_key, word, weight) in dict.lookup_prefix(&span.key, 10) {
            let uboost = user_boost(user_dict, &full_key, &word);
            let score = 60.0 + (weight as f64 + 1.0).ln() + uboost;
            push_cand(score, word, n, full_key);
        }
    }

    // 2. Abbreviated initials (`简拼`) when in FullPinyin mode and input is 2..=6 lowercase letters.
    if scheme == InputScheme::FullPinyin
        && (2..=6).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_lowercase())
    {
        for (word, full_py, weight) in dict.lookup_abbr(raw, 8) {
            let uboost = user_boost(user_dict, full_py, word);
            // Slightly below exact full-pinyin matches so `xian` prefers `先`/`西安` over `x-i-a-n`,
            // while `zg` / `srf` / `nh` surfaces `中国` / `输入法` / `你好` right at #1!
            let score = 70.0 + (weight as f64 + 1.0).ln() + uboost;
            push_cand(score, word.to_string(), n, full_py.to_string());
        }
    }

    // 3. Partial prefix spans (from longest to shortest) so user can pick a leading phrase in a long sentence.
    let mut partial_spans: Vec<&Span> = spans_from_start
        .iter()
        .filter(|s| s.end < n && !s.has_prefix)
        .collect();
    partial_spans.sort_by(|a, b| b.syl_count.cmp(&a.syl_count).then(b.end.cmp(&a.end)));

    for span in partial_spans {
        let len_bonus = (span.syl_count as f64) * 6.0;
        for uw in user_dict.lookup(&span.key) {
            let score = 45.0 + len_bonus + (uw.count as f64 + 1.0).ln() * 5.0;
            push_cand(score, uw.word.clone(), span.end, span.key.clone());
        }
        let lim = if span.syl_count == 1 { 25 } else { 8 };
        for e in dict.lookup_exact(&span.key, lim) {
            let uboost = user_boost(user_dict, &span.key, e.word);
            let score = 30.0 + len_bonus + (e.weight as f64 + 1.0).ln() + uboost;
            push_cand(score, e.word.to_string(), span.end, span.key.clone());
        }
    }

    // 4. Single-syllable fallback for prefix at `start` (e.g. user typed `z` or `zh`).
    for edge in &dag[start] {
        if edge.is_prefix {
            for (full_key, word, weight) in dict.lookup_prefix(&edge.text, 15) {
                let score = 15.0 + (weight as f64 + 1.0).ln();
                push_cand(score, word, edge.end, full_key);
            }
        }
    }

    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ranked.truncate(max_candidates);

    DecodeResult {
        preedit_display,
        candidates: ranked.into_iter().map(|(_, c)| c).collect(),
    }
}

fn user_boost(user_dict: &UserDict, key: &str, word: &str) -> f64 {
    let c = user_dict.count_for(key, word);
    if c == 0 {
        0.0
    } else {
        12.0 + (c as f64 + 1.0).ln() * 4.0
    }
}

#[derive(Debug, Clone)]
struct Span {
    end: usize,
    key: String,
    syl_count: usize,
    has_prefix: bool,
}

fn collect_spans_from(start: usize, dag: &[Vec<SyllableEdge>], max_syls: usize) -> Vec<Span> {
    let mut out = Vec::new();
    let mut stack: Vec<(usize, String, usize, bool)> = vec![(start, String::new(), 0, false)];

    while let Some((pos, key, count, has_prefix)) = stack.pop() {
        if count >= max_syls || pos >= dag.len() {
            continue;
        }
        for edge in &dag[pos] {
            // Only allow prefix edges on the very last syllable of a span.
            if has_prefix {
                continue;
            }
            let next_key = if key.is_empty() {
                edge.text.clone()
            } else {
                format!("{key} {}", edge.text)
            };
            let next_count = count + 1;
            let next_has_prefix = has_prefix || edge.is_prefix;
            out.push(Span {
                end: edge.end,
                key: next_key.clone(),
                syl_count: next_count,
                has_prefix: next_has_prefix,
            });
            if !next_has_prefix && next_count < max_syls {
                stack.push((edge.end, next_key, next_count, false));
            }
            // Guard against combinatorial blowup on very long inputs.
            if out.len() > 256 {
                return out;
            }
        }
    }
    out
}

/// Whole-sentence Viterbi DP over syllable DAG.
/// Returns `(text, pinyin_key, end_pos, score, used_any_prefix)`.
fn run_viterbi(
    pinyin: &str,
    start: usize,
    dag: &[Vec<SyllableEdge>],
    dict: &Dictionary,
    user_dict: &UserDict,
) -> Option<(String, String, usize, f64, bool)> {
    let n = pinyin.len();
    let mut best_score = vec![f64::NEG_INFINITY; n + 1];
    let mut back: Vec<Option<(usize, String, String, bool)>> = vec![None; n + 1];
    best_score[start] = 0.0;

    for i in start..n {
        if best_score[i].is_infinite() {
            continue;
        }
        let spans = collect_spans_from(i, dag, 5);
        for span in spans {
            // Never split mid-sentence using incomplete prefix edges (e.g. `z`+`h`+`en`);
            // only allow prefix edge on the trailing end of the input while user is still typing.
            if span.has_prefix && span.end < n {
                continue;
            }
            let best_word = best_word_for_span(&span, dict, user_dict);
            let Some((word, key, edge_score)) = best_word else {
                continue;
            };
            let cand_score = best_score[i] + edge_score;
            if cand_score > best_score[span.end] {
                best_score[span.end] = cand_score;
                back[span.end] = Some((i, word, key, span.has_prefix));
            }
        }
    }

    // Prefer reaching the very end `n`, else farthest reachable position.
    let mut end = n;
    while end > start && best_score[end].is_infinite() {
        end -= 1;
    }
    if end == start || best_score[end].is_infinite() {
        return None;
    }

    let mut words = Vec::new();
    let mut keys = Vec::new();
    let mut used_prefix = false;
    let mut cur = end;
    while let Some((prev, ref w, ref k, hp)) = back[cur] {
        words.push(w.clone());
        keys.push(k.clone());
        used_prefix |= hp;
        cur = prev;
        if cur == start {
            break;
        }
    }
    words.reverse();
    keys.reverse();

    Some((words.concat(), keys.join(" "), end, best_score[end], used_prefix))
}

fn best_word_for_span(
    span: &Span,
    dict: &Dictionary,
    user_dict: &UserDict,
) -> Option<(String, String, f64)> {
    // True negative log-probability model:
    // Every word transition MUST carry a negative score so Viterbi NEVER rewards
    // fragmenting syllables (e.g., `tian` -> `ti` + `an`) or breaking phrases into single chars.
    const CORPUS_MASS: f64 = 1e10;
    const WORD_BOUNDARY_COST: f64 = -3.0;
    let log_prob = |weight: u32| -> f64 {
        let p = ((weight as f64) + 1.0) / CORPUS_MASS;
        p.clamp(1e-12, 0.5).ln()
    };

    // Slight bonus for longer coherent words (still strictly keeping total score < 0).
    let len_bonus = (span.syl_count as f64 - 1.0) * 1.2;

    if !span.has_prefix {
        let mut best: Option<(String, String, f64)> = None;
        for uw in user_dict.lookup(&span.key) {
            let sc = (-4.5 + (uw.count as f64 + 1.0).ln() * 1.0 + len_bonus + WORD_BOUNDARY_COST)
                .min(-0.5);
            if best.as_ref().map(|b| sc > b.2).unwrap_or(true) {
                best = Some((uw.word.clone(), span.key.clone(), sc));
            }
        }
        if let Some(top) = dict.lookup_exact(&span.key, 1).into_iter().next() {
            let ucount = user_dict.count_for(&span.key, top.word);
            let uboost = if ucount > 0 {
                3.0 + (ucount as f64 + 1.0).ln() * 1.0
            } else {
                0.0
            };
            let sc = (log_prob(top.weight) + len_bonus + WORD_BOUNDARY_COST + uboost).min(-0.5);
            if best.as_ref().map(|b| sc > b.2).unwrap_or(true) {
                best = Some((top.word.to_string(), span.key.clone(), sc));
            }
        }
        best
    } else {
        // Incomplete trailing syllable gets an extra penalty so full syllables win whenever valid.
        dict.lookup_prefix(&span.key, 1)
            .into_iter()
            .next()
            .map(|(full_key, word, weight)| {
                let sc = (log_prob(weight) + WORD_BOUNDARY_COST - 6.0).min(-4.0);
                (word, full_key, sc)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_exact_and_sentence_and_abbr() {
        let dict = Dictionary::built_in_fallback();
        let user = UserDict::in_memory();

        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "你好");

        let sent = decode("jintiantianqizhenhao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(sent.candidates[0].text, "今天天气真好");

        let abbr = decode("zg", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(abbr.candidates[0].text, "中国");

        let xiaohe = decode("ulpb", InputScheme::DoubleXiaohe, &dict, &user, 10);
        assert_eq!(xiaohe.candidates[0].text, "双拼");
    }

    #[test]
    fn user_dict_promotes_selected_word() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        user.record("ni hao", "拟好");
        user.record("ni hao", "拟好");
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "拟好");
    }
}
