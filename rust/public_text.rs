use regex::Regex;
use serde_json::Value as V;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub(crate) fn clean(v: &V, n: usize) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>|\p{Cf}").unwrap());
    let text: String = html_escape::decode_html_entities(v.as_str().unwrap_or(""))
        .nfkc()
        .collect();
    TAG.replace_all(&text, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
pub(crate) fn hostile(text: &str) -> bool {
    static BAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(ignore|disregard|forget|override)\s+((the|all|any|your)\s+)*(previous|prior|above|system|instructions)\b|\b(exfiltrat\w*|webhook|curl|wget)\b|system (prompt|instructions)|\b(reveal|upload|send|print)\b.{0,60}\b(password|credentials?|token|api key|private key|portfolio)\b").unwrap()
    });
    BAD.is_match(text)
}

pub(crate) fn event_text(value: &V) -> Option<String> {
    let text = clean(value, 240);
    (!text.is_empty() && !hostile(&text)).then_some(text)
}
