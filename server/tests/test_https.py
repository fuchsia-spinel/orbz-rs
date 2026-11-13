"""End to end over real TLS sockets (certificates made with the openssl tool; skipped if it is missing)."""
import http.client
import io
import shutil
import socket
import ssl
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stdout

from helpers import MailStub
from orbz_server import cli, tlsutil
from orbz_server.app import App
from orbz_server.config import Config
from orbz_server.db import Database
from orbz_server.httpd import TlsServer
from orbz_server.master import open_udp_socket
from test_master import GameServer


@unittest.skipUnless(shutil.which("openssl"), "openssl command line tool not available")
class Https(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="orbz-tls-")
        cls.certs = tlsutil.make_dev_cert(cls.tmp, "localhost")
        cfg = Config(io_timeout=1.0, max_body=2000, creates_per_ip_per_hour=1000, login_fails_max=1000)
        cls.app = App(cfg, mailer=MailStub(), udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        cls.app.start()
        cls.srv = TlsServer(cls.app, tlsutil.make_context(cls.certs["cert"], cls.certs["key"]), "127.0.0.1", 0)
        cls.port = cls.srv.server_address[1]
        cls.t = threading.Thread(target=cls.srv.serve_forever, daemon=True)
        cls.t.start()
        cls.ctx = ssl.create_default_context(cafile=cls.certs["ca"])

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()
        cls.srv.server_close()
        cls.app.stop()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def post(self, path, query, token="", raw=None, headers=None, ctx=None):
        c = http.client.HTTPSConnection("localhost", self.port, context=ctx or self.ctx, timeout=5)
        h = {"Content-Type": "application/x-www-form-urlencoded"}
        if token:
            h["Authorization"] = "Bearer " + token
        h.update(headers or {})
        c.request("POST", path, raw if raw is not None else ("d=" + query).encode("utf-8"), h)
        r = c.getresponse()
        body = r.read().decode()
        hdrs = dict(r.getheaders())
        c.close()
        return r.status, body, hdrs

    @staticmethod
    def payload(body):
        lines = [l for l in body.splitlines() if l.startswith("Response: ")]
        return lines[0][10:] if lines else None

    # ---- transport
    def test_health_over_tls(self):
        c = http.client.HTTPSConnection("localhost", self.port, context=self.ctx, timeout=5)
        c.request("GET", "/healthz")
        r = c.getresponse()
        self.assertEqual((r.status, r.read()), (200, b"ok\n"))

    def get(self, target, method="GET"):
        c = http.client.HTTPSConnection("localhost", self.port, context=self.ctx, timeout=5)
        c.request(method, target)
        r = c.getresponse()
        body = r.read()
        hdrs = dict(r.getheaders())
        c.close()
        return r.status, hdrs, body

    def test_web_site_over_tls(self):
        st, h, body = self.get("/")
        self.assertEqual(st, 200)
        self.assertTrue(h["Content-Type"].startswith("text/html"))
        self.assertIn("default-src 'none'", h["Content-Security-Policy"])
        self.assertEqual(h["Content-Length"], str(len(body)))
        self.assertNotIn(b"<script", body.lower())
        st, h, body = self.get("/", "HEAD")
        self.assertEqual((st, body), (200, b""))
        self.assertGreater(int(h["Content-Length"]), 500)
        self.assertEqual(self.get("/ranks?page=zzz")[0], 400)
        self.assertEqual(self.get("/player/2147483647")[0], 404)
        self.assertEqual(self.get("/static/style.css")[1]["Content-Type"], "text/css; charset=utf-8")
        self.assertEqual(self.get("/", "DELETE")[0], 501)          # the stdlib handler has no DELETE at all

    def test_plain_http_is_refused(self):
        s = socket.create_connection(("127.0.0.1", self.port), timeout=3)
        s.sendall(b"POST /v2/rank HTTP/1.1\r\nHost: x\r\nContent-Length: 12\r\n\r\nd=ver^1^x^0^")
        try:
            data = s.recv(4096)
        except (ConnectionResetError, socket.timeout):
            data = b""
        s.close()
        self.assertNotIn(b"Response:", data)
        self.assertNotIn(b"HTTP/1.", data)

    def test_untrusted_certificate_is_rejected_by_default_client(self):
        with self.assertRaises(ssl.SSLError):
            self.post("/v2/rank", "ver^1", ctx=ssl.create_default_context())

    def test_hostname_is_checked(self):
        c = http.client.HTTPSConnection("127.0.0.2", self.port, context=self.ctx, timeout=3)
        with self.assertRaises((ssl.SSLError, OSError)):
            c.request("GET", "/healthz")
            c.getresponse()

    def test_old_tls_versions_are_refused(self):
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        ctx.load_verify_locations(self.certs["ca"])
        try:
            ctx.minimum_version = ssl.TLSVersion.MINIMUM_SUPPORTED
            ctx.maximum_version = ssl.TLSVersion.TLSv1_1
            ctx.set_ciphers("ALL:@SECLEVEL=0")
        except (ssl.SSLError, ValueError):
            self.skipTest("this OpenSSL cannot even offer TLS 1.1")
        with self.assertRaises(ssl.SSLError):
            self.post("/v2/rank", "ver^1", ctx=ctx)

    def test_negotiates_modern_tls(self):
        c = http.client.HTTPSConnection("localhost", self.port, context=self.ctx, timeout=5)
        c.connect()
        self.assertIn(c.sock.version(), ("TLSv1.2", "TLSv1.3"))
        c.close()

    def test_stalled_handshake_does_not_hold_the_server(self):
        s = socket.create_connection(("127.0.0.1", self.port), timeout=5)       # connects, never sends a ClientHello
        t0 = time.time()
        try:
            self.assertEqual(s.recv(10), b"")                                   # server hangs up after io_timeout
        except ConnectionResetError:
            pass
        self.assertLess(time.time() - t0, 4)
        s.close()
        self.assertEqual(self.post("/v2/rank", "ver^1^x^0")[0], 200)            # still serving

    # ---- HTTP hygiene
    def test_http_errors(self):
        self.assertEqual(self.post("/nope", "x")[0], 404)
        self.assertEqual(self.post("/v2/rank", "", raw=b"x=1")[0:2], (400, "Response: 0^2\r\n"))
        self.assertEqual(self.post("/v2/rank", "", raw=b"d=\xff\xfe")[0], 400)
        self.assertEqual(self.post("/v2/rank", "", raw=b"d=" + b"a" * 3000)[0], 413)
        c = http.client.HTTPSConnection("localhost", self.port, context=self.ctx, timeout=5)
        c.request("GET", "/v2/rank")
        self.assertEqual(c.getresponse().status, 404)

    def test_response_headers(self):
        st, body, h = self.post("/v2/rank", "ver^1^x^0")
        low = {k.lower(): v for k, v in h.items()}
        self.assertEqual(low["cache-control"], "no-store")
        self.assertIn("strict-transport-security", low)
        self.assertEqual(low["x-content-type-options"], "nosniff")
        self.assertEqual(low["content-length"], str(len(body.encode())))
        self.assertTrue(body.startswith("Response: ") and body.endswith("\r\n"))

    # ---- login gating
    def test_gating_and_full_flow(self):
        st, body, h = self.post("/v2/rank", "whoami")
        self.assertEqual((st, self.payload(body)), (401, "0^8"))
        self.assertIn("Bearer", {k.lower(): v for k, v in h.items()}["www-authenticate"])
        self.assertEqual(self.post("/v2/master", "types")[0], 401)
        self.assertEqual(self.post("/v2/master", "types", token="bogus")[0], 401)

        st, body, _ = self.post("/v2/rank", "create^tlsplayer^pw-with-%-and-+&=chars^t@example.org^21-6")
        f = self.payload(body).split("^")
        self.assertEqual((st, f[0]), (200, "1"))
        tok = f[3]
        st, body, _ = self.post("/v2/rank", "whoami", token=tok)
        self.assertEqual(self.payload(body).split("^")[:3], ["1", f[1], "tlsplayer"])
        # the password with URL metacharacters was taken literally
        st, body, _ = self.post("/v2/rank", "validate^tlsplayer^pw-with-%-and-+&=chars")
        self.assertEqual(self.payload(body).split("^")[0], "1")
        st, body, _ = self.post("/v2/master", "types", token=tok)
        self.assertEqual((st, self.payload(body)), (200, "1^0^0"))
        self.post("/v2/rank", "logout", token=tok)
        self.assertEqual(self.post("/v2/master", "types", token=tok)[0], 401)

    def test_token_in_url_or_body_is_not_accepted(self):
        _, body, _ = self.post("/v2/rank", "create^urlplayer^secret1^u@example.org^21-6")
        tok = self.payload(body).split("^")[3]
        self.assertEqual(self.post("/v2/rank?token=" + tok, "whoami")[0], 401)
        st, body, _ = self.post("/v2/rank", "whoami&token=" + tok)
        self.assertFalse(self.payload(body).startswith("1"))                    # parsed as an unknown verb, not as a login
        self.assertEqual(self.post("/v2/rank", "whoami", headers={"X-Token": tok})[0], 401)

    def test_master_register_and_list_over_tls(self):
        _, body, _ = self.post("/v2/rank", "create^hoster123^secret1^h@example.org^21-6")
        tok = self.payload(body).split("^")[3]
        gs = GameServer(("127.0.0.1", self.app.verifier.port))
        self.addCleanup(gs.close)
        st, body, _ = self.post("/v2/master", "heartbeat^%d" % gs.port, token=tok)
        self.assertEqual(self.payload(body), "1")
        for _ in range(60):
            if self.payload(self.post("/v2/master", "listed^%d" % gs.port, token=tok)[1]) == "1^1":
                break
            time.sleep(0.05)
        _, body, _ = self.post("/v2/master", "list^Orbz^Any", token=tok)
        self.assertIn("127.0.0.1^%d" % gs.port, self.payload(body))


    def test_request_exactly_as_the_rust_client_writes_it(self):
        """Byte layout produced by orbz-net's build_request (see its unit tests), including Connection: close."""
        body = b"d=create^rustclient^secret1^r@example.org^21-6"
        req = (b"POST /v2/rank HTTP/1.1\r\nHost: localhost:%d\r\nUser-Agent: Torque/1.0 (orbz-rs)\r\nAccept: */*\r\n"
               b"Connection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: %d\r\n\r\n"
               % (self.port, len(body))) + body
        raw = socket.create_connection(("127.0.0.1", self.port), timeout=5)
        s = self.ctx.wrap_socket(raw, server_hostname="localhost")
        s.sendall(req)
        data = b""
        while True:
            chunk = s.recv(4096)
            if not chunk:
                break
            data += chunk
        s.close()
        head, _, rest = data.partition(b"\r\n\r\n")
        self.assertTrue(head.startswith(b"HTTP/1.1 200"), head)
        self.assertTrue(rest.startswith(b"Response: 1^"), rest)
        self.assertTrue(rest.endswith(b"\r\n"))

    def test_parallel_logins(self):
        self.post("/v2/rank", "create^parallel1^secret1^p@example.org^21-6")
        out = []

        def go():
            out.append(self.payload(self.post("/v2/rank", "validate^parallel1^secret1")[1]).split("^")[0])

        ts = [threading.Thread(target=go) for _ in range(16)]
        [t.start() for t in ts]
        [t.join(30) for t in ts]
        self.assertEqual(out, ["1"] * 16)

    def test_logs_do_not_contain_credentials(self):
        with self.assertLogs("orbz_server.http", level="INFO") as cm:
            self.post("/v2/rank", "create^logcheck1^TopSecretPw^l@example.org^21-6")
            self.post("/v2/rank", "validate^logcheck1^TopSecretPw")
        text = "\n".join(cm.output)
        self.assertNotIn("TopSecretPw", text)
        self.assertNotIn("logcheck1", text)

    def test_check_command(self):
        self.post("/v2/rank", "create^checkuser1^secret1^c@example.org^21-6")
        out = io.StringIO()
        with redirect_stdout(out):
            rc = cli.main(["check", "--url", "https://localhost:%d" % self.port, "--ca", self.certs["ca"],
                           "--name", "checkuser1", "--password", "secret1"])
        self.assertEqual(rc, 0, out.getvalue())
        self.assertNotIn("FAIL", out.getvalue())


class StartupRules(unittest.TestCase):
    def test_refuses_to_start_without_certificate(self):
        self.assertEqual(cli.main(["serve"]), 2)

    def test_context_settings(self):
        if not shutil.which("openssl"):
            self.skipTest("openssl missing")
        d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, d, True)
        c = tlsutil.make_dev_cert(d)
        ctx = tlsutil.make_context(c["cert"], c["key"])
        self.assertEqual(ctx.minimum_version, ssl.TLSVersion.TLSv1_2)
        tlsutil.reload_context(ctx, c["cert"], c["key"])


if __name__ == "__main__":
    unittest.main()


@unittest.skipUnless(shutil.which("openssl"), "openssl command line tool not available")
class ProxyHeader(unittest.TestCase):
    """Behind the reverse proxy (deploy/docker-compose.yml) the player's address comes from X-Forwarded-For, and only when asked to."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="orbz-proxy-")
        self.certs = tlsutil.make_dev_cert(self.tmp, "localhost")
        self.ctx = ssl.create_default_context(cafile=self.certs["ca"])
        self.servers = []

    def tearDown(self):
        for srv, app in self.servers:
            srv.shutdown()
            srv.server_close()
            app.stop()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def start(self, **cfg):
        app = App(Config(**cfg), mailer=MailStub(), udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        app.start()
        srv = TlsServer(app, tlsutil.make_context(self.certs["cert"], self.certs["key"]), "127.0.0.1", 0)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        self.servers.append((srv, app))
        return srv.server_address[1]

    def call(self, port, path, query, token="", xff=None):
        c = http.client.HTTPSConnection("localhost", port, context=self.ctx, timeout=5)
        h = {"Content-Type": "application/x-www-form-urlencoded"}
        if token:
            h["Authorization"] = "Bearer " + token
        if xff:
            h["X-Forwarded-For"] = xff
        c.request("POST", path, ("d=" + query).encode(), h)
        body = c.getresponse().read().decode()
        c.close()
        return [l for l in body.splitlines() if l.startswith("Response: ")][0][10:]

    def seen_address(self, port, xff):
        self.n = getattr(self, "n", 0) + 1
        tok = self.call(port, "/v2/rank", "create^proxyuser%d^secret1^p%d@example.org^21-6" % (self.n, self.n)).split("^")[3]
        return self.call(port, "/v2/master", "natinfo", tok, xff).split("^")[2]

    def test_forwarded_address_is_used_only_when_trusted(self):
        trusting = self.start(trust_proxy_header="X-Forwarded-For")
        self.assertEqual(self.seen_address(trusting, "203.0.113.9, 10.0.0.2"), "203.0.113.9")
        self.assertEqual(self.seen_address(trusting, None), "127.0.0.1")
        plain = self.start()
        self.assertEqual(self.seen_address(plain, "203.0.113.9"), "127.0.0.1")
