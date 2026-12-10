#!/usr/bin/env bash
# Build the Vigil website and deploy it to Vercel (production).
#
#   tools/deploy_web.sh --head      run tools/gate.sh --deploy on HEAD; if it passes, build the last
#                                   commit (a clean export of HEAD), deploy, log the URL in
#                                   docs/DEPLOYMENTS.md. The only way to deploy: other people's
#                                   in-progress edits can neither break nor leak into the build
#   tools/deploy_web.sh --dry-run   build and stage only (working tree, or HEAD with --head)
#   tools/deploy_web.sh --check     verify node, the Vercel CLI and the token, and stage the function
#                                   from a fresh export of HEAD as --head does; deploy nothing
#   tools/deploy_web.sh --no-api    the static site only (no Vigil Cloud function, no migrations)
#
# Vigil Cloud's API is deployed with the site as one Vercel Function (Rust
# runtime): tools/cloud/stage_function.py stages code/crates/vigil-cloud-vercel
# and the crates it needs into the stage, vercel.json rewrites /api/v1/* and
# /device/v1/* to it, and the function is compiled here first so a broken one
# never reaches Vercel. Before deploying, the schema migrations of the deployed
# source run against the database (DATABASE_URL_UNPOOLED from
# ~/.config/vigil/cloud.env, mode 600; values are never printed), and the
# function's VIGIL_DATABASE_URL and VIGIL_COMMAND_SIGNING_KEY (the staff-command
# key, ~/.config/vigil/command-key.env from `vigil_cloud command-key`) are set
# on the project through stdin when it lacks them. After deploying,
# /api/v1/health must answer.
#
# The Vercel token is read from ~/.config/vercel/vigil-token (mode 600, never
# committed) and passed to the CLI through the VERCEL_TOKEN environment variable.
# The site is static (Vite build). It is staged in web/.deploy/site with a
# vercel.json for client-side routes and caching; the project link
# (.vercel/project.json) lives there too and survives rebuilds.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WEB="$ROOT/web"
STAGE="$WEB/.deploy/site"
PROJECT="${VIGIL_VERCEL_PROJECT:-vigil-care}"
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
VERCEL="${VERCEL_BIN:-$HOME/tools/vercel-cli/bin/vercel}"
TOKEN_FILE="${VERCEL_TOKEN_FILE:-$HOME/.config/vercel/vigil-token}"
export PATH="$NODE_BIN:$PATH"
# The environment shared with gate.sh and verify_patch.sh (no browser the deploy or its gate starts
# may use the shared GPU).
. "$ROOT/tools/gate_env.sh"

mode="deploy"
source_tree="working"
api=1
CLOUD_ENV="${VIGIL_CLOUD_ENV:-$HOME/.config/vigil/cloud.env}"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
for arg in "$@"; do
  case "$arg" in
    --dry-run) mode="dry-run" ;;
    --check) mode="check" ;;
    --head) source_tree="head" ;;
    --no-api) api=0 ;;
    *) echo "usage: $0 [--head] [--no-api] [--dry-run|--check]" >&2; exit 2 ;;
  esac
done

fail() { echo "ERROR: $*" >&2; exit 1; }

# The tools HEAD's export runs besides web/ and code/: the function's staging and the database
# steps (tools/cloud), and the feature firewall that the staging and the vigil_cloud build run
# (tools/provenance/feature_firewall.py). --check stages the function from such an export.
HEAD_TOOLS="tools/cloud tools/provenance"

[ -x "$NODE_BIN/node" ] || fail "node not found at $NODE_BIN"
[ -x "$VERCEL" ] || fail "Vercel CLI not found at $VERCEL (npm install -g vercel --prefix ~/tools/vercel-cli)"
[ -r "$TOKEN_FILE" ] || fail "token file $TOKEN_FILE missing"
perm=$(stat -c %a "$TOKEN_FILE")
[ "$perm" = "600" ] || fail "token file must be mode 600 (is $perm)"
export VERCEL_TOKEN="$(cat "$TOKEN_FILE")"

if [ "$mode" = "check" ]; then
  echo "node $(node --version), $("$VERCEL" --version 2>/dev/null | tail -1)"
  echo "vercel account: $("$VERCEL" whoami 2>/dev/null | tail -1)"
  # The --head path's own staging, on a fresh export of HEAD with exactly the tools --head exports:
  # a tool the staging needs but the export leaves out fails here, not in a deploy.
  check_dir=$(mktemp -d "${TMPDIR:-/tmp}/deploy-check.XXXXXX")
  trap 'rm -rf "$check_dir"' EXIT
  # shellcheck disable=SC2086 # HEAD_TOOLS is a word list
  git -C "$ROOT" archive HEAD code $HEAD_TOOLS | tar -x -C "$check_dir"
  python3 -I "$check_dir/tools/cloud/stage_function.py" --src "$check_dir" --stage "$check_dir/stage" > /dev/null \
    || fail "staging the function from an export of HEAD failed (see above)"
  [ -f "$check_dir/stage/Cargo.toml" ] || fail "staging from an export of HEAD wrote no Cargo.toml"
  echo "function staged from an export of HEAD ($HEAD_TOOLS)"
  echo "check: OK"
  exit 0
fi

BUILD="$WEB"
if [ "$mode" = "deploy" ]; then
  # Only the last commit is deployed, and only after the deploy gate passes on it
  # (tools/gate.sh --deploy: web tests and lint, cargo check, the generators' --checks, the
  # integrity checks and the audit ratchet; the release tests run at --full, after merges).
  [ "$source_tree" = "head" ] || fail "deploys must use --head (the gate verifies HEAD, not the working tree)"
  "$ROOT/tools/gate.sh" --deploy || fail "tools/gate.sh --deploy blocked the deploy (see its summary above)"
fi
SRC_ROOT="$ROOT"
shadow_root=""
if [ "$source_tree" = "head" ]; then
  # One immutable export per commit (reused if present), sharing node_modules.
  sha=$(git -C "$ROOT" rev-parse --short HEAD)
  export_dir="$WEB/.deploy/head/$sha"
  if [ ! -f "$export_dir/web/package.json" ]; then
    echo "== export HEAD ($sha) to $export_dir"
    mkdir -p "$export_dir"
    git -C "$ROOT" archive HEAD web | tar -x -C "$export_dir"
  fi
  if [ "$api" = 1 ] && { [ ! -f "$export_dir/code/Cargo.toml" ] \
      || [ ! -f "$export_dir/tools/provenance/feature_firewall.py" ]; }; then
    # The function and the migrations are built from the same commit as the site, with the
    # tools that build them (HEAD_TOOLS). An export from before tools/provenance was in it
    # is completed here.
    # shellcheck disable=SC2086 # HEAD_TOOLS is a word list
    git -C "$ROOT" archive HEAD code $HEAD_TOOLS | tar -x -C "$export_dir"
  fi
  # HEAD's deploy size budget too (the tool and its table).
  [ -f "$export_dir/docs/DEPLOY_BUDGET.md" ] \
    || git -C "$ROOT" archive HEAD docs/DEPLOY_BUDGET.md tools/deploy_budget | tar -x -C "$export_dir"
  ln -sfn "$WEB/node_modules" "$export_dir/web/node_modules"
  BUILD="$export_dir/web"
  SRC_ROOT="$export_dir"
  shadow_root="$WEB/.deploy/shadow/$sha"
fi

echo "== build ($source_tree tree)"
# HEAD's export builds in a node_modules view of this run's own: its `tsc -b` reads and writes no
# buildinfo or cache of another run's (tools/gate_env.sh web_build_in_shadow, #190); the working tree as it is.
web_build_in_shadow "$SRC_ROOT" "$shadow_root"
[ -f "$BUILD/dist/index.html" ] || fail "build produced no dist/index.html"

echo "== stage $STAGE"
mkdir -p "$STAGE"
rsync -a --delete --exclude .vercel --exclude renders/stream/full "$BUILD/dist/" "$STAGE/"
rewrites='{ "source": "/(.*)", "destination": "/index.html" }'
if [ "$api" = 1 ]; then
  echo "== stage the Vigil Cloud function"
  python3 -I "$SRC_ROOT/tools/cloud/stage_function.py" --src "$SRC_ROOT" --stage "$STAGE"
  # API routes first: the function's own router handles every /api/v1 and /device/v1 path.
  rewrites='{ "source": "/api/v1/(.*)", "destination": "/api/index" }, { "source": "/device/v1/(.*)", "destination": "/api/index" }, '"$rewrites"
  echo "== compile the function (so a broken one never reaches Vercel)"
  CARGO_TARGET_DIR="$ROOT/code/target-deploy" "$CARGO" check -q --manifest-path "$STAGE/Cargo.toml" --bin index \
    || fail "the staged function does not compile"
fi
cat > "$STAGE/vercel.json" <<JSON
{
  "\$schema": "https://openapi.vercel.sh/vercel.json",
  "rewrites": [$rewrites],
  "headers": [
    { "source": "/assets/(.*)", "headers": [{ "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }] },
    { "source": "/recordings/(.*)", "headers": [{ "key": "Cache-Control", "value": "public, max-age=300" }] },
    { "source": "/tenants/(.*)", "headers": [{ "key": "Cache-Control", "value": "public, max-age=300" }] }
  ]
}
JSON
# Never upload local credentials (vercel link writes .env.local), link metadata or build output.
# Source maps stay local too: browsers fetch them only with devtools open, and they are 7.4 MB of
# the 100 MB Hobby upload (docs/DEPLOY_BUDGET.md).
printf '%s\n' '.env*' '.vercel' '.gitignore' 'target' '*.map' > "$STAGE/.vercelignore"
du -sh "$STAGE" | awk '{print "staged size: " $1}'
# What is uploaded (site and function sources), against Vercel's Hobby limits and the area
# budgets of docs/DEPLOY_BUDGET.md.
python3 -I "$SRC_ROOT/tools/deploy_budget/budget.py" --upload "$STAGE" --budget "$SRC_ROOT/docs/DEPLOY_BUDGET.md" \
  || fail "the stage is over the deploy size budget (docs/DEPLOY_BUDGET.md)"

# The database steps go through tools/cloud/db.sh: it reads one KEY from a mode-600 env
# file and passes it to vigil_cloud as DATABASE_URL, never on a command line or in output.
APP_ENV="${VIGIL_CLOUD_APP_ENV:-$HOME/.config/vigil/cloud-app.env}"
KEY_ENV="${VIGIL_COMMAND_KEY_ENV:-$HOME/.config/vigil/command-key.env}"
VIGIL_CLOUD_BIN="$ROOT/code/target-deploy/release/vigil_cloud"
build_vigil_cloud() {
  # DEP-02: the service binary never resolves the simulator's sim-checkpoint feature.
  python3 "$SRC_ROOT/tools/provenance/feature_firewall.py" --cargo "$CARGO" --manifest "$SRC_ROOT/code/Cargo.toml" -p vigil-cloud \
    || fail "vigil_cloud would resolve sim-checkpoint (DEP-02)"
  CARGO_TARGET_DIR="$ROOT/code/target-deploy" "$CARGO" build -q --release --manifest-path "$SRC_ROOT/code/Cargo.toml" \
    -p vigil-cloud --bin vigil_cloud || fail "vigil_cloud does not build"
}
# The read-only schema check runs as the service's own role (vigil_cloud app-role, the role the
# function connects as), which must be bound by row-level security. Never as the owner: Neon
# gives the owner BYPASSRLS, so `schema` rightly reports it as not bound.
schema_check() {
  echo "== schema check (read-only, as the service role)"
  [ -r "$APP_ENV" ] || fail "$APP_ENV missing: run vigil_cloud app-role (docs/CLOUD.md)"
  bash "$SRC_ROOT/tools/cloud/db.sh" "$APP_ENV" VIGIL_DATABASE_URL "$VIGIL_CLOUD_BIN" schema \
    || fail "schema check failed: the service role is not bound by row-level security, the schema is behind, or the database is unreachable"
}

if [ "$mode" = "dry-run" ]; then
  if [ "$api" = 1 ] && [ -r "$APP_ENV" ]; then
    build_vigil_cloud
    schema_check
  elif [ "$api" = 1 ]; then
    echo "dry-run: no $APP_ENV, so the read-only schema check is skipped"
  fi
  if [ "$api" = 1 ] && [ ! -r "$KEY_ENV" ]; then
    echo "dry-run: no $KEY_ENV: a deploy needs it unless the project already has VIGIL_COMMAND_SIGNING_KEY"
  fi
  echo "dry-run: would deploy $STAGE to Vercel project $PROJECT"
  exit 0
fi

if [ ! -f "$STAGE/.vercel/project.json" ]; then
  echo "== link project $PROJECT"
  (cd "$STAGE" && "$VERCEL" link --yes --project "$PROJECT")
fi

if [ "$api" = 1 ]; then
  echo "== migrate the database (the schema of the deployed source, as the owner)"
  [ -r "$CLOUD_ENV" ] || fail "$CLOUD_ENV missing (the database environment)"
  build_vigil_cloud
  # Migrations run as the owner (DATABASE_URL_UNPOOLED: they create tables and policies).
  bash "$SRC_ROOT/tools/cloud/db.sh" "$CLOUD_ENV" DATABASE_URL_UNPOOLED "$VIGIL_CLOUD_BIN" migrate || fail "migrations failed"
  schema_check
  # The function connects as the service's own role (vigil_cloud app-role), never
  # as the database owner, which bypasses row-level security on Neon.
  [ "$(stat -c %a "$APP_ENV")" = "600" ] || fail "$APP_ENV must be mode 600"
  if ! (cd "$STAGE" && "$VERCEL" env ls production 2>/dev/null | grep -qw VIGIL_DATABASE_URL); then
    echo "== set VIGIL_DATABASE_URL on the project (the value is not printed)"
    sed -n 's/^VIGIL_DATABASE_URL=//p' "$APP_ENV" | head -1 | tr -d '\n' \
      | (cd "$STAGE" && "$VERCEL" env add VIGIL_DATABASE_URL production >/dev/null) || fail "could not set VIGIL_DATABASE_URL"
  fi
  # Staff actions are signed commands for the room nodes: the command key's seed
  # (vigil_cloud command-key) is set on the project once, through stdin.
  if ! (cd "$STAGE" && "$VERCEL" env ls production 2>/dev/null | grep -qw VIGIL_COMMAND_SIGNING_KEY); then
    [ -r "$KEY_ENV" ] || fail "$KEY_ENV missing: run vigil_cloud command-key (docs/CLOUD.md)"
    [ "$(stat -c %a "$KEY_ENV")" = "600" ] || fail "$KEY_ENV must be mode 600"
    echo "== set VIGIL_COMMAND_SIGNING_KEY on the project (the value is not printed)"
    sed -n 's/^VIGIL_COMMAND_SIGNING_KEY=//p' "$KEY_ENV" | head -1 | tr -d '\n' \
      | (cd "$STAGE" && "$VERCEL" env add VIGIL_COMMAND_SIGNING_KEY production >/dev/null) || fail "could not set VIGIL_COMMAND_SIGNING_KEY"
  fi
fi

echo "== deploy (production)"
out="$WEB/.deploy/last-deploy.log"
(cd "$STAGE" && "$VERCEL" deploy --prod --yes) > "$out" 2>&1 || { tail -20 "$out"; fail "vercel deploy failed"; }
url=$(grep -oE 'https://[a-z0-9-]+\.vercel\.app' "$out" | head -1)
[ -n "$url" ] || { tail -20 "$out"; fail "no deployment URL in the CLI output"; }
# The stable production address is the shortest alias of this deployment.
alias=$("$VERCEL" inspect "$url" 2>&1 | sed -n '/Aliases/,$p' | grep -oE 'https://[a-z0-9.-]+\.vercel\.app' | awk '{ print length, $0 }' | sort -n | head -1 | cut -d' ' -f2)
echo "deployed: $url"
echo "production: ${alias:-$url}"
if [ "$api" = 1 ]; then
  health=$(curl -s --max-time 60 "${alias:-$url}/api/v1/health" || true)
  case "$health" in
    *'"ok":true'*) echo "api: $health" ;;
    *) echo "ERROR: ${alias:-$url}/api/v1/health answered: ${health:-nothing}" >&2; api_failed=1 ;;
  esac
fi

log="$ROOT/docs/DEPLOYMENTS.md"
[ -f "$log" ] || printf '# Website deployments\n\nWritten by tools/deploy_web.sh.\n\n| time (UTC) | commit | production URL | deployment URL |\n|---|---|---|---|\n' > "$log"
commit=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)
dirty=""
if [ "$source_tree" = "working" ]; then
  dirty=$(git -C "$ROOT" status --porcelain 2>/dev/null | grep -q . && echo "+wip" || true)
fi
printf '| %s | %s%s | %s | %s |\n' "$(date -u +%Y-%m-%dT%H:%MZ)" "$commit" "$dirty" "${alias:-$url}" "$url" >> "$log"
echo "logged in docs/DEPLOYMENTS.md"
if [ "${api_failed:-0}" = 1 ]; then fail "the site is deployed but the API health check failed"; fi
