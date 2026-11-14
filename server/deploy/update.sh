#!/bin/sh
# Updates the Orbz deployment and rolls back if the new version does not come up healthy. Run by hand or, daily, by
# orbz-update.timer. Needs only docker (compose v2) and, when you build from a git checkout, git.
#
#   - makes a database backup first
#   - ORBZ_IMAGE set in .env (a published image):  pulls it and the proxy image
#     ORBZ_IMAGE empty (built from this folder):   `git pull --ff-only` (if this is a git checkout), then builds with fresh base images
#   - restarts what changed, waits for the server to report healthy, and otherwise puts the previous images back
#   - tells you (webhook / email from .env) when it updated, or when it had to roll back
set -eu
cd "$(dirname "$0")"

if command -v flock >/dev/null 2>&1; then
  exec 9>"${TMPDIR:-/tmp}/orbz-update.lock"
  flock -n 9 || { echo "another update is running"; exit 0; }
fi

[ -f .env ] && { set -a; . ./.env; set +a; }
IMAGE="${ORBZ_IMAGE:-orbz-server:local}"
WAIT="${UPDATE_WAIT_SECONDS:-180}"
DC="docker compose"

say()   { echo "$(date -u '+%Y-%m-%d %H:%M:%S') $*"; }
alert() { $DC run --rm --no-deps -T orbz orbz-admin alert "$1" "${2:-}" >/dev/null 2>&1 || true; }
img_id(){ docker image inspect --format '{{.Id}}' "$1" 2>/dev/null || echo none; }
health(){ id=$($DC ps -q orbz 2>/dev/null | head -n1); [ -n "$id" ] && docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}' "$id" 2>/dev/null || echo none; }

old_orbz=$(img_id "$IMAGE")
old_caddy=$(img_id caddy:2)

say "backing up the database first"
$DC run --rm --no-deps -T backup backup-schedule --dir /backups --once || { say "backup failed: not updating"; alert "update skipped" "The backup before the update failed, so nothing was changed."; exit 1; }

if [ -n "${ORBZ_IMAGE:-}" ]; then
  say "pulling $IMAGE and caddy"
  $DC pull orbz backup monitor caddy
else
  if [ -d ../../.git ] || git -C .. rev-parse --git-dir >/dev/null 2>&1; then
    say "git pull"
    git -C .. pull --ff-only || say "git pull failed; building what is here"
  fi
  say "building with fresh base images"
  $DC pull caddy
  $DC build --pull
fi

new_orbz=$(img_id "$IMAGE")
new_caddy=$(img_id caddy:2)
if [ "$old_orbz" = "$new_orbz" ] && [ "$old_caddy" = "$new_caddy" ]; then
  say "nothing new"
  exit 0
fi

say "restarting"
$DC up -d --remove-orphans

i=0
while [ "$i" -lt "$WAIT" ]; do
  [ "$(health)" = "healthy" ] && break
  sleep 3; i=$((i + 3))
done

if [ "$(health)" != "healthy" ]; then
  say "the new version is not healthy after ${WAIT}s: rolling back"
  [ "$old_orbz" != none ] && docker tag "$old_orbz" "$IMAGE"
  [ "$old_caddy" != none ] && docker tag "$old_caddy" caddy:2
  $DC up -d --no-build --pull never --remove-orphans
  alert "update ROLLED BACK" "The new version did not become healthy within ${WAIT}s, so the previous images were put back. Look at: docker compose logs orbz"
  exit 1
fi

say "updated"
docker image prune -f >/dev/null 2>&1 || true
alert "updated" "The server was updated and is healthy."
