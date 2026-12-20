"""One set of decision rules for the analyst tool, sandbox worker and host."""
from __future__ import annotations

import json
import math
from pathlib import Path
import re
import sys
from typing import Any

VALID_VERDICTS = {"REVIEW", "REJECT", "EXPIRED", "INSUFFICIENT_EVIDENCE"}


def _unique_fields(pairs):
    fields = {}
    for key, value in pairs:
        if key in fields:
            raise ValueError("Duplicate decision field")
        fields[key] = value
    return fields


def _invalid_constant(_value):
    raise ValueError("Non-finite JSON number")


def extract_json_object(text: str) -> dict[str, Any] | None:
    """Accept one card, optionally fenced. Never promote an example quoted in prose."""
    text = (text or "").strip()
    fence = re.fullmatch(r"```(?:json)?(.*)```", text, re.IGNORECASE | re.DOTALL)
    try:
        obj = json.loads(fence[1] if fence else text, object_pairs_hook=_unique_fields,
                         parse_constant=_invalid_constant)
    except (ValueError, RecursionError):
        return None
    return obj if isinstance(obj, dict) else None


def check_decision(bundle: dict, portfolio_fit: dict, parsed: dict, alpha_metrics: dict) -> dict:
    model_verdict = str(parsed.get("verdict", "")).upper().strip()
    if model_verdict not in VALID_VERDICTS:
        model_verdict = "INSUFFICIENT_EVIDENCE"

    validator_flags: list[str] = []

    # The model must explicitly cite both identifiers. Do not coerce a boolean,
    # float, or numeric-looking substring into a valid block.
    cited_id = parsed.get("snapshot_id")
    if not isinstance(cited_id, str) or not cited_id or cited_id != bundle["snapshot_id"]:
        validator_flags.append("Missing or mismatched snapshot citation.")
    cited_block = parsed.get("block")
    if type(cited_block) is not int or cited_block != bundle["block"]:
        validator_flags.append("Missing, malformed or mismatched block citation.")
    if not parsed or str(parsed.get("verdict", "")).upper().strip() not in VALID_VERDICTS:
        validator_flags.append("Missing or invalid verdict.")

    metrics = alpha_metrics or {}
    edge = metrics.get("expected_edge_bps")
    no_edge = (type(edge) not in (float, int) or not math.isfinite(edge) or edge <= 0
               or metrics.get("conviction_tier") not in ("HIGH", "MEDIUM", "LOW"))
    failed_fit = portfolio_fit.get("fits_portfolio") is not True
    final_verdict = model_verdict
    if model_verdict == "REVIEW" and (failed_fit or no_edge):
        validator_flags.append("REVIEW failed the deterministic edge or portfolio check.")
    elif model_verdict == "INSUFFICIENT_EVIDENCE" and (failed_fit or no_edge):
        final_verdict = "REJECT"
    rejected_by_validator = bool(validator_flags)
    if rejected_by_validator:
        # Even favorable economics cannot override an invalid citation.
        final_verdict = "REJECT" if model_verdict == "REVIEW" or failed_fit or no_edge else "INSUFFICIENT_EVIDENCE"

    return {"model_verdict": model_verdict, "verdict": final_verdict, "flags": validator_flags}


def check_staged(inputs: Path, draft: str | None = None) -> dict:
    """Without a draft, let the agent test REVIEW eligibility before deciding."""
    def read(name):
        return json.loads((inputs / (name + ".json")).read_text())

    bundle = read("snapshot")
    fit = read("portfolio_fit")
    metrics = read("alpha_metrics")
    if draft is not None:
        return check_decision(bundle, fit, extract_json_object(draft) or {}, metrics)

    citation = {"snapshot_id": bundle["snapshot_id"], "block": bundle["block"]}
    result = check_decision(bundle, fit, dict(citation, verdict="REVIEW"), metrics)
    return {**citation, "edgeforager_review_allowed": result["verdict"] == "REVIEW",
            "flags": result["flags"], "fits_portfolio": fit.get("fits_portfolio"),
            "expected_edge_bps": metrics.get("expected_edge_bps")}


if __name__ == "__main__":
    draft = None if sys.argv[1:] == ["--limits"] else sys.stdin.read()
    print(json.dumps(check_staged(Path("/sandbox/inputs"), draft)))
