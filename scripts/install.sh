#!/bin/sh
set -eu

VEYRHEIM_REPO="${VEYRHEIM_REPO:-Veyrheim/veyrheim}"
VEYRHEIM_INSTALL_DIR="${VEYRHEIM_INSTALL_DIR:-$HOME/.local/bin}"
VEYRHEIM_VERSION="${VEYRHEIM_VERSION:-}"

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    die "required command not found: $1"
  fi
}

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Darwin)
      target_os="apple-darwin"
      ;;
    Linux)
      target_os="unknown-linux-gnu"
      ;;
    *)
      die "unsupported operating system: $os"
      ;;
  esac

  case "$arch" in
    arm64|aarch64)
      target_arch="aarch64"
      ;;
    x86_64|amd64)
      target_arch="x86_64"
      ;;
    *)
      die "unsupported architecture: $arch"
      ;;
  esac

  printf '%s-%s\n' "$target_arch" "$target_os"
}

resolve_tag() {
  if [ -n "$VEYRHEIM_VERSION" ]; then
    case "$VEYRHEIM_VERSION" in
      cli-v*)
        printf '%s\n' "$VEYRHEIM_VERSION"
        ;;
      v*)
        printf 'cli-%s\n' "$VEYRHEIM_VERSION"
        ;;
      *)
        printf 'cli-v%s\n' "$VEYRHEIM_VERSION"
        ;;
    esac
    return 0
  fi

  api_url="https://api.github.com/repos/${VEYRHEIM_REPO}/releases"
  tag="$(curl -fsSL -H "Accept: application/vnd.github+json" -H "User-Agent: veyrheim-installer" "$api_url" | grep -o '"tag_name"[[:space:]]*:[[:space:]]*"cli-v[^"]*"' | head -n 1 | sed 's/.*"cli-v/cli-v/; s/"$//')"
  if [ -z "$tag" ]; then
    die "could not determine latest cli-v* release from ${api_url}"
  fi
  printf '%s\n' "$tag"
}

verify_sha256() {
  archive_path="$1"
  sums_path="$2"
  archive_name="$(basename "$archive_path")"

  expected="$(awk -v name="$archive_name" '$2 == name || $2 == "*" name { print $1; exit }' "$sums_path")"
  if [ -z "$expected" ]; then
    die "checksum for ${archive_name} not found in SHA256SUMS.txt"
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$archive_path" | awk '{ print $1 }')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$archive_path" | awk '{ print $1 }')"
  else
    die "neither sha256sum nor shasum is installed"
  fi

  if [ "$actual" != "$expected" ]; then
    die "SHA-256 mismatch for ${archive_name} (expected ${expected}, got ${actual})"
  fi
}

main() {
  if [ "$#" -gt 0 ] && [ -n "$1" ]; then
    VEYRHEIM_VERSION="$1"
  fi

  need_cmd curl
  need_cmd tar
  need_cmd mktemp

  target="$(detect_target)"
  tag="$(resolve_tag)"
  archive="veyrheim-${tag}-${target}.tar.gz"
  base_url="https://github.com/${VEYRHEIM_REPO}/releases/download/${tag}"

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' EXIT INT TERM

  printf 'Downloading %s...\n' "$archive"
  curl -fsSL "${base_url}/${archive}" -o "${tmpdir}/${archive}"
  curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${tmpdir}/SHA256SUMS.txt"

  verify_sha256 "${tmpdir}/${archive}" "${tmpdir}/SHA256SUMS.txt"

  tar -xzf "${tmpdir}/${archive}" -C "$tmpdir"
  if [ ! -f "${tmpdir}/veyrheim" ]; then
    die "extracted archive did not contain 'veyrheim' binary"
  fi

  mkdir -p "$VEYRHEIM_INSTALL_DIR"
  tmp_bin="${VEYRHEIM_INSTALL_DIR}/.veyrheim.tmp.$$"
  cp "${tmpdir}/veyrheim" "$tmp_bin"
  chmod 755 "$tmp_bin"
  mv -f "$tmp_bin" "${VEYRHEIM_INSTALL_DIR}/veyrheim"

  installed_version="$("${VEYRHEIM_INSTALL_DIR}/veyrheim" --version)"
  printf 'Installed %s to %s/veyrheim\n' "$installed_version" "$VEYRHEIM_INSTALL_DIR"

  case ":${PATH}:" in
    *":${VEYRHEIM_INSTALL_DIR}:"*)
      ;;
    *)
      printf '\nAdd %s to your PATH:\n' "$VEYRHEIM_INSTALL_DIR"
      printf '  export PATH="%s:$PATH"\n' "$VEYRHEIM_INSTALL_DIR"
      ;;
  esac
}

main "$@"
