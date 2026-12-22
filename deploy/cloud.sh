#!/bin/sh
# Sends the newest finished backup to the cloud, encrypted by restic before it leaves this machine.
# Only what changed is uploaded. Run by pdmlite-cloud.service.
set -eu
latest=$(find "$PDM_BACKUPS" -mindepth 1 -maxdepth 1 -type d -name 'pdmlite-????-??-??T?????????Z' | sort | tail -n 1)
if [ -z "$latest" ]; then
    echo "there is no backup in $PDM_BACKUPS to copy" >&2
    exit 1
fi
cd "$latest"
restic backup --quiet --host pdmlite --tag vault .
restic forget --quiet --host pdmlite --tag vault --group-by host,tags --keep-daily 30 --keep-monthly 12 --prune
restic check --quiet
