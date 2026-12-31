# skillharbor zero-dependency bootstrap script for Windows (VS Code Copilot / OpenCode / Claude)
# Supports:
#   - Auto-discovering the intranet `skillharbor` repository by code name via GitHub/GHE Search API when -Repo is omitted
#   - Non-destructive injection of `.vscode/mcp.json` / `opencode.json` via `harbor setup-mcp`
#   - Optional `-Adopt` to move pre-existing resident local skills into `~/.harbor/adopted`
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName "github.internal.corp" -Agent copilot -Adopt
param(
    [string]$Repo = $env:HARBOR_ORG_REPO,
    [string]$HostName = $(if ($env:HARBOR_GITHUB_HOST) { $env:HARBOR_GITHUB_HOST } else { "github.com" }),
    [string]$Agent = "copilot",
    [string]$Scope = "project",
    [string]$BinUrl = $env:HARBOR_BIN_URL,
    [string]$ExpectedSha256 = $env:HARBOR_BIN_SHA256,
    [string]$CaBundle = $env:HARBOR_CA_BUNDLE,
    [switch]$Adopt
)

$ErrorActionPreference = "Stop"

if ($CaBundle) {
    $env:HARBOR_CA_BUNDLE = $CaBundle
}

function Resolve-SkillharborRepo {
    param([string]$TargetHost)
    $ApiBase = if ($TargetHost -eq "github.com" -or $TargetHost -eq "www.github.com") {
        "https://api.github.com"
    } else {
        "https://$TargetHost/api/v3"
    }
    $SearchUrl = "$ApiBase/search/repositories?q=skillharbor+in:name&per_page=5"
    $Headers = @{ "User-Agent" = "skillharbor-bootstrap" }
    if ($env:GITHUB_TOKEN) {
        $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)"
    }
    Write-Host "[skillharbor] Discovering central 'skillharbor' repository via $ApiBase ..."
    $Resp = Invoke-RestMethod -Uri $SearchUrl -Headers $Headers -Method Get
    if ($Resp.items -and $Resp.items.Count -gt 0) {
        foreach ($Item in $Resp.items) {
            if ($Item.name -eq "skillharbor") {
                return $Item.full_name
            }
        }
        return $Resp.items[0].full_name
    }
    throw "Could not auto-discover 'skillharbor' repository on $TargetHost. Pass -Repo <org>/skillharbor or set GITHUB_TOKEN."
}

if (-not $Repo) {
    $Repo = Resolve-SkillharborRepo -TargetHost $HostName
    Write-Host "[skillharbor] Resolved repository: $Repo"
}

if ($Repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') {
    throw "Invalid repo anchor '$Repo' (expected owner/repo)"
}

$HarborHome = if ($env:HARBOR_HOME) { $env:HARBOR_HOME } else { Join-Path $env:USERPROFILE ".harbor" }
$BinDir = Join-Path $HarborHome "bin"
$CatalogDir = Join-Path $HarborHome "catalog-repo"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

# 1. Locate or download harbor.exe
$HarborBin = (Get-Command harbor -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)
if (-not $HarborBin -and (Test-Path (Join-Path $BinDir "harbor.exe"))) {
    $HarborBin = Join-Path $BinDir "harbor.exe"
}

if (-not $HarborBin) {
    if (-not $BinUrl) {
        $BinUrl = "https://$HostName/$Repo/releases/latest/download/harbor-windows-x64.exe"
    }
    Write-Host "[skillharbor] Downloading harbor.exe from $BinUrl ..."
    $TmpBin = Join-Path $BinDir "harbor.tmp.exe"
    $Headers = @{ "User-Agent" = "skillharbor-bootstrap" }
    if ($env:GITHUB_TOKEN) { $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
    Invoke-WebRequest -Uri $BinUrl -OutFile $TmpBin -Headers $Headers -UseBasicParsing
    if ($ExpectedSha256) {
        $Actual = (Get-FileHash -Path $TmpBin -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Actual -ne $ExpectedSha256.ToLowerInvariant()) {
            Remove-Item -Force $TmpBin
            throw "Checksum mismatch! expected=$ExpectedSha256 actual=$Actual"
        }
    }
    Move-Item -Force $TmpBin (Join-Path $BinDir "harbor.exe")
    $HarborBin = Join-Path $BinDir "harbor.exe"
}

# 2. Clone or fast-forward central catalog repository using user's GitHub credentials
$RepoUrl = "https://$HostName/$Repo.git"
if (Test-Path (Join-Path $CatalogDir ".git")) {
    Write-Host "[skillharbor] Updating central catalog at $CatalogDir ..."
    git -C $CatalogDir pull --ff-only
} else {
    Write-Host "[skillharbor] Cloning central catalog $RepoUrl ..."
    git clone --depth 1 $RepoUrl $CatalogDir
}

# 3. Install Meta-Skill (skill-ops) into target agent directory
$MetaCandidates = @(
    (Join-Path $CatalogDir "skills\skill-ops"),
    (Join-Path $CatalogDir "catalog\skill-ops")
)
foreach ($Cand in $MetaCandidates) {
    if (Test-Path (Join-Path $Cand "SKILL.md")) {
        & $HarborBin install $Cand --scope $Scope --agent $Agent
        break
    }
}

# 4. Deterministically inject/merge MCP client configuration (.vscode/mcp.json, opencode.json, .mcp.json)
$env:HARBOR_GITHUB_HOST = $HostName
Write-Host "[skillharbor] Configuring MCP client settings for agent '$Agent' ($Scope) ..."
& $HarborBin setup-mcp --repo $CatalogDir --root . --agent $Agent --scope $Scope --bin $HarborBin --host $HostName

# 5. Optional: adopt pre-existing resident skills to prevent host context bloat
if ($Adopt) {
    Write-Host "[skillharbor] Adopting resident local skills into on-demand BM25 index ..."
    & $HarborBin adopt --root . --agent $Agent
}

# 6. Run doctor diagnostics
Write-Host "[skillharbor] Running environment diagnostics ..."
& $HarborBin doctor

Write-Host ""
Write-Host "[skillharbor] Bootstrap complete! Agent Greeting Instructions:"
Write-Host "  1. Introduce skillharbor: one-sentence skill discovery, on-demand execution, and zero context bloat (<=300 tokens)."
Write-Host "  2. Explain trust badges: [Corp-Audited] (company-wide), [Dept-Audited] (department), [Team-Local] (team practical)."
Write-Host "  3. Note: if MCP tools are not yet visible in the active IDE window, reload the window once to activate the 'skillharbor' MCP server."
