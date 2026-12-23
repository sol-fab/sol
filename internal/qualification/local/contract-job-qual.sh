#!/usr/bin/env bash
# Focused local qualification for Sol's in-cluster contract reconciliation Job.
#
# This is a disposable k3d run, not production qualification. It exercises the
# production Job manifest, ConfigMap projection delivery, schema-registry
# registration, compatibility rejection, idempotency, failure/retry, and two
# concurrent reconciliation processes.
#
# Redpanda's Seastar runtime needs fs.aio-max-nr >= 66559. That is a Docker
# Desktop/WSL host prerequisite, not a Sol runtime dependency; preflight checks
# it and diagnoses or raises the host limit explicitly.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
SOL="${SOL:-$ROOT/_build/default/cli/bin/main.exe}"
HELPER="${HELPER:-$ROOT/_build/default/internal/qualification/local/contract_job_qual.exe}"
CLUSTER="${CLUSTER:-sol-w2-contract}"
NAMESPACE="${NAMESPACE:-contract-qual}"
KEEP="${KEEP:-0}"
RUNNER_IMAGE="${RUNNER_IMAGE:-sol-contract-runner:w2-qual}"
LOG_DIR="${LOG_DIR:-/tmp/sol-w2-contract-$(date -u +%Y%m%d-%H%M%S)}"

source "$ROOT/platform/local/scripts/lib/images.sh"
REDPANDA_IMAGE="${REDPANDA_IMAGE:-$SOL_IMAGE_REDPANDA}"

PF_PID=""
CLUSTER_CREATED=0
KUBE=""
CONTEXT=""

say() { printf '[%s] %s\n' "$(date -u +%H:%M:%SZ)" "$*"; }
fail() {
  printf 'contract-job-qual: %s\n' "$*" >&2
  exit 1
}
need_tool() { command -v "$1" >/dev/null 2>&1 || fail "$1 is not on PATH"; }

cleanup() {
  local status=$?
  if [ -n "$PF_PID" ]; then kill "$PF_PID" 2>/dev/null || true; fi
  if [ "$CLUSTER_CREATED" = 1 ]; then
    if [ "$KEEP" = 1 ]; then
      printf 'cluster retained: k3d-%s\n' "$CLUSTER" >>"$LOG_DIR/teardown-verdict.txt"
    else
      say "cleanup: deleting cluster $CLUSTER"
      if ! k3d cluster delete "$CLUSTER" >>"$LOG_DIR/cluster-delete.log" 2>&1; then
        say "cleanup: k3d cluster delete failed (see $LOG_DIR/cluster-delete.log)"
      fi
    fi
  fi
  exit "$status"
}
trap cleanup EXIT

ensure_aio_limit() {
  local current
  current="$(
    docker run --rm --privileged alpine:3.20 sh -c \
      'cat /proc/sys/fs/aio-max-nr' 2>/dev/null || true
  )"
  if [ -z "$current" ] || ! [[ "$current" =~ ^[0-9]+$ ]]; then
    fail "could not read the Docker Desktop/WSL VM's fs.aio-max-nr; Redpanda requires at least 66559. This is a local Redpanda host prerequisite, not a Sol runtime dependency."
  fi
  if [ "$current" -lt 66559 ]; then
    say "raising Docker Desktop/WSL fs.aio-max-nr from $current to 1048576 (local Redpanda host prerequisite, not a Sol runtime dependency)"
    if command -v wsl.exe >/dev/null 2>&1; then
      wsl.exe -d docker-desktop -- sysctl -w fs.aio-max-nr=1048576 \
        >>"$LOG_DIR/aio-limit.log" 2>&1 || true
    else
      docker run --rm --privileged alpine:3.20 \
        sysctl -w fs.aio-max-nr=1048576 >>"$LOG_DIR/aio-limit.log" 2>&1 || true
    fi
    current="$(
      docker run --rm --privileged alpine:3.20 sh -c \
        'cat /proc/sys/fs/aio-max-nr' 2>/dev/null || true
    )"
  fi
  if [ -z "$current" ] || ! [[ "$current" =~ ^[0-9]+$ ]] || [ "$current" -lt 66559 ]; then
    fail "Docker Desktop/WSL host prerequisite remains unmet: fs.aio-max-nr is $current, Redpanda requires at least 66559. This is not a Sol failure; raise it (for example with 'wsl.exe -d docker-desktop -- sysctl -w fs.aio-max-nr=1048576' on WSL or the equivalent on the Docker host) and rerun."
  fi
  say "Docker VM fs.aio-max-nr is $current"
}

write_identity() {
  {
    printf 'started_utc\t%s\n' "$(date -u +%FT%TZ)"
    printf 'sol_revision\t%s\n' "$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || printf unknown)"
    printf 'sol_version\t%s\n' "$("$SOL" --version 2>/dev/null || printf unknown)"
    printf 'cluster\t%s\n' "$CLUSTER"
    printf 'namespace\t%s\n' "$NAMESPACE"
    printf 'runner_image\t%s\n' "$RUNNER_IMAGE"
    printf 'redpanda_image\t%s\n' "$REDPANDA_IMAGE"
    printf 'k3d\t%s\n' "$(k3d version 2>/dev/null | head -n 1 || printf unknown)"
    printf 'docker\t%s\n' "$(docker version --format '{{.Server.Version}}' 2>/dev/null || printf unknown)"
    printf 'kubectl\t%s\n' "$(kubectl version --client 2>/dev/null | head -n 1 || printf unknown)"
    printf 'kernel\t%s\n' "$(uname -srm)"
  } >"$LOG_DIR/run-identity.txt"
}

preflight() {
  say "preflight"
  mkdir -p "$LOG_DIR"
  need_tool docker
  need_tool k3d
  need_tool kubectl
  need_tool curl
  need_tool python3
  [ -x "$SOL" ] || fail "Sol binary is not executable: $SOL"
  [ -x "$HELPER" ] || fail "qualification helper is not executable: $HELPER"
  docker version >/dev/null 2>&1 || fail "Docker is not available"
  if k3d cluster list 2>/dev/null | awk -v c="$CLUSTER" '$1 == c { found = 1 } END { exit !found }'; then
    fail "cluster $CLUSTER already exists; choose another CLUSTER or delete it first"
  fi
  write_identity
  ensure_aio_limit
}

create_cluster() {
  say "creating cluster $CLUSTER"
  k3d cluster create "$CLUSTER" \
    --servers 1 --agents 0 \
    --k3s-arg "--disable=traefik@server:0" \
    --wait >"$LOG_DIR/cluster-create.log" 2>&1
  CLUSTER_CREATED=1
  KUBE="$LOG_DIR/kubeconfig.yaml"
  CONTEXT="k3d-$CLUSTER"
  k3d kubeconfig get "$CLUSTER" >"$KUBE" 2>"$LOG_DIR/kubeconfig.err"
  export KUBECONFIG="$KUBE"
  kubectl --context "$CONTEXT" get nodes >"$LOG_DIR/nodes.txt"
}

kc() { kubectl --context "$CONTEXT" "$@"; }

build_runner() {
  say "building Sol runner image $RUNNER_IMAGE"
  local context="$LOG_DIR/runner-context"
  mkdir -p "$context" "$LOG_DIR/docker-config"
  cp "$SOL" "$context/sol"
  chmod 0755 "$context/sol"
  DOCKER_CONFIG="$LOG_DIR/docker-config" DOCKER_BUILDKIT=0 \
    docker build -f "$ROOT/internal/tooling/release/migration-runner.Dockerfile" \
      -t "$RUNNER_IMAGE" "$context" >"$LOG_DIR/runner-build.log" 2>&1
  k3d image import "$RUNNER_IMAGE" -c "$CLUSTER" >"$LOG_DIR/runner-import.log" 2>&1
  say "runner image imported"
}

deploy_redpanda() {
  say "deploying Redpanda and the schema registry"
  cat >"$LOG_DIR/redpanda.yaml" <<YAML
apiVersion: v1
kind: Namespace
metadata:
  name: redpanda
---
apiVersion: v1
kind: Namespace
metadata:
  name: $NAMESPACE
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: redpanda
  namespace: redpanda
spec:
  replicas: 1
  selector:
    matchLabels:
      app: redpanda
  template:
    metadata:
      labels:
        app: redpanda
    spec:
      containers:
        - name: redpanda
          image: $REDPANDA_IMAGE
          args:
            - redpanda
            - start
            - --overprovisioned
            - --smp
            - "1"
            - --memory
            - 512M
            - --reserve-memory
            - 0M
            - --node-id
            - "0"
            - --check=false
            - --kafka-addr
            - 0.0.0.0:9092
            - --advertise-kafka-addr
            - redpanda.redpanda.svc.cluster.local:9092
            - --schema-registry-addr
            - 0.0.0.0:8081
          ports:
            - name: kafka
              containerPort: 9092
            - name: schema-registry
              containerPort: 8081
            - name: admin
              containerPort: 9644
          readinessProbe:
            httpGet:
              path: /subjects
              port: 8081
            initialDelaySeconds: 2
            periodSeconds: 2
            failureThreshold: 30
---
apiVersion: v1
kind: Service
metadata:
  name: redpanda
  namespace: redpanda
spec:
  selector:
    app: redpanda
  ports:
    - name: kafka
      port: 9092
      targetPort: 9092
    - name: schema-registry
      port: 8081
      targetPort: 8081
    - name: admin
      port: 9644
      targetPort: 9644
YAML
  kc apply -f "$LOG_DIR/redpanda.yaml" >"$LOG_DIR/redpanda-apply.log" 2>&1
  if ! kc -n redpanda rollout status deployment/redpanda --timeout=300s \
    >"$LOG_DIR/redpanda-rollout.log" 2>&1; then
    kc -n redpanda get pods -o wide >"$LOG_DIR/redpanda-pods-failed.txt" 2>&1 || true
    kc -n redpanda describe pod -l app=redpanda >"$LOG_DIR/redpanda-describe-failed.txt" 2>&1 || true
    kc -n redpanda logs deployment/redpanda --tail=200 >"$LOG_DIR/redpanda-logs-failed.txt" 2>&1 || true
    fail "Redpanda did not become ready; see $LOG_DIR/redpanda-rollout.log"
  fi
  local port
  port="$(
    python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
  )"
  REGISTRY_PORT="$port"
  kc -n redpanda port-forward svc/redpanda "$REGISTRY_PORT:8081" \
    >"$LOG_DIR/port-forward.log" 2>&1 &
  PF_PID=$!
  local ready=0
  for _ in $(seq 1 100); do
    if curl -fsS "http://127.0.0.1:$REGISTRY_PORT/subjects" \
      >"$LOG_DIR/registry-subjects-initial.json" 2>/dev/null; then
      ready=1
      break
    fi
    sleep 0.2
  done
  [ "$ready" = 1 ] || fail "schema registry did not answer through the port-forward"
  say "schema registry is reachable on 127.0.0.1:$REGISTRY_PORT"
}

write_registry_check() {
  cat >"$LOG_DIR/check_registry.py" <<'PY'
import json
import sys
import urllib.parse
import urllib.request

base, expected_path = sys.argv[1], sys.argv[2]
expected = {line.strip() for line in open(expected_path, encoding="utf-8") if line.strip()}


def get(path):
    with urllib.request.urlopen(base + path, timeout=10) as response:
        return json.load(response)


subjects = set(get("/subjects"))
if subjects != expected:
    raise SystemExit(f"subjects differ: observed {sorted(subjects)}, expected {sorted(expected)}")
for subject in sorted(expected):
    quoted = urllib.parse.quote(subject, safe="")
    versions = get(f"/subjects/{quoted}/versions")
    if versions != [1]:
        raise SystemExit(f"{subject}: versions {versions}, expected [1]")
    config = get(f"/config/{quoted}")
    if config.get("compatibilityLevel") != "FULL":
        raise SystemExit(f"{subject}: compatibility {config!r}, expected FULL")
print(f"registry: {len(expected)} subject(s), compatibility FULL, versions [1]")
PY
}

prepare_projection() {
  say "building the declared projection and its incompatible variant"
  local workspaces="$LOG_DIR/workspaces"
  mkdir -p "$workspaces"
  (cd "$workspaces" && "$SOL" new workspace contractqual \
    >"$LOG_DIR/new-workspace.log" 2>&1)
  local good_ws="$workspaces/contractqual"
  local bad_ws="$workspaces/contractqual-bad"
  cp -R "$good_ws" "$bad_ws"
  python3 - "$bad_ws/events/payments/sol.toml" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = '"amount_cents":   { "type": "integer" }'
new = '"amount_cents":   { "type": "string" }'
if old not in text:
    raise SystemExit("could not find the generated amount_cents schema")
path.write_text(text.replace(old, new, 1))
PY
  (cd "$good_ws" && "$SOL" contract project >"$LOG_DIR/projection-good.json")
  (cd "$bad_ws" && "$SOL" contract project >"$LOG_DIR/projection-bad.json")
  python3 - "$LOG_DIR/projection-good.json" "$LOG_DIR/projection-bad.json" \
    >"$LOG_DIR/expected-subjects.txt" <<'PY'
import json
import sys

good = json.load(open(sys.argv[1], encoding="utf-8"))
bad = json.load(open(sys.argv[2], encoding="utf-8"))
if good.get("version") != 1 or bad.get("version") != 1:
    raise SystemExit("projection version is not 1")
good_topics = [event["topic"] for event in good["events"]]
bad_topics = [event["topic"] for event in bad["events"]]
if good_topics != bad_topics:
    raise SystemExit("the incompatible projection does not target the same topics")
if [event["schema"] for event in good["events"]] == [event["schema"] for event in bad["events"]]:
    raise SystemExit("the incompatible projection does not change a schema")
for topic in good_topics:
    print(topic + "-value")
PY
  write_registry_check
  say "projection prepared for $(tr '\n' ' ' <"$LOG_DIR/expected-subjects.txt")"
}

run_helper() {
  local name="$1"
  local projection="$2"
  say "contract Job: $name"
  "$HELPER" \
    --namespace "$NAMESPACE" \
    --image "$RUNNER_IMAGE" \
    --projection "$projection" \
    --context "$CONTEXT" >"$LOG_DIR/$name.out" 2>&1
}

check_registry() {
  local name="$1"
  python3 "$LOG_DIR/check_registry.py" \
    "http://127.0.0.1:$REGISTRY_PORT" "$LOG_DIR/expected-subjects.txt" \
    >"$LOG_DIR/registry-check-$name.log"
  cat "$LOG_DIR/registry-check-$name.log"
}

capture_failed_job() {
  kc -n "$NAMESPACE" get jobs -o name >"$LOG_DIR/failed-jobs.txt" 2>&1
  [ -s "$LOG_DIR/failed-jobs.txt" ] || fail "the failed reconciliation Job was not retained"
  kc -n "$NAMESPACE" get jobs -o yaml >"$LOG_DIR/failed-jobs.yaml" 2>&1
  kc -n "$NAMESPACE" get configmaps -o yaml >"$LOG_DIR/failed-configmaps.yaml" 2>&1
  while IFS= read -r job; do
    [ -n "$job" ] || continue
    kc -n "$NAMESPACE" logs "job/${job##*/}" \
      >"$LOG_DIR/failed-${job##*/}.logs" 2>&1 || true
  done <"$LOG_DIR/failed-jobs.txt"
}

cleanup_failed_jobs() {
  kc -n "$NAMESPACE" get jobs -o name 2>/dev/null |
    while IFS= read -r job; do
      [ -n "$job" ] || continue
      kc -n "$NAMESPACE" delete "$job" --ignore-not-found >/dev/null 2>&1 || true
    done
  kc -n "$NAMESPACE" get configmaps -o name 2>/dev/null |
    while IFS= read -r configmap; do
      case "$configmap" in
        configmap/sol-contract-*)
          kc -n "$NAMESPACE" delete "$configmap" --ignore-not-found >/dev/null 2>&1 || true
          ;;
      esac
    done
}

qualify() {
  build_runner
  deploy_redpanda
  prepare_projection

  run_helper job-good-1 "$LOG_DIR/projection-good.json"
  check_registry good-1

  run_helper job-good-2 "$LOG_DIR/projection-good.json"
  check_registry good-2-idempotent

  set +e
  "$HELPER" \
    --namespace "$NAMESPACE" \
    --image "$RUNNER_IMAGE" \
    --projection "$LOG_DIR/projection-bad.json" \
    --context "$CONTEXT" >"$LOG_DIR/job-bad.out" 2>&1
  bad_rc=$?
  set -e
  [ "$bad_rc" -ne 0 ] || fail "the incompatible projection was accepted"
  grep -Fq "HTTP 409" "$LOG_DIR/job-bad.out" || fail "the failure does not report the registry rejection"
  grep -Fq "incompatible" "$LOG_DIR/job-bad.out" || fail "the failure does not name incompatibility"
  grep -Fq "FULL" "$LOG_DIR/job-bad.out" || fail "the failure does not name FULL compatibility"
  capture_failed_job
  check_registry after-bad

  run_helper job-retry-good "$LOG_DIR/projection-good.json"
  check_registry retry-good

  set +e
  "$HELPER" --namespace "$NAMESPACE" --image "$RUNNER_IMAGE" \
    --projection "$LOG_DIR/projection-good.json" --context "$CONTEXT" \
    >"$LOG_DIR/job-concurrent-a.out" 2>&1 &
  concurrent_a=$!
  "$HELPER" --namespace "$NAMESPACE" --image "$RUNNER_IMAGE" \
    --projection "$LOG_DIR/projection-good.json" --context "$CONTEXT" \
    >"$LOG_DIR/job-concurrent-b.out" 2>&1 &
  concurrent_b=$!
  wait "$concurrent_a"; concurrent_a_rc=$?
  wait "$concurrent_b"; concurrent_b_rc=$?
  set -e
  [ "$concurrent_a_rc" -eq 0 ] || fail "concurrent reconciliation A failed"
  [ "$concurrent_b_rc" -eq 0 ] || fail "concurrent reconciliation B failed"
  check_registry concurrent

  cleanup_failed_jobs
  kc -n "$NAMESPACE" get jobs -o name >"$LOG_DIR/jobs-after-cleanup.txt" 2>&1
  [ ! -s "$LOG_DIR/jobs-after-cleanup.txt" ] || fail "a Sol contract Job remained after successful reconciliation"
  say "all contract reconciliation checks passed"
}

teardown_cluster() {
  say "tearing down cluster $CLUSTER"
  kc get nodes -o wide >"$LOG_DIR/nodes-final.txt" 2>&1 || true
  k3d cluster delete "$CLUSTER" >"$LOG_DIR/cluster-delete.log" 2>&1
  CLUSTER_CREATED=0
  local clusters containers
  if ! clusters="$(k3d cluster list 2>/dev/null)"; then
    clusters="UNKNOWN"
  fi
  if ! containers="$(docker ps -a --filter "name=k3d-$CLUSTER" --format '{{.Names}}' 2>/dev/null)"; then
    containers="UNKNOWN"
  fi
  local cluster_verdict container_verdict
  if printf '%s\n' "$clusters" | awk -v c="$CLUSTER" '$1 == c { found = 1 } END { exit !found }'; then
    cluster_verdict=PRESENT
  elif [ "$clusters" = "UNKNOWN" ]; then
    cluster_verdict=UNKNOWN
  else
    cluster_verdict=ABSENT
  fi
  if [ "$containers" = UNKNOWN ] || [ -z "$containers" ]; then
    if [ "$containers" = UNKNOWN ]; then container_verdict=UNKNOWN; else container_verdict=ABSENT; fi
  else
    container_verdict=PRESENT
  fi
  printf 'cluster\t%s\ncontainers\t%s\n' "$cluster_verdict" "$container_verdict" \
    >"$LOG_DIR/teardown-verdict.txt"
  if [ "$cluster_verdict/$container_verdict" != "ABSENT/ABSENT" ]; then
    fail "teardown did not establish cluster/container absence: $cluster_verdict/$container_verdict"
  fi
  say "teardown verified: cluster and containers ABSENT"
}

preflight
create_cluster
qualify
if [ "$KEEP" = 1 ]; then
  say "keeping cluster $CLUSTER (KEEP=1)"
else
  teardown_cluster
fi
say "evidence written to $LOG_DIR"
