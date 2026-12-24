#!/usr/bin/env bash
# scripts/thruput-smoke.sh
#
# FutureNet smoke test for Cougr Thruput projects.
#
# Runs identically in CI (workflow_dispatch / schedule) and locally. Every
# step executes inside a temporary HOME directory so no keys, seeds, or CLI
# configs are ever written to the user's real home; only temporary
# directories are used.
#
# It writes a sanitized JSON summary to a temporary file, or to the path in
# THRUPUT_SMOKE_SUMMARY when set, and prints that path on exit. The summary
# never contains keys, seeds, configs, or ELF artifacts.
#
# Exit codes:
#   0  success
#   1  script or usage error
#   2  network / faucet / RPC unavailable
#   3  contract check failure
#
# Run from the repository root:
#   bash scripts/thruput-smoke.sh

set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT" || exit 1

SUMMARY_FILE="${THRUPUT_SMOKE_SUMMARY:-$(mktemp -t thruput-smoke-summary.XXXXXX.json)}"

WORK_ROOT="$(mktemp -d)"
ERR_FILE="$(mktemp -t thruput-smoke-stderr.XXXXXX)"

EXIT_OK=0
EXIT_SCRIPT=1
EXIT_NETWORK=2
EXIT_CONTRACT=3

overall_exit=$EXIT_OK
RESULTS_JSON=""

# Invoked via trap on EXIT below.
# shellcheck disable=SC2317,SC2329
cleanup() {
  rm -rf "$WORK_ROOT" "$ERR_FILE"
  if [ -n "${SUMMARY_FILE:-}" ] && [ -f "$SUMMARY_FILE" ]; then
    printf 'Smoke summary written to %s\n' "$SUMMARY_FILE"
  fi
}
trap cleanup EXIT

# --- helpers ----------------------------------------------------------------

iso_now() {
  date -u +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || printf 'unknown'
}

json_escape() {
  local s
  s="$1"
  s="${s//\\/\\\\}"
  s="${s//\"/\\\"}"
  s="${s//$'\n'/\\n}"
  s="${s//$'\r'/\\r}"
  printf '%s' "$s"
}

json_str() {
  printf '"%s"' "$(json_escape "$1")"
}

# Extract a value from a JSON file by dot path. Prints nothing (and exits 0)
# when the path is absent. For arrays, prints each element on its own line.
json_get() {
  local file="$1"
  local path="$2"
  [ -f "$file" ] || return 0
  python3 - "$file" "$path" <<'PY'
import json
import sys

file, path = sys.argv[1], sys.argv[2]
try:
    with open(file, encoding="utf-8") as handle:
        data = json.load(handle)
except Exception:
    sys.exit(0)

current = data
for part in path.split("."):
    if isinstance(current, dict) and part in current:
        current = current[part]
    else:
        sys.exit(0)

if isinstance(current, list):
    for item in current:
        print(item)
elif current is not None:
    print(current)
PY
}

# Record one project result in the JSON results array.
# add_result <project> <status> <exit_code> <stage> <message>
add_result() {
  local project="$1"
  local status="$2"
  local code="$3"
  local stage="$4"
  local message="$5"
  local entry
  entry="$(printf '{"project":%s,"status":%s,"exit_code":%s,"stage":%s,"message":%s,"timestamp":%s}' \
    "$(json_str "$project")" \
    "$(json_str "$status")" \
    "$(json_str "$code")" \
    "$(json_str "$stage")" \
    "$(json_str "$message")" \
    "$(json_str "$(iso_now)")")"
  if [ -z "$RESULTS_JSON" ]; then
    RESULTS_JSON="[$entry]"
  else
    RESULTS_JSON="${RESULTS_JSON%]},$entry]"
  fi
}

write_summary() {
  local overall_status="$1"
  cat >"$SUMMARY_FILE" <<EOF
{
  "generated_at": $(json_str "$(iso_now)"),
  "network": "futurenet",
  "home_is_temporary": true,
  "overall_status": $(json_str "$overall_status"),
  "overall_exit_code": $overall_exit,
  "projects": ${RESULTS_JSON:-[]}
}
EOF
}

# Run a thruput subcommand and capture its stderr in ERR_FILE so failures can
# be logged safely. Stdout is discarded; the CLI exit code is returned.
thruput_run() {
  local rc=0
  command thruput "$@" >/dev/null 2>"$ERR_FILE" || rc=$?
  return "$rc"
}

# Remove secrets, keys, and filesystem paths from one CLI error line.
sanitize_error_line() {
  local line="$1"
  line="$(printf '%s' "$line" | tr -d '\000-\037' | tr -s '[:space:]' ' ')"
  line="$(printf '%s' "$line" | sed -E \
    -e 's/[A-Za-z0-9+\/=_-]{32,}/[redacted]/g' \
    -e 's#[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)+#<path>#g' \
    -e 's#(^|[[:space:](\"=])(/[^[:space:]]*|~[^[:space:]]*)#\1<path>#g' \
    -e 's/[?&][^[:space:]]*/[query redacted]/g' \
    -e 's/[Bb]earer [^[:space:]]+/Bearer [redacted]/g' \
    -e 's/([Tt]oken|[Ss]ecret|[Ss]eed|[Pp]assword|[Aa]uthorization)[=:][^[:space:]]+/\1=[redacted]/g')"
  if [ "${#line}" -gt 300 ]; then
    line="${line:0:300}..."
  fi
  printf '%s' "$line"
}

# Print one sanitized line from the captured CLI stderr to the job log.
# Confirmation reviews also write detail lines such as "recipient: ..." to
# stderr, so prefer the CLI's own error line and fall back to the last line.
log_cli_error() {
  local label="$1"
  local line=""
  if [ -f "$ERR_FILE" ]; then
    line="$(grep -iE '(^|[[:space:]])error:' "$ERR_FILE" | tail -n 1 || true)"
    if [ -z "$line" ]; then
      line="$(grep -v '^[[:space:]]*$' "$ERR_FILE" | tail -n 1 || true)"
    fi
  fi
  if [ -z "$line" ]; then
    line="no CLI error output captured"
  fi
  line="$(sanitize_error_line "$line")"
  printf 'thruput %s failed: %s\n' "$label" "$line" >&2
}

# Return 0 when the captured stderr looks like a flag or usage error rather
# than a network or faucet outage.
is_cli_usage_error() {
  [ -f "$ERR_FILE" ] || return 1
  grep -qiE 'usage:|unexpected argument|unrecognized|unknown (flag|option|argument)|invalid (value|option|flag)|required (argument|arguments)|required arguments were not provided|cannot be used|non-interactive|--yes|stdin is not a terminal|not a tty|interactive' "$ERR_FILE"
}

# Log a failed step and record its result. CLI flag/usage errors map to
# EXIT_SCRIPT; other failures keep default_code.
fail_step() {
  local project="$1"
  local stage="$2"
  local default_code="$3"
  local default_message="$4"
  local status="$5"
  local code="$default_code"
  local message="$default_message"

  log_cli_error "$stage"
  if is_cli_usage_error; then
    code="$EXIT_SCRIPT"
    message="thruput $stage CLI usage error"
    status="error"
  fi

  add_result "$project" "$status" "$code" "$stage" "$message"
  overall_exit=$(( overall_exit > code ? overall_exit : code ))
}

# --- discovery --------------------------------------------------------------

# Print one project directory per line: every Cargo.toml-bearing directory
# under examples/thruput/*/, plus crates/cougr-thruput/ when present.
discover_projects() {
  local found=()
  local dir
  for dir in "$REPO_ROOT"/examples/thruput/*/; do
    [ -d "$dir" ] || continue
    [ -f "$dir/Cargo.toml" ] || continue
    found+=("$dir")
  done
  if [ -f "$REPO_ROOT/crates/cougr-thruput/Cargo.toml" ]; then
    found+=("$REPO_ROOT/crates/cougr-thruput/")
  fi
  printf '%s\n' "${found[@]}"
}

# Copy a project into the isolated work directory. Build artifacts and VCS
# metadata are excluded so the repository stays clean and git-ignored build
# outputs are not reused.
copy_project_to_workdir() {
  local project_dir="$1"
  local project_work="$2"
  mkdir -p "$project_work"
  tar -C "$project_dir" \
    --exclude='target' \
    --exclude='.git' \
    --exclude='.thruput' \
    --exclude='dist' \
    --exclude='node_modules' \
    --exclude='*.elf' \
    --exclude='*.rv32a' \
    -cf - . | tar -C "$project_work" -xf -
}

# --- smoke one project ------------------------------------------------------

smoke_project() {
  local project_dir="$1"
  local project_name
  project_name="$(basename "$project_dir")"
  local smoke_json="$project_dir/smoke.json"

  # Isolated work directory so target/ and any artifacts stay out of git.
  local project_work="$WORK_ROOT/$project_name"
  mkdir -p "$project_work"

  # Isolated HOME so each project gets its own temporary profile and key.
  local project_home="$WORK_ROOT/home-$project_name"
  mkdir -p "$project_home"
  export HOME="$project_home"

  local stage="init"
  local code

  # 1. Create a temporary profile and signing key.
  if ! (cd "$project_work" && thruput_run init --non-interactive --generate-key); then
    fail_step "$project_name" "$stage" "$EXIT_SCRIPT" "thruput init failed" "error"
    return
  fi

  # 2. Copy project sources into the work directory so deploy has Cargo.toml,
  #    .cargo/contract.toml, thruput.toml, and src/ available while all build
  #    and deploy artifacts stay outside the repository.
  copy_project_to_workdir "$project_dir" "$project_work"

  # 3. Faucet: airdrop on FutureNet (network / faucet).
  stage="airdrop"
  if ! (cd "$project_work" && thruput_run airdrop --profile futurenet --non-interactive --yes); then
    fail_step "$project_name" "$stage" "$EXIT_NETWORK" "futurenet airdrop unavailable" "error"
    return
  fi

  # 4. Build the RV32 artifact that deploy --estimate needs.
  stage="build"
  if ! (cd "$project_work" && thruput_run build --non-interactive); then
    fail_step "$project_name" "$stage" "$EXIT_SCRIPT" "thruput build failed" "error"
    return
  fi

  # 5. Estimate deployment cost (RPC).
  stage="estimate"
  if ! (cd "$project_work" && thruput_run deploy --profile futurenet --estimate --non-interactive); then
    fail_step "$project_name" "$stage" "$EXIT_NETWORK" "futurenet deploy estimate unavailable" "error"
    return
  fi

  # Deploy configuration from the optional per-project smoke.json.
  local fund=""
  local init_method=""
  local init_args=()
  if [ -f "$smoke_json" ]; then
    fund="$(json_get "$smoke_json" deploy.fund)"
    init_method="$(json_get "$smoke_json" deploy.init.method)"
    if [ -n "$init_method" ]; then
      while IFS= read -r arg; do
        [ -n "$arg" ] && init_args+=("$arg")
      done < <(json_get "$smoke_json" deploy.init.args)
    fi
  fi

  # 6. Deploy with explicit --fund and --init plus --non-interactive --yes.
  #    Only attempted when smoke.json configures both --fund and --init, since
  #    those values are project-specific (see the per-project README for the
  #    funding estimate and init call). When not configured, the network
  #    steps above (init, airdrop, estimate) still validate Futurenet access.
  stage="deploy"
  if [ -n "$fund" ] && [ -n "$init_method" ]; then
    local deploy_args=(--profile futurenet --fund "$fund" --init "$init_method" --non-interactive --yes)
    local arg
    for arg in "${init_args[@]+"${init_args[@]}"}"; do
      deploy_args+=(--init-arg "$arg")
    done
    if ! (cd "$project_work" && thruput_run deploy "${deploy_args[@]}"); then
      fail_step "$project_name" "$stage" "$EXIT_NETWORK" "futurenet deploy failed" "error"
      return
    fi
  fi

  # 7. Call / view checks from smoke.json (contract checks).
  stage="checks"
  if [ -f "$smoke_json" ]; then
    local check_failed=0
    local check_script_failed=0
    while IFS=$'\t' read -r -a fields; do
      [ "${#fields[@]}" -gt 0 ] || continue
      local kind="${fields[0]}"
      [ -n "$kind" ] || continue
      local method="${fields[1]:-}"
      local check_args=("${fields[@]:2}")
      local check_cmd=()
      if [ "$kind" = "view" ]; then
        check_cmd=(view --profile futurenet --non-interactive "$project_name" "$method")
      else
        check_cmd=(call --profile futurenet --non-interactive --yes "$project_name" "$method")
      fi
      local arg
      for arg in "${check_args[@]+"${check_args[@]}"}"; do
        check_cmd+=("--arg" "$arg")
      done
      if ! (cd "$project_work" && thruput_run "${check_cmd[@]}"); then
        log_cli_error "check $kind $method"
        if is_cli_usage_error; then
          check_script_failed=1
          add_result "$project_name" "error" "$EXIT_SCRIPT" "$stage" "thruput check $kind CLI usage error"
          overall_exit=$(( overall_exit > EXIT_SCRIPT ? overall_exit : EXIT_SCRIPT ))
        else
          check_failed=1
          add_result "$project_name" "failure" "$EXIT_CONTRACT" "$stage" "check $kind $method failed"
        fi
      fi
    done < <(python3 - "$smoke_json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    data = json.load(handle)
for check in data.get("checks", []):
    parts = [check.get("kind", "view"), check.get("method", "")]
    parts.extend(check.get("args", []))
    print("\t".join(parts))
PY
    )
    if [ "$check_failed" -ne 0 ]; then
      overall_exit=$(( overall_exit > EXIT_CONTRACT ? overall_exit : EXIT_CONTRACT ))
      add_result "$project_name" "failure" "$EXIT_CONTRACT" "$stage" "one or more contract checks failed"
      return
    fi
    if [ "$check_script_failed" -ne 0 ]; then
      return
    fi
  fi

  add_result "$project_name" "ok" "$EXIT_OK" "$stage" "all smoke steps succeeded"
}

# --- main -------------------------------------------------------------------

main() {
  if ! command -v thruput >/dev/null 2>&1; then
    echo "thruput CLI is not on PATH. Install it with:" >&2
    echo "  cargo install thruput --locked --version 0.49.1" >&2
    write_summary "error"
    exit "$EXIT_SCRIPT"
  fi

  mapfile -t projects < <(discover_projects)

  if [ "${#projects[@]}" -eq 0 ]; then
    add_result "(none)" "skipped" "$EXIT_OK" "discover" "no Thruput project discovered"
    write_summary "skipped"
    exit "$EXIT_OK"
  fi

  local project_dir
  for project_dir in "${projects[@]}"; do
    smoke_project "$project_dir"
  done

  if [ "$overall_exit" -eq "$EXIT_OK" ]; then
    write_summary "ok"
  elif [ "$overall_exit" -eq "$EXIT_NETWORK" ]; then
    write_summary "network_unavailable"
  elif [ "$overall_exit" -eq "$EXIT_CONTRACT" ]; then
    write_summary "contract_check_failure"
  else
    write_summary "error"
  fi
  exit "$overall_exit"
}

main "$@"
