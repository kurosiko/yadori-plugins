#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HOSTS=()
KEY_PATH=""
ALLOW_UNSIGNED=0
OUT_PATH=""
WASM_PATH=""
YADORI_CLI="yadori"
BUILDER="${YADORI_CARGO_BUILDER:-cargo}"
SKIP_BUILD=0

usage() {
  cat <<'EOF'
Usage: scripts/pack.sh [options] (--key <signing.key> | --allow-unsigned) --out <classroom.yadori>

Options:
  --host <hostname>     Additional allowed HTTPS host (repeatable, supports leading '*.').
                        Built-in hosts (classroom.googleapis.com, oauth2.googleapis.com)
                        from manifest.json are always kept without duplicates.
  --key <path>          Ed25519 signing key created by `yadori keygen`.
  --allow-unsigned      Allow omitting --key (dev/dry-run only; cannot be installed without dev mode).
  --out <path>          Output .yadori package path.
  --wasm <path>         Use an explicit prebuilt .wasm binary (implies --skip-build).
  --yadori-cli <bin>    Path to yadori CLI binary (default: yadori).
  --builder <bin>       Cargo-compatible builder binary (default: $YADORI_CARGO_BUILDER or cargo).
  --skip-build          Reuse ${CARGO_TARGET_DIR:-target}/wasm32-wasip2/release/classroom.wasm.
EOF
}

while (( $# > 0 )); do
  case "$1" in
    --host)
      HOSTS+=("${2:-}")
      shift 2
      ;;
    --key)
      KEY_PATH="${2:-}"
      shift 2
      ;;
    --allow-unsigned)
      ALLOW_UNSIGNED=1
      shift
      ;;
    --out)
      OUT_PATH="${2:-}"
      shift 2
      ;;
    --wasm)
      WASM_PATH="${2:-}"
      SKIP_BUILD=1
      shift 2
      ;;
    --yadori-cli)
      YADORI_CLI="${2:-}"
      shift 2
      ;;
    --builder)
      BUILDER="${2:-}"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -z "$OUT_PATH" ]]; then
  echo "--out is required." >&2
  usage >&2
  exit 2
fi
if [[ -z "$KEY_PATH" && "$ALLOW_UNSIGNED" -eq 0 ]]; then
  echo "--key is required (or pass --allow-unsigned for dev/dry-run only)." >&2
  usage >&2
  exit 2
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  if ! command -v "$BUILDER" >/dev/null 2>&1; then
    echo "Builder binary not found: $BUILDER" >&2
    exit 1
  fi
  "$BUILDER" build --manifest-path "$ROOT/Cargo.toml" --locked --release --target wasm32-wasip2
fi

if [[ -n "$WASM_PATH" ]]; then
  WASM="$WASM_PATH"
else
  WASM="${CARGO_TARGET_DIR:-$ROOT/target}/wasm32-wasip2/release/classroom.wasm"
fi
if [[ ! -f "$WASM" ]]; then
  echo "Missing WASM binary: $WASM" >&2
  exit 1
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/yadori-classroom-pack.XXXXXX")"
chmod 700 "$TMP"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/src"

python3 - "$ROOT" "$TMP/src" "${HOSTS[@]}" <<'PY'
import json, shutil, sys
from pathlib import Path

root = Path(sys.argv[1])
out_dir = Path(sys.argv[2])
cli_hosts = sys.argv[3:]

manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
rules = []
seen = set()

def add_rule(raw_host: str, schemes=None, ports=None) -> None:
    host = raw_host.strip().lower()
    if not host or "://" in host or "/" in host or "?" in host or "#" in host or any(c.isspace() for c in host):
        raise SystemExit(f"Invalid hostname supplied (expected bare DNS host or '*.domain'): len={len(host)}")
    norm_schemes = schemes or ["https"]
    norm_ports = [int(p) for p in (ports or [443])]
    key = (host, tuple(norm_ports))
    if key not in seen:
        seen.add(key)
        rules.append({"host": host, "schemes": norm_schemes, "ports": norm_ports})

for existing in manifest.get("permissions", {}).get("network") or []:
    add_rule(existing["host"], existing.get("schemes"), existing.get("ports"))

for h in cli_hosts:
    add_rule(h, ["https"], [443])

if not rules:
    raise SystemExit("No valid HTTPS hosts resolved for permissions.network.")

manifest["permissions"]["network"] = rules
(out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
shutil.copyfile(root / "README.md", out_dir / "README.md")
print(f"network_rules={len(rules)}")
PY

mkdir -p "$(dirname "$OUT_PATH")"
PACK_ARGS=(plugin pack "$TMP/src" --wasm "$WASM" --out "$OUT_PATH")
INSPECT_ARGS=(plugin inspect)
EXPECT_SIGNED=0
if [[ -n "$KEY_PATH" ]]; then
  PACK_ARGS+=(--key "$KEY_PATH")
  EXPECT_SIGNED=1
else
  INSPECT_ARGS+=(--allow-unsigned)
fi
INSPECT_ARGS+=("$OUT_PATH")

"$YADORI_CLI" "${PACK_ARGS[@]}"

"$YADORI_CLI" "${INSPECT_ARGS[@]}" > "$TMP/inspect.json"

python3 - "$EXPECT_SIGNED" "$TMP/inspect.json" <<'PY'
import json, sys
from pathlib import Path
expect_signed = sys.argv[1] == "1"
data = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8"))
pid = data["id"]
ver = data["version"]
ntools = len(data["tools"])
warnings = data.get("warnings", [])
signed = bool(data.get("publisher_fingerprint"))
if (expect_signed and not signed) or warnings:
    types = [w.split("(")[0].split("{")[0].strip() for w in warnings]
    raise SystemExit(f"inspect failed: signed={signed} expect_signed={expect_signed} warnings={types}")
print(f"inspect_ok id={pid} version={ver} tools={ntools} warnings=0 signed={signed}")
PY
