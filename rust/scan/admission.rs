//! Reserve unified memory for both models before a public news poll can
//! wake the optional specialist. A deferred cycle can still archive prices.
use super::*;

fn assess(s: &V, reserve: u64, specialist: bool) -> V {
    let extra = if specialist && s["dgx_spark"] == true {
        20u64 << 30
    } else {
        0
    };
    let required = s["memory_floor_bytes"]
        .as_u64()
        .unwrap_or_default()
        .saturating_add(reserve)
        .saturating_add(extra);
    let why = if s["supported"] == true
        && s["memory_available_bytes"].as_u64().unwrap_or(0) <= required
    {
        "Memory pressure"
    } else if s["safe_to_start"] == false {
        "Cooling or sensor limit"
    } else {
        return V::Null;
    };
    json!({"reason":why,"available_bytes":s["memory_available_bytes"],"required_bytes":required,
        "gpu_c":s["gpu_temperature_c"],"thermal_c":s["thermal_temperature_c"]})
}

fn retry(previous: &V, mut decision: V, clock: i64) -> V {
    if decision.is_null() {
        return decision;
    }
    let strikes = previous["strikes"].as_i64().unwrap_or(0).clamp(0, 2) + 1;
    decision["strikes"] = json!(strikes);
    decision["retry_at"] = json!(clock + 300 * strikes);
    decision
}

pub(super) fn check(reserve: u64, specialist: bool, persist: bool) -> Result<V> {
    let path = state().join("audit/gpu-wait.json");
    let prior = if persist {
        crate::read_json(&path).unwrap_or_default()
    } else {
        V::Null
    };
    let clock = now();
    if prior["retry_at"]
        .as_i64()
        .is_some_and(|t| t > clock && t <= clock + 900)
    {
        return Ok(prior);
    }
    let sample = analyst::resources()?;
    let decision = retry(&prior, assess(&sample, reserve, specialist), clock);
    if persist && (!decision.is_null() || !prior.is_null()) {
        save_json(path, &decision)?;
    }
    Ok(decision)
}

#[test]
fn spark_accounts_for_specialist_and_limits_backoff() {
    let sample = json!({"supported":true,"dgx_spark":true,"memory_floor_bytes":12u64<<30,"memory_available_bytes":39u64<<30,"safe_to_start":true});
    let decision = assess(&sample, 20 << 30, true);
    assert_eq!(decision["reason"], "Memory pressure");
    assert!(assess(&sample, 20 << 30, false).is_null());
    let mut prior = V::Null;
    for delay in [300, 600, 900, 900] {
        prior = retry(&prior, decision.clone(), 100);
        assert_eq!(prior["retry_at"], 100 + delay);
    }
    assert!(retry(&prior, V::Null, 1500).is_null());
    assert_eq!(
        assess(&json!({"safe_to_start":false}), 0, false)["reason"],
        "Cooling or sensor limit"
    );
}
