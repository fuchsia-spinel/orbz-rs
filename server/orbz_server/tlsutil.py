"""TLS server context and a helper that makes a throw-away certificate for development."""
import os
import shutil
import ssl
import subprocess
import tempfile


def make_context(cert, key):
    if not cert or not key:
        raise ValueError("tls_cert and tls_key are required: the server speaks HTTPS only")
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.minimum_version = ssl.TLSVersion.TLSv1_2
    ctx.options |= ssl.OP_NO_COMPRESSION | ssl.OP_NO_RENEGOTIATION
    ctx.set_ciphers("ECDHE+AESGCM:ECDHE+CHACHA20")        # TLS 1.2 suites; TLS 1.3 suites are not configurable here
    ctx.load_cert_chain(cert, key)
    return ctx


def reload_context(ctx, cert, key):
    """Pick up a renewed certificate (e.g. after certbot) without restarting: affects new connections."""
    ctx.load_cert_chain(cert, key)


def make_dev_cert(out_dir, host="localhost", days=30):
    """Write ca.pem, server.pem, server.key into out_dir using the `openssl` command line tool.
    The CA is what you hand the game with --ca-file. Development only: use a real certificate in production."""
    openssl = shutil.which("openssl")
    if not openssl:
        raise RuntimeError("the openssl command line tool is required for dev certificates")
    os.makedirs(out_dir, exist_ok=True)
    sans = ["DNS:" + host] if not host.replace(".", "").isdigit() else ["IP:" + host]
    if host != "localhost":
        sans.append("DNS:localhost")
    sans.append("IP:127.0.0.1")
    with tempfile.TemporaryDirectory() as t:
        ext = os.path.join(t, "ext.cnf")
        with open(ext, "w") as fh:
            fh.write("basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=serverAuth\n"
                     "subjectAltName=" + ",".join(sans) + "\n")
        ca_key, ca_pem = os.path.join(out_dir, "ca.key"), os.path.join(out_dir, "ca.pem")
        key, csr, pem = os.path.join(out_dir, "server.key"), os.path.join(t, "s.csr"), os.path.join(out_dir, "server.pem")
        run = lambda *a: subprocess.run([openssl] + list(a), check=True, capture_output=True)
        run("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", ca_key,
            "-out", ca_pem, "-days", str(days), "-subj", "/CN=Orbz dev CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
        run("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", key, "-out", csr,
            "-subj", "/CN=" + host)
        run("x509", "-req", "-in", csr, "-CA", ca_pem, "-CAkey", ca_key, "-CAcreateserial", "-out", pem, "-days", str(days),
            "-extfile", ext)
    for p in (ca_key, key):
        os.chmod(p, 0o600)
    return {"ca": ca_pem, "cert": pem, "key": key}
