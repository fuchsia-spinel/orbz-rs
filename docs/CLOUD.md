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
| Python 3.8+ | stdlib only. The test suite here ran on 3.13; I did not run it on 3.8-3.10 or on aarch64 |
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

    internet --TCP 443--> caddy (Let's Encrypt cert) --TLS, checked against the server's own CA--> orbz-server :8443 (no published port)
    internet --UDP 28002----------------------------------------------------------------------> orbz-server (game server checks, NAT help)

* The server still has no plain-HTTP listener, so the proxy talks TLS to it too: on first start the container makes an internal CA and
  certificate (`/data/tls`, 10 years, name `orbz`) and Caddy trusts exactly that CA (`tls_trust_pool`, `tls_server_name orbz`).
* Caddy sets `X-Forwarded-For` to the real client address, replacing what the client sent, and the server is told to use it
  (`trust_proxy_header`, set by the image's first-start config; only the proxy can reach port 8443, nothing publishes it). This
  matters: the master compares the HTTPS client's address with the UDP address of a game server, and the login/creation limits are per address.
  Test: `ProxyHeader` in `server/tests/test_https.py`.
* **UDP is not proxied.** The master talks UDP to the players' game servers (verification probes, NAT bind/punch), so UDP 28002 is published
  straight from the container (`28002:28002/udp`). IPv4 only: Docker's IPv6 publishing is off by default, so players reach the site over IPv4.
* The game's `orbz.cfg` is `server = https://<DOMAIN>` (port 443 is the default for https).

Steps:

1. Create a droplet (Ubuntu LTS; a 1 GiB / $6 one is comfortable, the $4 / 512 MiB one fits the server, Caddy and Docker's daemon but has little left over, so add a swap file)
   and an `A` record `<DOMAIN>` -> the droplet's IPv4 address.
2. **Cloud Firewall** (Networking > Firewalls, free): inbound TCP 22 (ideally only from your address), TCP 80, TCP 443, UDP 28002. Use this rather than `ufw`: Docker
   publishes ports by writing its own iptables rules, which `ufw` does not filter. Only those three ports are published.
3. On the droplet: `curl -fsSL https://get.docker.com | sh`, then `git clone <your repo> && cd orbz-rs/server/deploy`.
4. `cp .env.example .env`, set `DOMAIN` and `ACME_EMAIL`, then `docker compose up -d --build`. The first certificate takes under a minute once DNS resolves
   (port 80 must be reachable for it). `docker compose logs -f` shows both services.
5. Check from your own computer: `python -m orbz_server check --url https://<DOMAIN> --name <a test player>` (creates nothing; it logs in), or open `https://<DOMAIN>/` in a browser.

Day to day (all from `server/deploy`):

    docker compose exec orbz orbz-admin admin players list              # any `admin ...` command
    docker compose exec orbz orbz-admin backup /data/backups/orbz-$(date +%a).sqlite
    docker compose cp orbz:/data/backups ./backups                        # then copy off the droplet; also consider DigitalOcean's droplet backups
    docker compose cp ./web/. orbz:/data/web/                             # website pictures made with `web-assets` on your own computer
    git pull && docker compose up -d --build                              # update (the data volumes stay)

Settings live in `/data/orbz-server.json` inside the `orbz-data` volume (written on first start from `.env`; every key is in `server/orbz-server.example.json`
and `server/orbz_server/config.py`). The slim image has no editor: `docker compose cp orbz:/data/orbz-server.json .`, edit, `docker compose cp orbz-server.json orbz:/data/`,
`docker compose restart orbz`. Keep the `caddy-data` volume: it holds the certificate, and Let's Encrypt limits how often one can be requested.

Not run here: there is no Docker daemon in the build environment, so the image has **not been built and Caddy has not run**. What was checked: the entrypoint script
(first start, config and certificate creation, health check against the running server), `docker compose config` accepting the compose file, and the
forwarded-address behaviour in the Python tests. Expect to fix small things on first contact (a Caddy option name, a volume permission); the logs will say which.

## Backups (new: `backup`)

A cloud disk can disappear with its instance, and a copy made with `cp` while the server runs can be torn. `python -m orbz_server --config my.json backup <file>`
uses SQLite's online backup (consistent while the server is writing), checks the copy, writes it under a temporary name and renames it,
with owner-only permissions. Example nightly job:

    17 3 * * *  orbz  python3 -m orbz_server --config /etc/orbz-server.json backup /var/backups/orbz/orbz-$(date +\%a).sqlite

(seven rotating files), then copy that folder to Object Storage or S3 with the provider's command line tool. Restore by stopping the server and putting the file at `db_path`.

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
Not run: the server on aarch64 or Python 3.8-3.10, a certbot issue, the firewall rules, a join through a real cloud NAT. The server numbers above are measured on the build machine, not on a micro VM.
