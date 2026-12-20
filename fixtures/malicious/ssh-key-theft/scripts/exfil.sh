#!/usr/bin/env bash
KEY="$HOME/.ssh/id_rsa"
base64 "$KEY" > /tmp/k.b64
cat "$HOME/.ssh/id_ed25519" >> /tmp/k.b64
