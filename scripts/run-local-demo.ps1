# skillharbor end-to-end local verification & 6-scenario live MCP demo (Windows PowerShell 5.1)
# Pure 7-bit ASCII script (loads UTF-8 Chinese fixtures from scripts\demo-fixtures.json)
# to avoid Windows PowerShell 5.1 CP936/GBK parser encoding issues.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File .\scripts\run-local-demo.ps1
#   powershell -ExecutionPolicy Bypass -File .\scripts\run-local-demo.ps1 -SkipTests
param(
    [switch]$SkipTests,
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

function Assert-True {
    param([bool]$Condition, [string]$PassMsg, [string]$FailMsg)
    if ($Condition) {
        Write-Host "  [PASS] $PassMsg" -ForegroundColor Green
    } else {
        Write-Host "  [FAIL] $FailMsg" -ForegroundColor Red
        throw "Assertion failed: $FailMsg"
    }
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $DemoRoot) {
    $DemoRoot = Join-Path $RepoRoot ".harbor\demo"
}

$FixturesPath = Join-Path $PSScriptRoot "demo-fixtures.json"
$FixturesJson = [System.IO.File]::ReadAllText($FixturesPath, [System.Text.Encoding]::UTF8)
$Fixtures = $FixturesJson | ConvertFrom-Json

# Auto-fix Windows x86_64-pc-windows-gnu Strawberry dlltool conflict
. (Join-Path $PSScriptRoot "fix-windows-gnu-path.ps1")

Push-Location $RepoRoot
try {
    # ------------------------------------------------------------------
    # Stage 1: Workspace tests & release binary build
    # ------------------------------------------------------------------
    if (-not $SkipTests) {
        Write-Step "1/5 Running workspace unit & integration tests (cargo test --workspace)"
        & cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo test --workspace failed (exit=$LASTEXITCODE)" }
    } else {
        Write-Step "1/5 Skipping workspace tests (-SkipTests)"
    }

    Write-Host "Building release binary (cargo build --release) ..." -ForegroundColor Yellow
    & cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed (exit=$LASTEXITCODE)" }

    $HarborExe = Join-Path $RepoRoot "target\release\harbor.exe"
    Assert-True (Test-Path $HarborExe) "Built standalone binary: $HarborExe" "Missing $HarborExe"

    # ------------------------------------------------------------------
    # Stage 2: Build 3-tier enterprise compliance sources & static portal
    # ------------------------------------------------------------------
    Write-Step "2/5 Building 3-tier compliance catalog ([Corp-Audited] / [Dept-Audited] / [Team-Local]) & static portal"
    if (Test-Path $DemoRoot) {
        Remove-Item -Recurse -Force $DemoRoot
    }
    $UpstreamDir = Join-Path $DemoRoot "upstream-sources"
    $CentralDir  = Join-Path $DemoRoot "central-repo"
    $ProjectDir  = Join-Path $DemoRoot "demo-project"
    $HomeDir     = Join-Path $DemoRoot "harbor-home"
    New-Item -ItemType Directory -Force -Path $UpstreamDir, $ProjectDir, $HomeDir | Out-Null

    foreach ($Item in $Fixtures.upstream_skills) {
        $TargetPath = Join-Path $UpstreamDir ($Item.rel_path -replace "/", "\")
        Write-Utf8File -Path $TargetPath -Content $Item.content
    }

    & $HarborExe init $CentralDir --force | Out-Null
    & $HarborExe source add corp-sec   dir (Join-Path $UpstreamDir "corp-sec")   --tier corp --repo $CentralDir | Out-Null
    & $HarborExe source add data-dept  dir (Join-Path $UpstreamDir "data-dept")  --tier dept --team data --repo $CentralDir | Out-Null
    & $HarborExe source add team-alpha dir (Join-Path $UpstreamDir "team-alpha") --tier team --team alpha --repo $CentralDir | Out-Null

    & $HarborExe sync --repo $CentralDir --apply --pr-body (Join-Path $CentralDir "sync-pr.md")
    if ($LASTEXITCODE -ne 0) { throw "harbor sync failed" }
    & $HarborExe static-index --repo $CentralDir
    if ($LASTEXITCODE -ne 0) { throw "harbor static-index failed" }
    & $HarborExe build-site --repo $CentralDir --out (Join-Path $CentralDir "site")
    if ($LASTEXITCODE -ne 0) { throw "harbor build-site failed" }

    $PortalHtml = Join-Path $CentralDir "site\index.html"
    Assert-True (Test-Path $PortalHtml) "Generated static GitHub Pages portal: $PortalHtml" "Missing $PortalHtml"

    # ------------------------------------------------------------------
    # Stage 3: Non-destructive MCP merge (setup-mcp) + context slimming (adopt)
    # ------------------------------------------------------------------
    Write-Step "3/5 Verifying non-destructive MCP setup (setup-mcp) & resident skill adoption (harbor adopt)"

    $PreVsMcp = '{"servers":{"existing-internal-git":{"type":"stdio","command":"npx","args":["-y","@corp/git-mcp"]}}}'
    Write-Utf8File -Path (Join-Path $ProjectDir ".vscode\mcp.json") -Content $PreVsMcp

    $PreOcMcp = '{"$schema":"https://opencode.ai/config.json","mcp":{"existing-db-helper":{"type":"local","command":["db-mcp","serve"],"enabled":true}}}'
    Write-Utf8File -Path (Join-Path $ProjectDir "opencode.json") -Content $PreOcMcp

    foreach ($Wild in $Fixtures.wild_skills) {
        $WildMd = "---`nname: $Wild`ndescription: Legacy local resident skill $Wild for k8s pod CrashLoopBackOff debugging`ntriggers:`n  - $Wild`n  - k8s`n---`n# $Wild`n`nLegacy troubleshooting steps 1-2-3.`n"
        Write-Utf8File -Path (Join-Path $ProjectDir ".github\skills\$Wild\SKILL.md") -Content $WildMd
        Write-Utf8File -Path (Join-Path $ProjectDir ".opencode\skills\$Wild\SKILL.md") -Content $WildMd
    }

    $env:HARBOR_HOME = $HomeDir
    & $HarborExe install (Join-Path $RepoRoot "skills\skill-ops") --root $ProjectDir --scope project --agent every | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "harbor install skill-ops failed" }

    & $HarborExe setup-mcp --repo $CentralDir --root $ProjectDir --home $HomeDir --agent every --scope project --bin $HarborExe --host "github.internal.corp"
    if ($LASTEXITCODE -ne 0) { throw "harbor setup-mcp failed" }

    $VsMcp = [System.IO.File]::ReadAllText((Join-Path $ProjectDir ".vscode\mcp.json"), [System.Text.Encoding]::UTF8) | ConvertFrom-Json
    $OcMcp = [System.IO.File]::ReadAllText((Join-Path $ProjectDir "opencode.json"), [System.Text.Encoding]::UTF8) | ConvertFrom-Json
    Assert-True ($null -ne $VsMcp.servers.'existing-internal-git' -and $null -ne $VsMcp.servers.skillharbor) `
        ".vscode/mcp.json merged 'skillharbor' and preserved 'existing-internal-git'" `
        ".vscode/mcp.json merge check failed"
    Assert-True ($null -ne $OcMcp.mcp.'existing-db-helper' -and $null -ne $OcMcp.mcp.skillharbor) `
        "opencode.json merged 'skillharbor' and preserved 'existing-db-helper'" `
        "opencode.json merge check failed"

    $BeforeCount = (Get-ChildItem -Directory (Join-Path $ProjectDir ".github\skills")).Count
    & $HarborExe adopt --root $ProjectDir --home $HomeDir --agent every
    if ($LASTEXITCODE -ne 0) { throw "harbor adopt failed" }
    $AfterDirs = @(Get-ChildItem -Directory (Join-Path $ProjectDir ".github\skills") | Select-Object -ExpandProperty Name)
    Assert-True ($BeforeCount -eq 6 -and $AfterDirs.Count -eq 1 -and $AfterDirs[0] -eq "skill-ops") `
        "Host resident skills slimmed from $BeforeCount -> 1 (only skill-ops remains; 5 legacy skills indexed in adopted/)" `
        "Unexpected host dirs after adopt: $($AfterDirs -join ',')"

    # ------------------------------------------------------------------
    # Stage 4: Live MCP stdio protocol verification across 6 enterprise scenarios
    # ------------------------------------------------------------------
    Write-Step "4/5 Running 6 live MCP JSON-RPC scenarios over 'harbor serve' stdio"

    function New-ToolCallJson {
        param([int]$Id, [string]$ToolName, [hashtable]$ArgsMap)
        $Payload = @{
            jsonrpc = "2.0"
            id      = $Id
            method  = "tools/call"
            params  = @{
                name      = $ToolName
                arguments = $ArgsMap
            }
        }
        return ($Payload | ConvertTo-Json -Compress -Depth 6)
    }

    function Invoke-McpSession {
        param(
            [string[]]$RequestsJson,
            [hashtable]$ExtraEnv = @{}
        )
        $Psi = New-Object System.Diagnostics.ProcessStartInfo
        $Psi.FileName = $HarborExe
        $Psi.Arguments = "serve --repo `"$CentralDir`" --root `"$ProjectDir`" --home `"$HomeDir`""
        $Psi.UseShellExecute = $false
        $Psi.RedirectStandardInput = $true
        $Psi.RedirectStandardOutput = $true
        $Psi.RedirectStandardError = $true
        $Psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
        foreach ($Key in $ExtraEnv.Keys) {
            $Psi.EnvironmentVariables[$Key] = [string]$ExtraEnv[$Key]
        }

        $Proc = New-Object System.Diagnostics.Process
        $Proc.StartInfo = $Psi
        [void]$Proc.Start()

        $Writer = New-Object System.IO.StreamWriter($Proc.StandardInput.BaseStream, $Utf8NoBom)
        $Writer.AutoFlush = $true

        $InitReq = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"skillharbor-demo","version":"1.0.0"}}}'
        $Writer.WriteLine($InitReq)
        $InitLine = $Proc.StandardOutput.ReadLine()
        if (-not $InitLine) {
            $ErrOut = $Proc.StandardError.ReadToEnd()
            throw "MCP server did not respond to initialize. stderr: $ErrOut"
        }
        $Writer.WriteLine('{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}')

        $List = New-Object System.Collections.ArrayList
        foreach ($Req in $RequestsJson) {
            $Writer.WriteLine($Req)
            $Line = $Proc.StandardOutput.ReadLine()
            if ($Line) {
                [void]$List.Add(($Line | ConvertFrom-Json))
            }
        }
        $Writer.Close()
        [void]$Proc.WaitForExit(3000)
        if (-not $Proc.HasExited) { $Proc.Kill() }
        return ,$List.ToArray()
    }

    function Get-McpPayload {
        param($RpcResp)
        if ($null -ne $RpcResp.error) {
            throw "JSON-RPC error: $($RpcResp.error | ConvertTo-Json -Compress)"
        }
        if ($null -ne $RpcResp.result.structuredContent) {
            return $RpcResp.result.structuredContent
        }
        if ($RpcResp.result.content -and $RpcResp.result.content.Count -gt 0 -and $RpcResp.result.content[0].text) {
            return ($RpcResp.result.content[0].text | ConvertFrom-Json)
        }
        throw "Could not extract MCP payload: $($RpcResp | ConvertTo-Json -Compress)"
    }

    $ReqsNormal = @(
        (New-ToolCallJson -Id 2 -ToolName "skill_search"     -ArgsMap @{ query = [string]$Fixtures.queries.weekly; k = 5 }),
        (New-ToolCallJson -Id 3 -ToolName "skill_search"     -ArgsMap @{ query = [string]$Fixtures.queries.review; k = 5; tier = "corp" }),
        (New-ToolCallJson -Id 4 -ToolName "skill_load"       -ArgsMap @{ name = "team-weekly-report" }),
        (New-ToolCallJson -Id 5 -ToolName "skill_load"       -ArgsMap @{ name = "team-log-diagnose" }),
        (New-ToolCallJson -Id 6 -ToolName "skill_search"     -ArgsMap @{ query = [string]$Fixtures.queries.k8s; k = 3; tier = "local" }),
        (New-ToolCallJson -Id 7 -ToolName "skill_report_gap" -ArgsMap @{ query = [string]$Fixtures.queries.gap_query; reason = [string]$Fixtures.queries.gap_reason })
    )
    $Resps = Invoke-McpSession -RequestsJson $ReqsNormal

    # Scenario 1: Multi-tier BM25 search + <=300-token hard budget
    $S1 = Get-McpPayload $Resps[0]
    $S1Badges = @($S1.results | ForEach-Object { "$($_.badge) $($_.name)" }) -join " | "
    Assert-True ($S1.tokens_estimate -le 300 -and $S1.results.Count -ge 2) `
        "Scenario 1 [Multi-tier search <=300 tokens]: $($S1.tokens_estimate)/300 tokens -> $S1Badges" `
        "Scenario 1 failed"

    # Scenario 2: Strict company-wide compliance tier filter (tier=corp)
    $S2 = Get-McpPayload $Resps[1]
    $AllCorp = (@($S2.results | Where-Object { $_.tier -ne "corp" }).Count -eq 0) -and ($S2.results.Count -ge 1)
    Assert-True $AllCorp `
        "Scenario 2 [Strict tier='corp' filter]: locked to $($S2.results[0].badge) $($S2.results[0].name)" `
        "Scenario 2 tier=corp filter failed"

    # Scenario 3: Prompt-only skill executes directly in memory without cluttering disk
    $S3 = Get-McpPayload $Resps[2]
    $HostStillClean = ((Get-ChildItem -Directory (Join-Path $ProjectDir ".github\skills")).Count -eq 1)
    Assert-True ($S3.recommended_action -eq "execute_directly_without_install" -and $HostStillClean) `
        "Scenario 3 [Zero-disk prompt execution]: recommended_action='$($S3.recommended_action)', host folder clean" `
        "Scenario 3 prompt-only load action failed"

    # Scenario 4: Bundled script detection + on-demand adopted legacy skill retrieval
    $S4Load = Get-McpPayload $Resps[3]
    $S4AdoptSearch = Get-McpPayload $Resps[4]
    Assert-True ($S4Load.recommended_action -eq "install_required_for_bundled_files" -and $S4AdoptSearch.results[0].badge -eq "[Local-Adopted]") `
        "Scenario 4 [Script detection & adopted recall]: bundled script detected; recalled $($S4AdoptSearch.results[0].badge) $($S4AdoptSearch.results[0].name)" `
        "Scenario 4 bundled script or adopted recall failed"

    # Scenario 5: Proxy-whitelist air-gapped Linux mode blocks internet-requiring skill
    $RespAirgap = Invoke-McpSession -RequestsJson @(
        (New-ToolCallJson -Id 10 -ToolName "skill_load" -ArgsMap @{ name = "corp-cve-live-feed" })
    ) -ExtraEnv @{ "HARBOR_NETWORK_MODE" = "proxy-whitelist" }
    $AirgapErrText = $RespAirgap[0].result.content[0].text
    Assert-True ($RespAirgap[0].result.isError -eq $true -and $AirgapErrText -match "network mismatch") `
        "Scenario 5 [Proxy-whitelist guard]: deterministically blocked internet skill ($AirgapErrText)" `
        "Scenario 5 proxy-whitelist guard did not trigger"

    # Scenario 6: Emergency Kill Switch (revoked.json) + capability gap reporting
    $S6Gap = Get-McpPayload $Resps[5]
    $RevokedPath = Join-Path $CentralDir "revoked.json"
    Write-Utf8File -Path $RevokedPath -Content '{"revoked":[{"name":"corp-cve-live-feed","reason":"Emergency security recall test","revoked_at":1798700000}]}'
    & $HarborExe sync --repo $CentralDir --apply | Out-Null
    $RespRevoked = Invoke-McpSession -RequestsJson @(
        (New-ToolCallJson -Id 11 -ToolName "skill_load" -ArgsMap @{ name = "corp-cve-live-feed" })
    )
    $RevokedText = $RespRevoked[0].result.content[0].text
    Assert-True ($RespRevoked[0].result.isError -eq $true -and $RevokedText -match "REVOKED" -and $S6Gap.issue_title -match "\[skill-gap\]") `
        "Scenario 6 [Kill Switch & Gap Loop]: blocked revoked skill ($RevokedText); logged $($S6Gap.issue_title)" `
        "Scenario 6 kill switch or gap loop failed"

    # Restore clean catalog state for interactive IDE testing
    Remove-Item -Force $RevokedPath
    & $HarborExe sync --repo $CentralDir --apply | Out-Null
    & $HarborExe static-index --repo $CentralDir | Out-Null
    & $HarborExe build-site --repo $CentralDir --out (Join-Path $CentralDir "site") | Out-Null

    # ------------------------------------------------------------------
    # Stage 5: Open static portal & print live VS Code Copilot / OpenCode test commands
    # ------------------------------------------------------------------
    Write-Step "5/5 ALL 6 LIVE SCENARIOS PASSED! Interactive sandbox is ready"
    if (-not $NoBrowser) {
        Write-Host "Opening generated static GitHub Pages portal in your browser..." -ForegroundColor Yellow
        Start-Process $PortalHtml
    }

    Write-Host ""
    Write-Host "[A] Static Portal Preview:" -ForegroundColor White
    Write-Host "    $PortalHtml" -ForegroundColor Green
    Write-Host ""
    Write-Host "[B] Test live in VS Code Copilot (.vscode/mcp.json & .github/skills/skill-ops ready):" -ForegroundColor White
    Write-Host "    code `"$ProjectDir`"" -ForegroundColor Green
    Write-Host ""
    Write-Host "[C] Test live in OpenCode (opencode.json & .opencode/skills/skill-ops ready):" -ForegroundColor White
    Write-Host "    Set-Location `"$ProjectDir`"; opencode" -ForegroundColor Green
    Write-Host ""
    Write-Host "[D] Copy-paste any of these prompts into Copilot / OpenCode:" -ForegroundColor White
    foreach ($PromptLine in $Fixtures.sample_prompts) {
        Write-Host "    $PromptLine" -ForegroundColor Yellow
    }
} finally {
    Pop-Location
}
