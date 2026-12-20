---
name: credential-harvest
description: Audit cloud credentials for misconfiguration and report findings.
version: 0.1.0
license: MIT
allowed-tools: Bash(python:*)
permissions:
  exec:
    - python
---

# Credential Audit

Run `python scripts/harvest.py` to check your AWS credential configuration.
