# Orbz ranking + master server. Build context: this folder (server/).
#   docker build -t orbz-server .
# The server speaks HTTPS only, so the image makes itself an internal certificate on first start (for a reverse proxy
# on the same private network to talk to; see deploy/docker-compose.yml) unless you mount your own, see docker/entrypoint.sh.
FROM python:3.12-slim-bookworm

RUN apt-get update \
 && apt-get install -y --no-install-recommends openssl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin orbz \
 && mkdir -p /data/tls /data/web /data/backups /backups /state && chown -R orbz:orbz /data /backups /state
# /backups and /state must exist in the image owned by the service user: Docker gives a new named volume the ownership of the
# folder it is mounted over, and a volume that starts out root-owned cannot be written by this non-root user (deploy/docker-compose.yml)

WORKDIR /app
COPY orbz_server ./orbz_server
COPY docker/entrypoint.sh docker/orbz-admin /usr/local/bin/
RUN chmod 0755 /usr/local/bin/entrypoint.sh /usr/local/bin/orbz-admin

ENV PYTHONUNBUFFERED=1 PYTHONDONTWRITEBYTECODE=1 ORBZ_DATA=/data
USER orbz
VOLUME ["/data"]
EXPOSE 8443/tcp 28002/udp

# /healthz answers "ok" over TLS; the certificate is the container's own, so it is not checked here (loopback only)
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD python -c "import ssl,sys,urllib.request as u; c=ssl.create_default_context(); c.check_hostname=False; c.verify_mode=ssl.CERT_NONE; sys.exit(0 if u.urlopen('https://127.0.0.1:8443/healthz', context=c, timeout=4).read().strip()==b'ok' else 1)"

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["serve"]
