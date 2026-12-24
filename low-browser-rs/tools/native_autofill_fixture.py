"""Hosted GitHub Actions only. Create temporary synthetic CA+TLS servers,
trust precisely this random CA in the disposable runner, remove in finally.
Never install trust on a developer machine; no TLS-error override.
"""
import contextlib
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading
import uuid

FORM = """<form method="post" action="/submit">
<input name="u" autocomplete="username" type="email">
<input name="p" autocomplete="current-password" type="password">
<button type="submit">Submit</button></form>"""
HTML = "<!doctype html><meta charset=utf-8><title>LOW synthetic marker fixture</title>" + FORM
POSTS = []


def call(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def openssl_path():
    path = shutil.which("openssl")
    if not path and sys.platform == "win32":
        path = r"C:\Program Files\Git\usr\bin\openssl.exe"
    if not path:
        raise RuntimeError("OpenSSL unavailable")
    return path


def cert_chain(root, name):
    """Separate random root and leaf. IP SAN 127.0.0.1; lifetime one day."""
    exe = openssl_path()
    ca, ca_key = root / (name+"-CA.pem"), root / (name+"-CA.key")
    leaf, leaf_key, csr = root / (name+".pem"), root / (name+".key"), root / (name+".csr")
    serial = root / (name+".srl")
    ext = root / (name+".conf")
    ext.write_text("[leaf]\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n", encoding="ascii")
    opts = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    call(exe, "req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
         "-subj", "/CN=LOW ephemeral marker CA "+uuid.uuid4().hex,
         "-addext", "basicConstraints=critical,CA:TRUE", "-addext",
         "keyUsage=critical,keyCertSign,cRLSign", "-keyout", str(ca_key), "-out", str(ca), **opts)
    call(exe, "req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=127.0.0.1",
         "-keyout", str(leaf_key), "-out", str(csr), **opts)
    call(exe, "x509", "-req", "-in", str(csr), "-CA", str(ca), "-CAkey", str(ca_key),
         "-CAcreateserial", "-CAserial", str(serial), "-days", "1",
         "-extfile", str(ext), "-extensions", "leaf", "-out", str(leaf), **opts)
    return ca, leaf, leaf_key


@contextlib.contextmanager
def trust(ca):
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("refusing to alter trust outside disposable GitHub-hosted CI")
    if sys.platform == "win32":
        # Precisely remove this random certificate by its SHA-1 store identity.
        thumb = hashlib.sha1(ssl.PEM_cert_to_DER_cert(ca.read_text())).hexdigest().upper()
        try:
            call("certutil.exe", "-user", "-f", "-addstore", "Root", str(ca))
            yield
        finally:
            call("certutil.exe", "-user", "-delstore", "Root", thumb)
    elif sys.platform == "linux":
        path = "/usr/local/share/ca-certificates/low-native-autofill-"+uuid.uuid4().hex+".crt"
        try:
            call("sudo", "install", "-m", "0644", str(ca), path)
            call("sudo", "update-ca-certificates")
            yield
        finally:
            call("sudo", "rm", "-f", path)
            call("sudo", "update-ca-certificates", "--fresh")
    else:
        raise RuntimeError("unsupported native runner")


@contextlib.contextmanager
def serve(leaf, key):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            body = HTML
            if self.path == "/iframe-only":
                body = '<!doctype html><meta charset=utf-8><title>LOW synthetic marker fixture</title><iframe src="/child"></iframe>'
            elif self.path == "/ambiguous":
                body += '<input type="password">'
            elif self.path == "/hidden":
                body = HTML.replace('name="p"', 'hidden name="p"')
            elif self.path == "/new-password":
                body = HTML.replace("current-password", "new-password")
            elif self.path == "/wrong-action":
                body = HTML.replace('action="/submit"', 'action="https://127.0.0.1:1/"')
            data = body.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            POSTS.append(self.path)
            self.send_error(400)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(leaf, key)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"https://127.0.0.1:{server.server_port}"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("native trust fixture runs only on disposable hosted CI")
    with tempfile.TemporaryDirectory(prefix="low-native-marker-") as directory:
        root = Path(directory)
        ca, leaf, key = cert_chain(root, "trusted")
        _, bad_leaf, bad_key = cert_chain(root, "untrusted")
        with trust(ca), serve(leaf, key) as a, serve(leaf, key) as b, serve(bad_leaf, bad_key) as bad:
            env = dict(os.environ)
            # Do not inherit external WebView2 flags/paths, especially debug
            # or certificate bypass flags. Wry uses its own temporary context.
            for name in ("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "WEBVIEW2_USER_DATA_FOLDER",
                         "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE"):
                env.pop(name, None)
            env.update(LOW_NATIVE_MARKER_A=a, LOW_NATIVE_MARKER_B=b, LOW_NATIVE_MARKER_BAD_CERT=bad)
            cmd = ["cargo", "test", "--locked", "--test", "native_autofill_marker",
                   "--", "--ignored", "--test-threads=1", "--nocapture"]
            if sys.platform == "linux":
                cmd = ["xvfb-run", "-a"] + cmd
            call(*cmd, env=env)
            if POSTS:
                raise AssertionError("marker test submitted a form")


if __name__ == "__main__":
    main()
