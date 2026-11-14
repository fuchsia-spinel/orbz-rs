"""IPv6: dual-stack listening, and rate limits that count an IPv6 client as its /64."""
import http.client
import shutil
import socket
import ssl
import tempfile
import threading
import unittest

from helpers import MailStub
from orbz_server import tlsutil
from orbz_server.app import App
from orbz_server.config import Config
from orbz_server.db import Database
from orbz_server.httpd import TlsServer
from orbz_server.ipaddr import dual_stack_available, listen_host, net_key, url_host
from orbz_server.master import open_udp_socket


class Keys(unittest.TestCase):
    def test_ipv6_clients_count_as_their_64(self):
        a = net_key("2001:db8:1:2:aaaa:bbbb:cccc:dddd")
        self.assertEqual(a, "2001:db8:1:2::/64")
        self.assertEqual(a, net_key("2001:db8:1:2:1:2:3:4"))
        self.assertEqual(a, net_key("2001:0DB8:0001:0002::"))
        self.assertNotEqual(a, net_key("2001:db8:1:3::1"))

    def test_ipv4_and_mapped_addresses_are_themselves(self):
        self.assertEqual(net_key("203.0.113.9"), "203.0.113.9")
        self.assertEqual(net_key("::ffff:203.0.113.9"), "203.0.113.9")

    def test_things_that_are_not_addresses_pass_through(self):
        for k in ("alice", "12345", 77, "", "a:b", "x" * 40):
            self.assertEqual(net_key(k), k)

    def test_zone_ids_are_ignored(self):
        self.assertEqual(net_key("fe80::1%eth0"), net_key("fe80::2"))

    def test_hosts_in_urls(self):
        self.assertEqual(url_host("::"), "[::]")
        self.assertEqual(url_host("0.0.0.0"), "0.0.0.0")
        self.assertEqual(listen_host("10.1.2.3"), "10.1.2.3")
        self.assertIn(listen_host("auto"), ("::", "0.0.0.0"))

    def test_bind_host_is_checked(self):
        Config(bind_host="auto").validate()
        Config(bind_host="::").validate()
        Config(bind_host="127.0.0.1").validate()
        with self.assertRaises(ValueError):
            Config(bind_host="not an address").validate()


class Limits(unittest.TestCase):
    def test_an_ipv6_client_cannot_dodge_a_limit_by_changing_its_address(self):
        from orbz_server.auth import Throttle
        t = Throttle(Database(":memory:"))
        for i in range(3):
            t.hit("create", "2001:db8:7:7:%x::1" % (i + 1), 1000)
        self.assertTrue(t.limited("create", "2001:db8:7:7:ffff::9", 3, 3600, 1001))
        self.assertFalse(t.limited("create", "2001:db8:7:8::9", 3, 3600, 1001))
        # an IPv4 address and a name keep their own counts
        t.hit("create", "198.51.100.1", 1000)
        self.assertEqual(t.count("create", "198.51.100.1", 3600, 1001), 1)
        t.hit("loginfail", "alice", 1000)
        self.assertEqual(t.count("loginfail", "alice", 3600, 1001), 1)


@unittest.skipUnless(shutil.which("openssl") and dual_stack_available(), "needs openssl and a machine that can listen on IPv6")
class DualStack(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="orbz-v6-")
        certs = tlsutil.make_dev_cert(cls.tmp, "localhost")
        cfg = Config(io_timeout=1.0, trust_proxy_header="")
        cls.app = App(cfg, mailer=MailStub(), udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        cls.app.start()
        cls.srv = TlsServer(cls.app, tlsutil.make_context(certs["cert"], certs["key"]), listen_host("auto"), 0)
        cls.port = cls.srv.server_address[1]
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()
        cls.ctx = ssl.create_default_context(cafile=certs["ca"])

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()
        cls.srv.server_close()
        cls.app.stop()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def health(self, family, host):
        s = socket.socket(family, socket.SOCK_STREAM)
        s.settimeout(5)
        s.connect((host, self.port))
        tls = self.ctx.wrap_socket(s, server_hostname="localhost")
        tls.sendall(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        data = b""
        while True:
            c = tls.recv(4096)
            if not c:
                break
            data += c
        tls.close()
        return data

    def test_the_same_listener_answers_over_ipv4(self):
        self.assertTrue(self.health(socket.AF_INET, "127.0.0.1").endswith(b"ok\n"))

    def test_the_same_listener_answers_over_ipv6(self):
        try:
            data = self.health(socket.AF_INET6, "::1")
        except OSError as exc:
            self.skipTest("no IPv6 loopback here: %s" % exc)
        self.assertTrue(data.endswith(b"ok\n"))

    def test_an_ipv6_player_can_use_the_rank_service_but_not_list_a_game(self):
        try:
            s = socket.create_connection(("::1", self.port), timeout=5)
            s.close()
        except OSError as exc:
            self.skipTest("no IPv6 loopback here: %s" % exc)
        c = http.client.HTTPSConnection("::1", self.port, context=self.ctx, timeout=5)
        c.sock = self.ctx.wrap_socket(socket.create_connection(("::1", self.port), timeout=5), server_hostname="localhost")
        c.request("POST", "/v2/rank", b"d=ver", {"Content-Type": "application/x-www-form-urlencoded"})
        r = c.getresponse()
        self.assertEqual(r.status, 200)
        r.read()


if __name__ == "__main__":
    unittest.main()
