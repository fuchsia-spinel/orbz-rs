"""Test helper for the Rust integration tests (crates/orbz/tests/nat_flow.rs): the real master/rank application behind a
PLAIN HTTP listener on loopback (the game's TLS client cannot be built in the test sandbox), with two accounts made.

`--log FILE` appends one line per rank request of the kinds listed in LOGGED (verb, then the reply) so a test can check what the
game posted. Prints one line  `READY <http port> <udp port> <host token> <client token>`  and serves until stdin closes.
Never use it outside tests: the real server has no plaintext listener.
"""
import sys
import threading
from http.server import ThreadingHTTPServer

sys.path.insert(0, __file__.rsplit("/", 1)[0])
sys.path.insert(0, __file__.rsplit("/", 2)[0])

from orbz_server.app import PATH_RANK            # noqa: E402
from orbz_server.httpd import Handler            # noqa: E402
from test_master import make_app                 # noqa: E402


LOGGED = ("result",)


def main():
    app = make_app(**({"nat_relay": False} if "--no-relay" in sys.argv else {}))
    if "--log" in sys.argv:
        logf = open(sys.argv[sys.argv.index("--log") + 1], "a", buffering=1)
        real = app.dispatch

        def dispatch(path, query, ip, token):
            out = real(path, query, ip, token)
            verb = query.split("^", 1)[0].strip().lower()
            if verb in LOGGED:
                logf.write("%s request=%s reply=%s\n" % (verb, query[:200], out[1][:100]))
            return out
        app.dispatch = dispatch
    toks = []
    for name in ("hostacct", "clientacct"):
        _, p, _ = app.dispatch(PATH_RANK, "create^%s^secret1^%s@example.org^21-6" % (name, name), "127.0.0.1", "")
        toks.append(p.split("^")[3])
    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    srv.app = app
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    print("READY %d %d %s %s" % (srv.server_address[1], app.verifier.port, toks[0], toks[1]), flush=True)
    sys.stdin.read()
    srv.shutdown()
    app.stop()


if __name__ == "__main__":
    main()
