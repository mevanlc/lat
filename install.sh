#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  ./install.sh [--bin-root dir] [--man-root dir]

Options:
  --bin-root DIR   Passed to `cargo install --root DIR` (installs to DIR/bin).
                   If omitted, no `--root` is passed to cargo.
  --man-root DIR   Directory containing `man/` (installs to DIR/man/man1/lat.1).
                   If omitted, defaults to "$HOME/.local/share".
  -h, --help       Show this help.
EOF
}

bin_root=""
man_root=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin-root)
      [[ $# -ge 2 ]] || { echo "error: --bin-root requires a value" >&2; usage >&2; exit 2; }
      bin_root="$2"
      shift 2
      ;;
    --man-root)
      [[ $# -ge 2 ]] || { echo "error: --man-root requires a value" >&2; usage >&2; exit 2; }
      man_root="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      break
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$script_dir"

if [[ -z "${man_root}" ]]; then
  : "${HOME:?HOME is not set}"
  man_root="${HOME}/.local/share"
fi

cargo_args=(install --path . --locked)
if [[ -n "${bin_root}" ]]; then
  cargo_args+=(--root "$bin_root")
fi

cargo "${cargo_args[@]}"

dest="${man_root}/man/man1/lat.1"
mkdir -p "$(dirname -- "$dest")"
install -m 0644 man/lat.1 "$dest"

echo "Installed lat manpage to: $dest"
