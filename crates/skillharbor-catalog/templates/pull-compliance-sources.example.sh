#!/usr/bin/env bash
# Example adapter for pulling already-approved skills from a non-GitHub internal
# compliance platform (REST API archive or internal GitLab repository) into
# .staging/corp-platform/ before `harbor sync --apply` runs.
#
# Usage:
#   1. Copy this file to `scripts/pull-compliance-sources.sh` in the central repo
#      and adjust the endpoint/layout to match your compliance platform.
#   2. Register the staged directory in `sources.yaml`:
#        harbor source add corp-platform dir .staging/corp-platform --tier corp
#   3. Configure `COMPLIANCE_PLATFORM_TOKEN` in Actions Secrets (and optionally
#      `HTTPS_PROXY` / `HARBOR_CA_BUNDLE` in Actions Variables).
#   `.github/workflows/sync.yml` automatically invokes `scripts/pull-compliance-sources.sh`
#   whenever that file exists, so client machines never need platform credentials.
set -euo pipefail

COMPLIANCE_PLATFORM_TOKEN="${COMPLIANCE_PLATFORM_TOKEN:-}"
COMPLIANCE_SOURCE_MODE="${COMPLIANCE_SOURCE_MODE:-rest}"
COMPLIANCE_PLATFORM_URL="${COMPLIANCE_PLATFORM_URL:-https://compliance.internal.corp/api/v1/approved-skills/bundle.tar.gz}"
COMPLIANCE_GITLAB_URL="${COMPLIANCE_GITLAB_URL:-https://gitlab.internal.corp/compliance/approved-skills.git}"
COMPLIANCE_GITLAB_BRANCH="${COMPLIANCE_GITLAB_BRANCH:-main}"
COMPLIANCE_GITLAB_SUBPATH="${COMPLIANCE_GITLAB_SUBPATH:-skills}"
HARBOR_CA_BUNDLE="${HARBOR_CA_BUNDLE:-}"
STAGING_DIR="${STAGING_DIR:-.staging/corp-platform}"

if [[ -z "${COMPLIANCE_PLATFORM_TOKEN}" ]]; then
  echo "error: COMPLIANCE_PLATFORM_TOKEN is required to pull internal compliance skills" >&2
  exit 1
fi

if [[ -n "${HTTPS_PROXY:-}" ]]; then
  export HTTPS_PROXY
  export https_proxy="${HTTPS_PROXY}"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

rm -rf "${STAGING_DIR}"
mkdir -p "${STAGING_DIR}"

case "${COMPLIANCE_SOURCE_MODE}" in
  rest)
    CURL_ARGS=(-fsSL -H "User-Agent: skillharbor-compliance-pull" -H "Authorization: Bearer ${COMPLIANCE_PLATFORM_TOKEN}")
    if [[ -n "${HARBOR_CA_BUNDLE}" && -f "${HARBOR_CA_BUNDLE}" ]]; then
      CURL_ARGS+=(--cacert "${HARBOR_CA_BUNDLE}")
    fi
    ARCHIVE="${TMP_DIR}/approved-skills.tar.gz"
    EXTRACT_DIR="${TMP_DIR}/extracted"
    mkdir -p "${EXTRACT_DIR}"
    echo "[compliance-pull] Fetching approved skills bundle from ${COMPLIANCE_PLATFORM_URL} ..."
    curl "${CURL_ARGS[@]}" "${COMPLIANCE_PLATFORM_URL}" -o "${ARCHIVE}"
    tar -xzf "${ARCHIVE}" -C "${EXTRACT_DIR}"

    # Support either a flat archive root or a single wrapping top-level directory.
    TOP_ENTRIES=("${EXTRACT_DIR}"/*)
    if [[ ${#TOP_ENTRIES[@]} -eq 1 && -d "${TOP_ENTRIES[0]}" && ! -f "${EXTRACT_DIR}/SKILL.md" && ! -f "${TOP_ENTRIES[0]}/SKILL.md" ]]; then
      cp -R "${TOP_ENTRIES[0]}"/. "${STAGING_DIR}/"
    else
      cp -R "${EXTRACT_DIR}"/. "${STAGING_DIR}/"
    fi
    ;;

  gitlab)
    export GIT_TERMINAL_PROMPT=0
    GIT_ARGS=(-c "http.extraHeader=PRIVATE-TOKEN: ${COMPLIANCE_PLATFORM_TOKEN}")
    if [[ -n "${HARBOR_CA_BUNDLE}" && -f "${HARBOR_CA_BUNDLE}" ]]; then
      GIT_ARGS+=(-c "http.sslCAInfo=${HARBOR_CA_BUNDLE}")
    fi
    REPO_DIR="${TMP_DIR}/gitlab-repo"
    echo "[compliance-pull] Cloning approved skills from ${COMPLIANCE_GITLAB_URL} (${COMPLIANCE_GITLAB_BRANCH}) ..."
    git "${GIT_ARGS[@]}" clone --depth 1 --branch "${COMPLIANCE_GITLAB_BRANCH}" "${COMPLIANCE_GITLAB_URL}" "${REPO_DIR}"

    SRC_DIR="${REPO_DIR}"
    if [[ -n "${COMPLIANCE_GITLAB_SUBPATH}" ]]; then
      SRC_DIR="${REPO_DIR}/${COMPLIANCE_GITLAB_SUBPATH}"
    fi
    if [[ ! -d "${SRC_DIR}" ]]; then
      echo "error: expected subpath '${COMPLIANCE_GITLAB_SUBPATH}' not found in ${COMPLIANCE_GITLAB_URL}" >&2
      exit 1
    fi
    cp -R "${SRC_DIR}"/. "${STAGING_DIR}/"
    rm -rf "${STAGING_DIR}/.git"
    ;;

  *)
    echo "error: unsupported COMPLIANCE_SOURCE_MODE='${COMPLIANCE_SOURCE_MODE}' (expected 'rest' or 'gitlab')" >&2
    exit 1
    ;;
esac

SKILL_COUNT="$(find "${STAGING_DIR}" -name 'SKILL.md' -type f | wc -l | tr -d ' ')"
echo "[compliance-pull] Staged ${SKILL_COUNT} approved skill(s) into ${STAGING_DIR}"
