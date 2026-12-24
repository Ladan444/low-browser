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


def call(*args, timeout=45, stage="fixture subprocess", **kwargs):
    print(f"[native marker fixture] {stage}", flush=True)
    subprocess.run(args, check=True, timeout=timeout, stdin=subprocess.DEVNULL, **kwargs)


def windows_root_command(stage, command, cert_der, thumb):
    """Documented .NET X509Store API, independent of the PS Cert: provider.
    Never use a CurrentUser Root GUI prompt path; no TLS-error override.
    """
    if (sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise RuntimeError("machine root command is restricted to disposable Windows hosted CI")
    env = dict(os.environ, LOW_NATIVE_TEST_CA_DER=str(cert_der),
               LOW_NATIVE_TEST_CA_THUMB=thumb)
    setup = r"""
$ErrorActionPreference = 'Stop'
$thumb = $env:LOW_NATIVE_TEST_CA_THUMB
if ($thumb -notmatch '^[0-9A-F]{40}$') { throw 'invalid synthetic CA identity' }
$principal = [Security.Principal.WindowsPrincipal]::new(
    [Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'hosted Windows runner is not elevated'
}
$der = [IO.File]::ReadAllBytes($env:LOW_NATIVE_TEST_CA_DER)
$cert = [Security.Cryptography.X509Certificates.X509Certificate2]::new($der)
if ($cert.Thumbprint -ne $thumb -or $cert.HasPrivateKey) {
    throw 'synthetic CA input identity mismatch'
}
$store = [Security.Cryptography.X509Certificates.X509Store]::new(
    [Security.Cryptography.X509Certificates.StoreName]::Root,
    [Security.Cryptography.X509Certificates.StoreLocation]::LocalMachine)
try {
    $flags = ([Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite -bor [Security.Cryptography.X509Certificates.OpenFlags]::OpenExistingOnly)
    $store.Open($flags)
    function Find-SyntheticCA {
        $store.Certificates.Find(
            [Security.Cryptography.X509Certificates.X509FindType]::FindByThumbprint,
            $thumb, $false)
    }
    function Confirm-ExactCA($candidate) {
        if ($candidate.Thumbprint -ne $thumb -or
            [Convert]::ToBase64String($candidate.RawData) -ne [Convert]::ToBase64String($der)) {
            throw 'certificate store DER identity mismatch'
        }
    }
"""
    teardown = r"""
} finally {
    $store.Close()
    $cert.Dispose()
}
"""
    call("powershell.exe", "-NoProfile", "-NonInteractive", "-Command", setup + command + teardown,
         env=env, timeout=45, stage=stage)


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
    opts = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL, "timeout": 25,
            "stage": "create synthetic TLS certificate"}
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
        # GitHub-hosted Windows VMs run as Administrator with UAC disabled.
        # CurrentUser Root can invoke a desktop trust prompt; use the documented
        # LocalMachine Root X509Store only on this disposable hosted environment.
        # https://docs.github.com/en/actions/reference/runners/github-hosted-runners
        # https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.x509certificates.x509store
        der = ssl.PEM_cert_to_DER_cert(ca.read_text())
        cert_der = ca.with_suffix(".cer")
        cert_der.write_bytes(der)
        thumb = hashlib.sha1(der).hexdigest().upper()  # Windows store identity, not TLS verification.
        # A pre-existing certificate must never be removed, even on a CI VM.
        windows_root_command("Windows machine root preflight", r"""
if (@(Find-SyntheticCA).Count -ne 0) { throw 'synthetic CA unexpectedly already exists' }
""", cert_der, thumb)
        try:
            windows_root_command("Windows machine root import and verify", r"""
if (@(Find-SyntheticCA).Count -ne 0) { throw 'synthetic CA unexpectedly already exists' }
$store.Add($cert)
$found = @(Find-SyntheticCA)
if ($found.Count -ne 1) { throw 'certificate import identity mismatch' }
Confirm-ExactCA $found[0]
Write-Host 'synthetic CA installed and exact identity verified'
""", cert_der, thumb)
            yield
        finally:
            # Also remove a partially imported CA if import throws or times out.
            windows_root_command("Windows machine root exact cleanup", r"""
$found = @(Find-SyntheticCA)
foreach ($stored in $found) {
    Confirm-ExactCA $stored
    $store.Remove($stored)
}
if (@(Find-SyntheticCA).Count -ne 0) { throw 'synthetic CA still exists after cleanup' }
Write-Host 'synthetic CA removal verified'
""", cert_der, thumb)
    elif sys.platform == "linux":
        path = "/usr/local/share/ca-certificates/low-native-autofill-"+uuid.uuid4().hex+".crt"
        try:
            call("sudo", "-n", "install", "-m", "0644", str(ca), path, stage="Linux CA import")
            call("sudo", "-n", "update-ca-certificates", timeout=90, stage="Linux trust refresh")
            yield
        finally:
            call("sudo", "-n", "rm", "-f", path, stage="Linux exact CA cleanup")
            call("sudo", "-n", "update-ca-certificates", "--fresh", timeout=90, stage="Linux trust cleanup refresh")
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
                   "--", "--exact", "native_autofill_marker_gate", "--ignored", "--test-threads=1", "--nocapture"]
            if sys.platform == "linux":
                # Real OS Secret Service test only in a fresh D-Bus session
                # with disposable XDG paths. Never use an existing keyring.
                for name, child in (("XDG_DATA_HOME","data"),("XDG_CONFIG_HOME","config"),
                                    ("XDG_CACHE_HOME","cache"),("XDG_RUNTIME_DIR","runtime")):
                    path = root / ("keyring-"+child)
                    path.mkdir(mode=0o700)
                    env[name] = str(path)
                script = 'printf %s "low-synthetic-ci-vault-unlock" | gnome-keyring-daemon --unlock --components=secrets >/dev/null; exec xvfb-run -a "$@"'
                cmd = ["dbus-run-session", "--", "bash", "-euc", script, "low-native-autofill-fixture"] + cmd
            call(*cmd, env=env, timeout=420, stage="run native isolated marker and OS-store async adapter")
            if POSTS:
                raise AssertionError("marker test submitted a form")


if __name__ == "__main__":
    main()
