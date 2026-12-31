# Live GitHub Skill Leaderboards Aggregation & Token-Compression Benchmark Demo
# Aggregates REAL top-ranked Agent Skill repositories from GitHub:
#   1. anthropics/skills         (skills/) -> [Corp-Audited]  tier=corp
#   2. vercel-labs/agent-skills  (skills/) -> [Dept-Audited]  tier=dept  (skills.sh official)
#   3. obra/superpowers          (skills/) -> [Team-Local]    tier=team  (top community workflow skills)
#   4. github/awesome-copilot    (skills/) -> [Dept-Audited]  tier=dept  (optional via -IncludeAwesomeCopilot)
#
# Pure 7-bit ASCII script for 100% Windows PowerShell 5.1 (CP936/GBK) compatibility.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File .\scripts\run-github-leaderboard-demo.ps1
#   powershell -ExecutionPolicy Bypass -File .\scripts\run-github-leaderboard-demo.ps1 -IncludeAwesomeCopilot
param(
    [switch]$IncludeAwesomeCopilot,
    [switch]$NoBrowser,
    [string]$DemoRoot = ""
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Write-Utf8File {
    param([string]$Path, [string]$Content)
    $Parent = Split-Path -Parent $Path
    if ($Parent -and -not (Test-Path $Parent)) {
        New-Item -ItemType Directory -Force -Path $Parent | Out-Null
    }
    [System.IO.File]::WriteAllText($Path, $Content, $Utf8NoBom)
}

function Write-Step {
    param([string]$Title)
    Write-Host ""
    Write-Host "==================================================================" -ForegroundColor Cyan
    Write-Host " $Title" -ForegroundColor Cyan
    Write-Host "==================================================================" -ForegroundColor Cyan
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $DemoRoot) {
    $DemoRoot = Join-Path $RepoRoot ".harbor\leaderboard-demo"
}

. (Join-Path $PSScriptRoot "fix-windows-gnu-path.ps1")

Push-Location $RepoRoot
try {
    # ------------------------------------------------------------------
    # 1. Incremental release build (picks up latest site & format fixes)
    # ------------------------------------------------------------------
    Write-Step "1/4 Building latest harbor release binary"
    & cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed (exit=$LASTEXITCODE)" }
    $HarborExe = Join-Path $RepoRoot "target\release\harbor.exe"

    # ------------------------------------------------------------------
    # 2. Initialize central catalog & wire real GitHub leaderboard sources
    # ------------------------------------------------------------------
    Write-Step "2/4 Aggregating REAL GitHub Skill Leaderboard Repositories"
    $CentralDir = Join-Path $DemoRoot "central-repo"
    $ProjectDir = Join-Path $DemoRoot "live-project"
    $HomeDir    = Join-Path $DemoRoot "harbor-home"

    if (-not (Test-Path $CentralDir)) {
        New-Item -ItemType Directory -Force -Path $CentralDir | Out-Null
    }
    New-Item -ItemType Directory -Force -Path $ProjectDir, $HomeDir | Out-Null

    & $HarborExe init $CentralDir --force | Out-Null

    # Configure site.json so the portal's 'Submit skill gap' link points to a real GitHub Issues page
    Write-Utf8File -Path (Join-Path $CentralDir "site.json") -Content '{"repo":"therain2020/skillharbor"}'

    Write-Host "Registering real GitHub leaderboard sources into sources.yaml ..." -ForegroundColor Yellow
    & $HarborExe source add anthropic-official github "anthropics/skills"        --subpath "skills" --branch "main" --tier "corp" --repo $CentralDir
    & $HarborExe source add vercel-skills-sh   github "vercel-labs/agent-skills" --subpath "skills" --branch "main" --tier "dept" --team "frontend" --repo $CentralDir
    & $HarborExe source add obra-superpowers   github "obra/superpowers"         --subpath "skills" --branch "main" --tier "team" --team "core-dev" --repo $CentralDir
    if ($IncludeAwesomeCopilot) {
        & $HarborExe source add github-copilot github "github/awesome-copilot"   --subpath "skills" --branch "main" --tier "dept" --team "devtools" --repo $CentralDir
    }

    Write-Host "Pulling live GitHub tarballs & normalizing heterogeneous SKILL.md files ..." -ForegroundColor Yellow
    $Sw = [System.Diagnostics.Stopwatch]::StartNew()
    & $HarborExe sync --repo $CentralDir --apply --pr-body (Join-Path $CentralDir "sync-pr.md")
    if ($LASTEXITCODE -ne 0) { throw "harbor sync against live GitHub failed (check network or set GITHUB_TOKEN if rate-limited)" }
    $Sw.Stop()

    & $HarborExe static-index --repo $CentralDir
    & $HarborExe build-site --repo $CentralDir --out (Join-Path $CentralDir "site")

    # Also rebuild the local offline demo site (if present) so its index.html gets the latest gap-link & inline_index fix
    $OldLocalDemoCentral = Join-Path $RepoRoot ".harbor\demo\central-repo"
    if (Test-Path (Join-Path $OldLocalDemoCentral "catalog\_index\manifest.json")) {
        & $HarborExe build-site --repo $OldLocalDemoCentral --out (Join-Path $OldLocalDemoCentral "site") | Out-Null
    }

    # ------------------------------------------------------------------
    # 3. Measure real Context Bloat vs skillharbor <=300-token routing
    # ------------------------------------------------------------------
    Write-Step "3/4 Real Leaderboard Data Statistics & Token-Compression Benchmark"

    $ManifestPath = Join-Path $CentralDir "catalog\_index\manifest.json"
    $Manifest = [System.IO.File]::ReadAllText($ManifestPath, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
    $TotalSkills = $Manifest.entries.Count

    $TotalBodyChars = 0
    $TotalDescChars = 0
    $BundledCount = 0
    $PromptOnlyCount = 0

    foreach ($Entry in $Manifest.entries) {
        $TotalDescChars += ($Entry.name.Length + $Entry.description.Length + 20)
        $SkillDir = Join-Path $CentralDir ($Entry.path -replace "/", "\")
        $SkillMdPath = Join-Path $SkillDir "SKILL.md"
        if (Test-Path $SkillMdPath) {
            $RawMd = [System.IO.File]::ReadAllText($SkillMdPath, [System.Text.Encoding]::UTF8)
            $TotalBodyChars += $RawMd.Length
        }
        $ExtraFiles = @(Get-ChildItem -Path $SkillDir -Force -ErrorAction SilentlyContinue | Where-Object {
            $_.Name -notin @("SKILL.md", "meta.json") -and (-not $_.Name.StartsWith("."))
        })
        if ($ExtraFiles.Count -gt 0) {
            $BundledCount += 1
        } else {
            $PromptOnlyCount += 1
        }
    }

    $AllBodyTokens = [Math]::Ceiling($TotalBodyChars / 4.0)
    $AllDescTokens = [Math]::Ceiling($TotalDescChars / 4.0)

    Write-Host ("  Aggregated Real Skills : {0} skills (synced in {1:N1}s)" -f $TotalSkills, $Sw.Elapsed.TotalSeconds) -ForegroundColor Green
    Write-Host ("  Skill Composition      : {0} prompt-only (zero-disk load) | {1} with bundled scripts/references" -f $PromptOnlyCount, $BundledCount) -ForegroundColor Green
    Write-Host ("  Naive Full-Install Cost: ~{0:N0} tokens (all SKILL.md bodies) | ~{1:N0} tokens (startup descriptions alone)" -f $AllBodyTokens, $AllDescTokens) -ForegroundColor Yellow

    # Run 5 real developer benchmark queries over live MCP stdio
    function Invoke-LeaderboardMcp {
        param([string[]]$RequestsJson)
        $Psi = New-Object System.Diagnostics.ProcessStartInfo
        $Psi.FileName = $HarborExe
        $Psi.Arguments = "serve --repo `"$CentralDir`" --root `"$ProjectDir`" --home `"$HomeDir`""
        $Psi.UseShellExecute = $false
        $Psi.RedirectStandardInput = $true
        $Psi.RedirectStandardOutput = $true
        $Psi.RedirectStandardError = $true
        $Psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8

        $Proc = New-Object System.Diagnostics.Process
        $Proc.StartInfo = $Psi
        [void]$Proc.Start()

        $Writer = New-Object System.IO.StreamWriter($Proc.StandardInput.BaseStream, $Utf8NoBom)
        $Writer.AutoFlush = $true
        $Writer.WriteLine('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"leaderboard-bench","version":"1.0.0"}}}')
        [void]$Proc.StandardOutput.ReadLine()
        $Writer.WriteLine('{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}')

        $List = New-Object System.Collections.ArrayList
        foreach ($Req in $RequestsJson) {
            $Writer.WriteLine($Req)
            $Line = $Proc.StandardOutput.ReadLine()
            if ($Line) { [void]$List.Add(($Line | ConvertFrom-Json)) }
        }
        $Writer.Close()
        [void]$Proc.WaitForExit(3000)
        if (-not $Proc.HasExited) { $Proc.Kill() }
        return ,$List.ToArray()
    }

    function Get-Payload {
        param($Resp)
        if ($null -ne $Resp.result.structuredContent) { return $Resp.result.structuredContent }
        return ($Resp.result.content[0].text | ConvertFrom-Json)
    }

    $BenchQueries = @(
        "create or edit PowerPoint presentation slides deck",
        "extract tables and form fields from PDF files",
        "React and Next.js performance optimization guidelines",
        "systematic root-cause debugging before fixing a bug",
        "build an MCP server in TypeScript or Python"
    )

    $Reqs = @()
    for ($i = 0; $i -lt $BenchQueries.Count; $i++) {
        $Obj = @{
            jsonrpc = "2.0"
            id      = (10 + $i)
            method  = "tools/call"
            params  = @{
                name      = "skill_search"
                arguments = @{ query = $BenchQueries[$i]; k = 5 }
            }
        }
        $Reqs += ($Obj | ConvertTo-Json -Compress -Depth 5)
    }

    $SearchResps = Invoke-LeaderboardMcp -RequestsJson $Reqs
    Write-Host ""
    Write-Host "  Live MCP Routing Results (Hard Budget <= 300 tokens):" -ForegroundColor White
    $LoadReqs = @()
    $TopNames = @()

    for ($i = 0; $i -lt $BenchQueries.Count; $i++) {
        $P = Get-Payload $SearchResps[$i]
        $Top = if ($P.results.Count -gt 0) { $P.results[0] } else { $null }
        if ($Top) {
            $TopNames += [string]$Top.name
            $LoadObj = @{
                jsonrpc = "2.0"
                id      = (100 + $i)
                method  = "tools/call"
                params  = @{
                    name      = "skill_load"
                    arguments = @{ name = [string]$Top.name }
                }
            }
            $LoadReqs += ($LoadObj | ConvertTo-Json -Compress -Depth 5)
            $SavingPct = [Math]::Round((1.0 - ($P.tokens_estimate / [double]$AllDescTokens)) * 100.0, 1)
            Write-Host ("    Query {0}: '{1}'" -f ($i + 1), $BenchQueries[$i]) -ForegroundColor Cyan
            Write-Host ("      -> Top-1: {0} {1} (source: {2}) | Search Cost: {3}/300 tokens (-{4}% vs startup scan)" -f $Top.badge, $Top.name, $Top.source, $P.tokens_estimate, $SavingPct) -ForegroundColor Green
        }
    }

    if ($LoadReqs.Count -gt 0) {
        $LoadResps = Invoke-LeaderboardMcp -RequestsJson $LoadReqs
        Write-Host ""
        Write-Host "  On-Demand Load Strategy Detection (Prompt-Only vs Bundled-Script):" -ForegroundColor White
        for ($j = 0; $j -lt $LoadResps.Count; $j++) {
            $LP = Get-Payload $LoadResps[$j]
            Write-Host ("    - {0,-28} -> has_bundled_files={1,-5} -> {2}" -f $LP.name, $LP.has_bundled_files, $LP.recommended_action) -ForegroundColor Yellow
        }
    }

    # ------------------------------------------------------------------
    # 4. Wire live-project for VS Code Copilot / Claude Code & open portal
    # ------------------------------------------------------------------
    Write-Step "4/4 Configuring live-project & opening 40+-skill GitHub Leaderboard Portal"
    $env:HARBOR_HOME = $HomeDir
    & $HarborExe install (Join-Path $RepoRoot "skills\skill-ops") --root $ProjectDir --scope project --agent every | Out-Null
    & $HarborExe setup-mcp --repo $CentralDir --root $ProjectDir --home $HomeDir --agent every --scope project --bin $HarborExe | Out-Null

    $PortalHtml = Join-Path $CentralDir "site\index.html"
    if (-not $NoBrowser) {
        Start-Process $PortalHtml
    }

    Write-Host "  [Portal]  $PortalHtml" -ForegroundColor Green
    Write-Host "  [Project] code `"$ProjectDir`"" -ForegroundColor Green
    Write-Host "  (Open live-project in VS Code Copilot or Claude Code to use all $TotalSkills real GitHub leaderboard skills on demand!)" -ForegroundColor White
} finally {
    Pop-Location
}
