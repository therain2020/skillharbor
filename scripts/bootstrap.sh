#!/usr/bin/env bash
# skillharbor zero-dependency bootstrap script for Linux / macOS
# Covers:
#   1. Google Cloud (GCP) OpenCode
#   2. Windows-hosted air-gapped / proxy-whitelist Linux OpenCode (respects HTTPS_PROXY & HARBOR_CA_BUNDLE)
#   3. macOS / Linux VS Code Copilot & Claude Code
#
# Supports code-name auto-discovery: if --repo / HARBOR_ORG_REPO is omitted, searches
# the intranet GitHub / GHE API for `skillharbor` using the user's GitHub credentials.
#
# Usage:
#   HARBOR_GITHUB_HOST="github.internal.corp" bash scripts/bootstrap.sh --agent opencode --adopt
set -euo pipefail

AGENT="${HARBOR_AGENT:-opencode}"
SCOPE="${HARBOR_SCOPE:-project}"
CATALOG_REPO="${HARBOR_ORG_REPO:-}"
GITHUB_HOST="${HARBOR_GITHUB_HOST:-}"
HARBOR_HOME="${HARBOR_HOME:-$HOME/.harbor}"
BIN_DIR="${HARBOR_BIN_DIR:-$HARBOR_HOME/bin}"
CATALOG_DIR="${HARBOR_CATALOG_DIR:-$HARBOR_HOME/catalog-repo}"
BIN_URL="${HARBOR_BIN_URL:-}"
EXPECTED_SHA256="${HARBOR_BIN_SHA256:-}"
CA_BUNDLE="${HARBOR_CA_BUNDLE:-}"
ADOPT=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --agent) AGENT="$2"; shift 2 ;;
    --scope) SCOPE="$2"; shift 2 ;;
    --repo) CATALOG_REPO="$2"; shift 2 ;;
    --host) GITHUB_HOST="$2"; shift 2 ;;
    --bin-url) BIN_URL="$2"; shift 2 ;;
    --sha256) EXPECTED_SHA256="$2"; shift 2 ;;
    --ca-bundle) CA_BUNDLE="$2"; shift 2 ;;
    --adopt) ADOPT=1; shift ;;
    *) echo "Unknown arg: $1" >&2; exit 1 ;;
  esac
done

detect_github_host() {
  local gh_hosts="${GH_CONFIG_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/gh}/hosts.yml"
  if [[ -f "$gh_hosts" ]]; then
    local line key
    while IFS= read -r line || [[ -n "$line" ]]; do
      line="${line%$'\r'}"
      # Only inspect top-level YAML keys (no leading whitespace, not a comment).
      if [[ "$line" =~ ^([^[:space:]#].*):[[:space:]]*(#.*)?$ ]]; then
        key="${BASH_REMATCH[1]}"
        key="${key#"${key%%[![:space:]]*}"}"
        key="${key%"${key##*[![:space:]]}"}"
        key="${key#\"}"
        key="${key%\"}"
        key="${key#\'}"
        key="${key%\'}"
        if [[ -n "$key" && "$key" != "github.com" && "$key" != "www.github.com" ]]; then
          printf '%s\n' "$key"
          return 0
        fi
      fi
    done < "$gh_hosts"
  fi

  local remote_url=""
  if command -v git >/dev/null 2>&1; then
    remote_url="$(git remote get-url origin 2>/dev/null || true)"
  fi
  if [[ -n "$remote_url" ]]; then
    local host=""
    if [[ "$remote_url" =~ ^https?://([^@/]+@)?([^/:]+(:[0-9]+)?)(/.*)?$ ]]; then
      host="${BASH_REMATCH[2]}"
    elif [[ "$remote_url" =~ ^(ssh|git)://([^@/]+@)?([^/:]+)(:[0-9]+)?(/.*)?$ ]]; then
      host="${BASH_REMATCH[3]}"
    elif [[ "$remote_url" =~ ^([^@/]+@)?([^/:]+): ]]; then
      local candidate="${BASH_REMATCH[2]}"
      # Ignore Windows drive letters like C:\repo or C:/repo.
      if [[ ! "$candidate" =~ ^[A-Za-z]$ ]]; then
        host="$candidate"
      fi
    fi
    if [[ -n "$host" ]]; then
      printf '%s\n' "$host"
      return 0
    fi
  fi

  printf '%s\n' "github.com"
}

if [[ -z "$GITHUB_HOST" ]]; then
  GITHUB_HOST="$(detect_github_host)"
  echo "[skillharbor] Auto-detected GitHub host: ${GITHUB_HOST}"
fi

if [[ -n "$CA_BUNDLE" ]]; then
  export HARBOR_CA_BUNDLE="$CA_BUNDLE"
fi

CURL_COMMON=(-fsSL -H "User-Agent: skillharbor-bootstrap")
if [[ -n "${HARBOR_CA_BUNDLE:-}" && -f "${HARBOR_CA_BUNDLE}" ]]; then
  CURL_COMMON+=(--cacert "${HARBOR_CA_BUNDLE}")
fi
if [[ -n "${GITHUB_TOKEN:-}" ]]; then
  CURL_COMMON+=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
fi

# Auto-discover `<org>/skillharbor` by code name when --repo is omitted
if [[ -z "$CATALOG_REPO" ]]; then
  if [[ "$GITHUB_HOST" == "github.com" || "$GITHUB_HOST" == "www.github.com" ]]; then
    API_BASE="https://api.github.com"
  else
    API_BASE="https://${GITHUB_HOST}/api/v3"
  fi
  echo "[skillharbor] Discovering 'skillharbor' repository via ${API_BASE} ..."
  SEARCH_JSON="$(curl "${CURL_COMMON[@]}" "${API_BASE}/search/repositories?q=skillharbor+in:name&per_page=5" || true)"
  CATALOG_REPO="$(printf '%s' "$SEARCH_JSON" | grep -oE '"full_name"[[:space:]]*:[[:space:]]*"[^"]+/skillharbor"' | head -n1 | sed -E 's/.*"([^"]+)".*/\1/' || true)"
  if [[ -z "$CATALOG_REPO" ]]; then
    CATALOG_REPO="$(printf '%s' "$SEARCH_JSON" | grep -oE '"full_name"[[:space:]]*:[[:space:]]*"[^"]+"' | head -n1 | sed -E 's/.*"([^"]+)".*/\1/' || true)"
  fi
  if [[ -z "$CATALOG_REPO" ]]; then
    echo "error: could not auto-discover 'skillharbor' on ${GITHUB_HOST}; pass --repo <org>/skillharbor or set GITHUB_TOKEN" >&2
    exit 1
  fi
  echo "[skillharbor] Resolved repository: ${CATALOG_REPO}"
fi

# Trust Before Execute: enforce fixed owner/repo anchor format
if [[ ! "$CATALOG_REPO" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "error: invalid repo anchor '$CATALOG_REPO' (expected owner/repo)" >&2
  exit 1
fi

mkdir -p "$BIN_DIR" "$HARBOR_HOME"

# 1. Install zero-dependency static harbor binary if not already present
HARBOR_BIN="$(command -v harbor || true)"
if [[ -z "$HARBOR_BIN" && -x "$BIN_DIR/harbor" ]]; then
  HARBOR_BIN="$BIN_DIR/harbor"
fi

if [[ -z "$HARBOR_BIN" ]]; then
  if [[ -z "$BIN_URL" ]]; then
    ASSET_NAME="harbor-linux-x64"
    if [[ "$(uname -s)" == "Darwin" ]]; then
      ASSET_NAME="harbor-macos-x64"
    fi
    BIN_URL="https://${GITHUB_HOST}/${CATALOG_REPO}/releases/latest/download/${ASSET_NAME}"
  fi
  echo "[skillharbor] Downloading harbor binary from ${BIN_URL} ..."
  TMP_BIN="${BIN_DIR}/harbor.tmp.$$"
  curl "${CURL_COMMON[@]}" -o "$TMP_BIN" "$BIN_URL"
  if [[ -n "$EXPECTED_SHA256" ]]; then
    ACTUAL_SHA256="$(sha256sum "$TMP_BIN" | awk '{print $1}')"
    if [[ "$ACTUAL_SHA256" != "$EXPECTED_SHA256" ]]; then
      rm -f "$TMP_BIN"
      echo "error: checksum mismatch! expected=${EXPECTED_SHA256} actual=${ACTUAL_SHA256}" >&2
      exit 1
    fi
  fi
  chmod +x "$TMP_BIN"
  mv "$TMP_BIN" "$BIN_DIR/harbor"
  HARBOR_BIN="$BIN_DIR/harbor"
fi

# 2. Clone or fast-forward central catalog repo using user's own GitHub credentials
REPO_URL="https://${GITHUB_HOST}/${CATALOG_REPO}.git"
GIT_ARGS=()
if [[ -n "${HARBOR_CA_BUNDLE:-}" && -f "${HARBOR_CA_BUNDLE}" ]]; then
  GIT_ARGS+=(-c "http.sslCAInfo=${HARBOR_CA_BUNDLE}")
fi
if [[ -n "${GITHUB_TOKEN:-}" ]]; then
  # Keep auth header transient via command-line -c so it is never persisted to .git/config.
  export GIT_TERMINAL_PROMPT=0
  GIT_ARGS+=(-c "http.extraHeader=Authorization: Bearer ${GITHUB_TOKEN}")
fi
if [[ -d "$CATALOG_DIR/.git" ]]; then
  echo "[skillharbor] Updating central catalog at ${CATALOG_DIR} ..."
  git ${GIT_ARGS[@]+"${GIT_ARGS[@]}"} -C "$CATALOG_DIR" pull --ff-only
else
  echo "[skillharbor] Cloning central catalog ${REPO_URL} ..."
  git ${GIT_ARGS[@]+"${GIT_ARGS[@]}"} clone --depth 1 "$REPO_URL" "$CATALOG_DIR"
fi

# 3. Install Meta-Skill (skill-ops) into target agent directory
META_SKILL_SRC=""
if [[ -f "$CATALOG_DIR/skills/skill-ops/SKILL.md" ]]; then
  META_SKILL_SRC="$CATALOG_DIR/skills/skill-ops"
elif [[ -f "$CATALOG_DIR/catalog/skill-ops/SKILL.md" ]]; then
  META_SKILL_SRC="$CATALOG_DIR/catalog/skill-ops"
fi

if [[ -n "$META_SKILL_SRC" ]]; then
  "$HARBOR_BIN" install "$META_SKILL_SRC" --scope "$SCOPE" --agent "$AGENT" || true
fi

# 4. Deterministically inject/merge MCP configuration (opencode.json / .vscode/mcp.json / .mcp.json)
export HARBOR_GITHUB_HOST="$GITHUB_HOST"
echo "[skillharbor] Configuring MCP client settings for agent '${AGENT}' (${SCOPE}) ..."
"$HARBOR_BIN" setup-mcp --repo "$CATALOG_DIR" --root . --agent "$AGENT" --scope "$SCOPE" --bin "$HARBOR_BIN" --host "$GITHUB_HOST"

# 5. Optional: adopt pre-existing resident skills to prevent host context bloat
if [[ "$ADOPT" -eq 1 ]]; then
  echo "[skillharbor] Adopting resident local skills into on-demand BM25 index ..."
  "$HARBOR_BIN" adopt --root . --agent "$AGENT"
fi

# 6. Run doctor & verify environment / proxy / CA bundle
echo "[skillharbor] Running environment diagnostics ..."
"$HARBOR_BIN" doctor

echo ""
echo "[skillharbor] Bootstrap complete! Agent Greeting Instructions:"
echo "  1. Introduce skillharbor: one-sentence skill discovery, on-demand execution, and zero context bloat (<=300 tokens)."
echo "  2. Explain trust badges: [Corp-Audited] (company-wide), [Dept-Audited] (department), [Team-Local] (team practical)."
echo "  3. Note: restart or reload your OpenCode / Copilot session once if the 'skillharbor' MCP tools have not refreshed yet."
