"""Model requests stay on the chosen origin even when a proxy is configured."""
import re
import urllib.request


def local_origin(url: str) -> str:
    """Only accept a bare HTTP origin. Pin localhost to numeric IPv4 loopback."""
    match = re.fullmatch(r"http://(?:127\.0\.0\.1|localhost):([0-9]{1,5})/?", url)
    if not match or not 1 <= int(match[1]) <= 65535:
        raise ValueError("Expected a loopback model endpoint http://127.0.0.1:PORT")
    return f"http://127.0.0.1:{int(match[1])}"


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        fp.close()
        raise RuntimeError("Model redirects are disabled")


def open_direct(request: urllib.request.Request, timeout: float):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())
    return opener.open(request, timeout=timeout)
