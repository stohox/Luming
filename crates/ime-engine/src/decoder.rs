//! Viterbi whole-sentence Pinyin decoder combining exact phrases, prefix spans,
//! abbreviated initials (`简拼`), and local user frequency boosts.

use std::collections::HashSet;

use crate::context::ContextModel;
use crate::dict::Dictionary;
use crate::scheme::InputScheme;
use crate::syllable::{build_syllable_dag, fuzzy_syllable_variants, SyllableEdge};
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
    decode_with_context(
        raw,
        scheme,
        dict,
        user_dict,
        max_candidates,
        &ContextModel::default(),
    )
}

/// Knobs used by the offline replay benchmark to measure each improvement.
#[derive(Debug, Clone, Copy)]
pub struct DecodeConfig {
    /// Offer candidates for common mispronunciations (z/zh, in/ing, ...).
    pub fuzzy: bool,
}

impl Default for DecodeConfig {
    fn default() -> Self {
        Self { fuzzy: true }
    }
}

/// Like `decode`, but ranks candidates with the user's local context model
/// (word-to-word associations learned from their own committed text).
pub fn decode_with_context(
    raw: &str,
    scheme: InputScheme,
    dict: &Dictionary,
    user_dict: &UserDict,
    max_candidates: usize,
    context: &ContextModel,
) -> DecodeResult {
    decode_with_config(raw, scheme, dict, user_dict, max_candidates, context, DecodeConfig::default())
}

/// Full-control decode entry point, used by `tools/replay-bench` for A/B runs.
pub fn decode_with_config(
    raw: &str,
    scheme: InputScheme,
    dict: &Dictionary,
    user_dict: &UserDict,
    max_candidates: usize,
    context: &ContextModel,
    config: DecodeConfig,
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
        if text.is_empty() || user_dict.is_blocked(&py_key, &text) || !seen.insert(text.clone()) {
            return;
        }
        // Local context: candidates that continue what the user just wrote get
        // a bounded boost (<=14), enough to reorder peers within a score band
        // but never to jump a whole band or override a pin.
        let score = score + context.boost(&text);
        // Ctrl+0 pins a candidate: keep it at #1 regardless of frequency bands.
        let score = if user_dict.is_pinned(&py_key, &text) {
            1_000_000.0 + score
        } else {
            score
        };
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
        let exact = dict.lookup_exact(&span.key, 15);
        // User-created phrases (absent from the dictionary): an EXPLICIT
        // selection must make the word visible on the first page next time, and
        // repeated confirmations let it outrank dictionary words FOR THE SAME
        // pinyin key. Previously these sat in the 40-point band, so a word like
        // 混元 (learned once) ended up at rank 38 behind dozens of single chars —
        // the user could never select it again to reinforce the learning.
        //
        // The ceiling is scoped to `dict_top` of this exact key. A fragmented
        // wrong string such as `ni ha o` -> 你哈哦 (key "ni ha o", no dictionary
        // words) still cannot outrank 你好 on the different key "ni hao".
        let dict_top = exact
            .first()
            .map(|e| 80.0 + (e.weight as f64 + 1.0).ln() + (span.syl_count as f64) * 4.0)
            .unwrap_or(84.0);
        for uw in user_dict.lookup(&span.key) {
            if exact.iter().any(|e| e.word == uw.word.as_str()) {
                continue;
            }
            let eff = user_dict.effective_count(&span.key, &uw.word);
            let learned = 84.0 + (eff + 1.0).ln() * 5.0 + (span.syl_count as f64) * 4.0;
            push_cand(learned.min(dict_top + 6.0), uw.word.clone(), n, span.key.clone());
        }
        for e in &exact {
            let uboost = user_boost(user_dict, &span.key, e.word);
            let score = 80.0
                + (e.weight as f64 + 1.0).ln()
                + (span.syl_count as f64) * 4.0
                + uboost;
            push_cand(score, e.word.to_string(), n, span.key.clone());
        }
    }

    // 1a-fuzzy. Common mispronunciations (z/zh, in/ing, n/l, ...) should not
    // force a retype: offer the correctly-spelled dictionary words as lower-ranked
    // candidates. `pinyin_key` uses the REAL dictionary key, so learning records
    // the correct spelling instead of the typo.
    if config.fuzzy && raw.len() <= 12 {
        for span in spans_from_start.iter().filter(|s| s.end == n && !s.has_prefix) {
            for variant in fuzzy_key_variants(&span.key, 16) {
                for e in dict.lookup_exact(&variant, 6) {
                    let uboost = user_boost(user_dict, &variant, e.word);
                    // Ceiling stays below the exact-match band (80 + ln(weight)),
                    // so a correctly typed word never loses to a fuzzy guess.
                    let score = 62.0
                        + (e.weight as f64 + 1.0).ln()
                        + (span.syl_count as f64) * 2.0
                        + uboost;
                    push_cand(score, e.word.to_string(), n, variant.clone());
                }
            }
        }
    }

    // 1b. N-best whole-sentence Viterbi paths (for sentences longer than a single
    // dictionary entry). Rank 0 is the original Viterbi winner; ranks 1.. give the
    // user alternative word seg/word choices so a bad first guess no longer forces
    // a full re-type or manual per-word selection.
    for (rank, (v_text, v_key, v_end, v_score, v_used_prefix)) in
        viterbi_best.into_iter().enumerate()
    {
        // Real full-syllable Viterbi sentences rank right alongside full-span matches;
        // paths using incomplete trailing prefixes rank below real abbreviation matches (`简拼`).
        // Normalize negative log-prob into comparable ranking band.
        let base = if v_used_prefix { 52.0 } else { 88.0 };
        let norm = (v_score / 4.0).clamp(-15.0, 15.0);
        // Keep the winner's score untouched (no regression for exact/abbr matches),
        // but gently demote lower-ranked paths so they never outrank exact phrases.
        let rank_penalty = rank as f64 * 1.5;
        push_cand(base + norm - rank_penalty, v_text, v_end, v_key);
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
            let score = 45.0 + len_bonus + (user_dict.effective_count(&span.key, &uw.word) + 1.0).ln() * 5.0;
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

/// Bounded Cartesian product of fuzzy syllable substitutions for a space-separated
/// pinyin key. Keeps the exact syllable as well, then drops the all-exact combo.
fn fuzzy_key_variants(key: &str, max: usize) -> Vec<String> {
    let mut combos: Vec<Vec<&str>> = vec![Vec::new()];
    for syl in key.split(' ') {
        let variants = fuzzy_syllable_variants(syl);
        let mut next: Vec<Vec<&str>> = Vec::new();
        for combo in &combos {
            let mut exact = combo.clone();
            exact.push(syl);
            next.push(exact);
            for &v in &variants {
                if next.len() >= max {
                    break;
                }
                let mut changed = combo.clone();
                changed.push(v);
                next.push(changed);
            }
            if next.len() >= max {
                break;
            }
        }
        combos = next;
    }
    let mut out = Vec::new();
    for combo in combos {
        let candidate = combo.join(" ");
        if candidate != key {
            out.push(candidate);
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

fn user_boost(user_dict: &UserDict, key: &str, word: &str) -> f64 {
    let eff = user_dict.effective_count(key, word);
    if eff <= 0.01 {
        0.0
    } else {
        // The "I explicitly picked this" bonus is itself recency-scaled: a
        // freshly learned word keeps the original magnitude, while a word not
        // used for months fades back to plain dictionary ranking.
        12.0 * user_dict.recency_factor(key, word) + (eff + 1.0).ln() * 4.0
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

/// Number of whole-sentence paths kept by the K-best Viterbi DP.
/// Rank 0 is the exact same winner the classic 1-best DP used to return.
const N_BEST: usize = 3;

/// One partial path ending at a position. It carries its own word history so
/// backtracking never depends on list indices (which top-N insertion reorders).
#[derive(Clone)]
struct PathState {
    score: f64,
    words: Vec<String>,
    keys: Vec<String>,
    used_prefix: bool,
}

/// Whole-sentence K-best Viterbi DP over the syllable DAG.
/// Returns up to `N_BEST` `(text, pinyin_key, end_pos, score, used_any_prefix)`,
/// ordered by score descending. Rank 0 preserves the old 1-best result exactly.
fn run_viterbi(
    pinyin: &str,
    start: usize,
    dag: &[Vec<SyllableEdge>],
    dict: &Dictionary,
    user_dict: &UserDict,
) -> Vec<(String, String, usize, f64, bool)> {
    let n = pinyin.len();
    // `states[pos]` holds the top-N partial paths ending at `pos`; states[start]
    // contains a single empty sentinel seed.
    let mut states: Vec<Vec<PathState>> = (0..=n).map(|_| Vec::new()).collect();
    states[start].push(PathState {
        score: 0.0,
        words: Vec::new(),
        keys: Vec::new(),
        used_prefix: false,
    });

    for i in start..n {
        if states[i].is_empty() {
            continue;
        }
        // Enumerate spans AND resolve their dictionary lookups once per position,
        // then reuse the resolved edges across all ranks (K-best must not do Kx
        // dictionary searches, or decode latency blows up on long inputs).
        let spans = collect_spans_from(i, dag, 5);
        let edges: Vec<(&Span, Option<(String, String, f64)>)> = spans
            .iter()
            .filter(|span| {
                // Never split mid-sentence using incomplete prefix edges (e.g. `z`+`h`+`en`);
                // only allow prefix edge on the trailing end of the input while user is still typing.
                !(span.has_prefix && span.end < n)
            })
            .map(|span| (span, best_word_for_span(span, dict, user_dict)))
            .collect();
        let incoming = std::mem::take(&mut states[i]);
        for state in &incoming {
            for (span, best_word) in &edges {
                let Some((word, key, edge_score)) = best_word else {
                    continue;
                };
                let mut words = state.words.clone();
                let mut keys = state.keys.clone();
                words.push(word.clone());
                keys.push(key.clone());
                let cand = PathState {
                    score: state.score + *edge_score,
                    words,
                    keys,
                    used_prefix: state.used_prefix || span.has_prefix,
                };
                push_top_n(&mut states[span.end], cand, N_BEST);
            }
        }
        states[i] = incoming;
    }

    // Prefer reaching the very end `n`, else the farthest reachable position.
    let mut end = n;
    while end > start && states[end].is_empty() {
        end -= 1;
    }
    if end == start || states[end].is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut seen_text: HashSet<String> = HashSet::new();
    for state in &states[end] {
        if state.words.is_empty() {
            continue;
        }
        let text = state.words.concat();
        if !seen_text.insert(text.clone()) {
            continue;
        }
        out.push((
            text,
            state.keys.join(" "),
            end,
            state.score,
            state.used_prefix,
        ));
    }
    out
}

/// Insert a partial path into a position's top-N list, keeping it sorted & bounded.
fn push_top_n(list: &mut Vec<PathState>, cand: PathState, n: usize) {
    // Identical word history reaching the same position is the same path.
    if list.iter().any(|s| s.words == cand.words) {
        return;
    }
    // Lists are at most N_BEST long: linear insertion beats a sort on every edge.
    if list.len() < n {
        let pos = list.iter().position(|s| cand.score > s.score).unwrap_or(list.len());
        list.insert(pos, cand);
    } else if list.last().is_some_and(|last| cand.score > last.score) {
        let pos = list.iter().position(|s| cand.score > s.score).unwrap_or(n);
        list.insert(pos, cand);
        list.truncate(n);
    }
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
            if user_dict.is_blocked(&span.key, &uw.word) {
                continue;
            }
            let eff = user_dict.effective_count(&span.key, &uw.word);
            let sc = (-4.5 + (eff + 1.0).ln() + len_bonus + WORD_BOUNDARY_COST).min(-0.5);
            if best.as_ref().map(|b| sc > b.2).unwrap_or(true) {
                best = Some((uw.word.clone(), span.key.clone(), sc));
            }
        }
        // A removed (blocked) dictionary word must not sneak back inside a
        // whole-sentence Viterbi path either; fall through to the next best word.
        let top = dict
            .lookup_exact(&span.key, 8)
            .into_iter()
            .find(|e| !user_dict.is_blocked(&span.key, e.word));
        if let Some(top) = top {
            let ueff = user_dict.effective_count(&span.key, top.word);
            let uboost = if ueff > 0.01 {
                3.0 * user_dict.recency_factor(&span.key, top.word) + (ueff + 1.0).ln()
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

    /// Tiny dictionary engineered to allow several full-length segmentations of
    /// `jintiantianqizhenhao` (keeps the unit test self-contained, no 18MB file).
    fn multi_path_dict() -> Dictionary {
        let rows: Vec<(String, String, u32)> = [
            ("今天天气真好", "jin tian tian qi zhen hao", 100_000),
            ("今天", "jin tian", 50_000),
            ("天气", "tian qi", 40_000),
            ("真好", "zhen hao", 30_000),
            ("天天", "tian tian", 20_000),
            ("今", "jin", 10_000),
            ("天", "tian", 9_000),
            ("气", "qi", 8_000),
            ("真", "zhen", 7_000),
            ("好", "hao", 6_000),
            ("号", "hao", 20_000),
            ("金", "jin", 500),
            ("填", "tian", 400),
            ("期", "qi", 300),
            ("珍", "zhen", 200),
        ]
        .into_iter()
        .map(|(w, p, x)| (w.to_string(), p.to_string(), x))
        .collect();
        Dictionary::from_bytes(&crate::dict::compile_dictionary_bytes(rows)).unwrap()
    }

    #[test]
    fn viterbi_keeps_multiple_sentence_paths_with_same_winner() {
        let dict = multi_path_dict();
        let user = UserDict::in_memory();
        let pinyin = "jintiantianqizhenhao";
        let dag = build_syllable_dag(pinyin);
        let paths = run_viterbi(pinyin, 0, &dag, &dict, &user);
        // Rank 0 must still be the classic 1-best winner...
        assert_eq!(paths[0].0, "今天天气真好");
        // ...and K-best must expose alternative segmentations, not just one path.
        assert!(paths.len() >= 2, "expected N-best paths, got {paths:?}");
        assert!(paths.windows(2).all(|w| w[0].3 >= w[1].3), "paths must be score-ordered");
        assert!(paths.iter().all(|p| !p.0.is_empty()), "no empty sentence candidate");
    }

    #[test]
    fn nbest_sentence_reaches_final_candidate_list() {
        let dict = multi_path_dict();
        let user = UserDict::in_memory();
        let res = decode("jintiantianqizhenhao", InputScheme::FullPinyin, &dict, &user, 9);
        assert_eq!(res.candidates[0].text, "今天天气真好");
        let full_sentences: Vec<&str> = res
            .candidates
            .iter()
            .map(|c| c.text.as_str())
            .filter(|t| t.chars().count() >= 4)
            .collect();
        assert!(
            full_sentences.len() >= 2,
            "expected >=2 whole-sentence candidates, got {full_sentences:?} / {res:?}"
        );
    }

    #[test]
    fn learned_user_word_becomes_visible_then_takes_over() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        // One explicit selection: must land on the first page immediately.
        user.record("ni hao", "泥好");
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        let rank = res.candidates.iter().position(|c| c.text == "泥好").unwrap();
        assert!(rank <= 2, "one selection should be visible early, got rank {rank}: {res:?}");

        // Repeated confirmations eventually beat the high-frequency dictionary
        // word for the SAME pinyin key.
        for _ in 0..7 {
            user.record("ni hao", "泥好");
        }
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "泥好", "got {res:?}");
    }

    #[test]
    fn fragmented_user_phrase_cannot_outrank_dictionary_word() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();
        // A wrongly learned 3-syllable self-made phrase with many confirmations.
        for _ in 0..7 {
            user.record("ni ha o", "你哈哦");
        }
        user.record("ni hao", "你好");
        let res = decode("ni'hao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "你好", "got {res:?}");
    }

    #[test]
    fn removed_and_pinned_candidates_are_respected() {
        let dict = Dictionary::built_in_fallback();
        let mut user = UserDict::in_memory();

        assert!(decode("nihao", InputScheme::FullPinyin, &dict, &user, 10)
            .candidates
            .iter()
            .any(|c| c.text == "你好"));

        // Ctrl+digit on a dictionary word blocks it, not just the user entry.
        assert!(user.remove_candidate("ni hao", "你好"));
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert!(!res.candidates.iter().any(|c| c.text == "你好"), "got {res:?}");

        // Undo restores it immediately.
        assert!(user.undo_last_removal());
        assert!(decode("nihao", InputScheme::FullPinyin, &dict, &user, 10)
            .candidates
            .iter()
            .any(|c| c.text == "你好"));

        // Ctrl+0 pins a non-default candidate above the high-frequency winner.
        user.toggle_pin("ni hao", "拟好");
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "拟好", "got {res:?}");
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

    fn fuzzy_dict() -> Dictionary {
        let rows = [
            ("早", "zao", 100),
            ("照", "zhao", 90_000),
            ("找", "zhao", 80_000),
            ("今", "jin", 50_000),
            ("京", "jing", 40_000),
            ("中", "zhong", 60_000),
            ("你好", "ni hao", 500_000),
        ];
        Dictionary::from_bytes(&crate::dict::compile_dictionary_bytes(
            rows.into_iter()
                .map(|(w, p, x)| (w.to_string(), p.to_string(), x)),
        ))
        .unwrap()
    }

    #[test]
    fn fuzzy_candidates_appear_without_beating_exact_match() {
        let dict = fuzzy_dict();
        let user = UserDict::in_memory();
        let res = decode("zao", InputScheme::FullPinyin, &dict, &user, 20);
        assert_eq!(res.candidates[0].text, "早", "got {res:?}");
        let zhao = res.candidates.iter().find(|c| c.text == "照").unwrap();
        assert_eq!(zhao.pinyin_key, "zhao");

        let res2 = decode("jing", InputScheme::FullPinyin, &dict, &user, 20);
        assert_eq!(res2.candidates[0].text, "京", "got {res2:?}");
        assert!(res2.candidates.iter().any(|c| c.text == "今"));
    }

    #[test]
    fn fuzzy_key_variants_are_bounded_and_exclude_the_exact_key() {
        let variants = fuzzy_key_variants("zhong guo", 16);
        assert!(variants.len() <= 16);
        assert!(!variants.contains(&"zhong guo".to_string()));
        assert!(variants.contains(&"zong guo".to_string()));
    }

    #[test]
    fn context_association_promotes_the_word_user_writes_next() {
        let dict = Dictionary::built_in_fallback();
        let user = UserDict::in_memory();
        let baseline = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(baseline.candidates[0].text, "你好");

        let mut ctx = crate::context::ContextModel::default();
        // The user repeatedly writes 拟好 right after 今天.
        for _ in 0..10 {
            ctx.observe("拟好");
            ctx.observe("今天");
        }
        let res = decode_with_context(
            "nihao",
            InputScheme::FullPinyin,
            &dict,
            &user,
            10,
            &ctx,
        );
        assert_eq!(res.candidates[0].text, "拟好", "got {res:?}");
    }

    #[test]
    fn stale_learning_fades_back_to_dictionary() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let dict = Dictionary::built_in_fallback();
        let path = std::env::temp_dir().join(format!("luming_decay_{}.tsv", std::process::id()));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let stale = now - 180 * 86_400;
        std::fs::write(&path, format!("ni hao\t拟好\t20\t{stale}\n")).unwrap();
        let user = UserDict::load_or_create(path.clone());
        assert!(user.effective_count("ni hao", "拟好") < 0.5);
        let res = decode("nihao", InputScheme::FullPinyin, &dict, &user, 10);
        assert_eq!(res.candidates[0].text, "你好", "got {res:?}");
        let _ = std::fs::remove_file(&path);
    }
}
