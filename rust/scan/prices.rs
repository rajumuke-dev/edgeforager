//! Check the configured targets before a live analyst turn. A new fetch
//! timestamp cannot refresh a previous close. No synthetic decision or score.
use super::*;

pub(crate) fn gap(p: &Plan, b: &V, clock: i64) -> Option<V> {
    let rows = b["instruments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut missing = vec![];
    let mut stale = vec![];
    let mut oldest = clock;
    let mut inspect = |sym: &str, row: &V| {
        let ts = row["observed_ts"].as_i64().unwrap_or(0);
        if row["symbol"] != sym
            || !row["price"].as_f64().is_some_and(|x| x > 0.)
            || ts <= 0
            || ts > clock
        {
            missing.push(sym.to_owned());
        } else if !crate::evidence::fresh_at(&row["observed_ts"], 3600, clock) {
            stale.push(sym.to_owned());
            oldest = oldest.min(ts);
        }
    };
    for sym in p.stocks.iter().chain(&p.commodities) {
        inspect(
            sym,
            rows.iter()
                .find(|r| r["symbol"] == *sym)
                .unwrap_or(&V::Null),
        );
    }
    if !p.stocks.is_empty() && p.extras.iter().any(|s| s == "tech-index") {
        inspect("QQQ", &b["supplement"]["tech-index"]["data"]);
    }
    if missing.is_empty() && stale.is_empty() {
        return None;
    }
    let status = if !missing.is_empty() {
        "Missing prices"
    } else if decisions::expected_close(p.asset() == "stocks", clock) {
        "Waiting for market"
    } else {
        "Stale prices"
    };
    Some(
        json!({"status":status,"verdict":"INSUFFICIENT_EVIDENCE","missing":missing,"stale":stale,
        "oldest_quote":(!stale.is_empty()).then_some(oldest)}),
    )
}

#[test]
fn old_close_missing_targets_and_benchmark_are_not_new_rejections() {
    let mut p = Plan::base_only(None);
    p.base = false;
    p.stocks = vec!["CRWV".into()];
    p.extras = vec!["tech-index".into()];
    let mut b = json!({"instruments":[{"symbol":"CRWV","price":50,"observed_ts":400}],
        "supplement":{"tech-index":{"data":{"symbol":"QQQ","observed_ts":4000,"price":600}}}});
    assert!(gap(&p, &b, 4000).is_none());
    assert_eq!(gap(&p, &b, 4001).unwrap()["stale"], json!(["CRWV"]));
    b["supplement"]["tech-index"]["data"]["observed_ts"] = json!(5000);
    assert_eq!(gap(&p, &b, 4001).unwrap()["missing"], json!(["QQQ"]));
    p.stocks.clear();
    p.commodities = vec!["SI=F".into()];
    assert_eq!(gap(&p, &b, 4001).unwrap()["missing"], json!(["SI=F"]));
}
