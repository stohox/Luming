//! Mandarin Pinyin syllable inventory and DAG segmentation.

use std::collections::HashSet;
use std::sync::OnceLock;

/// Complete inventory of valid Mandarin Pinyin syllables (using `v` for `ü` as in rime-ice).
pub const VALID_SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao",
    "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi", "bian", "biao", "bie", "bin", "bing", "bo", "bu",
    "ca", "cai", "can", "cang", "cao", "ce", "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong", "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo",
    "da", "dai", "dan", "dang", "dao", "de", "dei", "den", "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui", "dun", "duo",
    "e", "ei", "en", "eng", "er",
    "fa", "fan", "fang", "fei", "fen", "feng", "fiao", "fo", "fou", "fu",
    "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou", "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hm", "hng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui", "hun", "huo",
    "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan", "jue", "jun",
    "ka", "kai", "kan", "kang", "kao", "ke", "kei", "ken", "keng", "kong", "kou", "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo",
    "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu", "lo", "long", "lou", "lu", "luan", "lue", "lun", "luo", "lv", "lve",
    "m", "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou", "mu",
    "n", "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ng", "ni", "nian", "niang", "niao", "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nue", "nun", "nuo", "nv", "nve",
    "o", "ou",
    "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin", "ping", "po", "pou", "pu",
    "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu", "quan", "que", "qun",
    "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru", "rua", "ruan", "rui", "run", "ruo",
    "sa", "sai", "san", "sang", "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan", "sui", "sun", "suo",
    "ta", "tai", "tan", "tang", "tao", "te", "tei", "teng", "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun", "tuo",
    "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu",
    "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui", "zun", "zuo",
];

fn syllable_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| VALID_SYLLABLES.iter().copied().collect())
}

fn prefix_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut s = HashSet::new();
        for &syl in VALID_SYLLABLES {
            for len in 1..=syl.len() {
                s.insert(&syl[..len]);
            }
        }
        s
    })
}

pub fn is_valid_syllable(s: &str) -> bool {
    syllable_set().contains(s)
}

pub fn is_valid_prefix(s: &str) -> bool {
    prefix_set().contains(s)
}

/// Common confusable Pinyin pairs (flat/retroflex initials, front/back nasals,
/// and `n`/`l`). Used to offer fuzzy candidates without changing segmentation.
const FUZZY_INITIALS: &[(&str, &str)] = &[
    ("zh", "z"), ("z", "zh"),
    ("ch", "c"), ("c", "ch"),
    ("sh", "s"), ("s", "sh"),
    ("n", "l"), ("l", "n"),
];
const FUZZY_FINALS: &[(&str, &str)] = &[
    ("ing", "in"), ("in", "ing"),
    ("eng", "en"), ("en", "eng"),
    ("ang", "an"), ("an", "ang"),
    ("iang", "ian"), ("ian", "iang"),
    ("uang", "uan"), ("uan", "uang"),
];

/// Valid syllables that differ from `syl` by one common mispronunciation.
/// Results are ordered by rule order and deduplicated; `syl` itself is excluded.
pub fn fuzzy_syllable_variants(syl: &str) -> Vec<&'static str> {
    let set = syllable_set();
    let mut out: Vec<&'static str> = Vec::new();
    let mut add = |candidate: &str| {
        if let Some(&valid) = set.get(candidate) {
            if valid != syl && !out.contains(&valid) {
                out.push(valid);
            }
        }
    };
    for &(from, to) in FUZZY_INITIALS {
        if let Some(rest) = syl.strip_prefix(from) {
            add(&format!("{to}{rest}"));
        }
    }
    for &(from, to) in FUZZY_FINALS {
        if let Some(head) = syl.strip_suffix(from) {
            add(&format!("{head}{to}"));
        }
    }
    // Two confusions at once (e.g. `zhuang` typed as `zuan`) is common for
    // speakers who merge both retroflex initials and front/back nasals.
    for &(i_from, i_to) in FUZZY_INITIALS {
        if let Some(rest) = syl.strip_prefix(i_from) {
            for &(f_from, f_to) in FUZZY_FINALS {
                if let Some(head) = rest.strip_suffix(f_from) {
                    add(&format!("{i_to}{head}{f_to}"));
                }
            }
        }
    }
    out.truncate(24);
    out
}

/// Normalize `lue`/`nue` -> `lve`/`nve` to match `rime-ice` dictionary keys.
pub fn normalize_syllable(s: &str) -> &str {
    match s {
        "lue" => "lve",
        "nue" => "nve",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyllableEdge {
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// True if `text` is only an incomplete prefix (not a full syllable).
    pub is_prefix: bool,
}

/// Build a DAG of valid syllable spans over an input string containing `a-z` and `'`.
/// Apostrophes act as hard syllable boundaries and are skipped cleanly.
pub fn build_syllable_dag(input: &str) -> Vec<Vec<SyllableEdge>> {
    let bytes = input.as_bytes();
    let n = bytes.len();
    let mut adj: Vec<Vec<SyllableEdge>> = vec![Vec::new(); n + 1];

    let mut i = 0;
    while i < n {
        if bytes[i] == b'\'' {
            i += 1;
            continue;
        }
        // Max syllable length is 6 (`zhuang`, `chuang`, `shuang`).
        let max_end = (i + 6).min(n);
        let mut found_full = false;
        for end in (i + 1)..=max_end {
            if bytes[end - 1] == b'\'' {
                break;
            }
            let slice = &input[i..end];
            if is_valid_syllable(slice) {
                found_full = true;
                let mut next = end;
                while next < n && bytes[next] == b'\'' {
                    next += 1;
                }
                adj[i].push(SyllableEdge {
                    start: i,
                    end: next,
                    text: normalize_syllable(slice).to_string(),
                    is_prefix: false,
                });
            }
        }

        // Also allow trailing incomplete prefix (e.g., `zhon` at end of input)
        // or single-letter initial abbreviations (`zh`, `ch`, `sh`, or consonant) when no full match reaches end.
        for end in (i + 1)..=max_end {
            if bytes[end - 1] == b'\'' {
                break;
            }
            let slice = &input[i..end];
            if !is_valid_syllable(slice) && is_valid_prefix(slice) {
                let is_at_boundary = end == n || bytes[end] == b'\'';
                let is_initial = matches!(slice, "zh" | "ch" | "sh") || slice.len() == 1;
                if is_at_boundary || is_initial {
                    let mut next = end;
                    while next < n && bytes[next] == b'\'' {
                        next += 1;
                    }
                    adj[i].push(SyllableEdge {
                        start: i,
                        end: next,
                        text: slice.to_string(),
                        is_prefix: true,
                    });
                }
            }
        }

        // Guarantee forward progress even for invalid letters like `v` or `i` alone.
        if !found_full && adj[i].is_empty() {
            let mut next = i + 1;
            while next < n && bytes[next] == b'\'' {
                next += 1;
            }
            adj[i].push(SyllableEdge {
                start: i,
                end: next,
                text: input[i..i + 1].to_string(),
                is_prefix: true,
            });
        }

        i += 1;
    }

    adj
}

/// Produce a clean apostrophe-separated preedit display string (e.g., `"zhongguo"` -> `"zhong'guo"`).
/// Whether `input` can be covered entirely by complete pinyin syllables.
/// Used to tell `github.com` (English/URL) apart from `nihao。` (pinyin).
pub fn has_full_syllable_path(input: &str) -> bool {
    let n = input.len();
    if n == 0 {
        return false;
    }
    let dag = build_syllable_dag(input);
    let mut start = 0;
    while start < n && input.as_bytes()[start] == b'\'' {
        start += 1;
    }
    let mut reachable = vec![false; n + 1];
    reachable[start] = true;
    for i in start..n {
        if !reachable[i] {
            continue;
        }
        for edge in &dag[i] {
            if !edge.is_prefix {
                reachable[edge.end] = true;
            }
        }
    }
    reachable[n]
}

pub fn segment_for_display(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let bytes = input.as_bytes();
    let n = bytes.len();
    let mut start = 0;
    while start < n && bytes[start] == b'\'' {
        start += 1;
    }
    if start >= n {
        return input.to_string();
    }

    let dag = build_syllable_dag(input);
    // DP: minimize (prefix_count, segment_count) to prefer full longest syllables.
    const INF: (usize, usize) = (usize::MAX / 4, usize::MAX / 4);
    let mut dp = vec![INF; n + 1];
    let mut prev: Vec<Option<(usize, String)>> = vec![None; n + 1];
    dp[start] = (0, 0);

    for i in start..n {
        if dp[i] == INF {
            continue;
        }
        for edge in &dag[i] {
            let cost = (
                dp[i].0 + usize::from(edge.is_prefix),
                dp[i].1 + 1,
            );
            if cost < dp[edge.end] {
                dp[edge.end] = cost;
                prev[edge.end] = Some((i, edge.text.clone()));
            }
        }
    }

    let mut end = n;
    while end > start && dp[end] == INF {
        end -= 1;
    }
    let mut parts = Vec::new();
    let mut cur = end;
    while let Some((p, ref text)) = prev[cur] {
        parts.push(text.clone());
        cur = p;
        if cur == start {
            break;
        }
    }
    parts.reverse();
    if parts.is_empty() {
        input.to_string()
    } else {
        parts.join("'")
    }
}

/// Extract initial-letter abbreviation key for a space-separated syllable string.
/// E.g., `"ni hao"` -> `"nh"`, `"zhong guo"` -> `"zg"`.
pub fn initials_key(pinyin_spaced: &str) -> String {
    let mut out = String::new();
    for syl in pinyin_spaced.split(' ') {
        if let Some(ch) = syl.chars().next() {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_common_phrases() {
        assert_eq!(segment_for_display("nihao"), "ni'hao");
        assert_eq!(segment_for_display("zhongguo"), "zhong'guo");
        assert_eq!(segment_for_display("xi'an"), "xi'an");
        assert_eq!(segment_for_display("shurufa"), "shu'ru'fa");
    }

    #[test]
    fn supports_trailing_prefix() {
        let dag = build_syllable_dag("nih");
        assert!(dag[0].iter().any(|e| e.text == "ni" && !e.is_prefix));
        assert!(dag[2].iter().any(|e| e.text == "h" && e.is_prefix));
    }

    #[test]
    fn computes_initials() {
        assert_eq!(initials_key("ni hao"), "nh");
        assert_eq!(initials_key("zhong guo ren min"), "zgrm");
    }

    #[test]
    fn fuzzy_variants_cover_common_confusions() {
        assert!(fuzzy_syllable_variants("zao").contains(&"zhao"));
        assert!(fuzzy_syllable_variants("zhong").contains(&"zong"));
        assert!(fuzzy_syllable_variants("jin").contains(&"jing"));
        assert!(fuzzy_syllable_variants("zhen").contains(&"zheng"));
        assert!(fuzzy_syllable_variants("nan").contains(&"lan"));
        assert!(fuzzy_syllable_variants("xiang").contains(&"xian"));
        assert!(fuzzy_syllable_variants("zhuang").contains(&"zuan"));
        assert!(!fuzzy_syllable_variants("zao").contains(&"zao"));
        assert!(fuzzy_syllable_variants("notasyllable").is_empty());
    }
}
