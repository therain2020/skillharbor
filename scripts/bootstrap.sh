#!/usr/bin/env bash
# skillharbor zero-dependency bootstrap script for Linux / macOS
# Covers:
#   1. Google Cloud (GCP) OpenCode
#   2. Windows-hosted air-gapped / proxy-whitelist Linux OpenCode (respects HTTPS_PROXY & HARBOR_CA_BUNDLE)
#   3. macOS / Linux VS Code Copilot & Claude Code
#
# Supports code-name auto-discovery: if --repo / HARBOR_ORG_REPO is omitted, searches
# the intranet GitHub / GHE API for `skillharbor` using the user's GitHub credentials.
# Supports private / internal GHE release asset downloads via the Releases API when GITHUB_TOKEN is set.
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
INCLUDE_GLOBAL=0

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
    --include-global) INCLUDE_GLOBAL=1; shift ;;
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

extract_release_asset_url() {
  local release_json="$1"
  local asset_name="$2"
  printf '%s' "$release_json" | awk -v target="$asset_name" '
    { buf = buf "\n" $0 }
    END {
      s = buf
      n = length(s)
      depth = 0
      expect_val = 0
      last_key = ""
      obj_url = ""
      obj_name = ""
      i = 1
      while (i <= n) {
        c = substr(s, i, 1)
        if (c == " " || c == "\t" || c == "\n" || c == "\r") {
          i++
          continue
        }
        if (c == "\"") {
          i++
          start = i
          has_esc = 0
          while (i <= n) {
            ch = substr(s, i, 1)
            if (ch == "\\") {
              has_esc = 1
              i += 2
              if (i > n) break
            } else if (ch == "\"") {
              break
            } else {
              i++
            }
          }
          raw_len = i - start
          if (i <= n) i++
          j = i
          while (j <= n) {
            ws = substr(s, j, 1)
            if (ws == " " || ws == "\t" || ws == "\n" || ws == "\r") { j++ } else { break }
          }
          if (j <= n && substr(s, j, 1) == ":") {
            if (depth == 2) {
              last_key = substr(s, start, raw_len)
              expect_val = 1
            } else {
              last_key = ""
              expect_val = 0
            }
            i = j + 1
          } else {
            if (depth == 2 && expect_val) {
              str = substr(s, start, raw_len)
              if (has_esc) {
                gsub(/\\\//, "/", str)
              }
              if (last_key == "url" && str ~ /^https?:\/\/.*\/releases\/assets\/[0-9]+$/) {
                obj_url = str
              } else if (last_key == "name") {
                obj_name = str
              }
            }
            expect_val = 0
          }
          continue
        }
        if (c == "{") {
          depth++
          if (depth == 2) {
            obj_url = ""
            obj_name = ""
          }
          expect_val = 0
          last_key = ""
        } else if (c == "}") {
          if (depth == 2 && obj_name == target && obj_url != "") {
            print obj_url
            exit 0
          }
          if (depth == 2) {
            obj_url = ""
            obj_name = ""
          }
          if (depth > 0) depth--
          expect_val = 0
          last_key = ""
        } else if (c == "[" || c == "]" || c == ",") {
          expect_val = 0
        } else if (expect_val) {
          while (i <= n) {
            vc = substr(s, i, 1)
            if (vc == "," || vc == "}" || vc == "]" || vc == " " || vc == "\t" || vc == "\n" || vc == "\r") {
              break
            }
            i++
          }
          expect_val = 0
          continue
        }
        i++
      }
    }
  '
}

compute_sha256() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}' | tr '[:upper:]' '[:lower:]'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}' | tr '[:upper:]' '[:lower:]'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print $NF}' | tr '[:upper:]' '[:lower:]'
  else
    echo "error: no SHA-256 tool found (tried sha256sum, shasum, openssl)" >&2
    return 1
  fi
}

if [[ -z "$GITHUB_HOST" ]]; then
  GITHUB_HOST="$(detect_github_host)"
  echo "[skillharbor] Auto-detected GitHub host: ${GITHUB_HOST}"
fi

if [[ "$GITHUB_HOST" == "github.com" || "$GITHUB_HOST" == "www.github.com" ]]; then
  API_BASE="https://api.github.com"
else
  API_BASE="https://${GITHUB_HOST}/api/v3"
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
  TMP_BIN="${BIN_DIR}/harbor.tmp.$$"
  if [[ -n "$BIN_URL" ]]; then
    echo "[skillharbor] Downloading harbor binary from ${BIN_URL} ..."
    curl "${CURL_COMMON[@]}" -o "$TMP_BIN" "$BIN_URL"
  else
    ASSET_NAME="harbor-linux-x64"
    if [[ "$(uname -s)" == "Darwin" ]]; then
      ASSET_NAME="harbor-macos-x64"
    fi
    ASSET_API_URL=""
    if [[ -n "${GITHUB_TOKEN:-}" ]]; then
      RELEASE_API_URL="${API_BASE}/repos/${CATALOG_REPO}/releases/latest"
      echo "[skillharbor] Resolving release asset '${ASSET_NAME}' via ${RELEASE_API_URL} ..."
      RELEASE_JSON="$(curl "${CURL_COMMON[@]}" -H "Accept: application/vnd.github+json" "$RELEASE_API_URL" 2>/dev/null || true)"
      if [[ -n "$RELEASE_JSON" ]]; then
        ASSET_API_URL="$(extract_release_asset_url "$RELEASE_JSON" "$ASSET_NAME" || true)"
      fi
    fi
    if [[ -n "$ASSET_API_URL" ]]; then
      echo "[skillharbor] Downloading harbor binary via Releases API ${ASSET_API_URL} ..."
      curl "${CURL_COMMON[@]}" -H "Accept: application/octet-stream" -o "$TMP_BIN" "$ASSET_API_URL"
    else
      BIN_URL="https://${GITHUB_HOST}/${CATALOG_REPO}/releases/latest/download/${ASSET_NAME}"
      echo "[skillharbor] Downloading harbor binary from ${BIN_URL} ..."
      curl "${CURL_COMMON[@]}" -o "$TMP_BIN" "$BIN_URL"
    fi
  fi
  if [[ -n "$EXPECTED_SHA256" ]]; then
    ACTUAL_SHA256="$(compute_sha256 "$TMP_BIN")" || { rm -f "$TMP_BIN"; exit 1; }
    EXPECTED_SHA256_LOWER="$(printf '%s' "$EXPECTED_SHA256" | tr '[:upper:]' '[:lower:]')"
    if [[ "$ACTUAL_SHA256" != "$EXPECTED_SHA256_LOWER" ]]; then
      rm -f "$TMP_BIN"
      echo "error: checksum mismatch! expected=${EXPECTED_SHA256_LOWER} actual=${ACTUAL_SHA256}" >&2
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
  ADOPT_ARGS=(--root . --agent "$AGENT")
  if [[ "$INCLUDE_GLOBAL" -eq 1 || "$SCOPE" == "global" ]]; then
    ADOPT_ARGS+=(--include-global)
  fi
  echo "[skillharbor] Adopting resident local skills into on-demand BM25 index ..."
  "$HARBOR_BIN" adopt "${ADOPT_ARGS[@]}"
fi

# 6. Run doctor & verify environment / proxy / CA bundle
echo "[skillharbor] Running environment diagnostics ..."
"$HARBOR_BIN" doctor

BIN_DIR_CLEAN="${BIN_DIR%/}"
case ":${PATH:-}:" in
  *":${BIN_DIR}:"*|*":${BIN_DIR_CLEAN}:"*) ;;
  *)
    echo ""
    echo "[skillharbor] Note: '${BIN_DIR}' is not currently in your PATH. Add it to your shell profile or run:"
    echo "  export PATH=\"${BIN_DIR}:\$PATH\""
    ;;
esac

echo ""
echo "[skillharbor] Bootstrap complete! Agent Greeting Instructions:"
echo "  1. Introduce skillharbor: one-sentence skill discovery, on-demand execution, and zero context bloat (<=300 tokens)."
echo "  2. Explain trust badges: [Corp-Audited] (company-wide), [Dept-Audited] (department), [Team-Local] (team practical)."
echo "  3. Note: restart or reload your OpenCode / Copilot session once if the 'skillharbor' MCP tools have not refreshed yet."
