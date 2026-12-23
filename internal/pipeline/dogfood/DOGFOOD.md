# Sol Dogfood Runbook

This runbook is for engineers validating Sol as a first-time user would: create
a fresh workspace, deploy it to the local substrate, hit the running service,
and record every point of friction.

The goal is not to prove that individual components work. The goal is to prove
the product claim:

> From a prepared Sol substrate, a developer can create, deploy, and reach a new
> service in minutes without writing Kubernetes, Helm, Terraform, or CI glue.
>
> "Minutes" assumes the Docker image build cache is warm. The first `sol local deploy` on a
> machine that has never built the generated images also compiles the shared opam
> dependencies inside the image and takes several minutes (measured ~5m34s for the
> first workspace vs ~22s for the next one — see FRIC-024).

Run reports live in `internal/pipeline/dogfood/`. Each run produces one dated file there.

---

## Rules

- Start from a fresh generated workspace outside `examples/`.
- Do the first pass manually. Do not build a harness until the manual path is
  boring.
- Time each major command.
- Record every failure, confusing message, missing default, stale process, and
  documentation mismatch.
- Do not paper over failures with private knowledge. If a step requires context
  that is not in the command output or docs, log it.

---

## Prerequisites

### System packages (Ubuntu/Debian)

```bash
sudo apt-get update
sudo apt-get install -y \
  librdkafka-dev \
  libpq-dev \
  libpq5 \
  pkg-config \
  build-essential
```

`librdkafka-dev` and `libpq-dev` are needed at build time because the generated
workspace links Sol framework source (including C FFI stubs) via `vendor/`.
`libpq5` and `librdkafka1` are runtime dependencies of the `sol` binary itself —
install them before running any `sol` command, not just before `dune build`.

### OCaml toolchain

Install opam and OCaml 5.4.1:

```bash
bash -c "$(curl -fsSL https://opam.ocaml.org/install.sh)"
opam init --bare
opam switch create 5.4.1
eval $(opam env)
```

Install required packages:

```bash
opam install -y \
  eio eio_main \
  cohttp-eio \
  yojson \
  base64 \
  alcotest \
  cmdliner \
  caqti caqti-driver-postgresql caqti-eio
```

### Kubernetes toolchain

Tested versions — other versions may work but are not validated. Docker 29.x is
the daemon the local cluster is validated against; the k3d, kubectl and helm pins
live in one place,
[`internal/tooling/scripts/ci-toolchain.sh`](../../tooling/scripts/ci-toolchain.sh):

```bash
# User-local install, no root; ~/.local/bin is on PATH on most setups. Drop
# SOL_TOOLCHAIN_DEST to install into /usr/local/bin with sudo, as CI does.
SOL_TOOLCHAIN_DEST="$HOME/.local/bin" bash internal/tooling/scripts/ci-toolchain.sh

hash -r
which sol k3d helm kubectl   # sol must be the binary you built, not /usr/games/sol
```

The script downloads pinned release binaries directly rather than piping an
upstream install script to a shell: k3d's own `install.sh` targets
`/usr/local/bin` and its `K3D_INSTALL_DIR` override has been observed to fall
back to a sudo prompt anyway (FRIC-019).

If Docker was installed via apt and your user is not yet in the `docker` group,
either re-login or run `newgrp docker` before `sol local deploy` — otherwise
every k3d/kubectl call fails to reach the daemon.

k3d is pinned to the version in that script because `sol local deploy` passes
chart values tuned against it (Redpanda CPU/replica settings, node-exporter
disable flag). Older k3d versions may reject those values or install different
chart defaults.

Docker Engine 29 removed every Docker API below 1.44, while k3d's client still
speaks 1.43. `sol local deploy` bridges that automatically: it pins
`DOCKER_API_VERSION` to the daemon's minimum for its k3d calls (FRIC-017), so the
combination works without any manual environment changes.

`sol local deploy` builds through BuildKit when the `docker-buildx` plugin is present
(recommended: the generated Dockerfiles disable provenance/SBOM attestations,
which some cloud container runtimes cannot pull). Stock Ubuntu `docker.io`
ships no buildx plugin, so without it `sol local deploy` falls back to Docker's legacy
builder — which rejects the attestation flags outright — and prints a warning
instead (FRIC-018). Installing the `docker-buildx` package or dropping the
plugin into `~/.docker/cli-plugins/` restores the BuildKit path.

Separately, know what this substrate does **not** do: the k3s it ships (v1.27.4)
uses kube-router, which does not honour cross-namespace `namespaceSelector`
NetworkPolicy rules — `ipBlock` rules work, `namespaceSelector` rules never do,
and egress policy is not enforced at all. Expect that when testing policy
changes locally, and do not read a 200 from a policy experiment as proof the rule
matched. Bumping k3s does not change it: measured identically on v1.27.4 and
v1.35.5 (BUG-024).

These three versions are also hardcoded in `.github/workflows/ci.yml`'s
`golden-path-smoke` job (FRIC-009). No automated check keeps the two in
sync — update both by hand on any bump.

### Required on `PATH`

```
sol  dune  docker  kubectl  k3d  helm
```

**Watch for `/usr/games/sol`.** Ubuntu ships a solitaire game under that exact
name, so if the built `sol` is not first on `PATH`, every `sol …` invocation
silently runs the game — `sol --version` answers `Unknown option --version`, and
`sol --help` shows an unrelated program. Check `which sol` before starting and
fix the ordering (or use an absolute path / `alias sol=$SOL_HOME/.dogfood-bin/sol`).
The same applies inside helper shells (`sg`, `sh -c`) that may not source your
`PATH` setup (FRIC-028).

### Building the CLI from source

The `sol` binary is an OCaml 5.4+ project with eleven external `*-eio` opam
dependencies, several of which are not on opam yet. From a fresh machine:

```bash
# 1. Refresh the opam index (a stale index does not know about OCaml 5.4.1).
opam update

# 2. Toolchain. `dune-project` requires OCaml >= 5.4.0, and a new switch has no dune.
opam switch create 5.4.1
eval $(opam env)
opam install -y dune

# 3. Pin the external packages at the commits support-refs.txt declares (BUG-059),
#    then install sol's dependency closure.
bash internal/ci/pin-support-packages.sh
opam install -y --deps-only --with-test .

# 4. Build the CLI.
dune build cli/sol/bin/main.exe
```

`librdkafka-dev`, `libpq-dev`, and `libpq5` (above) are required for step 3 to
compile the C stubs; `dune` alone is not enough.

### Sol checkout

`sol new workspace` infers the Sol checkout from the binary path via
`/proc/self/exe`. If inference fails, set:

```bash
export SOL_HOME=/path/to/sol/checkout
```

---

## Fresh Run

Build the current CLI and put it first on PATH:

```bash
cd <your-sol-checkout>
eval $(opam env)
dune build cli/sol/bin/main.exe
export SOL_HOME=$(pwd)
mkdir -p "$SOL_HOME/.dogfood-bin"
ln -sf "$SOL_HOME/_build/default/cli/sol/bin/main.exe" "$SOL_HOME/.dogfood-bin/sol"
export PATH="$SOL_HOME/.dogfood-bin:$PATH"
hash -r
which sol   # must point at the freshly built binary
```

Do not dogfood an older installed `sol` from `~/.local/bin` or another checkout.

Create a fresh dogfood area:

```bash
mkdir -p ~/sol-dogfood
cd ~/sol-dogfood
rm -rf <workspace-name>
```

Generate a workspace:

```bash
/usr/bin/time -f 'elapsed=%E' sol new workspace <workspace-name>
cd <workspace-name>
```

Verify the generated workspace builds:

```bash
/usr/bin/time -f 'elapsed=%E' dune build
```

Provision or reconcile local substrate:

```bash
/usr/bin/time -f 'elapsed=%E' sol local deploy
```

Deploy services:

```bash
/usr/bin/time -f 'elapsed=%E' sol local deploy
```

Apply migrations:

```bash
/usr/bin/time -f 'elapsed=%E' sol migrate
```

Check status:

```bash
sol local status
```

Exercise the service:

```bash
curl http://localhost:8080/health

curl -X POST http://localhost:8080/charges \
  -H 'Content-Type: application/json' \
  -d '{"customer_id":"cus_test","amount_cents":777,"currency":"usd"}'

curl http://localhost:8080/notifications
```

Expected results:

- `/health` returns `ok`.
- `POST /charges` returns `{"id":"ch_...","accepted":true}`.
- `/notifications` includes the row — written by `notify_worker` after consuming
  the `Charged` Kafka event, not directly by the HTTP service.

---

## Useful Diagnostics

Cluster state:

```bash
kubectl get pods -A
k3d cluster list
```

Workspace pods (substitute your workspace name):

```bash
kubectl get pods -n <workspace>-payments
kubectl get pods -n <workspace>-comms
```

Application logs (Loki):

A Sol service does **not** echo its structured logs to container stdout —
`Sol_obs` pushes them straight to Loki. `kubectl logs` therefore shows only
container-level output (startup crashes, panics), not the `charge event received`
/ HTTP request lines. Use Loki for application logs:

```bash
# Prints a copyable Grafana Explore URL for the unit, then streams.
sol local logs --scope comms/notify_worker --no-follow

# Raw LogQL fallback. App-pushed streams carry a `service` label of the form
# <workspace>_<domain>_<unit> (e.g. dogfood_2026_09_13-notify-worker), so match
# on that rather than on `app`/`namespace`.
curl -sG http://localhost:3100/loki/api/v1/query_range \
  --data-urlencode 'query={service=~".*notify-worker.*"}' \
  --data-urlencode 'limit=20' | jq -r '.data.result[].values[][1]'
```

`kubectl logs` is still the right tool when the container never starts
(`CrashLoopBackOff`, image-pull errors, panics):

```bash
kubectl logs -n <workspace>-payments deploy/charge-svc --tail=120
kubectl logs -n <workspace>-comms deploy/notify-worker --tail=120
```

Generated runtime env:

```bash
kubectl get configmap -n <workspace>-payments charge-svc-env -o yaml
kubectl get configmap -n <workspace>-comms notify-worker-env -o yaml
```

Port-forward state:

```bash
ps -eo pid,sid,cmd | grep 'kubectl port-forward'
cat /tmp/sol-pf-charge-svc.log 2>/dev/null || true
```

---

## Run Report Template

Copy this into a new file `internal/pipeline/dogfood/RUN_<YYYY-MM-DD>.md` for each run.

```markdown
# Dogfood Run — <YYYY-MM-DD>

Engineer:
Machine/OS:
Sol commit:

## Tool versions

Docker:
k3d:
kubectl:
helm:
dune:
OCaml:

## Timings

| Step | Elapsed |
|------|---------|
| sol new workspace | |
| dune build | |
| sol local deploy, fresh cluster | |
| sol local deploy, existing cluster | |
| sol local deploy | |
| sol migrate | |
| first successful curl | |

Did the flow complete without manual intervention? yes/no
Could a new engineer understand the failure messages? yes/no

## Friction Log

_(one entry per issue; delete section if none)_

**Step:**
**Command:**
**Expected:**
**Actual:**
**Time lost:**
**Workaround:**
**Blocks two-minute claim?** yes/no
**Suggested fix:**

## Findings

_(anything discovered about correctness, messaging, or missing defaults)_

## Tickets filed

_(links or IDs of any tickets created from friction/findings above)_
```

---

## Current Known Gaps

- The local dogfood path uses a source link into a Sol checkout under
  `vendor/framework`. This unblocks dogfood, but it is
  not the final distribution model. The long-term answer is opam packages or an
  explicit `sol sdk vendor` command.
- `sol local deploy` is substrate bootstrap/reconcile work. It should not be counted as
  everyday deploy latency once a substrate exists.

---

## Success Bar

A run is successful when an engineer can start from an empty dogfood directory
and reach all of these without editing generated files:

- generated workspace builds
- local substrate is healthy
- `sol local deploy` deploys all generated services
- `sol migrate` applies migrations
- `sol local status` shows ready pods and a reachable URL
- `curl /health` succeeds
- `POST /charges` publishes a `Charged` Kafka event
- `notify_worker` consumes the event and writes the notification row
- `GET /notifications` shows the worker-written record
