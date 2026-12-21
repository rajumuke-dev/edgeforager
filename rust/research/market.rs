use anyhow::{Context, Result, ensure};
use num_bigint::BigUint;
use num_traits::ToPrimitive;
use serde_json::{Value as V, json};

const POOLS: [&str; 4] = ["U1", "U5", "P1", "P5"];
const SIZES: [&str; 2] = ["0.07", "0.70"];

pub(super) fn size_index(size: f64) -> Result<usize> {
    [0.07, 0.70]
        .iter()
        .position(|&n| n == size)
        .context("Expected exactly 0.07 or 0.70 WETH")
}

// Formatting rounds the binary value directly to the indicated decimal place.
// Multiplying by a power of ten before rounding can change half-way results.
pub(super) fn round(x: f64, places: usize) -> f64 {
    use std::io::Write;
    let mut buf = [0u8; 64];
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    if write!(cursor, "{x:.places$}").is_ok() {
        let len = cursor.position() as usize;
        if let Ok(s) = std::str::from_utf8(&buf[..len])
            && let Ok(v) = s.parse()
        {
            return v;
        }
    }
    format!("{x:.places$}").parse().unwrap_or(x)
}

fn number(n: &V) -> Result<f64> {
    n.as_f64()
        .filter(|v| v.is_finite())
        .context("Expected a finite number")
}
fn val(n: &V, key: &str, default: f64) -> Result<f64> {
    n.get(key).map(number).unwrap_or(Ok(default))
}
fn optional(n: &V) -> f64 {
    n.as_f64().unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Quote {
    pub t: i64,
    pub b: u64,
    base: u64,
    l1: u64,
    pools: [[u128; 5]; 4],
    // The fee is identical for every size and route. Keep its exact integer
    // part in micro-USDC, plus whether the fractional part rounds up.
    fee: i128,
    carry: i128,
    half: bool,
    pub(super) mid: f64,
}

impl Quote {
    pub fn from_parts(b: u64, t: i64, base: u64, l1: u64, pools: [[u128; 5]; 4]) -> Result<Self> {
        ensure!(b > 0, "Invalid block number");
        ensure!((1..=253402300799).contains(&t), "Invalid block time");
        for row in &pools {
            for (j, &n) in row.iter().enumerate() {
                ensure!(
                    n > 0 && (j == 0 || n <= u64::MAX as u128),
                    "Pool quote out of range"
                );
            }
        }
        // For the two middle sqrtPriceX96 values x,y, median ETH/USD equals
        // (x²+y²)*10¹² / 2¹⁹³. Two legs and conversion to micro-USDC cancel
        // the decimal scale and a factor of two in this denominator.
        let mut prices = pools.map(|p| p[0]);
        prices.sort_unstable();
        let sum = BigUint::from(prices[1]).pow(2) + BigUint::from(prices[2]).pow(2);
        let mid = sum.to_f64().context("Price overflow")? * 1e12 / 2f64.powi(193);
        let gas = (base as u128 + 1_000_000) * 250_000 + l1 as u128;
        let numerator = sum * gas;
        let fee = (&numerator >> 192usize)
            .to_i128()
            .filter(|&n| n <= u64::MAX as i128)
            .context("Fee overflow")?;
        let half = numerator.trailing_zeros() == Some(191);
        let carry = i128::from(numerator.bit(191) && (fee % 2 == 1 || !half));
        Ok(Self {
            b,
            t,
            base,
            l1,
            pools,
            fee,
            carry,
            half,
            mid,
        })
    }
    pub fn parse(raw: &V) -> Result<Self> {
        let b = raw["b"]
            .as_u64()
            .filter(|b| *b > 0)
            .context("Invalid block number")?;
        let t = raw["t"]
            .as_i64()
            .filter(|t| (1..=253402300799).contains(t))
            .context("Invalid block time")?;
        let base = raw["base"].as_u64().context("Invalid Base gas price")?;
        let l1 = raw["l1"].as_u64().context("Invalid L1 cost")?;
        let mut pools = [[0; 5]; 4];
        for (i, key) in POOLS.iter().enumerate() {
            let items = raw[key]
                .as_array()
                .filter(|a| a.len() == 5)
                .context("Missing pool quotes")?;
            for (j, v) in items.iter().enumerate() {
                // No float conversion of sqrtPriceX96 or token quantities.
                let n = v
                    .as_number()
                    .and_then(|v| v.as_u128())
                    .context("Expected a positive pool integer")?;
                pools[i][j] = n;
            }
        }
        Self::from_parts(b, t, base, l1, pools)
    }
    pub fn raw(&self) -> V {
        let mut raw = json!({"b":self.b,"t":self.t,"base":self.base,"l1":self.l1});
        for (pool, row) in POOLS.iter().zip(self.pools.iter()) {
            raw[pool] = json!(row);
        }
        raw
    }
    pub fn best(&self, index: usize) -> (usize, usize) {
        // Equal gross values resolve lexicographically by buy, sell name.
        let mut top = None;
        for (a, buy) in POOLS.iter().enumerate() {
            for (z, sell) in POOLS.iter().enumerate() {
                if a / 2 == z / 2 {
                    continue;
                }
                let gross =
                    self.pools[z][2 + 2 * index] as i128 - self.pools[a][1 + 2 * index] as i128;
                top = top.max(Some((gross, buy, sell, a, z)));
            }
        }
        let (_, _, _, a, z) = top.unwrap();
        (a, z)
    }
    pub(crate) fn public_gap(&self) -> bool {
        (0..2).any(|size| {
            let (buy, sell, _) = self.amounts(self.best(size), size);
            sell > buy
        })
    }
    fn amounts(&self, (a, z): (usize, usize), index: usize) -> (i128, i128, i128) {
        let buy = self.pools[a][1 + 2 * index] as i128;
        let sell = self.pools[z][2 + 2 * index] as i128;
        let before_fraction = sell - buy - self.fee;
        // On an exact half micro-USDC, both displayed fees and net values
        // round to even. The two roundings can go in opposite directions.
        let carry = if self.half {
            before_fraction & 1
        } else {
            self.carry
        };
        (buy, sell, before_fraction - carry)
    }
    // slot0 is a marginal price. Do not infer any available size from it.
    pub(super) fn spot_bps(&self, (buy, sell): (usize, usize)) -> f64 {
        let ratio = self.pools[sell][0] as f64 / self.pools[buy][0] as f64;
        (ratio * ratio - 1.) * 10000.
    }
    pub(super) fn widest_spot(&self) -> (usize, usize) {
        (0..4)
            .flat_map(|a| (0..4).map(move |b| (a, b)))
            .filter(|(a, b)| a / 2 != b / 2)
            .max_by(|&a, &b| self.spot_bps(a).total_cmp(&self.spot_bps(b)))
            .unwrap()
    }
    pub(super) fn gross_bps(&self, route: (usize, usize), index: usize) -> f64 {
        let (buy, sell, _) = self.amounts(route, index);
        (sell - buy) as f64 / buy as f64 * 10000.
    }
    pub fn bps(&self, route: (usize, usize), index: usize) -> f64 {
        let (buy, _, net) = self.amounts(route, index);
        usd(net) / usd(buy) * 10_000.
    }
    pub(super) fn leg(&self, (a, z): (usize, usize), index: usize) -> V {
        let (buy, sell, net) = self.amounts((a, z), index);
        json!({
            "size_weth":([0.07,0.70][index]),"buy_pool":POOLS[a],"sell_pool":POOLS[z],
            "buy_usdc":usd(buy),"sell_usdc":usd(sell),"gas_usdc":usd(self.fee+self.carry),
            "spot_gap_bps":round(self.spot_bps((a,z)),6),
            "before_gas_usdc":usd(sell-buy),"before_gas_bps":round(self.gross_bps((a,z),index),6),
            "net_usdc":usd(net),"clears_costs":sell-buy>self.fee
        })
    }
}
fn usd(v: i128) -> f64 {
    v as f64 / 1e6
}

pub fn snapshot(raw: &V, size: f64, forced: Option<(&str, &str)>) -> Result<V> {
    let index = size_index(size)?;
    let q = Quote::parse(raw)?;
    let pool = |name: &str| {
        POOLS
            .iter()
            .position(|&n| n == name)
            .context("Unknown Base pool")
    };
    let route = match forced {
        None => q.best(index),
        Some((buy, sell)) => (pool(buy)?, pool(sell)?),
    };
    ensure!(route.0 / 2 != route.1 / 2, "Expected distinct venues");
    let spot = q.widest_spot();
    Ok(
        json!({"widest_spot":{"buy_pool":POOLS[spot.0],"sell_pool":POOLS[spot.1],"bps":round(q.spot_bps(spot),6)},
        "cost_scope":"Spot excludes fees and impact. Size quotes include LP fees and impact. Net subtracts modeled L1 and L2 costs only. No fills.",
        "block":q.b,"timestamp":q.t,"eth_usd_mid":round(q.mid,2),
        "route":{"buy_pool":POOLS[route.0],"sell_pool":POOLS[route.1]},
        "sizes":{"0.07":q.leg(route,0),"0.70":q.leg(route,1)}}),
    )
}

pub fn fit(bundle: &V, p: &V) -> Result<V> {
    let calc = &bundle["deterministic_calc"];
    if !matches!(bundle["asset_class"].as_str(), None | Some("crypto")) {
        return general_fit(bundle, p);
    }
    let target = number(&p["order_size_weth"])?;
    let leg = &calc["sizes"][SIZES[size_index(target)?]];
    ensure!(number(&leg["size_weth"])? == target, "Quote size mismatch");
    let amount = number(&leg["buy_usdc"])?;
    ensure!(amount > 0., "Positive USDC quote required");
    let edge = number(&leg["net_usdc"])?;
    let mut reasons = Vec::new();
    match val(p, "min_net_edge_usd", 0.01) {
        Ok(min) if min >= 0. => {
            if leg["clears_costs"] != true || edge <= 0. || edge < min {
                reasons.push(format!("Net edge ({edge:+.6} USDC) fails the cost or minimum edge check ({min:.6} USDC)."));
            }
        }
        _ => reasons.push("min_net_edge_usd must be finite and nonnegative.".into()),
    }
    match val(p, "max_position_usd", 2500.) {
        Ok(max) if max > 0. => {
            if amount > max {
                reasons.push(format!(
                    "Notional (${amount:.6}) exceeds max_position_usd (${max:.6})."
                ));
            }
        }
        _ => reasons.push("max_position_usd must be finite and positive.".into()),
    }
    let balance = match p.get("holdings") {
        None => "unknown",
        Some(h) if h.is_object() && h.get("USDC").is_none() => "unknown",
        Some(h) => match number(&h["USDC"]) {
            Ok(b) if b >= amount => "sufficient",
            Ok(b) if b >= 0. => {
                reasons.push(format!(
                    "Notional ({amount:.6} USDC) exceeds available USDC balance ({b:.6})."
                ));
                "insufficient"
            }
            _ => {
                reasons.push("USDC balance must be a finite, nonnegative number.".into());
                "invalid"
            }
        },
    };
    let fits = reasons.is_empty();
    if fits {
        reasons.push(format!(
            "Clears modeled costs ({edge:+.6} USDC) and position limit."
        ));
    }
    if balance == "unknown" {
        reasons.push("USDC balance unavailable. Funding has not been verified.".into());
    }
    Ok(
        json!({"matched_size_weth":target,"usdc_balance_status":balance,"notional_usd":amount,
        "net_usdc":edge,"clears_costs":leg["clears_costs"],"fits_portfolio":fits,
        "recommended_verdict":if fits{"REVIEW"}else{"REJECT"},"reasons":reasons}),
    )
}

pub(crate) fn relative_move(row: &V, tech: &V) -> Option<f64> {
    let t = row["observed_ts"].as_i64()?;
    let u = tech["observed_ts"].as_i64()?;
    if row["asset_class"] != "stocks"
        || tech["symbol"] != "QQQ"
        || row["currency"] != "USD"
        || tech["currency"] != "USD"
        || t <= 0
        || u <= 0
        || t.div_euclid(86400) != u.div_euclid(86400)
        || t.abs_diff(u) > 300
    {
        return None;
    }
    Some(round(
        row["change_pct"].as_f64()? - tech["change_pct"].as_f64()?,
        3,
    ))
}

fn general_fit(bundle: &V, p: &V) -> Result<V> {
    let prices = bundle["instruments"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|r| matches!(r["asset_class"].as_str(), Some("stocks" | "commodities")));
    let mut qualifying = vec![];
    let max = val(p, "max_position_usd", 2500.)?;
    let min = val(p, "min_move_pct_for_review", 1.5)?;
    let mut held = vec![];
    let mut top = V::Null;
    let mut count = 0;
    let mut noteworthy_count = 0;
    for row in bundle["instruments"].as_array().into_iter().flatten() {
        let sym = row["symbol"].as_str().context("Missing market symbol")?;
        let qty = val(&p["holdings"], sym, 0.)?;
        if let Some(price) = row["price"].as_f64().filter(|_| qty != 0.) {
            held.push(json!({"symbol":sym,"qty":qty,"mark_usd":round(qty*price,2)}));
        }
        let change = optional(&row["change_pct"]);
        let noteworthy = if row["asset_class"] == "prediction-markets" {
            !prices && optional(&row["volume_usd"]) >= 50_000.
        } else {
            change.abs() >= min
                || p["relative_trigger_pp"].as_f64().is_some_and(|threshold| {
                    relative_move(row, &bundle["supplement"]["tech-index"]["data"])
                        .is_some_and(|v| v.abs() >= min.max(threshold))
                })
        };
        if noteworthy {
            qualifying.push(sym);
        }
        if count == 0 || change.abs() > optional(&top["change_pct"]).abs() {
            top = json!({"symbol":sym,"name":row["name"],"asset_class":row["asset_class"],"price":row["price"],
                "change_pct":change,"noteworthy":noteworthy,"held_qty":qty});
        }
        count += 1;
        noteworthy_count += i32::from(noteworthy);
    }
    let mut reasons = vec![];
    if count == 0 {
        reasons.push("No public market instruments collected.".into());
    } else if noteworthy_count == 0 {
        reasons.push(format!("No instrument cleared the private min_move_pct_for_review ({min:.2}%) or liquidity screen."));
    }
    if max <= 0. {
        reasons.push("max_position_usd must be positive.".into());
    }
    let fits = reasons.is_empty();
    if fits {
        reasons.push(format!("{noteworthy_count} instrument(s) cleared private move/liquidity threshold within ${max:.0} max position."));
    }
    Ok(
        json!({"mode":"multi-asset","instrument_count":count,"noteworthy_count":noteworthy_count,"qualifying_symbols":qualifying,"top_mover":top,
        "held_exposure":held,"max_position_usd":max,"min_move_pct_for_review":min,"fits_portfolio":fits,
        "recommended_verdict":if fits{"REVIEW"}else{"REJECT"},"reasons":reasons}),
    )
}

fn catalyst(feed: &V) -> V {
    let (mut score, mut high, mut risk, mut hostile) = (0., 0, 0, 0);
    for post in feed["posts"].as_array().into_iter().flatten() {
        let triage = &post["triage"];
        if triage["flagged_hostile"] == true {
            hostile += 1;
            continue;
        }
        match triage["relevance"].as_str() {
            Some("high_catalyst") => {
                high += 1;
                score += match triage["sentiment"].as_str() {
                    Some("bullish") => 0.5,
                    Some("bearish") => -0.5,
                    _ => 0.2,
                };
            }
            Some("operational_risk") => {
                risk += 1;
                score -= 0.4;
            }
            _ => {}
        }
    }
    json!({"catalyst_score":round(score,3).clamp(-1.,1.),"high_catalyst_count":high,"risk_count":risk,"hostile_count":hostile})
}

fn scale(t: i64, key: &str, min: f64) -> Result<(f64, &'static str)> {
    let data = crate::read_json(crate::root().join("config/dex-calibration.json"))?;
    let start = data["train_start_ts"]
        .as_i64()
        .context("No calibration start")?;
    let end = data["train_end_ts"]
        .as_i64()
        .context("No calibration end")?;
    ensure!(
        data["schema_version"] == 1 && start > 0 && start < end,
        "Invalid DEX calibration"
    );
    if t <= end {
        return Ok((50., "pre-calibration"));
    }
    let row = &data["sizes"][key];
    if number(&row["positive_net"])? < 10. {
        return Ok((50., "sparse-history"));
    }
    let reference = number(&row["reference_bps"])?;
    ensure!(reference > 0., "Invalid DEX reference");
    Ok((min.max(1.).max(reference), "base-quantile-v1"))
}

fn composite(
    edge: f64,
    ratio: f64,
    liquidity: f64,
    cat: &V,
    fits: bool,
    r: &V,
    scale: f64,
) -> Result<(f64, &'static str)> {
    let mut weights = [
        val(r, "weight_edge", 0.45)?,
        val(r, "weight_cost_efficiency", 0.1)?,
        val(r, "weight_liquidity", 0.2)?,
        val(r, "weight_catalyst", 0.15)?,
        val(r, "weight_portfolio_fit", 0.1)?,
    ];
    ensure!(weights.iter().all(|&w| w >= 0.), "Negative score weight");
    let total = weights.iter().sum::<f64>().max(1e-6);
    ensure!(total.is_finite(), "Score weight overflow");
    for w in &mut weights {
        *w = *w / total * 100.;
    }
    let [we, wc, wl, wcat, wf] = weights;
    let catalyst = number(&cat["catalyst_score"])?;
    let mut score = round(
        (edge / scale * we).clamp(0., we)
            + ((ratio - 1.) * (wc / 2.)).clamp(0., wc)
            + (liquidity * wl).clamp(0., wl)
            + (wcat * 0.5 + catalyst * (wcat * 0.5)).clamp(0., wcat)
            + if fits { wf } else { 0. },
        1,
    );
    if !fits
        || edge <= 0.
        || edge < val(r, "min_edge_bps", 5.)?
        || ratio < val(r, "min_edge_to_cost_ratio", 1.5)?
    {
        return Ok((score.min(25.), "NO_EDGE"));
    }
    if optional(&cat["hostile_count"]) > 0. {
        score = round(score - 15., 1).max(0.);
    }
    let tier = if score >= 70.
        && (r["require_catalyst_for_high_conviction"] != true || catalyst.abs() >= 0.2)
    {
        "HIGH"
    } else if score >= 45. {
        "MEDIUM"
    } else {
        "LOW"
    };
    Ok((score, tier))
}

pub fn alpha(bundle: &V, fit: &V, portfolio: &V, r: &V, oms: &V) -> Result<V> {
    let cat = catalyst(&bundle["social_feed"]);
    let calc = &bundle["deterministic_calc"];
    if calc.is_null() || fit["mode"] == "multi-asset" {
        return general_alpha(bundle, fit, portfolio, r, oms, &cat);
    }
    let i = size_index(number(&fit["matched_size_weth"])?)?;
    ensure!(
        i == size_index(number(&portfolio["order_size_weth"])?)?,
        "Scoring size differs from portfolio size"
    );
    let key = SIZES[i];
    let leg = &calc["sizes"][key];
    let buy = leg["buy_pool"].as_str().context("Missing buy venue")?;
    let sell = leg["sell_pool"].as_str().context("Missing sell venue")?;
    let notional = number(&leg["buy_usdc"])?;
    ensure!(notional > 0., "Invalid notional");
    let gross = number(&leg["sell_usdc"])? - notional;
    let gas = number(&leg["gas_usdc"])?;
    let net = number(&leg["net_usdc"])?;
    let edge = net / notional * 10000.;
    let ratio = if gas > 0. { gross / gas } else { 0. };
    let (scale, basis) = scale(
        calc["timestamp"]
            .as_i64()
            .context("Missing Base timestamp")?,
        key,
        val(r, "min_edge_bps", 5.)?,
    )?;
    // Gate on the full value before rounding any of the display fields.
    let (score, tier) = composite(
        edge,
        ratio,
        [0.85, 0.65][i],
        &cat,
        fit["fits_portfolio"] == true,
        r,
        scale,
    )?;
    Ok(
        json!({"schema_version":1,"edge_style":r["style"].as_str().unwrap_or("balanced"),
        "asset_class":"crypto","instrument":format!("WETH/USDC ({buy}->{sell} @ {key} WETH)"),
        "direction":"CROSS_VENUE_ARB","gross_edge_bps":round(gross/notional*10000.,2),
        "modeled_cost_bps":round(gas/notional*10000.,2),"expected_edge_bps":round(edge,2),
        "edge_to_cost_ratio":round(ratio,2),"score_basis":basis,"edge_scale_bps":scale,
        "suggested_notional_usd":round(notional,2),"expected_pnl_usd":round(net,4),
        "catalyst_score":cat["catalyst_score"],"catalyst_detail":cat,"alpha_score":score,"conviction_tier":tier}),
    )
}

fn general_alpha(bundle: &V, fit: &V, p: &V, r: &V, oms: &V, cat: &V) -> Result<V> {
    let max = val(p, "max_position_usd", 2500.)?;
    let style = r["style"].as_str().unwrap_or("balanced");
    let tech = &bundle["supplement"]["tech-index"]["data"];
    let mut candidates = vec![];
    for row in bundle["instruments"].as_array().into_iter().flatten() {
        let symbol = row["symbol"].as_str().context("Missing symbol")?;
        let ac = row["asset_class"]
            .as_str()
            .or_else(|| bundle["asset_class"].as_str())
            .unwrap_or("multi-asset");
        let price = optional(&row["price"]);
        let change = optional(&row["change_pct"]);
        let relative_change = relative_move(row, tech);
        let effective_change = relative_change.unwrap_or(change);
        let horizon = if matches!(ac, "stocks" | "commodities") {
            3600
        } else {
            60
        };
        let (gross, cost, direction, liquidity, pos) = if ac == "prediction-markets" {
            let liq = optional(&row["liquidity_usd"]);
            let volume = optional(&row["volume_usd"]);
            let cost = if liq >= 50000. {
                25.
            } else if liq >= 10000. {
                60.
            } else {
                150.
            };
            let gross = round(
                optional(&cat["catalyst_score"]).abs() * 80.
                    + if volume >= 100000. { 20. } else { 0. },
                2,
            );
            (gross, cost, "EVENT_WATCH", (liq / 100000.).min(1.), price)
        } else {
            let low = row["range_5d_low"].as_f64().unwrap_or(price);
            let high = row["range_5d_high"].as_f64().unwrap_or(price);
            let pos = ((price - low) / (high - low).max(1e-6)).clamp(0., 1.);
            let default = if ac == "commodities" || matches!(symbol, "SPY" | "XLE") {
                val(r, "futures_cost_bps", 5.)?
            } else {
                val(r, "equity_cost_bps", 10.)?
            };
            let cost = oms["orderbook"][symbol]["spread_bps"]
                .as_f64()
                .unwrap_or(default);
            ensure!(cost >= 0., "Invalid spread cost");
            let mean = style == "mean_reversion" || r["prefer_mean_reversion"] == true;
            let direction = match (mean, effective_change > 0., effective_change < 0.) {
                (true, true, _) => "MEAN_REVERSION_SHORT",
                (true, _, true) => "MEAN_REVERSION_LONG",
                (false, true, _) => "MOMENTUM_LONG",
                (false, _, true) => "MOMENTUM_SHORT",
                _ => "FLAT",
            };
            (
                round((effective_change.abs() * 15.).min(120.), 2),
                cost,
                direction,
                if matches!(ac, "commodities" | "stocks") {
                    0.9
                } else {
                    0.7
                },
                pos,
            )
        };
        let net = round(gross - cost, 2);
        let ratio = if cost > 0. {
            round(gross / cost, 2)
        } else {
            0.
        };
        let restricted = oms["oms_state"]["restricted_symbols"]
            .as_array()
            .is_some_and(|xs| xs.iter().any(|x| x == symbol));
        let notional = if restricted || net <= 0. {
            0.
        } else {
            round(max * if net > 20. { 0.5 } else { 0.25 }, 2)
        };
        let (score, tier) = composite(
            net,
            ratio,
            liquidity,
            cat,
            fit["fits_portfolio"] == true && !restricted,
            r,
            50.,
        )?;
        let mut item = json!({"symbol":symbol,"name":row["name"].as_str().unwrap_or(symbol),
            "asset_class":ac,"venue":row["venue"],"currency":row["currency"],"market_id":row["market_id"],
            "outcome_id":row["outcome_id"],"observed_ts":row["observed_ts"],"settlement_horizon_seconds":horizon,
            "price":price,"change_pct":change,"range_5d_pos":round(pos,3),"direction":direction,
            "gross_edge_bps":gross,"modeled_cost_bps":cost,"expected_edge_bps":net,
            "edge_to_cost_ratio":ratio,"suggested_notional_usd":notional,"expected_pnl_usd":round(notional*(net/10000.),2),
            "alpha_score":score,"conviction_tier":tier});
        // Preserve the source's public price levels with this exact quote.
        // Recovering the close from the rounded change can shift it by a tick.
        for field in ["prev_close", "day_low", "day_high"] {
            if row[field].is_number() {
                item[field] = row[field].clone();
            }
        }
        if let Some(rel) = relative_change {
            item["relative_change_pct"] = json!(rel);
        }
        candidates.push(item);
    }
    candidates.sort_by(|a, b| {
        let a_watch = a["direction"] == "EVENT_WATCH";
        let b_watch = b["direction"] == "EVENT_WATCH";
        let qualifies = |row: &V| {
            fit["qualifying_symbols"]
                .as_array()
                .is_some_and(|xs| xs.contains(&row["symbol"]))
        };
        a_watch
            .cmp(&b_watch)
            .then_with(|| qualifies(b).cmp(&qualifies(a)))
            .then_with(|| optional(&b["alpha_score"]).total_cmp(&optional(&a["alpha_score"])))
            .then_with(|| {
                optional(&b["expected_edge_bps"]).total_cmp(&optional(&a["expected_edge_bps"]))
            })
    });
    let mut result = json!({"schema_version":1,"asset_class":bundle["asset_class"],"instrument":"none","direction":"FLAT",
        "gross_edge_bps":0.,"modeled_cost_bps":0.,"expected_edge_bps":0.,"edge_to_cost_ratio":0.,"suggested_notional_usd":0.,
        "expected_pnl_usd":0.,"catalyst_score":cat["catalyst_score"],"catalyst_detail":cat,"alpha_score":0.,"conviction_tier":"NO_EDGE"});
    if let Some(best) = candidates.first() {
        for key in [
            "asset_class",
            "direction",
            "gross_edge_bps",
            "modeled_cost_bps",
            "expected_edge_bps",
            "edge_to_cost_ratio",
            "suggested_notional_usd",
            "expected_pnl_usd",
            "alpha_score",
            "conviction_tier",
        ] {
            result[key] = best[key].clone();
        }
        // Event attention scores have no directional valuation. Never turn
        // them or a stale reference price into a live economic conclusion.
        let stale = bundle["source_mode"] == "live-openshell-a"
            && !chrono::DateTime::parse_from_rfc3339(
                bundle["first_seen_utc"].as_str().unwrap_or_default(),
            )
            .ok()
            .zip(best["observed_ts"].as_i64())
            .is_some_and(|(seen, t)| (0..=1200).contains(&seen.timestamp().saturating_sub(t)));
        result["evidence_incomplete"] = json!(
            stale
                || best["direction"] == "EVENT_WATCH"
                || bundle["feed_errors"]
                    .as_array()
                    .is_some_and(|errors| errors.iter().any(|e| e
                        .as_str()
                        .is_some_and(|s| s.starts_with("query1.finance.yahoo.com")
                            || s.starts_with("gamma-api.polymarket.com"))))
        );
        result["score_basis"] = json!("Heuristic ranking only. No historical return estimate.");
        result["edge_style"] = json!(style);
        result["instrument"] = json!(format!(
            "{} ({})",
            best["symbol"].as_str().unwrap_or(""),
            best["name"].as_str().unwrap_or("")
        ));
        result["ranked_universe"] = V::Array(candidates);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> V {
        serde_json::from_str(include_str!("../../config/replay/quotes.jsonl")).unwrap()
    }
    #[test]
    fn exact_micro_usdc_and_forced_follow() {
        let raw = sample();
        let first = snapshot(&raw, 0.07, None).unwrap();
        assert_eq!(Quote::parse(&raw).unwrap().raw(), raw);
        assert_eq!(first["route"], json!({"buy_pool":"P1","sell_pool":"U5"}));
        assert_eq!(first["eth_usd_mid"], 1393.40);
        assert_eq!(first["sizes"]["0.07"]["before_gas_usdc"], 0.06995);
        assert!(
            first["widest_spot"]["bps"].as_f64().unwrap()
                >= first["sizes"]["0.07"]["spot_gap_bps"].as_f64().unwrap()
        );
        assert_eq!(first["sizes"]["0.07"]["gas_usdc"], 0.011373);
        assert_eq!(first["sizes"]["0.07"]["net_usdc"], 0.058577);
        assert_eq!(first["sizes"]["0.70"]["net_usdc"], -0.265504);
        let later: V = serde_json::from_str(
            include_str!("../../config/replay/follow.jsonl")
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        let forced = snapshot(&later, 0.07, Some(("P1", "U5"))).unwrap();
        assert_eq!(forced["sizes"]["0.07"]["net_usdc"], -0.089846);
        let small = snapshot(&later, 0.07, None).unwrap();
        let large = snapshot(&later, 0.70, None).unwrap();
        assert_ne!(small["route"], large["route"]);
        assert_eq!(small["sizes"]["0.07"]["net_usdc"], -0.066975);
        assert_eq!(large["sizes"]["0.70"]["net_usdc"], -1.563724);
    }
    #[test]
    fn invalid_quotes_and_sizes_fail_closed() {
        let mut raw = sample();
        assert!(snapshot(&raw, 0.2, None).is_err());
        assert!(snapshot(&raw, 0.7, Some(("P1", "P5"))).is_err());
        for bad in [V::Null, json!(-1), json!(0), json!(false), json!(1.1)] {
            raw["P5"][1] = bad;
            assert!(snapshot(&raw, 0.07, None).is_err());
        }
    }
    #[test]
    fn balance_requires_micro_usdc_precision() {
        let b = json!({"deterministic_calc":snapshot(&sample(),0.07,None).unwrap()});
        let mut p = json!({"order_size_weth":0.07});
        assert_eq!(fit(&b, &p).unwrap()["usdc_balance_status"], "unknown");
        p["holdings"] = json!({"USDC":97.529155});
        let f = fit(&b, &p).unwrap();
        assert_eq!(f["usdc_balance_status"], "insufficient");
        assert_eq!(f["fits_portfolio"], false);
        p["holdings"]["USDC"] = json!(97.529156);
        let f = fit(&b, &p).unwrap();
        assert_eq!(f["fits_portfolio"], true);
        assert_eq!(f["usdc_balance_status"], "sufficient");
        p["holdings"]["USDC"] = V::Null;
        assert_eq!(fit(&b, &p).unwrap()["usdc_balance_status"], "invalid");
    }
    #[test]
    fn score_threshold_precedes_rounding() {
        let b = json!({"deterministic_calc":snapshot(&sample(),0.07,None).unwrap()});
        let p = json!({"order_size_weth":0.07,"holdings":{"USDC":200}});
        let f = fit(&b, &p).unwrap();
        let metrics = alpha(&b, &f, &p, &V::Null, &V::Null).unwrap();
        assert_eq!(metrics["score_basis"], "base-quantile-v1");
        assert_eq!(metrics["alpha_score"], 89.5);
        assert_eq!(metrics["expected_edge_bps"], 6.01);
        let rules = json!({"min_edge_bps":6.01});
        let gated = alpha(&b, &f, &p, &rules, &V::Null).unwrap();
        assert_eq!(gated["conviction_tier"], "NO_EDGE");
        assert_eq!(
            scale(1795178700, "0.07", 1.).unwrap(),
            (50., "pre-calibration")
        );
        assert_eq!(
            scale(1795178701, "0.70", 1.).unwrap(),
            (50., "sparse-history")
        );
    }
    #[test]
    fn ranking_respects_restrictions_and_costs() {
        let b = json!({"asset_class":"stocks","instruments":[
           {"asset_class":"stocks","symbol":"AAPL","price":140,"change_pct":6.0},
           {"asset_class":"stocks","symbol":"NVDA","price":120,"change_pct":3.0}
        ]});
        let p = json!({"holdings":{"NVDA":2}});
        let f = fit(&b, &p).unwrap();
        assert_eq!(f["held_exposure"][0]["mark_usd"], 240.);
        let oms = json!({"oms_state":{"restricted_symbols":["AAPL"]},"orderbook":{"NVDA":{"spread_bps":4.}}});
        let m = alpha(&b, &f, &p, &json!({"style":"mean_reversion"}), &oms).unwrap();
        assert_eq!(m["direction"], "MEAN_REVERSION_SHORT");
        let mut live = b.clone();
        live["source_mode"] = json!("live-openshell-a");
        live["first_seen_utc"] = json!("2026-12-05T00:45:02Z");
        assert_eq!(
            alpha(&live, &f, &p, &V::Null, &oms).unwrap()["evidence_incomplete"],
            true
        );
        for r in live["instruments"].as_array_mut().unwrap() {
            r["observed_ts"] = json!(1796431500);
        }
        assert_eq!(
            alpha(&live, &f, &p, &V::Null, &oms).unwrap()["evidence_incomplete"],
            false
        );
        assert_eq!(m["ranked_universe"][0]["symbol"], "NVDA");
        assert_eq!(m["modeled_cost_bps"], 4.);
        assert_eq!(m["ranked_universe"][1]["suggested_notional_usd"], 0.);
    }
    #[test]
    fn mixed_commodities_and_events_rank_tradeable_first_and_stocks_use_tech_relative() {
        let now_ts = 1796431500;
        let b = json!({
            "asset_class": "all",
            "source_mode": "live-openshell-a",
            "first_seen_utc": "2026-12-05T00:45:02Z",
            "instruments": [
                {"asset_class":"prediction-markets","symbol":"POLY-770451-3215010","name":"Tail","price":0.0055,"liquidity_usd":300000,"volume_usd":3000000},
                {"asset_class":"commodities","symbol":"GC=F","name":"GC=F","price":3640.0,"change_pct":-1.2,"observed_ts":now_ts}
            ]
        });
        let p = json!({"max_position_usd": 2500.});
        let f = fit(&b, &p).unwrap();
        let m = alpha(&b, &f, &p, &json!({"style":"balanced"}), &V::Null).unwrap();
        assert_eq!(m["ranked_universe"][0]["symbol"], "GC=F");
        assert_eq!(m["evidence_incomplete"], false);
        assert_eq!(m["direction"], "MOMENTUM_SHORT");
        assert_eq!(m["ranked_universe"][0]["settlement_horizon_seconds"], 3600);

        let sb = json!({
            "asset_class": "stocks",
            "source_mode": "live-openshell-a",
            "first_seen_utc": "2026-12-05T00:45:02Z",
            "instruments": [
                {"asset_class":"stocks","symbol":"ORCL","currency":"USD","name":"ORCL","price":122.0,"change_pct":2.0,"observed_ts":now_ts,"day_high":123.5,"day_low":119.5,"prev_close":119.61}
            ],
            "supplement": {
                "tech-index": {"data": {"symbol": "QQQ", "currency":"USD", "change_pct": 0.5, "observed_ts": now_ts}}
            }
        });
        let sf = fit(&sb, &p).unwrap();
        let sm = alpha(&sb, &sf, &p, &json!({"style":"balanced"}), &V::Null).unwrap();
        assert_eq!(sm["ranked_universe"][0]["relative_change_pct"], 1.5);
        for field in ["prev_close", "day_low", "day_high"] {
            assert_eq!(sm["ranked_universe"][0][field], sb["instruments"][0][field]);
        }
        assert_eq!(sm["direction"], "MOMENTUM_LONG");
        assert_eq!(sm["gross_edge_bps"], 22.5);
    }

    #[test]
    fn round_matches_decimal_formatting() {
        for (val, places) in [
            (0.0, 2),
            (-0.005, 2),
            (1.005, 2),
            (12345.6789012, 6),
            (-987654.321, 3),
        ] {
            let expected: f64 = format!("{val:.places$}").parse().unwrap();
            assert_eq!(round(val, places), expected);
        }
    }
}

#[test]
fn a_reference_contract_cannot_qualify_a_below_threshold_future() {
    let b = json!({"asset_class":"all","instruments":[
      {"asset_class":"prediction-markets","symbol":"POLY","volume_usd":500000},
      {"asset_class":"commodities","symbol":"SI=F","change_pct":-1.25}]});
    let f = fit(&b, &json!({})).unwrap();
    assert_eq!(f["noteworthy_count"], 0);
    assert_eq!(f["fits_portfolio"], false);
}

#[test]
fn a_relative_trigger_requires_explicit_opt_in_and_aligned_qqq() {
    let mut b = json!({"asset_class":"stocks","instruments":[
        {"asset_class":"stocks","symbol":"CRWV","currency":"USD","observed_ts":1796431500,"change_pct":-1.0}],
        "supplement":{"tech-index":{"data":{"symbol":"QQQ","currency":"USD","observed_ts":1796431501,"change_pct":1.0}}}});
    let p = json!({"relative_trigger_pp":1.5});
    assert_eq!(fit(&b, &json!({})).unwrap()["fits_portfolio"], false);
    assert_eq!(fit(&b, &p).unwrap()["qualifying_symbols"], json!(["CRWV"]));
    b["supplement"]["tech-index"]["data"]["observed_ts"] = json!(1796431801);
    assert_eq!(fit(&b, &p).unwrap()["fits_portfolio"], false);
}
