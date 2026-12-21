//! Local portfolio imports and strategy preferences. Never sent to A.
use super::*;
use std::{collections::HashMap, path::PathBuf};

pub fn default_rules() -> Value {
    json!({"style":"balanced","personal_thesis":"Prefer setups where modeled net edge exceeds costs by at least 2x, avoid chasing 5-day highs without a verified catalyst, and respect OMS exposure limits.",
      "weight_edge":0.45,"weight_cost_efficiency":0.10,"weight_liquidity":0.20,"weight_catalyst":0.15,"weight_portfolio_fit":0.10,
      "min_edge_bps":5.0,"min_edge_to_cost_ratio":1.5,"equity_cost_bps":10.0,"futures_cost_bps":5.0,
      "prefer_mean_reversion":false,"require_catalyst_for_high_conviction":false,"custom_watchlist_notes":{}})
}

pub fn rules() -> Result<Value> {
    let mut v = default_rules();
    let path = home().join("edge_rules.json");
    if path.try_exists()? {
        let data = read_json(path)?;
        for (k, x) in data
            .as_object()
            .context("Expected edge_rules.json object")?
        {
            let Some(slot) = v.get_mut(k) else {
                continue;
            };
            let valid = match slot {
                Value::Number(_) => number(x).is_some_and(|n| n >= 0.),
                Value::Bool(_) => x.is_boolean(),
                Value::Object(_) => x.is_object(),
                _ => x.is_string(),
            };
            ensure!(valid, "Invalid edge setting {k}");
            *slot = x.clone();
        }
    }
    Ok(v)
}

#[derive(clap::Args, Debug)]
pub struct EdgeArgs {
    #[arg(long,value_parser=["balanced","momentum","mean_reversion","catalyst","spread_arb"])]
    style: Option<String>,
    #[arg(long)]
    thesis: Option<String>,
    #[arg(long)]
    min_edge_bps: Option<f64>,
    #[arg(long)]
    min_ratio: Option<f64>,
    #[arg(long)]
    require_catalyst: bool,
    #[arg(long, conflicts_with = "require_catalyst")]
    no_require_catalyst: bool,
}
pub fn edge(args: EdgeArgs) -> Result<()> {
    let mut v = rules()?;
    let old = v.clone();
    if let Some(style) = args.style {
        v["prefer_mean_reversion"] = json!(style == "mean_reversion");
        v["style"] = json!(style);
    }
    if let Some(thesis) = args.thesis {
        v["personal_thesis"] = json!(thesis);
    }
    for (k, x) in [
        ("min_edge_bps", args.min_edge_bps),
        ("min_edge_to_cost_ratio", args.min_ratio),
    ] {
        if let Some(n) = x {
            ensure!(n.is_finite() && n >= 0., "Expected finite, nonnegative {k}");
            v[k] = json!(n);
        }
    }
    if args.require_catalyst || args.no_require_catalyst {
        v["require_catalyst_for_high_conviction"] = json!(args.require_catalyst);
    }
    if v != old {
        save_json(home().join("edge_rules.json"), &v)?;
    }
    println!("{v:#}");
    Ok(())
}

fn trades(path: &Path) -> Result<Vec<Value>> {
    let mut data = Vec::new();
    for row in csv::Reader::from_path(path)?.deserialize::<HashMap<String, String>>() {
        let row = row?;
        let field = |key: &str| row.get(key).map(|s| s.trim()).unwrap_or("");
        let mut trade = json!({"timestamp":field("timestamp"),"symbol":field("symbol"),"side":field("side").to_uppercase(),"setup":field("setup")});
        for k in ["qty", "price", "pnl_usd"] {
            let n = if field(k).is_empty() {
                0.
            } else {
                field(k).parse::<f64>()?
            };
            ensure!(n.is_finite(), "Invalid trade {k}");
            trade[k] = json!(n);
        }
        data.push(trade);
    }
    Ok(data)
}

fn summary(data: &[Value]) -> Result<Value> {
    let mut wins = 0;
    let mut total = 0.;
    let mut by_symbol = serde_json::Map::new();
    for trade in data {
        let pnl = number(&trade["pnl_usd"]).context("Invalid P&L in saved trade record")?;
        let row = by_symbol
            .entry(trade["symbol"].as_str().unwrap_or("UNKNOWN"))
            .or_insert_with(|| json!({"wins":0,"trades":0,"pnl_usd":0.}));
        if pnl > 0. {
            wins += 1;
            row["wins"] = json!(row["wins"].as_u64().unwrap_or(0) + 1);
        }
        row["trades"] = json!(row["trades"].as_u64().unwrap_or(0) + 1);
        total += pnl;
        let subtotal = number(&row["pnl_usd"]).context("Trade P&L overflow")? + pnl;
        ensure!(
            subtotal.is_finite() && total.is_finite(),
            "Trade P&L overflow"
        );
        row["pnl_usd"] = json!(round2(subtotal));
    }
    Ok(
        json!({"count":data.len(),"win_rate":(!data.is_empty()).then(||(wins as f64*1000./data.len() as f64).round_ties_even()/1000.),
        "total_pnl_usd":round2(total),"by_symbol":by_symbol,"recent":&data[data.len().saturating_sub(5)..]}),
    )
}

pub fn oms() -> Result<Value> {
    let dir = home().join("private_oms");
    let load = |name: &str, default| -> Result<Value> {
        let path = dir.join(name);
        if path.try_exists()? {
            read_json(path)
        } else {
            Ok(default)
        }
    };
    let trades = load("trades.json", json!([]))?;
    let positions = load("oms_positions.json", json!({}))?;
    let book = load("orderbook.json", json!({}))?;
    let mut oms = json!({"positions":{},"open_orders":[],"daily_pnl_usd":0.,"daily_loss_limit_usd":null,"restricted_symbols":[]});
    for (k, x) in positions.as_object().context("Invalid OMS positions")? {
        if oms.get(k).is_some() {
            oms[k] = x.clone();
        }
    }
    let connected = !trades.as_array().context("Invalid trades")?.is_empty()
        || positions != json!({})
        || book != json!({});
    Ok(
        json!({"connected":connected,"trade_record":summary(rows(&trades))?,"oms_state":oms,"orderbook":book}),
    )
}

#[derive(clap::Args, Debug)]
pub struct ConnectArgs {
    #[arg(long)]
    trades: Option<PathBuf>,
    #[arg(long)]
    positions: Option<PathBuf>,
    #[arg(long)]
    orderbook: Option<PathBuf>,
}

pub fn connect(args: ConnectArgs) -> Result<()> {
    let dir = home().join("private_oms");
    let mut writes = vec![];
    if let Some(path) = args.trades {
        let data = trades(&path)?;
        summary(&data)?;
        writes.push(("trades.json", Value::Array(data)));
    }
    for (name, file) in [
        ("oms_positions.json", args.positions),
        ("orderbook.json", args.orderbook),
    ] {
        if let Some(path) = file {
            let v = read_json(path)?;
            ensure!(v.is_object(), "Expected a JSON object for {name}");
            writes.push((name, v));
        }
    }
    if writes.is_empty() {
        println!("{:#}", oms()?);
    }
    for (name, v) in writes {
        save_json(dir.join(name), &v)?;
        println!("Imported {name} into private storage.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trade_history() -> Result<()> {
        let path = tempfile::NamedTempFile::new()?;
        fs::write(
            path.path(),
            "symbol,side,pnl_usd\nABC,buy,-3.75\nABC,sell,2.5\n",
        )?;
        let s = summary(&trades(path.path())?)?;
        assert_eq!(s["total_pnl_usd"], -1.25);
        assert_eq!(s["win_rate"], 0.5);
        assert_eq!(s["by_symbol"]["ABC"]["trades"], 2);
        assert_eq!(s["recent"][1]["side"], "SELL");
        fs::write(path.path(), "symbol,pnl_usd\nABC,NaN\n")?;
        assert!(trades(path.path()).is_err());
        Ok(())
    }
}
