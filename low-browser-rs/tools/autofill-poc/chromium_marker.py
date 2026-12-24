"""Chromium CDP mechanism test, NOT Windows WebView2 or Linux WebKit acceptance.
Creates temporary NSS DB and synthetic localhost certificates; no certificate
error override, no system trust changes, no remote page or actual credential.
Run with: python chromium_marker.py /path/to/sandboxed/chromium
"""
import contextlib
import functools
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import secrets
import ssl
import subprocess
import sys
import tempfile
import threading
from playwright.sync_api import sync_playwright, Error

SCRIPT = (Path(__file__).parent / "isolated-marker.js").read_text()
MARKER = "LOW-SYNTHETIC-MARKER-ONLY"
FORM = """<form method="post" action="/submit">
<input name="u" autocomplete="username" type="email">
<input name="p" autocomplete="current-password" type="password">
<button type="submit">Submit</button></form>"""
HTML = "<!doctype html><meta charset=utf-8><title>LOW synthetic fixture</title>" + FORM
POSTS = []


def command(*args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def certificate(root, name):
    key, cert = root / (name+".key"), root / (name+".pem")
    command("openssl", "req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes",
            "-days", "1", "-subj", "/CN=LOW marker fixture",
            "-addext", "subjectAltName=IP:127.0.0.1",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-keyout", str(key), "-out", str(cert))
    return key, cert


@contextlib.contextmanager
def serve(key, cert):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            body = HTML
            if self.path == "/iframe":
                body += '<iframe src="/child" title="synthetic subframe"></iframe>'
            elif self.path == "/ambiguous":
                body += '<input type="password">'
            elif self.path == "/wrong-action":
                body = HTML.replace('action="/submit"', 'action="https://127.0.0.1:1/"')
            elif self.path == "/hidden":
                body = HTML.replace('name="p"', 'hidden name="p"')
            elif self.path == "/new-password":
                body = HTML.replace("current-password", "new-password")
            data = body.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            POSTS.append(self.path)
            self.send_error(400)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"https://127.0.0.1:{server.server_port}"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def isolated_world(cdp, frame_id, event_contexts):
    world = "low-marker-" + secrets.token_hex(16)
    result = cdp.send("Page.createIsolatedWorld", {
        "frameId": frame_id, "worldName": world, "grantUniveralAccess": False
    })
    local_id = result["executionContextId"]
    matches = [
        c for c in event_contexts if c["id"] == local_id
        and c.get("name") == world and c.get("auxData", {}).get("frameId") == frame_id
    ]
    assert len(matches) == 1, "unique event correlation failed"
    unique = matches[0].get("uniqueId")
    assert unique, "unique context missing"
    loaded = cdp.send("Runtime.evaluate", {
        "expression": SCRIPT, "uniqueContextId": unique,
        "silent": True, "returnByValue": True
    })
    assert "exceptionDetails" not in loaded, "isolated marker install failed"
    return unique


def call(cdp, world, method, origin, href, nonce):
    assert method in ("lowMarkerProbe", "lowMarkerConfirm")
    result = cdp.send("Runtime.callFunctionOn", {
        "functionDeclaration": f"function(a,b,c){{return globalThis.{method}?.(a,b,c)===true}}",
        "uniqueContextId": world,
        "arguments": [{"value": v} for v in (origin, href, nonce)],
        "returnByValue": True, "silent": True
    })
    assert "exceptionDetails" not in result, "isolated marker failed"
    return result["result"]["value"]


def run(browser, origin_a, origin_b, untrusted):
    page = browser.pages[0] if browser.pages else browser.new_page()
    cdp = browser.new_cdp_session(page)
    contexts = []
    cdp.on("Runtime.executionContextCreated", lambda event: contexts.append(event["context"]))
    cdp.send("Runtime.enable")
    cdp.send("Page.enable")

    def load(origin, path="/"):
        url = origin + path
        resp = page.goto(url, wait_until="load")
        assert resp and resp.ok and resp.security_details(), "trusted HTTPS required"
        page.wait_for_function("document.readyState === 'complete'")
        return url

    def world(frame_id=None):
        tree = cdp.send("Page.getFrameTree")["frameTree"]
        return isolated_world(cdp, frame_id or tree["frame"]["id"], contexts)

    def blank():
        assert page.locator("input[name=u]").input_value() == ""
        assert page.locator("input[name=p]").input_value() == ""

    def fresh(origin=origin_a, path="/"):
        href = load(origin, path)
        return href, world(), secrets.token_hex(16)

    # Real verified local TLS, positive only after explicit synthetic confirm.
    href, w, nonce = fresh()
    assert page.evaluate("typeof globalThis.lowMarkerProbe") == "undefined"
    # Main world attempts to replace function and native setter; isolated world
    # retains own pristine prototypes and global. No raw marker in main JS source.
    page.evaluate("window.lowMarkerConfirm=()=>{throw new Error('ordinary JS')};"
                  "Object.defineProperty(HTMLInputElement.prototype,'value',"
                  "{set(){throw new Error('ordinary setter')},configurable:true})")
    assert call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
    assert call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
    # Inspect via an independent isolated world because ordinary fixture deliberately
    # overwrote its own input accessor.
    verification = world()
    result = cdp.send("Runtime.evaluate", {
        "expression": "Array.from(document.querySelectorAll('input')).map(e=>e.value)",
        "uniqueContextId": verification, "returnByValue": True
    })["result"]["value"]
    assert result == [MARKER, MARKER]
    assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
    assert not POSTS

    # Unique context must be dead after reload and cross-port navigation.
    for next_origin in (origin_a, origin_b):
        href, w, nonce = fresh()
        assert call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
        load(next_origin)
        try:
            assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
        except Error as exc:
            assert "context" in str(exc).lower(), str(exc)
        blank()

    # DOM replacement/URL change/nonce mismatch invalidate the old attempt.
    for mutation in (
        "document.querySelector('form').outerHTML=document.querySelector('form').outerHTML",
        "history.pushState({},'', '/other')",
        "document.querySelector('form').action='https://127.0.0.1:1/'",
    ):
        href, w, nonce = fresh()
        assert call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
        page.evaluate(mutation)
        assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
        blank()
    href, w, nonce = fresh()
    assert call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
    assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, secrets.token_hex(16))
    assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
    blank()

    # Reject ambiguous/hidden/new-password/cross-origin actions, wrong port.
    for path in ("/ambiguous", "/hidden", "/new-password", "/wrong-action"):
        href, w, nonce = fresh(path=path)
        assert not call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
        assert not call(cdp, w, "lowMarkerConfirm", origin_a, href, nonce)
        blank()
    href, w, nonce = fresh(origin_b)
    assert not call(cdp, w, "lowMarkerProbe", origin_a, href, nonce)
    blank()

    # Same-origin child is still not the top frame.
    href = load(origin_a, "/iframe")
    child = cdp.send("Page.getFrameTree")["frameTree"]["childFrames"][0]["frame"]
    w = world(child["id"])
    assert not call(cdp, w, "lowMarkerProbe", origin_a, child["url"], secrets.token_hex(16))
    blank()

    # No certificate bypass: wrong trust chain must fail.
    try:
        page.goto(untrusted, wait_until="load")
        raise AssertionError("untrusted HTTPS unexpectedly loaded")
    except Error as exc:
        assert "CERT" in str(exc).upper(), str(exc)
    assert not POSTS
    print("PASS Chromium CDP: isolated marker, exact origin, DOM/document race, TLS, one-shot, no submit")


def main():
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="low-marker-poc-") as directory:
        root = Path(directory)
        key, cert = certificate(root, "trusted")
        bad_key, bad_cert = certificate(root, "untrusted")
        # Only the temporary user's NSS profile is changed. Both known locations
        # are initialized for different Chromium versions.
        for nss in (root / ".pki/nssdb", root / ".local/share/pki/nssdb"):
            nss.mkdir(parents=True)
            command("certutil", "-N", "--empty-password", "-d", "sql:"+str(nss))
            command("certutil", "-A", "-d", "sql:"+str(nss), "-n", "LOW temporary fixture",
                    "-t", "C,,", "-i", str(cert))
        with serve(key, cert) as a, serve(key, cert) as b, serve(bad_key, bad_cert) as bad:
            with sync_playwright() as pw:
                context = pw.chromium.launch_persistent_context(
                    str(root/"chromium-profile"), executable_path=binary, headless=True,
                    chromium_sandbox=True, ignore_https_errors=False,
                    env={**os.environ, "HOME": str(root), "XDG_DATA_HOME": str(root/".local/share")},
                    args=["--disable-background-networking", "--no-default-browser-check",
                          "--no-first-run", "--disable-component-update",
                          "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"])
                try:
                    run(context, a, b, bad)
                finally:
                    context.close()


if __name__ == "__main__":
    main()
