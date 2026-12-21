//! Fixed Base WETH/USDC quote grid. The private size never enters this module.
use anyhow::{Context, Result, ensure};
use num_bigint::BigUint;
use serde_json::{Value as V, json};
const MC: &str = "ca11bde05977b3631167028862be2a173976ca11";
const USD: &str = "833589fcd6edb6e08f4c7c32d4f71b54bda02913";
const ETH: &str = "4200000000000000000000000000000000000006";
pub(crate) const POOLS: [(&str, &str); 4] = [
    ("U5", "d0b53d9277642d899df5c87a3966a349a798f224"),
    ("P5", "b775272e537cc670c65dc852908ad47015244eaf"),
    ("U1", "b4cb800910b228ed3d0834cf79d697127bbb00e5"),
    ("P1", "72ab388e2e2f6facef59e3c3fa2c4e29011c2d38"),
];
pub fn body(block: Option<u64>) -> String {
    sized_body(block, [70_000_000_000_000_000, 700_000_000_000_000_000])
}
pub fn curve_body(block: u64) -> String {
    sized_body(
        Some(block),
        [20_000_000_000_000_000, 350_000_000_000_000_000],
    )
}
fn sized_body(block: Option<u64>, sizes: [u64; 2]) -> String {
    let mut calls = vec![
        (MC, "42cbb15c".into()),
        (MC, "0f28c97d".into()),
        (MC, "3e64a696".into()),
        (
            "420000000000000000000000000000000000000f",
            format!("f1c7a58b{:064x}", 600),
        ),
    ];
    for (name, pool) in POOLS {
        let quoter = if name.starts_with('U') {
            "3d4e44eb1374240ce5f1b871ab261cd16335b76a"
        } else {
            "b048bbc1ee6b733fffcfb9e9cef7375518e25997"
        };
        let fee = if name.ends_with('5') { 500 } else { 100 };
        calls.push((pool, "3850c7bd".into()));
        for size in sizes {
            for (method, a, b) in [("bd21704a", USD, ETH), ("c6a5026a", ETH, USD)] {
                calls.push((
                    quoter,
                    format!("{method}{a:0>64}{b:0>64}{size:064x}{fee:064x}{:064x}", 0),
                ));
            }
        }
    }
    let mut data = format!("0xbce38bd7{:064x}{:064x}{:064x}", 0, 64, calls.len());
    let mut tail = String::new();
    let offset = calls.len() * 32;
    for (addr, args) in calls {
        data.push_str(&format!("{:064x}", offset + tail.len() / 2));
        tail.push_str(&format!(
            "{addr:0>64}{:064x}{:064x}{args}",
            64,
            args.len() / 2
        ));
        tail.extend(std::iter::repeat_n('0', (64 - args.len() % 64) % 64));
    }
    let tag = block
        .map(|b| format!("0x{b:x}"))
        .unwrap_or_else(|| "latest".into());
    format!(
        r#"{{"jsonrpc": "2.0", "id": 1, "method": "eth_call", "params": [{{"to": "0x{MC}", "data": "{data}{tail}", "gasPrice": "0x2540be400"}}, "{tag}"]}}"#
    )
}
pub fn decode(reply: &V, pinned: Option<u64>) -> Result<V> {
    let bytes = hex::decode(
        reply["result"]
            .as_str()
            .and_then(|s| s.strip_prefix("0x"))
            .context("Missing Base result")?,
    )?;
    let word =
        |pos: usize| -> Result<&[u8]> { bytes.get(pos..pos + 32).context("Truncated Base quote") };
    let offset = |pos: usize| -> Result<usize> {
        let n = usize::try_from(BigUint::from_bytes_be(word(pos)?))?;
        ensure!(n <= bytes.len(), "Invalid Base offset");
        Ok(n)
    };
    ensure!(
        offset(0)? == 32 && offset(32)? == 24,
        "Expected 24 Base results"
    );
    let mut items = vec![];
    let mut diagnostics = json!({});
    for i in 0..24 {
        let start = 64 + offset(64 + i * 32)?;
        ensure!(
            offset(start)? == 1 && offset(start + 32)? == 64,
            "Failed pool call"
        );
        let size = offset(start + 64)?;
        let is_quote = i >= 4 && (i - 4) % 5 != 0;
        ensure!(
            if i < 4 {
                size == 32
            } else if is_quote {
                size == 128
            } else {
                size >= 32 && size.is_multiple_of(32)
            },
            "Invalid quote length"
        );
        ensure!(start + 96 + size <= bytes.len(), "Truncated quote data");
        let n = BigUint::from_bytes_be(word(start + 96)?);
        ensure!(i < 4 || n != BigUint::default(), "Empty pool quote");
        // QuoterV2 also returns post-swap sqrt price, initialized ticks
        // crossed and a gas estimate. These describe the simulated leg only.
        if is_quote {
            let pool = POOLS[(i - 4) / 5].0;
            let leg = ["buy_small", "sell_small", "buy_large", "sell_large"][(i - 5) % 5];
            let field = |offset| -> Result<V> {
                Ok(serde_json::from_str(
                    &BigUint::from_bytes_be(word(start + 96 + offset)?).to_string(),
                )?)
            };
            diagnostics[pool][leg] = json!({"sqrt_price_x96_after":field(32)?,
                "initialized_ticks_crossed":field(64)?,"quoter_gas_estimate":field(96)?});
        }
        items.push(serde_json::from_str::<V>(&n.to_string())?);
    }
    let block = items[0].as_u64().context("Invalid block")?;
    ensure!(
        block > 0 && pinned.is_none_or(|b| b == block) && items[1].as_i64().is_some_and(|t| t > 0),
        "Wrong block or timestamp"
    );
    let mut raw = json!({"b":block,"t":items[1],"base":items[2],"l1":items[3]});
    for (i, (key, _)) in POOLS.iter().enumerate() {
        raw[key] = json!(&items[4 + i * 5..9 + i * 5]);
    }
    raw["quoter_diagnostics"] = diagnostics;
    Ok(raw)
}
#[test]
fn exact_body() {
    assert_eq!(
        crate::digest(body(None)),
        "477acea609473f4fadf218562c005c49b8daf49dc5c1124c3c59883ea3d6780d"
    );
    assert_eq!(
        crate::digest(body(Some(66205625))),
        "96550ebf7d0ecdb7e28d32c94448760a3c92cf4238896dc3242d0d2b5acc2992"
    );
    assert!(decode(&json!({"result":"0x00"}), None).is_err());
}
