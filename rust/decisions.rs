//! Host validation and outcome tracking. The isolated C worker checks citations
//! and eligibility independently of the research workspace.
mod alerts;
mod channels;
mod memory;
mod monitor;
pub(crate) mod movers;
pub(crate) use monitor::expected_close;
mod settings;
pub mod telegram;

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde_json::{Value, json};
use std::{fs, path::Path};
use uuid::Uuid;

const LIVE: &str = "live-openshell-a";
const QUOTE_AGE: i64 = 1200;
pub(crate) const CAPTURE_AGE: i64 = 15;
pub(crate) const RECHECK_SECONDS: i64 = 60;
pub(crate) const RECHECK_AGE: i64 = 5 * 60;

fn strval(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}
fn positive(v: &Value) -> bool {
    number(v).is_some_and(|x| x > 0.)
}
fn stamp(v: &Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.timestamp_millis())
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub fn production(strategy: &str) -> bool {
    !strategy.is_empty()
        && !matches!(
            strategy
                .split(['-', '_', '.'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "demo" | "test" | "verify" | "m1" | "m2"
        )
}

fn parse(text: &str) -> Value {
    // Deserialize the top-level map directly. Going through Value first
    // silently accepts duplicate fields and can reverse the model's decision.
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Field {
        Block(u64),
        Text(String),
        Other(serde::de::IgnoredAny),
    }
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("one decision")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
            let mut obj = serde_json::Map::new();
            while let Some(key) = map.next_key::<String>()? {
                // Explicit u64 avoids treating serde_json's private number
                // map encoding as an integer supplied by a model.
                let value = match map.next_value::<Field>()? {
                    Field::Block(n) => json!(n),
                    Field::Text(s) => json!(s),
                    Field::Other(_) => Value::Null,
                };
                if obj.contains_key(&key) {
                    return Err(A::Error::custom("expected unique decision fields"));
                }
                obj.insert(key, value);
            }
            Ok(Value::Object(obj))
        }
    }
    let text = text.trim();
    let text = match text.strip_prefix("```").and_then(|s| s.strip_suffix("```")) {
        Some(s)
            if s.get(..4)
                .is_some_and(|tag| tag.eq_ignore_ascii_case("json")) =>
        {
            &s[4..]
        }
        Some(s) => s,
        None => text,
    };
    let mut de = serde_json::Deserializer::from_str(text);
    de.deserialize_map(Unique)
        .and_then(|v| de.end().map(|_| v))
        .unwrap_or_default()
}

pub(crate) fn citation(text: &str) -> String {
    let parsed = parse(text);
    json!({"snapshot_id":parsed["snapshot_id"],"block":parsed["block"],"verdict":parsed["verdict"]})
        .to_string()
}

fn review_checks(bundle: &Value, fit: &Value, p: &Value, metrics: &Value) -> Value {
    json!({
        "snapshot":!strval(&p["snapshot_id"]).is_empty() && p["snapshot_id"]==bundle["snapshot_id"],
        "block":p["block"].is_u64() && p["block"]==bundle["block"],
        "portfolio":fit["fits_portfolio"]==true && fit["qualifying_symbols"].as_array()
            .is_none_or(|xs| xs.contains(&metrics["ranked_universe"][0]["symbol"])),
        "positive_edge":positive(&metrics["expected_edge_bps"]),
        "conviction":matches!(strval(&metrics["conviction_tier"]), "HIGH" | "MEDIUM" | "LOW")
    })
}

fn assess(bundle: &Value, fit: &Value, p: &Value, metrics: &Value) -> Value {
    let raw = strval(&p["verdict"]).trim().to_uppercase();
    let mut flags = vec![];
    let checks = review_checks(bundle, fit, p, metrics);
    if checks["snapshot"] != true {
        flags.push("Missing or mismatched snapshot citation.");
    }
    if checks["block"] != true {
        flags.push("Missing, malformed or mismatched block citation.");
    }
    let model = match raw.as_str() {
        "REVIEW" | "REJECT" | "EXPIRED" | "INSUFFICIENT_EVIDENCE" => raw.as_str(),
        _ => {
            flags.push("Missing or invalid verdict.");
            "INSUFFICIENT_EVIDENCE"
        }
    };
    let eligible = checks["portfolio"] == true
        && checks["positive_edge"] == true
        && checks["conviction"] == true;
    if model == "REVIEW" && !eligible {
        flags.push("REVIEW failed the deterministic edge or portfolio check.");
    }
    // Thin or incomplete evidence cannot become an affirmative finding.
    // Keep a correctly cited abstention even if the score fails the edge gate.
    let incomplete = metrics["evidence_incomplete"] == true;
    let verdict = if model == "REVIEW" && incomplete && flags.is_empty() {
        flags.push("Missing or stale market evidence prevents review.");
        "INSUFFICIENT_EVIDENCE"
    } else if !flags.is_empty() {
        if model == "REVIEW" || !eligible {
            "REJECT"
        } else {
            "INSUFFICIENT_EVIDENCE"
        }
    } else {
        model
    };
    json!({"model_verdict":model,"verdict":verdict,"flags":flags})
}

pub fn check(bundle: &Value, fit: &Value, text: &str, metrics: &Value) -> Value {
    assess(bundle, fit, &parse(text), metrics)
}
pub fn limits(bundle: &Value, fit: &Value, metrics: &Value) -> Value {
    let p = json!({"snapshot_id":bundle["snapshot_id"],"block":bundle["block"],"verdict":"REVIEW"});
    let result = assess(bundle, fit, &p, metrics);
    json!({"snapshot_id":p["snapshot_id"],"block":p["block"],"edgeforager_review_allowed":result["verdict"]=="REVIEW",
        "flags":result["flags"],"fits_portfolio":fit["fits_portfolio"],"expected_edge_bps":metrics["expected_edge_bps"]})
}

fn validated(card: &Value) -> bool {
    card["rejected_by_validator"] == false
        && card["validator_flags"] == json!([])
        && card["model_verdict"] == card["verdict"]
        && matches!(strval(&card["verdict"]), "REVIEW" | "REJECT")
        && (card["runtime"]["agent_runtime"] != "openshell-b"
            || card["sandbox_checks_matched"] == true)
}
fn authoritative(bundle: &Value, fit: &Value) -> Value {
    if bundle["deterministic_calc"].is_object() && fit["mode"] != "multi-asset" {
        json!({"mode":"base-dex","route":bundle["deterministic_calc"]["route"],
        "matched_size_weth":fit["matched_size_weth"],"usdc_balance_status":fit["usdc_balance_status"],
        "net_usdc":fit["net_usdc"],"notional_usd":fit["notional_usd"],
        "fits_portfolio":fit["fits_portfolio"],"reasons":fit["reasons"]})
    } else {
        json!({"mode":"multi-asset","asset_class":bundle["asset_class"],
        "instrument_count":fit["instrument_count"],"noteworthy_count":fit["noteworthy_count"],
        "top_mover":fit["top_mover"],"held_exposure":fit["held_exposure"],
        "fits_portfolio":fit["fits_portfolio"],"reasons":fit["reasons"]})
    }
}

use crate::{home, now, read_json, research, root, save_json, state};
pub use alerts::{deliver, demo_alert, demo_preview, digest_due, notifications};
pub use channels::configure_alerts;
pub use memory::{MemoryArgs, memory, memory_md, recall, scan_recall, settle, settle_follow};
pub use settings::{ConnectArgs, EdgeArgs, connect, default_rules, edge, oms, rules};

fn build_card(input: &Value, turn: &Value, strategy: &str) -> Result<Value> {
    static STRATEGY_RE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}$").unwrap());
    static SNAPSHOT_RE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,139}$").unwrap());
    ensure!(
        STRATEGY_RE.is_match(strategy),
        "Invalid strategy identifier"
    );
    let bundle = &input["bundle"];
    let snapshot = bundle["snapshot_id"]
        .as_str()
        .context("Missing snapshot ID")?;
    ensure!(
        SNAPSHOT_RE.is_match(snapshot),
        "Invalid snapshot identifier"
    );
    let fit = &input["fit"];
    let metrics = &input["alpha_metrics"];
    let text = strval(&turn["text"]);
    let parsed = parse(text);
    let mut result = assess(bundle, fit, &parsed, metrics);
    let matched = turn["decision_checks"] == result;
    if !matched {
        if let Some(flags) = result["flags"].as_array_mut() {
            flags.push(json!("Sandbox checks do not match the original evidence."));
        }
        if result["verdict"] == "REVIEW" {
            result["verdict"] = json!("REJECT");
        }
    }
    let historical = bundle["source_mode"] == LIVE
        && bundle["asset_class"] == "crypto"
        && input["verification"] != true;
    if historical
        && result["verdict"] == "REVIEW"
        && turn["validation"]["report"]["status"] != "PASS"
    {
        let status = turn["validation"]["report"]["status"]
            .as_str()
            .unwrap_or("MISSING");
        if let Some(flags) = result["flags"].as_array_mut() {
            flags.push(json!(format!(
                "Independent Base replay did not pass ({status})."
            )));
        }
        result["verdict"] = json!(if status == "INSUFFICIENT_EVIDENCE" {
            "INSUFFICIENT_EVIDENCE"
        } else {
            "REJECT"
        });
    }
    let comment = |field: &str, fallback: &str| {
        parsed[field]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_string()
    };
    let id = format!(
        "card-{snapshot}-{strategy}-{}",
        &Uuid::new_v4().simple().to_string()[..16]
    );
    Ok(json!({"card_id":id,"created_utc":Utc::now().to_rfc3339(),
    "mandate_id":input["profile"]["mandate_id"],"mandate_revision":input["profile"]["mandate_revision"],"mandate_name":input["profile"]["mandate_name"],
    "asset_class":bundle["asset_class"].as_str().unwrap_or("crypto"),"strategy_id":strategy,
    "snapshot_id":snapshot,"block":bundle["block"],"observed_utc":bundle["observed_utc"],
    "source_mode":bundle["source_mode"],"first_seen_utc":bundle["first_seen_utc"],
    "verdict":result["verdict"],"model_verdict":result["model_verdict"],
    "rejected_by_validator":!rows(&result["flags"]).is_empty(),"validator_flags":result["flags"],
    "sandbox_checks_matched":matched,"validator_sandbox":turn["validator_sandbox"],"validation":turn["validation"],"alpha_metrics":metrics,"authoritative_numbers":authoritative(bundle,fit),
    "analyst_summary":comment("summary","The analyst returned an incomplete or invalid response. No usable summary was recorded."),
    "strongest_objection":comment("strongest_objection","Not provided by model."),
    "next_check":comment("next_check","Re-check on subsequent settled snapshot."),"runtime":turn["runtime"]}))
}

// Keep a small copy of the evidence as it was at decision time, even when
// public files expire. Do not persist a second portfolio, news body or mandate.
pub(crate) fn snapshot_summary(b: &Value) -> Value {
    let social = &b["social_feed"];
    json!({"snapshot_id":b["snapshot_id"], "block":b["block"], "observed_utc":b["observed_utc"],
        "source_mode":b["source_mode"],"request_sha256":b["request_sha256"],
        "sizes":b["deterministic_calc"]["sizes"],"instruments":b["instruments"],
        "measurements":crate::evidence::summary(b),"reference_comparisons":b["reference_comparisons"],
        "status_source":b["status_feed"]["source"],"status_available":b["status_feed"]["available"],
        "news_source":social["source"],"news_available":social["available"],
        "posts":social["posts"].as_array().map(Vec::len),"cached_headlines":crate::evidence::headlines(b).as_object().map(|m|m.values().flat_map(rows).filter(|p|p["cached"]==true).count()),"quarantined":social["quarantined_count"],
        "feed_errors":b["feed_errors"]})
}

fn decision_trace(input: &Value, turn: &Value, card: &Value) -> Value {
    let mut rules = input["edge_rules"].clone();
    if let Some(obj) = rules.as_object_mut() {
        obj.retain(|key, v| key == "style" || v.is_boolean() || v.is_number());
    }
    let recall = &input["recall"];
    let parsed = parse(strval(&turn["text"]));
    json!({"card_id":card["card_id"],"snapshot":snapshot_summary(&input["bundle"]),
        "session":turn["session"],"trace":turn["trace"],"rules":rules,
        "track_record":recall["track_record"],"lessons":recall["relevant_lessons"].as_array().map(Vec::len),
        "oms_connected":input["oms_context"]["connected"],
        "citation":{"snapshot_id":parsed["snapshot_id"],"block":parsed["block"]},
        "review_checks":review_checks(&input["bundle"],&input["fit"],&parsed,&input["alpha_metrics"]),
        "sandbox_checks":turn["decision_checks"]})
}

pub fn validate(input: &Value, turn: &Value, strategy: &str) -> Result<Value> {
    let card = build_card(input, turn, strategy)?;
    save_json(
        state()
            .join("traces")
            .join(format!("{}.json", strval(&card["card_id"]))),
        &decision_trace(input, turn, &card),
    )?;
    save_json(
        state()
            .join("cards")
            .join(format!("{}.json", strval(&card["card_id"]))),
        &card,
    )?;
    // A mandate's most recent check can fall outside the ranked window.
    // Save only a pointer. A failed index write must not block delivery.
    if let Some(id) = card["mandate_id"].as_str() {
        let path = state()
            .join("audit/mandates")
            .join(format!("{}.json", crate::digest(id)));
        if let Err(e) = save_json(path, &card["card_id"]) {
            eprintln!("Could not index the mandate decision. {e}");
        }
    }
    Ok(card)
}

fn round2(n: f64) -> f64 {
    format!("{n:.2}").parse().unwrap_or(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_base_requires_independent_replay_even_when_model_and_limits_agree() {
        let b = json!({"asset_class":"crypto","block":123,"snapshot_id":"test","source_mode":LIVE});
        let fit = json!({"fits_portfolio":true});
        let a = json!({"expected_edge_bps":20,"conviction_tier":"HIGH"});
        let text=json!({"block":123,"snapshot_id":"test","verdict":"REVIEW","summary":"private","validation":{"report":{"status":"PASS"}}}).to_string();
        assert!(!citation(&text).contains("private"));
        assert!(!citation(&text).contains("PASS"));
        let input = json!({"bundle":b,"fit":fit,"alpha_metrics":a});
        let mut turn = json!({"text":text,"decision_checks":check(&b,&fit,&text,&a)});
        assert_eq!(
            build_card(&input, &turn, "watch").unwrap()["verdict"],
            "REJECT"
        );
        for (status, expected) in [
            ("PASS", "REVIEW"),
            ("INSUFFICIENT_EVIDENCE", "INSUFFICIENT_EVIDENCE"),
            ("FAIL", "REJECT"),
            ("OUTSIDE_MANDATE", "REJECT"),
        ] {
            turn["validation"]["report"]["status"] = json!(status);
            assert_eq!(
                build_card(&input, &turn, "watch").unwrap()["verdict"],
                expected
            );
        }
    }
    #[test]
    fn citations_and_independent_checks() {
        let b = json!({"block":123,"snapshot_id":"test"});
        let f = json!({"fits_portfolio":true});
        let a = json!({"expected_edge_bps":20,"conviction_tier":"HIGH"});
        let p = json!({"block":123,"snapshot_id":"test","verdict":"REVIEW"});
        let raw = format!("```json\n{p}\n```");
        let checks = check(&b, &f, &raw, &a);
        assert_eq!(checks["verdict"], "REVIEW");
        let mut missing = a.clone();
        missing["evidence_incomplete"] = json!(true);
        assert_eq!(
            check(&b, &f, &raw, &missing)["verdict"],
            "INSUFFICIENT_EVIDENCE"
        );
        let abstain = raw.replace("REVIEW", "INSUFFICIENT_EVIDENCE");
        assert_eq!(
            check(&b, &json!({}), &abstain, &a)["verdict"],
            "INSUFFICIENT_EVIDENCE"
        );
        assert_eq!(limits(&b, &f, &a)["edgeforager_review_allowed"], true);
        let input = json!({"bundle":b,"fit":f,"alpha_metrics":a});
        let turn = json!({"text":raw,"decision_checks":checks});
        assert!(validated(&build_card(&input, &turn, "watch").unwrap()));
        assert_eq!(
            build_card(&input, &json!({"text":raw}), "watch").unwrap()["verdict"],
            "REJECT"
        );
        assert!(build_card(&input, &turn, "/tmp").is_err());
        for bad in [
            "true",
            "123.0",
            r#"{"$serde_json::private::Number":"123"}"#,
            "\"123\"",
            "null",
            "124",
        ] {
            let text = p.to_string().replace("123", bad);
            assert_eq!(check(&b, &f, &text, &a)["verdict"], "REJECT");
        }
        for bad in [
            p.to_string().replace("123", r#"123,"verdict":"REJECT""#),
            format!("Example: {p}"),
            format!("{p}{p}"),
            format!("[{p}]"),
        ] {
            assert_ne!(check(&b, &f, &bad, &a)["verdict"], "REVIEW");
        }
        assert_eq!(check(&b, &json!({}), &raw, &a)["verdict"], "REJECT");
        assert_eq!(
            check(&b, &f, &raw, &json!({"expected_edge_bps":20}))["verdict"],
            "REJECT"
        );
    }
}
