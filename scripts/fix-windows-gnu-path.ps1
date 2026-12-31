# Auto-fix Windows x86_64-pc-windows-gnu toolchain PATH when C:\Strawberry\c\bin
# shadows a complete 64-bit MinGW-w64 (e.g. WinGet WinLibs / MSYS2 / Scoop).
# Pure 7-bit ASCII script for 100% Windows PowerShell 5.1 (CP936/GBK) compatibility.
#
# Usage:
#   . .\scripts\fix-windows-gnu-path.ps1

$ErrorActionPreference = "Stop"

function Test-Working64BitDlltool {
    param(
        [string]$DlltoolExe,
        [string]$ExtraPathDir = ""
    )
    if (-not $DlltoolExe -or -not (Test-Path $DlltoolExe)) {
        return $false
    }
    $TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("harbor-dlltool-check-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
    $OldPath = $env:PATH
    try {
        $BinParent = Split-Path -Parent $DlltoolExe
        if ($ExtraPathDir) {
            $env:PATH = "$BinParent;$ExtraPathDir;$OldPath"
        } else {
            $env:PATH = "$BinParent;$OldPath"
        }
        $SubDir = Join-Path $TmpDir "pkg"
        $HashDir = Join-Path $SubDir "hash\out"
        New-Item -ItemType Directory -Force -Path $HashDir | Out-Null

        $MixedOut = "$SubDir/hash\out"
        $DefFile = "$MixedOut\bcryptprimitives.dll_imports.def"
        $LibFile = "$MixedOut\bcryptprimitives.dll_imports.lib"
        $DefText = "LIBRARY bcryptprimitives.dll`r`nEXPORTS`r`n  ProcessPrng`r`n"
        $RealDefPath = Join-Path $HashDir "bcryptprimitives.dll_imports.def"
        [System.IO.File]::WriteAllText($RealDefPath, $DefText, (New-Object System.Text.UTF8Encoding($false)))

        Push-Location $TmpDir
        try {
            $Out = & $DlltoolExe -d $DefFile -D "bcryptprimitives.dll" -l $LibFile -m "i386:x86-64" -f "--64" "--no-leading-underscore" "--temp-prefix" "bcryptprimitives.dll" 2>&1
            $Code = $LASTEXITCODE
        } finally {
            Pop-Location
        }
        $RealLibPath = Join-Path $HashDir "bcryptprimitives.dll_imports.lib"
        return ($Code -eq 0 -and (Test-Path $RealLibPath) -and ((Get-Item $RealLibPath).Length -gt 0))
    } catch {
        return $false
    } finally {
        $env:PATH = $OldPath
        Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
    }
}

function Test-Working64BitGcc {
    param([string]$GccExe)
    if (-not $GccExe -or -not (Test-Path $GccExe)) {
        return $false
    }
    try {
        $BinParent = Split-Path -Parent $GccExe
        $TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("harbor-gcc-check-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
        $OldPath = $env:PATH
        try {
            $env:PATH = "$BinParent;$OldPath"
            $Machine = (& $GccExe -dumpmachine 2>$null | Select-Object -First 1)
            if (-not $Machine -or ($Machine -notmatch "x86_64")) {
                return $false
            }
            $CFile = Join-Path $TmpDir "probe.c"
            $OFile = Join-Path $TmpDir "probe.o"
            $CSource = "#include <stdint.h>`n#include <string.h>`nint probe(const char* s, int n) { int acc = 0; for (int i = 0; i < n; ++i) { acc += s[i] * (i + 1); } return acc + (int)sizeof(uint64_t); }`n"
            [System.IO.File]::WriteAllText($CFile, $CSource, (New-Object System.Text.UTF8Encoding($false)))
            $Out = & $GccExe -O3 -ffunction-sections -fdata-sections -m64 -c $CFile -o $OFile 2>&1
            return ($LASTEXITCODE -eq 0 -and (Test-Path $OFile) -and ((Get-Item $OFile).Length -gt 0))
        } finally {
            $env:PATH = $OldPath
            Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
        }
    } catch {
        return $false
    }
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ShimDir = Join-Path $RepoRoot ".harbor\toolchain-shim"

# Always remove any stale mixed-DLL shim directory from earlier runs first
$CleanPathParts = @($env:PATH -split ";" | Where-Object { $_ -and ($_ -ne $ShimDir) })
$env:PATH = ($CleanPathParts -join ";")
if (Test-Path $ShimDir) {
    Remove-Item -Recurse -Force $ShimDir -ErrorAction SilentlyContinue
}

$Sysroot = ""
$HostTriple = ""
if (Get-Command rustc.exe -ErrorAction SilentlyContinue) {
    $SysrootLine = (& rustc --print sysroot 2>$null | Select-Object -First 1)
    if ($SysrootLine) { $Sysroot = $SysrootLine.Trim() }
    $Vv = (& rustc -vV 2>$null)
    foreach ($Line in $Vv) {
        if ($Line -match "^host:\s*(.+)$") {
            $HostTriple = $Matches[1].Trim()
        }
    }
}

if ($HostTriple -like "*windows-gnu*") {
    $CurDll = (Get-Command dlltool.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)
    $CurGcc = (Get-Command gcc.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)

    $DllOk = Test-Working64BitDlltool -DlltoolExe $CurDll
    $GccOk = Test-Working64BitGcc -GccExe $CurGcc
    $SameToolchain = ($DllOk -and $GccOk -and ((Split-Path -Parent $CurDll) -eq (Split-Path -Parent $CurGcc)))

    if (-not $SameToolchain) {
        # Priority 1: Find a complete, self-consistent 64-bit MinGW-w64 bin directory (e.g. WinGet WinLibs, MSYS2, Scoop)
        # where gcc.exe (-O3 -m64), as.exe, ld.exe, and dlltool.exe all belong to the exact same toolchain build.
        $CandidateMingwDirs = New-Object System.Collections.Generic.List[string]

        if ($env:LOCALAPPDATA) {
            $WinGetPkgDir = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"
            if (Test-Path $WinGetPkgDir) {
                Get-ChildItem -Path $WinGetPkgDir -Directory -Filter "*WinLibs*" -ErrorAction SilentlyContinue | ForEach-Object {
                    $Wb = Join-Path $_.FullName "mingw64\bin"
                    if (Test-Path $Wb) { $CandidateMingwDirs.Add($Wb) }
                }
            }
        }

        foreach ($Dir in @(
            "C:\msys64\mingw64\bin",
            "C:\msys64\ucrt64\bin",
            "C:\msys64\clang64\bin",
            "D:\msys64\mingw64\bin",
            "D:\msys64\ucrt64\bin",
            "C:\mingw64\bin",
            "D:\mingw64\bin",
            "C:\w64devkit\bin",
            "D:\w64devkit\bin",
            "C:\TDM-GCC-64\bin",
            "D:\TDM-GCC-64\bin",
            "C:\Program Files\Git\mingw64\bin",
            "C:\ProgramData\chocolatey\lib\mingw\tools\install\mingw64\bin",
            "$env:USERPROFILE\scoop\apps\mingw\current\bin",
            "$env:USERPROFILE\scoop\apps\mingw-winlibs\current\bin",
            "$env:USERPROFILE\scoop\apps\mingw-winlibs-ucrt\current\bin"
        )) {
            if (Test-Path $Dir) { $CandidateMingwDirs.Add($Dir) }
        }

        foreach ($Part in ($env:PATH -split ";")) {
            if ($Part -and ($Part -notmatch "(?i)Strawberry") -and (Test-Path (Join-Path $Part "gcc.exe")) -and (Test-Path (Join-Path $Part "dlltool.exe"))) {
                $CandidateMingwDirs.Add($Part)
            }
        }

        $UnifiedBin = ""
        foreach ($BinDir in $CandidateMingwDirs) {
            $CandDll = Join-Path $BinDir "dlltool.exe"
            $CandGcc = Join-Path $BinDir "gcc.exe"
            if ((Test-Working64BitDlltool -DlltoolExe $CandDll) -and (Test-Working64BitGcc -GccExe $CandGcc)) {
                $UnifiedBin = $BinDir
                break
            }
        }

        if ($UnifiedBin) {
            # Put the complete unified 64-bit MinGW-w64 bin directory first on PATH (no mixed DLLs!)
            $Filtered = @($env:PATH -split ";" | Where-Object { $_ -and ($_ -ne $UnifiedBin) })
            $env:PATH = "$UnifiedBin;" + ($Filtered -join ";")
            $GccVer = (& (Join-Path $UnifiedBin "gcc.exe") --version 2>$null | Select-Object -First 1)
            Write-Host "[toolchain] Activated unified 64-bit MinGW-w64 toolchain first on PATH:" -ForegroundColor Green
            Write-Host "            $UnifiedBin ($GccVer)" -ForegroundColor Green
        } else {
            # Fallback when only rustup self-contained dlltool.exe exists and no external WinLibs/MSYS2 is installed
            Write-Warning "No unified external 64-bit MinGW-w64 found; falling back to rustup self-contained dlltool."
            if ($Sysroot -and (Test-Path $Sysroot)) {
                $SelfDll = Get-ChildItem -Path $Sysroot -Filter "dlltool.exe" -File -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
                if ($SelfDll -and (Test-Working64BitDlltool -DlltoolExe $SelfDll.FullName)) {
                    New-Item -ItemType Directory -Force -Path $ShimDir | Out-Null
                    Copy-Item -Force $SelfDll.FullName (Join-Path $ShimDir "dlltool.exe")
                    $env:PATH = "$ShimDir;$env:PATH"
                }
            }
        }
    } else {
        $GccVer = (& $CurGcc --version 2>$null | Select-Object -First 1)
        Write-Host "[toolchain] Unified 64-bit MinGW-w64 already active: $(Split-Path -Parent $CurGcc) ($GccVer)" -ForegroundColor Green
    }
}
