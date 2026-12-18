#!/usr/bin/env bash
# Photon Painter universal installer / updater / uninstaller (GitHub Releases).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --update
#   curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --uninstall
#
# Run with --help for all options.

set -euo pipefail

APP_NAME="photon-painter"
APP_LABEL="Photon Painter"
FLATPAK_ID="io.github.tienv2i.PhotonPainter"
REPO="${PHOTON_PAINTER_REPO:-tienv2i/photon-painter}"
DEFAULT_VERSION="v1.4.1-beta"

ACTION="install"
METHOD="auto"
METHOD_EXPLICIT=0
VERSION=""
INCLUDE_PRE=0
PREFIX="${HOME}/.local"
INSTALL_DESKTOP=1
SKIP_VERIFY=0
FORCE=0
DRY_RUN=0

INSTALLED_METHOD=""
INSTALLED_VER=""
RESOLVED_TAG=""
RESOLVED_ASSETS=""

TMP_DIR=""
cleanup() {
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

log()  { printf '[photon-painter] %s\n' "$*"; }
warn() { printf '[photon-painter] warning: %s\n' "$*" >&2; }
die()  { printf '[photon-painter] error: %s\n' "$*" >&2; exit 1; }

has_cmd() { command -v "$1" >/dev/null 2>&1; }

usage() {
  cat <<'EOF'
Photon Painter installer, updater & uninstaller (GitHub Releases)

Usage:
  install.sh [OPTIONS]
  curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- [OPTIONS]

Actions:
  --install              Download and install Photon Painter (default)
  --update               Update existing installation in-place (preserves method & settings)
  --uninstall            Remove installed Photon Painter (auto-detects install method)

Options:
  --method <METHOD>      Install method: auto, deb, rpm, arch, flatpak, appimage, tarball
                         (default: auto — picks native package manager, else tarball)
  --version <TAG>        Release tag to install (e.g. v1.4.1-beta). Defaults to latest
                         GitHub release (falls back to latest prerelease / v1.4.1-beta).
  --pre                  Prefer the newest prerelease when --version is omitted
  --force                Reinstall/downgrade even if installed version matches or is newer
  --prefix <DIR>         Install prefix for tarball/appimage (default: ~/.local)
  --no-desktop           Skip .desktop launcher and icon for tarball/appimage
  --skip-verify          Skip SHA-256 checksum verification against SHA256SUMS.txt
  --dry-run              Show detected OS, asset, and commands without making changes
  --repo <OWNER/REPO>    GitHub repository (default: tienv2i/photon-painter)
  -h, --help             Show this help message
EOF
}

parse_args() {
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --install)      ACTION="install" ;;
      --update|--upgrade) ACTION="update" ;;
      --uninstall)    ACTION="uninstall" ;;
      --method)       [ "$#" -ge 2 ] || die "--method requires a value"; METHOD="$2"; METHOD_EXPLICIT=1; shift ;;
      --method=*)     METHOD="${1#*=}"; METHOD_EXPLICIT=1 ;;
      --version)      [ "$#" -ge 2 ] || die "--version requires a value"; VERSION="$2"; shift ;;
      --version=*)    VERSION="${1#*=}" ;;
      --pre|--prerelease) INCLUDE_PRE=1 ;;
      --force)        FORCE=1 ;;
      --prefix)       [ "$#" -ge 2 ] || die "--prefix requires a value"; PREFIX="$2"; shift ;;
      --prefix=*)     PREFIX="${1#*=}" ;;
      --no-desktop)   INSTALL_DESKTOP=0 ;;
      --skip-verify)  SKIP_VERIFY=1 ;;
      --dry-run)      DRY_RUN=1 ;;
      --repo)         [ "$#" -ge 2 ] || die "--repo requires a value"; REPO="$2"; shift ;;
      --repo=*)       REPO="${1#*=}" ;;
      -h|--help)      usage; exit 0 ;;
      *)              die "unknown option: $1 (run with --help)" ;;
    esac
    shift
  done

  case "$METHOD" in
    auto|deb|rpm|arch|flatpak|appimage|tarball) ;;
    *) die "unsupported --method: $METHOD (expected: auto, deb, rpm, arch, flatpak, appimage, tarball)" ;;
  esac
}

run_cmd() {
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '[dry-run] %s\n' "$*"
  else
    "$@"
  fi
}

run_root() {
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '[dry-run] sudo %s\n' "$*"
    return 0
  fi
  if [ "$(id -u)" -eq 0 ]; then
    "$@"
  elif has_cmd sudo; then
    sudo "$@"
  else
    die "root privileges (sudo) are required for system package installation; re-run with --method tarball for a user-local install"
  fi
}

http_get() {
  local url="$1"
  local accept="${2:-text/html,application/xhtml+xml}"
  if has_cmd curl; then
    curl -fsSL -H "Accept: ${accept}" -H "User-Agent: photon-painter-installer" "$url"
  elif has_cmd wget; then
    wget -qO- --header="Accept: ${accept}" --header="User-Agent: photon-painter-installer" "$url"
  else
    die "either curl or wget is required"
  fi
}

http_redirect_url() {
  local url="$1"
  if has_cmd curl; then
    curl -sSI -o /dev/null -w '%{redirect_url}' -H "User-Agent: photon-painter-installer" "$url"
  elif has_cmd wget; then
    wget --spider --max-redirect=0 -S "$url" 2>&1 | awk 'tolower($1) == "location:" { print $2; exit }' | tr -d '\r'
  else
    die "either curl or wget is required"
  fi
}

http_download() {
  local url="$1"
  local dest="$2"
  if has_cmd curl; then
    curl -fL --progress-bar -H "User-Agent: photon-painter-installer" -o "$dest" "$url"
  elif has_cmd wget; then
    wget -q --show-progress --header="User-Agent: photon-painter-installer" -O "$dest" "$url"
  else
    die "either curl or wget is required"
  fi
}

detect_platform() {
  OS="$(uname -s)"
  ARCH="$(uname -m)"

  case "$OS" in
    Linux) ;;
    Darwin)
      die "macOS prebuilt binaries are not published yet. Build from source: git clone https://github.com/${REPO}.git && cd photon-painter && cargo xtask install all"
      ;;
    MINGW*|MSYS*|CYGWIN*)
      die "Windows prebuilt binaries are not published yet. Build from source: git clone https://github.com/${REPO}.git && cd photon-painter && cargo xtask install all"
      ;;
    *)
      die "unsupported operating system: $OS"
      ;;
  esac

  case "$ARCH" in
    x86_64|amd64) ARCH_NORM="x86_64" ;;
    *)
      die "prebuilt releases currently support x86_64 Linux only (detected: $ARCH). Build from source with: cargo xtask install all --desktop"
      ;;
  esac

  DISTRO_ID=""
  DISTRO_LIKE=""
  if [ -r /etc/os-release ]; then
    # Keep os-release variables (especially VERSION) out of the installer.
    local distro
    distro="$(
      # shellcheck disable=SC1091
      . /etc/os-release
      printf '%s:%s' "${ID:-}" "${ID_LIKE:-}"
    )"
    DISTRO_ID="${distro%%:*}"
    DISTRO_LIKE="${distro#*:}"
  fi
}

resolve_method() {
  if [ "$METHOD" != "auto" ]; then
    return
  fi

  local combined=" ${DISTRO_ID} ${DISTRO_LIKE} "
  if [[ "$combined" == *" arch "* ]] && has_cmd pacman; then
    METHOD="arch"
  elif { [[ "$combined" == *" debian "* ]] || [[ "$combined" == *" ubuntu "* ]]; } && has_cmd apt-get; then
    METHOD="deb"
  elif { [[ "$combined" == *" fedora "* ]] || [[ "$combined" == *" rhel "* ]] || [[ "$combined" == *" centos "* ]] || [[ "$combined" == *" rocky "* ]] || [[ "$combined" == *" alma "* ]]; } && has_cmd dnf; then
    METHOD="rpm"
  elif [[ "$combined" == *" suse "* ]] && has_cmd zypper; then
    METHOD="rpm"
  elif has_cmd apt-get; then
    METHOD="deb"
  elif has_cmd dnf || has_cmd zypper; then
    METHOD="rpm"
  elif has_cmd pacman; then
    METHOD="arch"
  else
    METHOD="tarball"
  fi
}

# Resolve release tag and assets without burning GitHub REST API rate limits,
# falling back to GitHub API and finally bundled DEFAULT_VERSION if needed.
fetch_web_release_info() {
  local base_web="https://github.com/${REPO}"
  local tag="$VERSION"

  if [ -z "$tag" ]; then
    if [ "$INCLUDE_PRE" -eq 0 ]; then
      local redir
      redir="$(http_redirect_url "${base_web}/releases/latest" 2>/dev/null || true)"
      case "$redir" in
        */releases/tag/*) tag="${redir##*/releases/tag/}" ;;
      esac
    fi
    if [ -z "$tag" ]; then
      [ "$INCLUDE_PRE" -eq 0 ] && warn "no stable release found; falling back to latest prerelease"
      local html
      html="$(http_get "${base_web}/releases" 2>/dev/null || true)"
      tag="$(printf '%s' "$html" | grep -oE "/${REPO}/releases/tag/[^\"<>?]+" | head -n 1 | sed 's#.*/##' || true)"
    fi
  fi

  [ -n "$tag" ] || return 1

  local exp_html paths p name
  exp_html="$(http_get "${base_web}/releases/expanded_assets/${tag}" 2>/dev/null || true)"
  paths="$(printf '%s' "$exp_html" | grep -oE "/${REPO}/releases/download/${tag}/[^\"<>?]+" | awk '!seen[$0]++' || true)"
  [ -n "$paths" ] || return 1

  printf '%s\n' "$tag"
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    name="${p##*/}"
    printf '%s\thttps://github.com%s\n' "$name" "$p"
  done <<<"$paths"
}

fetch_api_release_info() {
  local api_base="https://api.github.com/repos/${REPO}/releases"
  local json=""

  if [ -n "$VERSION" ]; then
    json="$(http_get "${api_base}/tags/${VERSION}" "application/vnd.github+json")" || return 1
  elif [ "$INCLUDE_PRE" -eq 0 ] && json="$(http_get "${api_base}/latest" "application/vnd.github+json" 2>/dev/null)"; then
    :
  else
    json="$(http_get "${api_base}?per_page=10" "application/vnd.github+json")" || return 1
  fi

  if has_cmd python3; then
    python3 -c '
import json, sys
data = json.load(sys.stdin)
if isinstance(data, list):
    rel = next((r for r in data if not r.get("draft")), None)
    if rel is None:
        sys.exit(1)
else:
    rel = data
print(rel["tag_name"])
for a in rel.get("assets", []):
    print(a["name"] + "\t" + a["browser_download_url"])
' <<<"$json"
  else
    local tag urls u name
    tag="$(printf '%s' "$json" | grep -oE '"tag_name"[[:space:]]*:[[:space:]]*"[^"]+"' | head -n 1 | sed -E 's/.*"([^"]+)"$/\1/')"
    [ -n "$tag" ] || return 1
    printf '%s\n' "$tag"
    urls="$(printf '%s' "$json" | grep -oE '"browser_download_url"[[:space:]]*:[[:space:]]*"[^"]+"' | sed -E 's/.*"([^"]+)"$/\1/')"
    while IFS= read -r u; do
      [ -n "$u" ] || continue
      case "$u" in
        */releases/download/"${tag}"/*)
          name="${u##*/}"
          printf '%s\t%s\n' "$name" "$u"
          ;;
      esac
    done <<<"$urls"
  fi
}

fetch_release_info() {
  local info=""
  if info="$(fetch_web_release_info)" && [ -n "$info" ]; then
    printf '%s\n' "$info"
    return 0
  fi
  if info="$(fetch_api_release_info 2>/dev/null)" && [ -n "$info" ]; then
    printf '%s\n' "$info"
    return 0
  fi
  if [ -n "$VERSION" ]; then
    die "release tag '${VERSION}' or its assets could not be found in ${REPO}"
  fi
  warn "GitHub release lookup failed; falling back to bundled release ${DEFAULT_VERSION}"
  local dl="https://github.com/${REPO}/releases/download/${DEFAULT_VERSION}"
  printf '%s\n' "${DEFAULT_VERSION}"
  printf 'photon-painter-%s-x86_64-unknown-linux-gnu.tar.gz\t%s/photon-painter-%s-x86_64-unknown-linux-gnu.tar.gz\n' "${DEFAULT_VERSION}" "$dl" "${DEFAULT_VERSION}"
  printf 'Photon-Painter-%s-x86_64.AppImage\t%s/Photon-Painter-%s-x86_64.AppImage\n' "${DEFAULT_VERSION}" "$dl" "${DEFAULT_VERSION}"
  printf 'Photon-Painter-%s-x86_64.flatpak\t%s/Photon-Painter-%s-x86_64.flatpak\n' "${DEFAULT_VERSION}" "$dl" "${DEFAULT_VERSION}"
  printf 'SHA256SUMS.txt\t%s/SHA256SUMS.txt\n' "$dl"
}

select_asset() {
  local assets_text="$1"
  local pattern=""

  case "$METHOD" in
    deb)      pattern='^photon-painter[_-].*(amd64|x86_64)\.deb$' ;;
    rpm)      pattern='^photon-painter-.*\.x86_64\.rpm$' ;;
    arch)     pattern='^photon-painter-.*-x86_64\.pkg\.tar\.zst$' ;;
    appimage) pattern='^Photon-Painter-.*-x86_64\.AppImage$' ;;
    flatpak)  pattern='^Photon-Painter-.*-x86_64\.flatpak$' ;;
    tarball)  pattern='^photon-painter-.*-x86_64-unknown-linux-gnu\.tar\.gz$' ;;
  esac

  ASSET_NAME=""
  ASSET_URL=""
  CHECKSUM_URL=""
  local name url
  while IFS=$'\t' read -r name url; do
    [ -n "$name" ] || continue
    if [ "$name" = "SHA256SUMS.txt" ]; then
      CHECKSUM_URL="$url"
    fi
    if [ -z "$ASSET_NAME" ] && [[ "$name" =~ $pattern ]]; then
      ASSET_NAME="$name"
      ASSET_URL="$url"
    fi
  done <<<"$assets_text"
}

verify_checksum() {
  local file_path="$1"
  local file_name="$2"
  if [ "$SKIP_VERIFY" -eq 1 ]; then
    warn "skipping SHA-256 verification (--skip-verify)"
    return 0
  fi
  if [ -z "$CHECKSUM_URL" ]; then
    warn "SHA256SUMS.txt not found in release; skipping checksum verification"
    return 0
  fi
  local sums_file="${TMP_DIR}/SHA256SUMS.txt"
  http_download "$CHECKSUM_URL" "$sums_file"
  local expected
  expected="$(awk -v f="$file_name" '$2 == f { print $1; exit }' "$sums_file")"
  if [ -z "$expected" ]; then
    warn "no checksum entry for ${file_name} in SHA256SUMS.txt; skipping"
    return 0
  fi
  local actual=""
  if has_cmd sha256sum; then
    actual="$(sha256sum "$file_path" | awk '{ print $1 }')"
  elif has_cmd shasum; then
    actual="$(shasum -a 256 "$file_path" | awk '{ print $1 }')"
  else
    warn "sha256sum/shasum not found; skipping checksum verification"
    return 0
  fi
  if [ "$expected" != "$actual" ]; then
    die "SHA-256 mismatch for ${file_name} (expected ${expected}, got ${actual})"
  fi
  log "verified SHA-256 for ${file_name}"
}

refresh_desktop_caches() {
  local share_dir="$1"
  if [ "$DRY_RUN" -eq 1 ]; then
    return 0
  fi
  if has_cmd update-desktop-database && [ -d "${share_dir}/applications" ]; then
    update-desktop-database "${share_dir}/applications" >/dev/null 2>&1 || true
  fi
  if has_cmd gtk-update-icon-cache && [ -d "${share_dir}/icons/hicolor" ]; then
    gtk-update-icon-cache -q -t -f "${share_dir}/icons/hicolor" >/dev/null 2>&1 || true
  fi
}

write_desktop_entry() {
  local bin_path="$1"
  local share_dir="${PREFIX}/share"
  local desktop_dir="${share_dir}/applications"
  local desktop_file="${desktop_dir}/${APP_NAME}.desktop"

  if [ "$DRY_RUN" -eq 1 ]; then
    printf '[dry-run] write %s (Exec=%s %%F)\n' "$desktop_file" "$bin_path"
    return 0
  fi
  mkdir -p "$desktop_dir"
  cat >"$desktop_file" <<EOF
[Desktop Entry]
Type=Application
Name=${APP_LABEL}
Comment=Layered GPU-accelerated raster and vector painting studio
Icon=${APP_NAME}
StartupWMClass=${APP_NAME}
TryExec=${bin_path}
Exec=${bin_path} %F
Terminal=false
Categories=Graphics;2DGraphics;RasterGraphics;Photography;
MimeType=image/png;image/apng;image/jpeg;image/webp;image/gif;image/bmp;image/x-bmp;image/x-ms-bmp;image/tiff;image/avif;image/avif-sequence;image/heic;image/heic-sequence;image/heif;image/heif-sequence;image/icns;image/x-icns;image/vnd.microsoft.icon;image/x-icon;image/openraster;image/svg+xml;
EOF
  log "installed desktop entry ${desktop_file}"
}

write_install_meta() {
  local method="$1"
  local tag="$2"
  local meta_dir="${PREFIX}/share/${APP_NAME}"
  local meta_file="${meta_dir}/install-info"
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '[dry-run] write %s (method=%s, version=%s)\n' "$meta_file" "$method" "$tag"
    return 0
  fi
  mkdir -p "$meta_dir"
  cat >"$meta_file" <<EOF
method=${method}
version=${tag}
EOF
}

check_path_hint() {
  local bin_dir="$1"
  case ":${PATH}:" in
    *":${bin_dir}:"*) ;;
    *) warn "${bin_dir} is not in your PATH. Add: export PATH=\"${bin_dir}:\$PATH\"" ;;
  esac
}

detect_installed() {
  INSTALLED_METHOD=""
  INSTALLED_VER=""

  if has_cmd dpkg-query; then
    local dq
    dq="$(dpkg-query -W -f='${Status}\t${Version}\n' "$APP_NAME" 2>/dev/null || true)"
    if [[ "$dq" == install\ ok\ installed* ]]; then
      INSTALLED_METHOD="deb"
      INSTALLED_VER="${dq##*$'\t'}"
      return 0
    fi
  fi
  if has_cmd rpm && rpm -q "$APP_NAME" >/dev/null 2>&1; then
    INSTALLED_METHOD="rpm"
    INSTALLED_VER="$(rpm -q --qf '%{VERSION}\n' "$APP_NAME" 2>/dev/null | head -n 1 || true)"
    return 0
  fi
  if has_cmd pacman && pacman -Q "$APP_NAME" >/dev/null 2>&1; then
    INSTALLED_METHOD="arch"
    INSTALLED_VER="$(pacman -Q "$APP_NAME" 2>/dev/null | awk '{print $2}' || true)"
    return 0
  fi
  if has_cmd flatpak && flatpak info "$FLATPAK_ID" >/dev/null 2>&1; then
    INSTALLED_METHOD="flatpak"
    INSTALLED_VER="$(flatpak info "$FLATPAK_ID" 2>/dev/null | awk -F': *' '/Version:/ {print $2; exit}' || true)"
    return 0
  fi

  local meta_file="${PREFIX}/share/${APP_NAME}/install-info"
  if [ -r "$meta_file" ]; then
    local m="" v=""
    m="$(awk -F= '$1=="method" {print $2; exit}' "$meta_file" || true)"
    v="$(awk -F= '$1=="version" {print $2; exit}' "$meta_file" || true)"
    if [ -n "$m" ] && [ -e "${PREFIX}/bin/${APP_NAME}" ]; then
      INSTALLED_METHOD="$m"
      INSTALLED_VER="$v"
      return 0
    fi
  fi

  if [ -x "${PREFIX}/bin/${APP_NAME}" ]; then
    if [ -x "${PREFIX}/bin/${APP_NAME}-cli" ]; then
      INSTALLED_METHOD="tarball"
      INSTALLED_VER="$("${PREFIX}/bin/${APP_NAME}-cli" --version 2>/dev/null | awk '{print $NF}' || true)"
    else
      INSTALLED_METHOD="appimage"
      INSTALLED_VER="$("${PREFIX}/bin/${APP_NAME}" --version 2>/dev/null | awk '{print $NF}' || true)"
    fi
    return 0
  fi
  return 1
}

# Compare two version strings: prints "eq", "lt", "gt", or "unknown".
# Normalizes GitHub tags (v1.3.2, v1.3.1-beta) and distro versions (1.3.2-1, 1.3.1.beta, 1.3.1beta-1).
compare_versions() {
  local a="$1"
  local b="$2"
  if has_cmd python3; then
    python3 -c '
import re, sys
def norm(s):
    s = s.strip()
    if s.startswith(("v", "V")):
        s = s[1:]
    # Strip trailing distro package release like "-1" when not preceded by prerelease word
    s = re.sub(r"-\d+$", "", s)
    m = re.match(r"^(\d+)\.(\d+)\.(\d+)(?:[.~-]?([a-zA-Z]+)[.-]?(\d*))?$", s)
    if not m:
        return None
    maj, min_, pat = int(m.group(1)), int(m.group(2)), int(m.group(3))
    pre_tag = (m.group(4) or "").lower()
    pre_num = int(m.group(5)) if m.group(5) else 0
    # Stable release has higher rank (1) than any prerelease (0)
    is_stable = 1 if not pre_tag else 0
    return (maj, min_, pat, is_stable, pre_tag, pre_num)
va, vb = norm(sys.argv[1]), norm(sys.argv[2])
if va is None or vb is None:
    print("unknown")
elif va == vb:
    print("eq")
elif va < vb:
    print("lt")
else:
    print("gt")
' "$a" "$b"
  else
    local na="${a#v}" nb="${b#v}"
    na="${na%-1}"; nb="${nb%-1}"
    if [ "$na" = "$nb" ]; then
      printf 'eq\n'
    else
      printf 'unknown\n'
    fi
  fi
}

resolve_release_for_method() {
  local info
  info="$(fetch_release_info)" || die "could not parse GitHub release metadata for ${REPO}"
  RESOLVED_TAG="$(printf '%s\n' "$info" | head -n 1)"
  RESOLVED_ASSETS="$(printf '%s\n' "$info" | tail -n +2)"

  select_asset "$RESOLVED_ASSETS"
  if [ -z "$ASSET_URL" ]; then
    if [ "$METHOD" != "tarball" ]; then
      warn "no ${METHOD} asset found in ${RESOLVED_TAG}; trying tarball"
      METHOD="tarball"
      select_asset "$RESOLVED_ASSETS"
    fi
  fi
  if [ -z "$ASSET_URL" ]; then
    die "no ${APP_NAME} asset found for method '${METHOD}' in release ${RESOLVED_TAG}."
  fi
}

install_resolved_asset() {
  local tag="$RESOLVED_TAG"
  log "release ${tag} -> ${ASSET_NAME}"

  if [ "$DRY_RUN" -eq 1 ]; then
    printf '[dry-run] download %s\n' "$ASSET_URL"
    [ -n "$CHECKSUM_URL" ] && [ "$SKIP_VERIFY" -eq 0 ] && printf '[dry-run] verify SHA256SUMS.txt\n'
  else
    TMP_DIR="$(mktemp -d)"
    local pkg_path="${TMP_DIR}/${ASSET_NAME}"
    http_download "$ASSET_URL" "$pkg_path"
    verify_checksum "$pkg_path" "$ASSET_NAME"
  fi

  local pkg_arg="${TMP_DIR:-/tmp}/${ASSET_NAME}"
  case "$METHOD" in
    deb)
      if has_cmd apt-get; then
        run_root env DEBIAN_FRONTEND=noninteractive apt-get install -y "$pkg_arg"
      else
        run_root dpkg -i "$pkg_arg"
      fi
      ;;
    rpm)
      if has_cmd dnf; then
        run_root dnf install -y "$pkg_arg"
      elif has_cmd zypper; then
        run_root zypper --non-interactive install --allow-unsigned-rpm "$pkg_arg"
      elif has_cmd yum; then
        run_root yum install -y "$pkg_arg"
      else
        run_root rpm -Uvh "$pkg_arg"
      fi
      ;;
    arch)
      run_root pacman -U --noconfirm "$pkg_arg"
      ;;
    flatpak)
      has_cmd flatpak || die "flatpak is not installed"
      run_cmd flatpak install --user -y --or-update "$pkg_arg"
      ;;
    appimage)
      local bin_dir="${PREFIX}/bin"
      run_cmd mkdir -p "$bin_dir"
      run_cmd install -m 0755 "$pkg_arg" "${bin_dir}/${APP_NAME}"
      write_install_meta "appimage" "$tag"
      if [ "$INSTALL_DESKTOP" -eq 1 ]; then
        local icon_dir="${PREFIX}/share/icons/hicolor/scalable/apps"
        run_cmd mkdir -p "$icon_dir"
        if [ "$DRY_RUN" -eq 1 ]; then
          printf '[dry-run] download icon to %s/%s.svg\n' "$icon_dir" "$APP_NAME"
        else
          http_download "https://raw.githubusercontent.com/${REPO}/${tag}/assets/icons/${APP_NAME}.svg" \
            "${icon_dir}/${APP_NAME}.svg" || warn "failed to download icon"
        fi
        write_desktop_entry "${bin_dir}/${APP_NAME}"
        refresh_desktop_caches "${PREFIX}/share"
      fi
      check_path_hint "$bin_dir"
      ;;
    tarball)
      local bin_dir="${PREFIX}/bin"
      run_cmd mkdir -p "$bin_dir"
      if [ "$DRY_RUN" -eq 1 ]; then
        printf '[dry-run] extract %s -> %s/{%s,%s-cli}\n' "$ASSET_NAME" "$bin_dir" "$APP_NAME" "$APP_NAME"
      else
        local stage_dir="${TMP_DIR}/extract"
        mkdir -p "$stage_dir"
        tar -xzf "$pkg_arg" -C "$stage_dir"
        local inner
        inner="$(find "$stage_dir" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
        [ -n "$inner" ] || die "unexpected tarball layout"
        install -m 0755 "${inner}/${APP_NAME}" "${bin_dir}/${APP_NAME}"
        if [ -f "${inner}/${APP_NAME}-cli" ]; then
          install -m 0755 "${inner}/${APP_NAME}-cli" "${bin_dir}/${APP_NAME}-cli"
        fi
        if [ "$INSTALL_DESKTOP" -eq 1 ] && [ -f "${inner}/icons/${APP_NAME}.svg" ]; then
          local icon_dir="${PREFIX}/share/icons/hicolor/scalable/apps"
          mkdir -p "$icon_dir"
          cp "${inner}/icons/${APP_NAME}.svg" "${icon_dir}/${APP_NAME}.svg"
        fi
      fi
      write_install_meta "tarball" "$tag"
      if [ "$INSTALL_DESKTOP" -eq 1 ]; then
        write_desktop_entry "${bin_dir}/${APP_NAME}"
        refresh_desktop_caches "${PREFIX}/share"
      fi
      check_path_hint "$bin_dir"
      ;;
  esac
}

do_install() {
  detect_platform
  resolve_method
  log "detected ${OS} ${ARCH_NORM} (distro: ${DISTRO_ID:-unknown}) -> method: ${METHOD}"

  resolve_release_for_method
  install_resolved_asset
  log "done! ${APP_LABEL} ${RESOLVED_TAG} installed via ${METHOD}."
}

do_update() {
  detect_platform
  if ! detect_installed; then
    warn "${APP_LABEL} is not currently installed; performing fresh installation."
    do_install
    return 0
  fi

  if [ "$METHOD_EXPLICIT" -eq 0 ]; then
    METHOD="$INSTALLED_METHOD"
  fi
  log "installed ${APP_LABEL} ${INSTALLED_VER:-unknown} (method: ${INSTALLED_METHOD}); checking for updates..."

  resolve_release_for_method
  local cmp="unknown"
  if [ -n "$INSTALLED_VER" ]; then
    cmp="$(compare_versions "$INSTALLED_VER" "$RESOLVED_TAG")"
  fi

  if [ "$FORCE" -eq 0 ]; then
    case "$cmp" in
      eq)
        log "already up to date (${RESOLVED_TAG} via ${METHOD}). Pass --force to reinstall."
        return 0
        ;;
      gt)
        die "installed version (${INSTALLED_VER}) is newer than target (${RESOLVED_TAG}). Pass --force to downgrade."
        ;;
    esac
  fi

  if has_cmd pgrep && pgrep -x "$APP_NAME" >/dev/null 2>&1; then
    warn "${APP_LABEL} is currently running; restart the app after the update completes."
  fi

  log "updating ${APP_LABEL} (${INSTALLED_VER:-unknown} -> ${RESOLVED_TAG}) via ${METHOD}"
  install_resolved_asset
  log "done! ${APP_LABEL} updated to ${RESOLVED_TAG} via ${METHOD}."
}

do_uninstall() {
  local removed=0

  # 1. Native system packages
  if has_cmd dpkg-query && dpkg-query -W -f='${Status}\n' "$APP_NAME" 2>/dev/null | grep -q "install ok installed"; then
    log "removing deb package ${APP_NAME}"
    if has_cmd apt-get; then
      run_root env DEBIAN_FRONTEND=noninteractive apt-get remove -y "$APP_NAME"
    else
      run_root dpkg -r "$APP_NAME"
    fi
    removed=1
  fi
  if has_cmd rpm && rpm -q "$APP_NAME" >/dev/null 2>&1; then
    log "removing rpm package ${APP_NAME}"
    if has_cmd dnf; then
      run_root dnf remove -y "$APP_NAME"
    elif has_cmd zypper; then
      run_root zypper --non-interactive remove "$APP_NAME"
    else
      run_root rpm -e "$APP_NAME"
    fi
    removed=1
  fi
  if has_cmd pacman && pacman -Qi "$APP_NAME" >/dev/null 2>&1; then
    log "removing arch package ${APP_NAME}"
    run_root pacman -R --noconfirm "$APP_NAME"
    removed=1
  fi

  # 2. Flatpak
  if has_cmd flatpak && flatpak info "$FLATPAK_ID" >/dev/null 2>&1; then
    log "removing flatpak ${FLATPAK_ID}"
    run_cmd flatpak uninstall -y "$FLATPAK_ID"
    removed=1
  fi

  # 3. User-local tarball / AppImage files
  local path
  for path in \
    "${PREFIX}/bin/${APP_NAME}" \
    "${PREFIX}/bin/${APP_NAME}-cli" \
    "${PREFIX}/share/applications/${APP_NAME}.desktop" \
    "${PREFIX}/share/icons/hicolor/scalable/apps/${APP_NAME}.svg" \
    "${PREFIX}/share/${APP_NAME}/install-info"; do
    if [ -e "$path" ] || [ -L "$path" ]; then
      log "removing ${path}"
      run_cmd rm -f "$path"
      removed=1
    fi
  done
  if [ "$DRY_RUN" -eq 0 ] && [ -d "${PREFIX}/share/${APP_NAME}" ]; then
    rmdir "${PREFIX}/share/${APP_NAME}" 2>/dev/null || true
  fi

  if [ "$removed" -eq 1 ]; then
    refresh_desktop_caches "${PREFIX}/share"
    log "done! ${APP_LABEL} uninstalled."
  else
    log "${APP_LABEL} does not appear to be installed (checked deb/rpm/arch/flatpak and ${PREFIX})."
  fi
}

main() {
  parse_args "$@"
  case "$ACTION" in
    install)   do_install ;;
    update)    do_update ;;
    uninstall) do_uninstall ;;
  esac
}

main "$@"
