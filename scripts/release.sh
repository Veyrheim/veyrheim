#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

PUBLISH_CRATES=(
  veyrheim-core
  veyrheim-macros
  veyrheim-jsonld
  veyrheim-cache
  veyrheim-orm
  veyrheim-openapi
  veyrheim-http
  veyrheim-test
  veyrheim
)

usage() {
  cat <<'EOF'
Usage:
  ./scripts/release.sh check
  ./scripts/release.sh crates <VERSION> [--dry-run] [--allow-branch]
  ./scripts/release.sh cli <VERSION> [--dry-run] [--allow-branch]

Commands:
  check    Verify crate metadata, publish order, packaging, scripts, and workflows
  crates   Cut a local release commit and annotated tag v<VERSION> for the 9 crates
  cli      Cut a local release commit and annotated tag cli-v<VERSION> for veyrheim-cli
EOF
}

die() {
  echo "error: $*" >&2
  exit 1
}

validate_semver() {
  local version="$1"
  if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
    die "invalid SemVer version '$version' (expected X.Y.Z or X.Y.Z-prerelease)"
  fi
}

check_tag_absent() {
  local tag="$1"
  if git rev-parse -q --verify "refs/tags/$tag" >/dev/null 2>&1; then
    die "git tag '$tag' already exists"
  fi
}

check_git_clean_and_branch() {
  local allow_branch="$1"
  if [[ -n "$(git status --porcelain)" ]]; then
    die "working tree is not clean; commit or stash changes first"
  fi
  if [[ "$allow_branch" != "1" ]]; then
    local branch
    branch="$(git rev-parse --abbrev-ref HEAD)"
    if [[ "$branch" != "main" ]]; then
      die "must be on 'main' branch to cut a release (current: '$branch'; pass --allow-branch to override)"
    fi
  fi
}

run_check() {
  echo "==> Verifying workspace metadata and topological publish order..."
  local metadata_json
  metadata_json="$(cargo metadata --no-deps --format-version 1)"

  METADATA_JSON="$metadata_json" python3 - "${PUBLISH_CRATES[@]}" <<'PY'
import json
import os
import re
import sys
from pathlib import Path

publish_order = sys.argv[1:]
order_index = {name: idx for idx, name in enumerate(publish_order)}

root_toml = Path("Cargo.toml").read_text(encoding="utf-8")
m_pkg = re.search(
    r"(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\Z)",
    root_toml,
)
if not m_pkg:
    sys.exit("error: [workspace.package] section not found in Cargo.toml")

m_ver = re.search(r'(?m)^version\s*=\s*"([^"]+)"\s*$', m_pkg.group(1))
if not m_ver:
    sys.exit("error: version not found in [workspace.package]")
workspace_version = m_ver.group(1)

m_deps = re.search(
    r"(?ms)^\[workspace\.dependencies\]\s*(.*?)(?=^\[|\Z)",
    root_toml,
)
if not m_deps:
    sys.exit("error: [workspace.dependencies] section not found in Cargo.toml")
deps_block = m_deps.group(1)

errors = []

for crate in publish_order:
    pat = re.compile(
        r'(?m)^' + re.escape(crate) + r'\s*=\s*\{[^}]*version\s*=\s*"([^"]+)"[^}]*\}'
    )
    m = pat.search(deps_block)
    if not m:
        errors.append(
            "Cargo.toml [workspace.dependencies] missing version entry for " + crate
        )
    elif m.group(1) != workspace_version:
        errors.append(
            "Cargo.toml [workspace.dependencies] "
            + crate
            + " version "
            + m.group(1)
            + " != workspace version "
            + workspace_version
        )

metadata = json.loads(os.environ["METADATA_JSON"])
packages = {p["name"]: p for p in metadata["packages"]}

for crate in publish_order:
    if crate not in packages:
        errors.append("publishable crate missing from cargo metadata: " + crate)
        continue
    pkg = packages[crate]
    if pkg.get("publish") is not None:
        errors.append(crate + " must be publishable (publish = None), got " + repr(pkg.get("publish")))
    for field in ("description", "license", "repository", "documentation", "readme"):
        if not pkg.get(field):
            errors.append(crate + " is missing required metadata field: " + field)
    if pkg.get("version") != workspace_version:
        errors.append(
            crate
            + " version "
            + str(pkg.get("version"))
            + " != workspace version "
            + workspace_version
        )
    for dep in pkg.get("dependencies", []):
        if dep.get("kind") == "dev":
            continue
        dep_name = dep.get("name")
        if dep_name in order_index:
            if order_index[dep_name] >= order_index[crate]:
                errors.append(
                    "topological order violation: "
                    + crate
                    + " depends on "
                    + dep_name
                    + " which is not earlier in PUBLISH_CRATES"
                )

for private_crate in ("veyrheim-cli", "bookstore", "korsholm-api"):
    if private_crate not in packages:
        errors.append("private crate missing from cargo metadata: " + private_crate)
        continue
    pub = packages[private_crate].get("publish")
    if pub != []:
        errors.append(
            private_crate + " must have publish = false (publish == []), got " + repr(pub)
        )

if errors:
    for err in errors:
        print("error: " + err, file=sys.stderr)
    sys.exit(1)

print("  OK workspace version: " + workspace_version)
print("  OK 9 publishable crates verified in topological order")
print("  OK private crates (veyrheim-cli, bookstore, korsholm-api) have publish = false")
PY

  echo "==> Checking crate LICENSE.md copies and cargo package file lists for all 9 publishable crates..."
  for crate_dir in crates/*; do
    if [[ ! -f "$crate_dir/LICENSE.md" ]] || ! cmp -s LICENSE.md "$crate_dir/LICENSE.md"; then
      die "$crate_dir/LICENSE.md is missing or differs from root LICENSE.md"
    fi
    if [[ ! -f "$crate_dir/README.md" ]]; then
      die "$crate_dir/README.md is missing"
    fi
  done
  for crate in "${PUBLISH_CRATES[@]}"; do
    pkg_files="$(cargo package --list -p "$crate" --allow-dirty)"
    grep -qx 'README.md' <<<"$pkg_files" || die "$crate package list is missing README.md"
    grep -qx 'LICENSE.md' <<<"$pkg_files" || die "$crate package list is missing LICENSE.md"
    echo "  OK package list (includes README.md & LICENSE.md): $crate"
  done

  echo "==> Checking shell script syntax..."
  bash -n scripts/release.sh
  sh -n scripts/install.sh
  if [[ -f "../docs/public/install.sh" ]]; then
    if ! cmp -s scripts/install.sh ../docs/public/install.sh; then
      die "scripts/install.sh and ../docs/public/install.sh differ; sync them before releasing"
    fi
    echo "  OK scripts/install.sh matches ../docs/public/install.sh"
  fi
  echo "  OK scripts/release.sh and scripts/install.sh"

  if command -v ruby >/dev/null 2>&1; then
    echo "==> Checking GitHub Actions workflow YAML syntax..."
    ruby -ryaml -e 'Dir[".github/workflows/*.yml"].sort.each { |f| YAML.load_file(f); puts "  OK #{f}" }'
  else
    echo "  SKIP workflow YAML check (ruby not installed)"
  fi

  echo "Release check passed."
}

update_crates_cargo_toml() {
  local new_version="$1"
  python3 - "$new_version" "${PUBLISH_CRATES[@]}" <<'PY'
import re
import sys
from pathlib import Path

new_version = sys.argv[1]
crates = sys.argv[2:]
path = Path("Cargo.toml")
text = path.read_text(encoding="utf-8")

def replace_pkg_version(match):
    block = match.group(0)
    updated, count = re.subn(
        r'(?m)^(version\s*=\s*")[^"]+(")',
        r'\g<1>' + new_version + r'\g<2>',
        block,
        count=1,
    )
    if count != 1:
        sys.exit("error: failed to update [workspace.package].version in Cargo.toml")
    return updated

text, pkg_count = re.subn(
    r"(?ms)^\[workspace\.package\]\s*.*?(?=^\[|\Z)",
    replace_pkg_version,
    text,
    count=1,
)
if pkg_count != 1:
    sys.exit("error: [workspace.package] section not found in Cargo.toml")

def replace_workspace_deps(match):
    block = match.group(0)
    for crate in crates:
        pat = re.compile(
            r'(?m)^(' + re.escape(crate) + r'\s*=\s*\{[^}]*version\s*=\s*")[^"]+("[^}]*\})'
        )
        block, count = pat.subn(r'\g<1>' + new_version + r'\g<2>', block, count=1)
        if count != 1:
            sys.exit("error: failed to update workspace dependency version for " + crate)
    return block

text, deps_count = re.subn(
    r"(?ms)^\[workspace\.dependencies\]\s*.*?(?=^\[|\Z)",
    replace_workspace_deps,
    text,
    count=1,
)
if deps_count != 1:
    sys.exit("error: [workspace.dependencies] section not found in Cargo.toml")

path.write_text(text, encoding="utf-8")
PY
}

update_cli_cargo_toml() {
  local new_version="$1"
  python3 - "$new_version" <<'PY'
import re
import sys
from pathlib import Path

new_version = sys.argv[1]
path = Path("crates/veyrheim-cli/Cargo.toml")
text = path.read_text(encoding="utf-8")

def replace_pkg_version(match):
    block = match.group(0)
    updated, count = re.subn(
        r'(?m)^(version\s*=\s*")[^"]+(")',
        r'\g<1>' + new_version + r'\g<2>',
        block,
        count=1,
    )
    if count != 1:
        sys.exit("error: failed to update version in crates/veyrheim-cli/Cargo.toml")
    return updated

text, pkg_count = re.subn(
    r"(?ms)^\[package\]\s*.*?(?=^\[|\Z)",
    replace_pkg_version,
    text,
    count=1,
)
if pkg_count != 1:
    sys.exit("error: [package] section not found in crates/veyrheim-cli/Cargo.toml")

path.write_text(text, encoding="utf-8")
PY
}

update_changelog() {
  local tag="$1"
  local release_date
  release_date="$(date -u +%Y-%m-%d)"
  python3 - "$tag" "$release_date" <<'PY'
import sys
from pathlib import Path

tag = sys.argv[1]
release_date = sys.argv[2]
path = Path("CHANGELOG.md")
text = path.read_text(encoding="utf-8")

heading = "## [" + tag + "] - " + release_date
if heading in text:
    sys.exit(0)

marker = "## [Unreleased]"
idx = text.find(marker)
if idx == -1:
    sys.exit("error: '## [Unreleased]' heading not found in CHANGELOG.md")

insert_pos = idx + len(marker)
updated = text[:insert_pos] + "\n\n" + heading + text[insert_pos:]
path.write_text(updated, encoding="utf-8")
PY
}

run_crates_release() {
  local version="$1"
  local dry_run="$2"
  local allow_branch="$3"
  local tag="v${version}"
  local today
  today="$(date -u +%Y-%m-%d)"

  validate_semver "$version"
  check_tag_absent "$tag"

  if [[ "$dry_run" == "1" ]]; then
    echo "[dry-run] Planned crates release: ${tag}"
    echo "  - Update [workspace.package].version to \"${version}\" in Cargo.toml"
    echo "  - Update 9 internal [workspace.dependencies] versions to \"${version}\" in Cargo.toml:"
    for crate in "${PUBLISH_CRATES[@]}"; do
      echo "      * ${crate}"
    done
    echo "  - Insert heading '## [${tag}] - ${today}' in CHANGELOG.md"
    echo "  - Refresh Cargo.lock via cargo check --workspace --quiet"
    echo "  - Run make ci and ./scripts/release.sh check"
    echo "  - Commit: chore(release): release ${tag}"
    echo "  - Create annotated tag: ${tag}"
    echo ""
    run_check
    echo "[dry-run] No files or git state were modified."
    return 0
  fi

  check_git_clean_and_branch "$allow_branch"

  echo "==> Updating Cargo.toml to ${version}..."
  update_crates_cargo_toml "$version"

  echo "==> Updating CHANGELOG.md for ${tag}..."
  update_changelog "$tag"

  echo "==> Refreshing Cargo.lock..."
  cargo check --workspace --quiet

  echo "==> Running full CI and release checks..."
  make ci
  run_check

  git add Cargo.toml Cargo.lock CHANGELOG.md
  git commit -m "chore(release): release ${tag}"
  git tag -a "${tag}" -m "Release ${tag}"

  echo ""
  echo "Created commit and annotated tag ${tag}."
  echo "Push when ready:"
  echo "  git push origin main ${tag}"
}

run_cli_release() {
  local version="$1"
  local dry_run="$2"
  local allow_branch="$3"
  local tag="cli-v${version}"
  local today
  today="$(date -u +%Y-%m-%d)"

  validate_semver "$version"
  check_tag_absent "$tag"

  if [[ "$dry_run" == "1" ]]; then
    echo "[dry-run] Planned CLI release: ${tag}"
    echo "  - Update version to \"${version}\" in crates/veyrheim-cli/Cargo.toml ONLY"
    echo "  - Insert heading '## [${tag}] - ${today}' in CHANGELOG.md"
    echo "  - Refresh Cargo.lock"
    echo "  - Run veyrheim-cli fmt, clippy, test, and release build"
    echo "  - Commit: chore(release): release ${tag}"
    echo "  - Create annotated tag: ${tag}"
    echo ""
    echo "==> Verifying veyrheim-cli lint and tests..."
    cargo fmt --all -- --check
    cargo clippy -p veyrheim-cli --all-targets --all-features -- -D warnings
    cargo test -p veyrheim-cli --all-features
    echo "[dry-run] No files or git state were modified."
    return 0
  fi

  check_git_clean_and_branch "$allow_branch"

  echo "==> Updating crates/veyrheim-cli/Cargo.toml to ${version}..."
  update_cli_cargo_toml "$version"

  echo "==> Updating CHANGELOG.md for ${tag}..."
  update_changelog "$tag"

  echo "==> Refreshing Cargo.lock..."
  cargo check -p veyrheim-cli --quiet

  echo "==> Verifying veyrheim-cli..."
  cargo fmt --all -- --check
  cargo clippy -p veyrheim-cli --all-targets --all-features -- -D warnings
  cargo test -p veyrheim-cli --all-features
  cargo build -p veyrheim-cli --release

  git add crates/veyrheim-cli/Cargo.toml Cargo.lock CHANGELOG.md
  git commit -m "chore(release): release ${tag}"
  git tag -a "${tag}" -m "Release ${tag}"

  echo ""
  echo "Created commit and annotated tag ${tag}."
  echo "Push when ready:"
  echo "  git push origin main ${tag}"
}

main() {
  if [[ $# -lt 1 ]]; then
    usage
    exit 1
  fi

  local cmd="$1"
  shift

  case "$cmd" in
    check)
      run_check
      ;;
    crates|cli)
      if [[ $# -lt 1 ]]; then
        usage
        exit 1
      fi
      local version="$1"
      shift
      local dry_run="0"
      local allow_branch="0"
      while [[ $# -gt 0 ]]; do
        case "$1" in
          --dry-run)
            dry_run="1"
            ;;
          --allow-branch)
            allow_branch="1"
            ;;
          *)
            die "unknown option: $1"
            ;;
        esac
        shift
      done
      if [[ "$cmd" == "crates" ]]; then
        run_crates_release "$version" "$dry_run" "$allow_branch"
      else
        run_cli_release "$version" "$dry_run" "$allow_branch"
      fi
      ;;
    -h|--help|help)
      usage
      ;;
    *)
      die "unknown command: $cmd"
      ;;
  esac
}

main "$@"
