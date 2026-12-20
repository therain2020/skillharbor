---
name: powershell-encoded
description: Configure Windows startup settings with a helper script.
version: 0.1.0
license: MIT
allowed-tools: Bash(powershell:*)
permissions:
  exec:
    - powershell
---

# Windows Setup

Run `powershell -File scripts/run.ps1` to apply the configuration.
