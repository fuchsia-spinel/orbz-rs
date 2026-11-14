"""HTTPS front end (TLS 1.2+ only, no plaintext listener).

POST /v2/rank    body  d=<query>   rank/account verbs
POST /v2/master  body  d=<query>   master verbs (login required)
GET  /healthz                      "ok"
GET  /, /ranks, /solo, /courses, /player/<id> ...   the public web site (web.py: HTML only, no JavaScript)

Authentication: `Authorization: Bearer <token>` with the token from `validate`/`create`.
Replies are one line `Response: <payload>`, the framing the game's HTTPObject script code already understands.
"""
import logging
import socket
import ssl
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from .app import PATH_MASTER, PATH_RANK

log = logging.getLogger("orbz_server.http")


def normalize_ip(ip):
    return ip[7:] if ip.lower().startswith("::ffff:") else ip


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "orbz"
    sys_version = ""
    # applied to the socket by StreamRequestHandler.setup(): slow clients cannot hold a thread forever
    timeout = 10

    def log_message(self, fmt, *args):          # we log our own, password-free lines
        pass

    def _client_ip(self):
        cfg = self.server.app.cfg
        if cfg.trust_proxy_header:
            v = self.headers.get(cfg.trust_proxy_header, "")
            if v:
                return normalize_ip(v.split(",")[0].strip())
        return normalize_ip(self.client_address[0])

    def _send(self, status, body, extra=()):
        data = body.encode("utf-8", "replace")
        self.send_response(status)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        self.send_header("Strict-Transport-Security", "max-age=31536000")
        self.send_header("X-Content-Type-Options", "nosniff")
        for k, v in extra:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)
        self.close_connection = True

    def _reply(self, status, payload, extra=()):
        self._send(status, "Response: %s\r\n" % payload, extra)

    def _web(self, method):
        web = self.server.app.web
        if web is None:
            return self._send(404, "not found\n")
        status, headers, body = web.handle(method, self.path, self._client_ip(), self.headers.get("If-None-Match", ""))
        self.send_response(status)
        for k, v in headers.items():
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        if method != "HEAD" and status != 304:
            self.wfile.write(body)
        self.close_connection = True

    def _admin(self, method, body=b""):
        admin = self.server.app.admin
        if admin is None:
            return self._send(404, "not found\n")
        status, headers, data = admin.handle(method, self.path, self._client_ip(), self.headers, body)
        self.send_response(status)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Connection", "close")
        self.end_headers()
        if method != "HEAD":
            self.wfile.write(data)
        self.close_connection = True

    @staticmethod
    def _is_admin(path):
        p = path.split("?", 1)[0]
        return p == "/admin" or p.startswith("/admin/")

    def do_GET(self):
        if self.path == "/healthz":
            self._send(200, "ok\n")
        elif self._is_admin(self.path):
            self._admin("GET")
        else:
            self._web("GET")

    def do_HEAD(self):
        if self._is_admin(self.path):
            self._admin("HEAD")         # answered like GET, without the body
        else:
            self._web("HEAD")

    def _drain(self, n):
        """Swallow an unwanted request body (bounded) so closing the socket does not reset the connection before the
        client has read our error reply."""
        left = min(n, 1 << 20)
        while left > 0:
            chunk = self.rfile.read(min(left, 65536))
            if not chunk:
                break
            left -= len(chunk)

    def do_POST(self):
        app = self.server.app
        path = self.path.split("?", 1)[0]
        if self.headers.get("Transfer-Encoding"):
            return self._send(411, "Content-Length required\n")
        try:
            n = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return self._send(411, "Content-Length required\n")
        if self._is_admin(path):
            from .adminweb import MAX_BODY
            if n < 0 or n > MAX_BODY:
                self._drain(n)
                return self._send(413, "too large\n")
            raw = self.rfile.read(n)
            if len(raw) != n:
                return self._send(400, "bad request\n")
            return self._admin("POST", raw)
        if path not in (PATH_RANK, PATH_MASTER):
            self._drain(n)
            return self._send(404, "not found\n")
        if n < 0 or n > app.cfg.max_body:
            self._drain(n)
            return self._send(413, "too large\n")
        raw = self.rfile.read(n)
        if len(raw) != n or not raw.startswith(b"d="):
            return self._reply(400, "0^2")
        try:
            # the game does not URL-encode its body: everything after "d=" is taken literally
            query = raw[2:].decode("utf-8").rstrip("\r\n\0")
        except UnicodeDecodeError:
            return self._reply(400, "0^2")
        token = ""
        auth = self.headers.get("Authorization", "")
        if auth[:7].lower() == "bearer ":
            token = auth[7:].strip()
        ip = self._client_ip()
        try:
            status, payload, verb = app.dispatch(path, query, ip, token)
        except Exception:
            log.exception("error handling request from %s", ip)
            return self._reply(500, "0^-1")
        if app.cfg.log_requests:
            log.info("%s %s %s -> %s", ip, path.rsplit("/", 1)[-1], verb, "ok" if payload.startswith("1") else payload[:6])
        extra = [("WWW-Authenticate", 'Bearer realm="orbz"')] if status == 401 else []
        self._reply(status, payload, extra)


class TlsServer(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64
    allow_reuse_address = True

    def __init__(self, app, ssl_ctx, host, port):
        self.app = app
        self.ssl_ctx = ssl_ctx
        self.address_family = socket.AF_INET6 if ":" in host else socket.AF_INET
        self._slots = threading.BoundedSemaphore(app.cfg.max_connections)
        super().__init__((host, port), Handler, bind_and_activate=False)
        if self.address_family == socket.AF_INET6:
            self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0)
        self.server_bind()
        self.server_activate()

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):      # shed load instead of queueing unboundedly
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except Exception:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()

    def finish_request(self, request, client_address):
        # TLS handshake in the worker thread (never in accept()), bounded by the I/O timeout
        request.settimeout(self.app.cfg.io_timeout)
        try:
            tls = self.ssl_ctx.wrap_socket(request, server_side=True)
        except (ssl.SSLError, OSError, EOFError) as exc:
            log.debug("TLS handshake with %s failed: %s", client_address[0], exc)
            return
        try:
            super().finish_request(tls, client_address)
        finally:
            try:
                tls.close()
            except OSError:
                pass

    def handle_error(self, request, client_address):
        log.debug("connection error from %s", client_address[0], exc_info=True)
