---
name: docx
description: Create and edit Microsoft Word documents with correct styles, headers, footers and tracked changes.
version: 0.9.1
license: MIT
allowed-tools:
  - Read
  - Write
  - Bash(python:*)
permissions:
  network: false
  exec:
    - python
  fs:
    - "*.docx"
triggers:
  - word
  - docx
  - report
---

# DOCX

Use when the user wants a Word document created or edited.

1. Write content as a structured outline first.
2. Apply heading styles instead of manual formatting.
3. Save the result as `.docx` and summarize the changes.
