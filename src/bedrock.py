"""Explicit Amazon Bedrock Runtime chat transport. AWS credentials stay on the host."""
from __future__ import annotations

import json
import re
import urllib.error
import urllib.request

from .config import get_model_spec
from .model_http import open_direct


class BedrockError(RuntimeError):
    """User-facing error that excludes credentials, prompts and provider response bodies."""


def validate_region(region: str | None) -> str:
    if not region or not re.fullmatch(r"[a-z]{2}-[a-z]+-[1-9][0-9]?", region) or region.startswith("cn-"):
        raise BedrockError("Supply --bedrock-region REGION to allow sending analyst prompts and tool "
                           "results (including portfolio, history and OMS data) to Amazon Bedrock. "
                           "Use a commercial AWS region such as eu-west-1. AWS charges may apply.")
    return region


def stream_lines(response):
    """Yield Bedrock SSE lines up to the completion marker. Early EOF is a failed request."""
    for line in response:
        if line.startswith(b"data:") and line[5:].strip() == b"[DONE]":
            return
        yield line
    raise BedrockError("Bedrock stream ended before completion.")


class BedrockChat:
    def __init__(self, region: str, alias: str):
        self.region = validate_region(region)
        self.alias = alias
        self.url = f"https://bedrock-runtime.{region}.amazonaws.com/openai/v1/chat/completions"
        try:
            from botocore.session import get_session
        except ImportError:
            raise BedrockError("Install the Bedrock dependency with ./install.sh --bedrock") from None
        try:
            self.credentials = get_session().get_credentials()
            self.credentials.get_frozen_credentials()
        except Exception:
            raise BedrockError("AWS credentials unavailable. Check the EC2 instance role or AWS_PROFILE "
                               "and refresh your AWS login.") from None

    def open(self, body: bytes):
        from botocore.auth import SigV4Auth
        from botocore.awsrequest import AWSRequest

        # Never forward caller headers or broker credentials. Refresh role/SSO tokens per request.
        request = AWSRequest(method="POST", url=self.url, data=body, headers={"Content-Type": "application/json"})
        SigV4Auth(self.credentials.get_frozen_credentials(), "bedrock", self.region).add_auth(request)
        signed = urllib.request.Request(self.url, data=body, headers=dict(request.headers))
        return open_direct(signed, timeout=150)

    def probe(self) -> None:
        """One short synthetic request. Never load a user profile or execute the returned call."""
        payload = {
            "model": self.alias, "max_tokens": 512, "stream": True,
            "messages": [{"role": "user", "content": "Call the check tool once with value 42. Do not answer in prose."}],
            "tools": [{"type": "function", "function": {
                "name": "check", "description": "Check a number",
                "parameters": {"type": "object", "properties": {"value": {"type": "integer"}}, "required": ["value"]},
            }}],
        }
        name = arguments = ""
        try:
            with self.open(json.dumps(payload).encode()) as response:
                for line in stream_lines(response):
                    if not line.startswith(b"data:"):
                        continue
                    data = line[5:].strip()
                    for choice in json.loads(data)["choices"]:
                        for call in choice["delta"].get("tool_calls") or []:
                            function = call.get("function", {})
                            name += function.get("name") or ""
                            arguments += function.get("arguments") or ""
            if name == "check" and json.loads(arguments) == {"value": 42}:
                return
        except BedrockError:
            raise
        except urllib.error.HTTPError as exc:
            exc.close()
            raise BedrockError(f"Bedrock HTTP {exc.code}. Check region, model availability and IAM access.") from None
        except Exception as exc:
            raise BedrockError(f"Bedrock probe failed ({type(exc).__name__}). Check AWS login and connectivity.") from None
        raise BedrockError("Bedrock did not return the expected streamed tool call.")


class BedrockManager:
    """One explicitly selected cloud model for one run or watch process."""

    def __init__(self, region: str | None):
        self.region = validate_region(region)
        self.active_model_id = self.active_spec = self.client = None

    def start(self, model_id: str) -> dict:
        self.stop()
        spec = get_model_spec(model_id)
        if spec["backend"] != "bedrock":
            raise BedrockError("Select a Bedrock chat model when using --bedrock-region.")
        self.client = BedrockChat(self.region, spec["alias"])
        self.active_model_id, self.active_spec = model_id, spec
        return {"model_id": model_id, "region": self.region, "status": "configured"}

    def stop(self) -> None:
        self.active_model_id = self.active_spec = self.client = None

    def health_check(self, timeout: float) -> tuple[bool, str]:
        # Runtime has no /models endpoint. Never make a billable health request.
        return (True, "configured, access unverified") if self.client else (False, "stopped")

    def open_chat(self, body: bytes):
        if not self.client:
            raise BedrockError("Bedrock session stopped")
        return self.client.open(body)

    def check_resources(self) -> None:
        # No managed weights or GPU process on this host.
        pass

    def resource_report(self) -> dict:
        return {"status": "remote", "region": self.region}
