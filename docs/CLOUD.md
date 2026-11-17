# Running the server on a free cloud tier (Oracle Cloud or AWS)

Evaluated 2026-11-11. This is an *additional* way to host the server; the single-file SQLite setup in `server/README.md`
stays the default and nothing here changes it.

## Short answer

* **It runs as it is.** The server is one stdlib-only Python process and one SQLite file. Nothing in the code has to change
  for either cloud. What it takes is a small virtual machine with a public IPv4 address, two open ports (TCP 8443, UDP 28002),
  a host name with a certificate, and a backup job.
* **Oracle Cloud "Always Free" is the only one of the two that is free without an end date.** The AMD micro VM or the Arm
  A1 VM are both far larger than the server needs. Two things need handling: Oracle may reclaim an Always Free VM that looks
  idle (this server will look idle), and the account needs a credit card and a careful choice of home region.
* **AWS is a six-month trial, not a free tier.** Accounts opened since 15 July 2025 get $100 of credits (up to $200 by trying
  services) and the free plan ends after 6 months or when the credits run out, whichever is first; then the account closes
  unless you move to the paid plan. It is a fine place to try the server for a few months and an expensive place to leave it.
* **A $4-6 a month droplet (DigitalOcean) is probably the better choice than either free tier** if a few dollars a month is acceptable: see
  "A plain VPS instead" below.
* **A managed database is not worth adding.** The data is a few megabytes. SQLite on the VM's disk plus a nightly backup to
  object storage gives the same durability. A second storage back end would cost days of work and a non-stdlib driver (see the
  last section). If you still want one, MySQL/PostgreSQL-compatible services are the only reasonable targets, DynamoDB is not.

## What the server needs (measured)

Measured on this build machine with the real TLS server, the demo data set (15 players, 35 challenges, 5 courses) and eight
parallel clients opening a new TLS connection for every request:

| | measured | note |
|---|---|---|
| memory | 27 MB idle, 30 MB after 2,400 requests | a 1 GB VM is about 30 times more than needed |
| CPU per request | about 1 ms (a TLS handshake dominates; page, picture, `/healthz` all cost the same) | about 800 requests per second on one core here |
| CPU per login | about 35 ms (scrypt) | about 0.3 s on a 1/8-core micro VM |
| disk | the database file is a few MB for thousands of scores; 25 course pictures about 400 KB | |
| traffic | a request is a few KB; the website pages 4-14 KB | the NAT relay (below) is the only large source |

| requirement | why |
|---|---|
| public IPv4 address | players reach the server and each other over IPv4 (the UDP master and the NAT broker are IPv4 only) |
| TCP 8443 (configurable) | HTTPS only: game rank/master requests and the website. There is no plain-HTTP listener |
| UDP 28002 (configurable) | master verification of listed game servers and the NAT broker (bind, punch, relay) |
| a host name and a certificate | the game checks the certificate chain and the name. Let's Encrypt works; without a name use a private CA (`gen-cert`, then `ca-file =` in the player's `orbz.cfg`) |
| Python 3.12+ | stdlib only. CI runs the test suite on 3.12 and 3.13; older versions are not tested, and neither is aarch64 |
| a writable data folder | `db_path`; WAL mode (three files), owner-only permissions |

## Oracle Cloud Always Free

From Oracle's documentation ([Free Tier](https://docs.oracle.com/en-us/iaas/Content/FreeTier/freetier.htm),
[Always Free resources](https://docs.oracle.com/iaas/Content/FreeTier/freetier_topic-Always_Free_Resources.htm)):

* Compute: up to two AMD micro VMs (1/8 OCPU with burst, 1 GB, up to 50 Mbps to the internet) **or** Arm A1 capacity of
  2 OCPUs and 12 GB in total (1,500 OCPU-hours and 9,000 GB-hours a month). The A1 allowance was larger in the past; the
  documentation now says 2 OCPUs and 12 GB.
* 200 GB of boot/block volume, 5 volume backups, **10 TB of outbound data a month**, 20 GB of object storage once the trial is over.
* Always Free compute must be created in your **home region**, chosen at sign-up.
* The 30-day trial ($300 credit) is separate; the Always Free resources continue after it.
* **Idle reclamation:** Oracle may reclaim an Always Free instance if, over seven days, the 95th-percentile CPU and the network
  use are both under 20% (and memory under 20% for A1). A community game server idles at close to 0% CPU, so it matches.
* "Out of host capacity" errors are common for A1 shapes; the documentation suggests another availability domain, waiting, or
  upgrading to Pay As You Go, where Always Free resources stay free and only usage above them is billed.

What it takes:

1. Create the account (credit card for verification; pick the home region with care, it cannot be changed).
2. Create one VM (the micro shape is enough; A1 gives more headroom if capacity is available) with a public IPv4 address.
3. Open **both** firewalls: the VCN security list (ingress TCP 8443, UDP 28002, TCP 80 only while issuing a certificate) and the
   VM's own firewall. Oracle's Ubuntu images ship iptables rules that only allow SSH, so the ports stay closed until you add
   rules there too and make them persistent. This is the most common reason "it doesn't work" on Oracle; I did not run it here.
4. Give the VM a host name (a DNS A record, or a free dynamic-DNS name) and get a certificate (certbot; the existing
   `deploy/orbz-server.service` reloads it on SIGHUP).
5. Install the server (copy `server/`), create the `orbz` user, enable the unit, set `tls_cert`, `tls_key`, `db_path`, `public_url`.
6. For the website pictures run `python -m orbz_server web-assets <game folder>` **on your own computer** (that is where the game
   is) and copy the resulting `data/web` folder to the VM. The VM never needs the game.
7. Schedule `python -m orbz_server backup /var/backups/orbz.sqlite` and copy the file off the VM (Object Storage, or your own computer).
8. Deal with idle reclamation: upgrading the account to Pay As You Go keeps the free resources free and removes the capacity
   problem. Whether it also exempts instances from reclamation is **not stated on the pages above**; check Oracle's current
   terms before relying on it. Do not run busy loops to fake load.

Settings for a micro VM (50 Mbps): `"nat_max_sessions": 100` (the relay limit is 256 kbps per session, so 100 sessions is 25.6 Mbps
at most), `"max_connections": 128`. Defaults are fine on A1.

## AWS Free Tier

From AWS's pages ([announcement](https://aws.amazon.com/about-aws/whats-new/2025/07/aws-free-tier-credits-month-free-plan),
[free tier](https://aws.amazon.com/free/), [EC2 free-tier types](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-free-tier-usage.html)):

* Accounts created on or after 15 July 2025: $100 credit at sign-up plus up to $100 for trying services. The free plan ends
  after 6 months or when the credits run out; the account then closes unless you upgrade. You cannot scale beyond the credits on the free plan.
* Eligible EC2 types on those accounts: t3.micro, t3.small, t4g.micro, t4g.small (Arm), c7i-flex.large, m7i-flex.large.
* "Always free" services (30+) continue on both plans, within monthly limits; the pages I could read do not list them.

What it takes: the same as above on a `t3.micro` or `t4g.small` (security group: TCP 8443, UDP 28002; an Elastic IP; Let's Encrypt),
and a decision at month six.

Costs that matter, **from my own knowledge, not from the pages above**, so check the pricing calculator before relying on them:
a public IPv4 address has been billed by the hour (about $3.65 a month) since 2024, so the address eats credits even when the VM is off;
after the credits a `t3.micro` is roughly $8 a month and a `t4g.small` roughly $12; outbound traffic has a 100 GB monthly allowance.

**The NAT relay and egress.** When two players' routers cannot be punched the master relays their game packets (limit 256 kbps per
session). One session relayed around the clock is about 83 GB a month. Against a 100 GB allowance that is a problem after a couple of busy sessions;
against Oracle's 10 TB it is not. On AWS set `"nat_relay": false` (players whose routers cannot be punched then cannot join each other) or lower
`nat_relay_kbps`.

## A plain VPS instead (DigitalOcean's cheapest droplet)

From DigitalOcean's [pricing page](https://digitalocean.com/pricing/droplets): the cheapest Basic droplet is **$4 a month: 1 vCPU, 512 MiB, 10 GiB SSD, 500 GiB
outbound transfer** (inbound free), with a public IPv4 address included; the next step, 1 GiB / 25 GiB disk, starts at $6 (from their
[2022 announcement](https://www.digitalocean.com/blog/new-4-dollar-droplet-updated-pricing?refcode=e66deae78e0e)). Backups are 20% of the droplet price weekly
(about $0.80) or 30% daily (about $1.20), per the pricing page.

Measured against what this server needs: 512 MiB is about 17 times its 30 MB, a full 1 vCPU is eight times a micro VM's burst baseline, and 500 GiB of
transfer covers about six relayed sessions running around the clock (83 GB each a month), where AWS's 100 GB would not. Compared with the free tiers it
has no end date (AWS), no idle reclamation and no capacity errors (Oracle), a single firewall to configure (their cloud firewall, or ufw), and a price that
does not change. The cost is $48 a year ($72 for the 1 GiB droplet, which is the more comfortable choice: the 10 GiB disk is mostly the operating system).
It is still one machine: keep the nightly `backup` and copy it off the droplet. The setup steps are the Oracle ones above, minus the capacity and idle problems.
I have not run the server on a droplet and the overage price per extra GiB is not on the page I could read.

**Recommendation:** use a droplet if reliability and low effort matter more than $4-6 a month; try Oracle Always Free first only if it must cost nothing,
and expect to deal with reclamation; use AWS only as a trial.

## Side by side

| | Oracle Always Free | AWS free plan |
|---|---|---|
| ends | no end date (while the account is in good standing) | 6 months or when credits run out |
| after that | free | account closes, or paid plan at roughly $10-15 a month |
| VM | 2 micro (1 GB) or A1 2 OCPU/12 GB | t3/t4g micro/small |
| internet traffic | 10 TB a month | 100 GB a month (my knowledge) |
| UDP and fixed IP | yes | yes (Elastic IP is billed) |
| main risks | idle reclamation, capacity errors on A1, firewall in two places, sign-up checks | the end date, IPv4 charge, relay traffic |
| code changes | none | none |

## Docker + reverse proxy on a DigitalOcean droplet (`server/Dockerfile`, `server/deploy/`)

One `docker compose up` gives the server and a Caddy reverse proxy that gets and renews a Let's Encrypt certificate by itself, so there is
no certbot, systemd unit or Python install to look after.

    internet --TCP 443 (IPv4 + IPv6)--> caddy (host network, Let's Encrypt cert) --TLS to 127.0.0.1:8443--> orbz-server (published on loopback only)
    internet --UDP 28002 (IPv4)-----------------------------------------------------------------------> orbz-server (game server checks, NAT help)

* The server still has no plain-HTTP listener, so the proxy talks TLS to it too: on first start the container makes an internal CA and
  certificate (`/data/tls`, 10 years, name `orbz`) and Caddy trusts exactly that CA (`tls_trust_pool`, `tls_server_name orbz`).
* **IPv6.** Caddy runs with `network_mode: host` (Linux), so it listens on the droplet's IPv4 *and* IPv6 addresses itself and sees every visitor's
  real address; Docker's own port publishing would show IPv6 visitors as its gateway address, which would break the per-address limits. Give the
  droplet an IPv6 address (DigitalOcean: tick "IPv6" when creating it or under Networking), add an `AAAA` record next to the `A` record and open
  TCP 80/443 for IPv6 in the firewall. The server itself listens dual-stack (`bind_host: "auto"`: `::` with IPv4 as well, IPv4 only if the machine has no IPv6)
  and counts an IPv6 visitor as its whole /64 for the login, creation and page limits, since one household owns billions of addresses in it.
  **The game protocol stays IPv4:** the game's UDP game-server traffic and the master's "which address is this host" checks are IPv4-only, so the master
  refuses to list a host that connects over IPv6 (`":" in ctx.ip`); IPv6 is for the website, ranks and logins. Tests: `server/tests/test_ipv6.py`
  (the dual-stack listener test is skipped on machines without IPv6, as this build machine is, so it has not run here).
* Caddy sets `X-Forwarded-For` to the real client address, replacing what the client sent, and the server is told to use it
  (`trust_proxy_header`, set by the image's first-start config; the server's port is bound to 127.0.0.1, so only processes on the droplet can reach it).
  Test: `ProxyHeader` in `server/tests/test_https.py`.
* **UDP is not proxied.** The master talks UDP to the players' game servers (verification probes, NAT bind/punch), so UDP 28002 is published
  straight from the container (`28002:28002/udp`), IPv4 only.
* The game's `orbz.cfg` is `server = https://<DOMAIN>` (port 443 is the default for https).

Steps:

1. Create a droplet (Ubuntu LTS; a 1 GiB / $6 one is comfortable, the $4 / 512 MiB one fits the server, Caddy and Docker's daemon but has little left over, so add a swap file)
   and an `A` record `<DOMAIN>` -> the droplet's IPv4 address.
2. **Cloud Firewall** (Networking > Firewalls, free): inbound TCP 22 (ideally only from your address), TCP 80, TCP 443 (IPv4 and IPv6), UDP 28002. Use this rather than `ufw`: Docker
   publishes ports by writing its own iptables rules, which `ufw` does not filter. Only those three ports are published.
3. On the droplet: `curl -fsSL https://get.docker.com | sh`, then `git clone <your repo> && cd orbz-rs/server/deploy`.
4. `cp .env.example .env`, set `DOMAIN` and `ACME_EMAIL`, then `docker compose up -d --build`. The first certificate takes under a minute once DNS resolves
   (port 80 must be reachable for it). `docker compose logs -f` shows both services.
5. Check from your own computer: `python -m orbz_server check --url https://<DOMAIN> --name <a test player>` (creates nothing; it logs in), or open `https://<DOMAIN>/` in a browser.
6. **The admin page.** `docker compose logs orbz | grep "setup code"` prints a one-time setup code; open `https://<DOMAIN>/admin`, enter it with the administrator's user name, e-mail address and a long unique password (12+ characters). There is no second factor, so the password is the only protection; if you always manage the server from the same address, uncomment the `@admin_outsiders` lines in `deploy/Caddyfile` and `docker compose restart caddy` to hide `/admin` from everyone else. Forgotten password: `docker compose exec orbz orbz-admin admin-web reset`.

Day to day (all from `server/deploy`):

    docker compose exec orbz orbz-admin admin players list              # any `admin ...` command
    docker compose exec orbz orbz-admin backup /data/backups/orbz-$(date +%a).sqlite
    docker compose cp orbz:/data/backups ./backups                        # then copy off the droplet; also consider DigitalOcean's droplet backups
    docker compose cp ./web/. orbz:/data/web/                             # website pictures made with `web-assets` on your own computer (below)
    docker compose restart orbz                                           # the site reads the pictures when it starts
    docker compose exec orbz orbz-admin config set web_download_url https://example.com/orbz.zip   # any setting, checked before it is saved; then restart orbz
    sh update.sh                                                          # update with a backup first and an automatic rollback (below)

**Adding courses (high-score boards).** With `COURSES_MODE=strict` (the default) scores are accepted only for courses on the server's verified list, and a course is
identified by a digest of its mission file plus every terrain, interior, shape and script it uses, so the server needs those files once to compute it. Do it from the
same files your players have (the base game, plus each course pack on top):

    docker compose exec orbz mkdir -p /data/courses                             # only needed on images built before this was added to the entrypoint
    docker compose cp /path/to/Orbz orbz:/data/courses/Orbz                     # the folder that contains fps/
    docker compose cp /path/to/coursepackv6 orbz:/data/courses/pack
    docker compose exec orbz orbz-admin admin courses import /data/courses/Orbz --extra /data/courses/pack
    docker compose exec orbz orbz-admin admin courses list                      # check the names and counts
    # the files are not needed afterwards (docker cp wrote them as root and the server's user has no privileges, so remove them from a throwaway container;
    # the volume is called <project>_orbz-data, see `docker volume ls`; not run here):
    docker run --rm -v orbz_orbz-data:/data alpine rm -rf /data/courses

`import` adds every mission that has a MissionInfo block and skips (and reports) any whose files are missing. Run it again after adding another pack; existing courses are kept.
A course that a player's files change (a modded copy) has a different digest and so a board of its own; it is not on the list until you import it. Alternatively set
`courses_mode` to `learn` for a while (edit `/data/orbz-server.json`, see below): the first score for an unknown digest then creates a *waiting* course, and the admin page's
Courses list (or `admin courses approve <digest>`) turns it into a verified one. Leave `learn` on and anybody can create boards, so switch back to `strict` once you have what you want.
Not verified here: the digest of a real course pack against your running game on your machine beyond the checks in the Python and end-to-end tests; if a board stays empty
for a course you imported, compare `admin courses list` with the course's digest in the game's log.

**Website pictures (course thumbnails, logo, medals) and the Solo challenge names.** The game's artwork is not part of this package, so the site shows plain boxes until you
make the pictures from your own copy of the game. Do it on the computer that has the game and this folder (it needs `crates/orbz/scripts`, which holds the challenge list the
original ships only compiled), then copy the result to the droplet:

    cd orbz-rs/server
    pip install pillow            # optional: shrinks the 61 course pictures from 1024x768 to thumbnails (without it they are copied as they are)
    python -m orbz_server web-assets "C:\path\to\Orbz" --extra "C:\path\to\coursepackv6" --out web
    # then copy the folder `web` to the droplet (scp -r web root@<droplet>:~/web), and on the droplet:
    docker compose cp ~/web/. orbz:/data/web/ && docker compose restart orbz

Not run against your real files here (the tests use small stand-ins), so read the `note:` lines it prints: they name any picture it could not find.

Settings live in `/data/orbz-server.json` inside the `orbz-data` volume (written on first start from `.env`; every key is in `server/orbz-server.example.json`
and `server/orbz_server/config.py`). The slim image has no editor: `docker compose cp orbz:/data/orbz-server.json .`, edit, `docker compose cp orbz-server.json orbz:/data/`,
`docker compose restart orbz`. Keep the `caddy-data` volume: it holds the certificate, and Let's Encrypt limits how often one can be requested.

Not run here: there is no Docker daemon in the build environment, so the image has **not been built and Caddy has not run**. What was checked: the entrypoint script
(first start, config and certificate creation, health check against the running server), `docker compose config` accepting the compose file, and the
forwarded-address behaviour in the Python tests. Expect to fix small things on first contact (a Caddy option name, a volume permission); the logs will say which.

## Backups, monitoring, alerts and updates (the `backup`, `monitor` services and `update.sh`)

All three are part of `docker compose up`; settings are in `.env` (see `.env.example`).

**Scheduled backups.** The `backup` service runs `backup-schedule`: every night at `BACKUP_HOUR` (UTC, default 3) it writes a consistent copy of the database
with SQLite's online backup (safe while the server writes; checked, flushed, renamed into place, owner-only) to the `orbz-backups` volume, keeps the newest
`BACKUP_KEEP` daily files (14) and `BACKUP_KEEP_WEEKLY` Sunday files (8), and raises an alert if a backup fails. By hand: `docker compose exec orbz orbz-admin backup /data/backups/now.sqlite`.
Restore: stop the server, put a file at `db_path` (`/data/orbz.sqlite`), start it. The volume lives on the same disk as the data, so also copy it off the droplet
(`docker compose cp backup:/backups ./backups`, or the provider's object storage) or enable the droplet's own backups; this is the part no script here can do for you.
Without Docker: `python3 -m orbz_server --config my.json backup-schedule --dir /var/backups/orbz` as a service, or the one-line `backup` in a cron job.

If a `backup` or `monitor` volume was created by an earlier version of the image (root-owned, so "Permission denied" on `/backups` or `/state`), fix it once:
`docker compose run --rm --no-deps -u root --entrypoint chown backup -R 10001:10001 /backups` and the same with `monitor` and `/state`.

**Monitoring and alerts.** The `monitor` service checks every minute: the public site over TLS (and how many days the certificate has left, alerting under 14),
the server on its internal address, free disk space (under 10 %), and the age of the newest backup (over 36 h). A problem alerts after 3 failed rounds in a row, repeats
every 12 hours while it lasts, and sends one "recovered" message. Where alerts go (any combination; with none, they are only in `docker compose logs monitor backup`):
* `ALERT_WEBHOOK`: a Slack or Discord incoming-webhook URL (`ALERT_WEBHOOK_FORMAT=json`), or an ntfy topic URL (`plain`);
* `ALERT_EMAIL` with the `SMTP_*` settings;
* `HEARTBEAT_URL`: a dead-man's-switch such as healthchecks.io, pinged after every good round (and `/fail` after a bad one). This is the one that also tells you when the
  whole droplet is down, which nothing running on that droplet can report.
Test the path: `docker compose exec orbz orbz-admin alert "test" "hello"`.

**Automatic updates.** `deploy/update.sh` (run by hand, or daily by `orbz-update.timer`) takes a backup, updates, waits up to `UPDATE_WAIT_SECONDS` (180) for the server to report healthy and
otherwise puts the previous images back and alerts you; it alerts on success as well. Two modes:
* `ORBZ_IMAGE` empty (default): the image is built from this folder; the script runs `git pull --ff-only` (if it is a git checkout) and rebuilds with fresh base images.
* `ORBZ_IMAGE=ghcr.io/<you>/orbz-server:latest`: pulls that published image (and `caddy:2`). The CI workflow's `image` job builds and pushes it (linux/amd64 and arm64;
  tags `latest`, the version tag and the commit) to GitHub's container registry on every push to `main`/`master` and on version tags; make the package public, or `docker login ghcr.io` on the droplet.
  Pin a version tag instead of `latest` if you want to choose when to update.
**Setting up the image publishing.** Nothing to configure in the workflow: the `image` job in `.github/workflows/ci.yml` signs in to GitHub's container registry with the
run's own token (`packages: write` is set in the job). Steps:
1. Push to `main` (or push a tag like `v0.3.0`); once the tests and the `docker` job pass, the `image` job builds the amd64 and arm64 image and pushes
   `ghcr.io/<your github user or organisation, lower case>/orbz-server` with the tags `latest`, the version and the commit. If the job is denied, open the repository's
   Settings > Actions > General > Workflow permissions and allow read and write (organisations can forbid package writes there).
2. First run only: on GitHub open your profile (or organisation) > Packages > `orbz-server` > Package settings. Under "Change visibility" make it public so the droplet
   can pull it without a login (otherwise run `docker login ghcr.io` on the droplet with a personal access token that has `read:packages`). Also under "Manage Actions access"
   make sure the repository is listed with write access, so later runs may overwrite the package.
3. On the droplet set `ORBZ_IMAGE=ghcr.io/<owner>/orbz-server:latest` in `.env` (or a version tag to pin) and run `sh update.sh`; from then on the timer pulls instead of building.
   All three server services (`orbz`, `backup`, `monitor`) read `ORBZ_IMAGE`; `docker compose up -d` starts whatever image of that name is on the droplet (it only builds from the folder when none is there, or with `--build`).

Install the timer: `sudo cp orbz-update.service orbz-update.timer /etc/systemd/system/` (edit the paths in the service), `sudo systemctl enable --now orbz-update.timer`.
Rollback means "previous image, same data": a release that changes the database layout in a way old code cannot read is the case this cannot repair, which is what the backup taken
first is for.

Tested here: the retention, scheduling, alert state machine (fail-after, repeat, recovery), webhook and mail formats, and the monitor's checks against a local TLS server
(`server/tests/test_ops.py`, 21 tests); `update.sh` with a fake `docker` for the success, failed-update/rollback, lock and backup-first paths
(`server/tests/test_update_script.py`, 5 tests); `docker compose config` accepting the file. **Not run:** the image build, Caddy, the GHCR push, a real webhook or mail
server, systemd. Expect a first-contact fix or two.

## If you still want a managed database

I looked at what it would take and recommend against it, but here is the size of it:

* The SQL is spread over `rank.py` (36 calls), `cli.py` (26), `web.py` (17) and `auth.py` (12), 91 call sites in all, plus the schema.
  There is no storage layer to swap, only `Database.q/one/x/scalar` returning SQLite rows.
* SQLite-specific parts that a port has to rewrite: `INSERT OR REPLACE` / `INSERT OR IGNORE` / `ON CONFLICT`, `COLLATE NOCASE` names
  (case-insensitive unique player names), `LIKE ... ESCAPE`, `AUTOINCREMENT` / `lastrowid`, `BEGIN IMMEDIATE` transactions, named `:params`, `PRAGMA`.
* A driver is needed (`psycopg`, `pymysql`, `python-oracledb`): the server stops being stdlib-only.
* Oracle's free Autonomous Database (two instances of 1 OCPU / 20 GB, 20 simultaneous sessions) and MySQL HeatWave (one system, 50 GB) would hold the
  data; DynamoDB would not suit it: the rank order, "how many players are above me" and the top-N boards are ordered scans and counts that a key-value store
  answers badly.
* My estimate: 3-5 days including tests for a PostgreSQL/MySQL-style back end, plus the ongoing cost of two dialects. What it would buy: nothing a
  nightly backup does not already give for a database this size.

## What I did not verify

I could not create an Oracle or AWS account here. Everything about the clouds comes from their documentation pages (linked) and, where marked, my own knowledge.
Not run: the server on aarch64 or Python older than 3.12, a certbot issue, the firewall rules, a join through a real cloud NAT. The server numbers above are measured on the build machine, not on a micro VM.
