# skillharbor zero-dependency bootstrap script for Windows (VS Code Copilot / OpenCode / Claude)
# Pure 7-bit ASCII script for 100% Windows PowerShell 5.1 (CP936/GBK) compatibility.
# Supports:
#   - Auto-detecting intranet GHE host from gh hosts.yml or current git origin when -HostName is omitted
#   - Auto-discovering the intranet `skillharbor` repository by code name via GitHub/GHE Search API when -Repo is omitted
#   - Private/internal GHE release asset download via Releases API (`Accept: application/octet-stream`) when GITHUB_TOKEN is set
#   - Enterprise self-signed CA bundles via curl.exe --cacert and transient git -c http.sslCAInfo=...
#   - Non-interactive GITHUB_TOKEN via transient git -c http.extraHeader=Authorization: Bearer ... (never persisted)
#   - Non-destructive injection of `.vscode/mcp.json` / `opencode.json` via `harbor setup-mcp`
#   - Optional `-Adopt` (and `-IncludeGlobal`) to move pre-existing resident local skills into `~/.harbor/adopted`
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName "github.internal.corp" -Agent copilot -Adopt
param(
    [string]$Repo = $env:HARBOR_ORG_REPO,
    [string]$HostName = $env:HARBOR_GITHUB_HOST,
    [string]$Agent = "copilot",
    [string]$Scope = "project",
    [string]$BinUrl = $env:HARBOR_BIN_URL,
    [string]$ExpectedSha256 = $env:HARBOR_BIN_SHA256,
    [string]$CaBundle = $env:HARBOR_CA_BUNDLE,
    [switch]$Adopt,
    [switch]$IncludeGlobal
)

$ErrorActionPreference = "Stop"

if ($CaBundle) {
    $env:HARBOR_CA_BUNDLE = $CaBundle
}

function Get-ActiveCaBundle {
    if ($env:HARBOR_CA_BUNDLE -and (Test-Path -LiteralPath $env:HARBOR_CA_BUNDLE -PathType Leaf)) {
        return $env:HARBOR_CA_BUNDLE
    }
    return $null
}

function Get-CurlExe {
    $Cmd = Get-Command curl.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($Cmd -and $Cmd.Source) {
        return $Cmd.Source
    }
    return $null
}

function Get-GitHubApiBase {
    param([string]$TargetHost)
    if ($TargetHost -eq "github.com" -or $TargetHost -eq "www.github.com") {
        return "https://api.github.com"
    }
    return "https://$TargetHost/api/v3"
}

function Resolve-GitHubHost {
    $HostFiles = New-Object System.Collections.Generic.List[string]
    if ($env:GH_CONFIG_DIR) {
        $HostFiles.Add((Join-Path $env:GH_CONFIG_DIR "hosts.yml"))
    }
    if ($env:APPDATA) {
        $HostFiles.Add((Join-Path $env:APPDATA "GitHub CLI\hosts.yml"))
    }
    if ($env:XDG_CONFIG_HOME) {
        $HostFiles.Add((Join-Path $env:XDG_CONFIG_HOME "gh\hosts.yml"))
    }
    if ($env:USERPROFILE) {
        $HostFiles.Add((Join-Path $env:USERPROFILE ".config\gh\hosts.yml"))
    }

    foreach ($HostsFile in $HostFiles) {
        if (Test-Path -LiteralPath $HostsFile -PathType Leaf) {
            foreach ($RawLine in (Get-Content -LiteralPath $HostsFile -ErrorAction SilentlyContinue)) {
                if ($RawLine -match '^([^\s#].*?):\s*(?:#.*)?$') {
                    $Key = $Matches[1].Trim().Trim('"').Trim("'")
                    if ($Key -and $Key -ne "github.com" -and $Key -ne "www.github.com") {
                        return $Key
                    }
                }
            }
        }
    }

    if (Get-Command git -ErrorAction SilentlyContinue) {
        $RemoteUrl = (& git remote get-url origin 2>$null | Select-Object -First 1)
        if ($LASTEXITCODE -eq 0 -and $RemoteUrl) {
            $RemoteUrl = $RemoteUrl.Trim()
            if ($RemoteUrl -match '^https?://(?:[^@/]+@)?([^/:]+(?::[0-9]+)?)(?:/.*)?$') {
                return $Matches[1]
            }
            if ($RemoteUrl -match '^(?:ssh|git)://(?:[^@/]+@)?([^/:]+)(?::[0-9]+)?(?:/.*)?$') {
                return $Matches[1]
            }
            if ($RemoteUrl -match '^(?:[^@/]+@)?([^/:]+):') {
                $Candidate = $Matches[1]
                if ($Candidate -notmatch '^[A-Za-z]$') {
                    return $Candidate
                }
            }
        }
    }

    return "github.com"
}

if ([string]::IsNullOrWhiteSpace($HostName)) {
    $HostName = Resolve-GitHubHost
    Write-Host "[skillharbor] Auto-detected GitHub host: $HostName"
}

$ActiveCa = Get-ActiveCaBundle
$CurlExe = Get-CurlExe

function Resolve-SkillharborRepo {
    param([string]$TargetHost)
    $ApiBase = Get-GitHubApiBase -TargetHost $TargetHost
    $SearchUrl = "$ApiBase/search/repositories?q=skillharbor+in:name&per_page=5"
    Write-Host "[skillharbor] Discovering central 'skillharbor' repository via $ApiBase ..."
    if ($ActiveCa -and $CurlExe) {
        $CurlArgs = @("-fsSL", "--cacert", $ActiveCa, "-H", "User-Agent: skillharbor-bootstrap")
        if ($env:GITHUB_TOKEN) {
            $CurlArgs += @("-H", "Authorization: Bearer $($env:GITHUB_TOKEN)")
        }
        $RawJson = (& $CurlExe @CurlArgs $SearchUrl | Out-String)
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to query $SearchUrl via curl.exe (exit code $LASTEXITCODE)."
        }
        $Resp = $RawJson | ConvertFrom-Json
    } else {
        if ($ActiveCa) {
            Write-Warning "HARBOR_CA_BUNDLE is set but curl.exe was not found; falling back to Invoke-RestMethod without --cacert."
        }
        $Headers = @{ "User-Agent" = "skillharbor-bootstrap" }
        if ($env:GITHUB_TOKEN) {
            $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)"
        }
        $Resp = Invoke-RestMethod -Uri $SearchUrl -Headers $Headers -Method Get
    }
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

function Resolve-ReleaseAssetUrl {
    param(
        [string]$TargetHost,
        [string]$TargetRepo,
        [string]$AssetName
    )
    $ApiBase = Get-GitHubApiBase -TargetHost $TargetHost
    $ReleaseUrl = "$ApiBase/repos/$TargetRepo/releases/latest"
    Write-Host "[skillharbor] Resolving release asset '$AssetName' via $ReleaseUrl ..."
    try {
        if ($ActiveCa -and $CurlExe) {
            $CurlArgs = @(
                "-fsSL",
                "--cacert", $ActiveCa,
                "-H", "User-Agent: skillharbor-bootstrap",
                "-H", "Accept: application/vnd.github+json"
            )
            if ($env:GITHUB_TOKEN) {
                $CurlArgs += @("-H", "Authorization: Bearer $($env:GITHUB_TOKEN)")
            }
            $RawJson = (& $CurlExe @CurlArgs $ReleaseUrl | Out-String)
            if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($RawJson)) {
                return $null
            }
            $Release = $RawJson | ConvertFrom-Json
        } else {
            if ($ActiveCa) {
                Write-Warning "HARBOR_CA_BUNDLE is set but curl.exe was not found; falling back to Invoke-RestMethod without --cacert."
            }
            $Headers = @{
                "User-Agent" = "skillharbor-bootstrap"
                "Accept" = "application/vnd.github+json"
            }
            if ($env:GITHUB_TOKEN) {
                $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)"
            }
            $Release = Invoke-RestMethod -Uri $ReleaseUrl -Headers $Headers -Method Get
        }
        if ($Release -and $Release.assets) {
            foreach ($Asset in $Release.assets) {
                if ($Asset.name -eq $AssetName -and $Asset.url) {
                    return [string]$Asset.url
                }
            }
        }
    } catch {
        Write-Warning "Releases API lookup failed ($($_.Exception.Message)); falling back to direct release download URL."
    }
    return $null
}

if (-not $Repo) {
    $Repo = Resolve-SkillharborRepo -TargetHost $HostName
    Write-Host "[skillharbor] Resolved repository: $Repo"
}

if ($Repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') {
    throw "Invalid repo anchor '$Repo' (expected owner/repo)"
}

$HarborHome = if ($env:HARBOR_HOME) { $env:HARBOR_HOME } else { Join-Path $env:USERPROFILE ".harbor" }
$BinDir = if ($env:HARBOR_BIN_DIR) { $env:HARBOR_BIN_DIR } else { Join-Path $HarborHome "bin" }
$CatalogDir = if ($env:HARBOR_CATALOG_DIR) { $env:HARBOR_CATALOG_DIR } else { Join-Path $HarborHome "catalog-repo" }
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

# 1. Locate or download harbor.exe
$HarborBin = (Get-Command harbor -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)
if (-not $HarborBin -and (Test-Path (Join-Path $BinDir "harbor.exe"))) {
    $HarborBin = Join-Path $BinDir "harbor.exe"
}

if (-not $HarborBin) {
    $AssetName = "harbor-windows-x64.exe"
    $DownloadUrl = $BinUrl
    $UseOctetStream = $false
    if (-not $DownloadUrl) {
        if ($env:GITHUB_TOKEN) {
            $AssetApiUrl = Resolve-ReleaseAssetUrl -TargetHost $HostName -TargetRepo $Repo -AssetName $AssetName
            if ($AssetApiUrl) {
                $DownloadUrl = $AssetApiUrl
                $UseOctetStream = $true
            }
        }
        if (-not $DownloadUrl) {
            $DownloadUrl = "https://$HostName/$Repo/releases/latest/download/$AssetName"
        }
    }
    Write-Host "[skillharbor] Downloading harbor.exe from $DownloadUrl ..."
    $TmpBin = Join-Path $BinDir "harbor.tmp.exe"
    if ($ActiveCa -and $CurlExe) {
        $CurlArgs = @("-fsSL", "--cacert", $ActiveCa, "-H", "User-Agent: skillharbor-bootstrap")
        if ($UseOctetStream) {
            $CurlArgs += @("-H", "Accept: application/octet-stream")
        }
        if ($env:GITHUB_TOKEN) {
            $CurlArgs += @("-H", "Authorization: Bearer $($env:GITHUB_TOKEN)")
        }
        & $CurlExe @CurlArgs -o $TmpBin $DownloadUrl
        if ($LASTEXITCODE -ne 0) {
            Remove-Item -Force -ErrorAction SilentlyContinue $TmpBin
            throw "Failed to download harbor.exe from $DownloadUrl via curl.exe (exit code $LASTEXITCODE)."
        }
    } else {
        if ($ActiveCa) {
            Write-Warning "HARBOR_CA_BUNDLE is set but curl.exe was not found; falling back to Invoke-WebRequest without --cacert."
        }
        $Headers = @{ "User-Agent" = "skillharbor-bootstrap" }
        if ($UseOctetStream) {
            $Headers["Accept"] = "application/octet-stream"
        }
        if ($env:GITHUB_TOKEN) { $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
        Invoke-WebRequest -Uri $DownloadUrl -OutFile $TmpBin -Headers $Headers -UseBasicParsing
    }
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
$GitArgs = @()
if ($ActiveCa) {
    $GitArgs += @("-c", "http.sslCAInfo=$ActiveCa")
}
$PrevPrompt = $env:GIT_TERMINAL_PROMPT
try {
    if ($env:GITHUB_TOKEN) {
        # Keep auth header transient via command-line -c so it is never persisted to .git/config.
        $env:GIT_TERMINAL_PROMPT = "0"
        $GitArgs += @("-c", "http.extraHeader=Authorization: Bearer $($env:GITHUB_TOKEN)")
    }
    if (Test-Path (Join-Path $CatalogDir ".git")) {
        Write-Host "[skillharbor] Updating central catalog at $CatalogDir ..."
        & git @GitArgs -C $CatalogDir pull --ff-only
    } else {
        Write-Host "[skillharbor] Cloning central catalog $RepoUrl ..."
        & git @GitArgs clone --depth 1 $RepoUrl $CatalogDir
    }
    if ($LASTEXITCODE -ne 0) {
        throw "git command failed with exit code $LASTEXITCODE"
    }
} finally {
    if ($env:GITHUB_TOKEN) {
        if ($null -eq $PrevPrompt) {
            Remove-Item Env:GIT_TERMINAL_PROMPT -ErrorAction SilentlyContinue
        } else {
            $env:GIT_TERMINAL_PROMPT = $PrevPrompt
        }
    }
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
    $AdoptArgs = @("--root", ".", "--agent", $Agent)
    if ($IncludeGlobal -or $Scope -eq "global") {
        $AdoptArgs += "--include-global"
    }
    Write-Host "[skillharbor] Adopting resident local skills into on-demand BM25 index ..."
    & $HarborBin adopt @AdoptArgs
}

# 6. Run doctor diagnostics
Write-Host "[skillharbor] Running environment diagnostics ..."
& $HarborBin doctor

$NormalizedBinDir = $BinDir.TrimEnd('\', '/')
$PathEntries = @()
if ($env:PATH) {
    $PathEntries = $env:PATH -split ';' | ForEach-Object { $_.Trim().TrimEnd('\', '/') } | Where-Object { $_ }
}
$BinInPath = $false
foreach ($Entry in $PathEntries) {
    if ($Entry.Equals($NormalizedBinDir, [System.StringComparison]::OrdinalIgnoreCase)) {
        $BinInPath = $true
        break
    }
}
if (-not $BinInPath) {
    Write-Host ""
    Write-Host "[skillharbor] Note: '$BinDir' is not currently in your PATH. Add it to your current session or PowerShell profile:"
    Write-Host "  `$env:PATH = `"$BinDir;`$env:PATH`""
}

Write-Host ""
Write-Host "[skillharbor] Bootstrap complete! Agent Greeting Instructions:"
Write-Host "  1. Introduce skillharbor: one-sentence skill discovery, on-demand execution, and zero context bloat (<=300 tokens)."
Write-Host "  2. Explain trust badges: [Corp-Audited] (company-wide), [Dept-Audited] (department), [Team-Local] (team practical)."
Write-Host "  3. Note: if MCP tools are not yet visible in the active IDE window, reload the window once to activate the 'skillharbor' MCP server."
