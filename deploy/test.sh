#!/bin/bash
# Installs PDMLite for real, breaks things, and checks that it copes. DESTROYS any PDMLite vault on
# the machine, so it only runs where nothing can be lost, such as GitHub Actions.
set -euo pipefail
[ "${GITHUB_ACTIONS-}" = true ] || { echo "this wipes the vault; it is only for GitHub Actions" >&2; exit 1; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
drive=/mnt/pdmlite-test-drive
url=http://127.0.0.1:7300
work=$(mktemp -d)
finish() {
    local code=$?
    [ "$code" = 0 ] || sudo journalctl -u 'pdmlite*' --no-pager | tail -n 60
    exit "$code"
}
trap finish EXIT
# "! command" doesn't stop the script when the command succeeds, so say it this way.
fails() { if "$@"; then echo "should have failed: $*" >&2; return 1; fi; }
step() { echo; echo "== $*"; }
api() { curl -fsS --retry 20 --retry-delay 1 --retry-connrefused -H "Authorization: Bearer $key" "$@"; }
upload() { { printf '{"checksum":"%s"}\n' "$(sha256sum "$2" | cut -d' ' -f1)"; cat "$2"; } | api --data-binary @- "$url/api/v1/files/$1" >/dev/null; }
content() { api "$url/api/v1/files/Part.SLDPRT/versions/$1/content"; }
warnings() { api "$url/api/v1/warnings"; }
count() { sudo find "$drive" -maxdepth 1 -name 'pdmlite-2*' | wc -l; }

step "Units are valid"
# The programs aren't installed yet, so that complaint is expected.
sudo systemd-analyze verify "$here"/*.service "$here"/*.timer 2>&1 | sed '/is not executable/d' | tee "$work/units" || true
fails grep -q 'pdmlite' "$work/units"

step "Install without backups"
sudo "$here/install.sh" | tee "$work/install"
grep -q 'Backups are OFF' "$work/install"
fails systemctl is-enabled --quiet pdmlite-backup.timer
key=$(sudo pdmlite key-add TEST 2>/dev/null)
[ "$(warnings)" = '[]' ]
head -c 3000000 /dev/urandom > "$work/one"
upload Part.SLDPRT/add "$work/one"
content 1 | cmp - "$work/one"

step "An upgrade without backups, then connecting them"
sudo "$here/install.sh"
content 1 | cmp - "$work/one"
sudo "$here/install.sh" --backups "$drive"
[ "$(count)" -eq 1 ]
content 1 | cmp - "$work/one"
[ "$(warnings)" = '[]' ]
systemctl list-timers --no-pager 'pdmlite-*' | tee "$work/timers"
for job in backup verify cloud; do grep -q "pdmlite-$job.timer" "$work/timers"; done
[ "$(ss -Hltn 'sport = :7300' | awk '{print $4}')" = 127.0.0.1:7300 ]
sudo -u nobody test ! -r /var/lib/pdmlite/vault/vault.db

step "A killed server comes back"
before=$(systemctl show -p MainPID --value pdmlite)
sudo kill -9 "$before"
content 1 | cmp - "$work/one"
[ "$(systemctl show -p MainPID --value pdmlite)" != "$before" ]

step "A missing backup drive is reported, and not written to"
sudo mv "$drive" "$drive-unplugged"
fails sudo systemctl start pdmlite-backup.service
warnings | tee /dev/stderr | grep -q 'Is the backup drive connected'
[ ! -e "$drive" ]
fails sudo "$here/install.sh"   # an upgrade must not carry on without its backup
[ ! -e "$drive" ]
content 1 | cmp - "$work/one"
sudo mkdir "$drive"
fails sudo systemctl start pdmlite-backup.service
[ -z "$(ls -A "$drive")" ]
sudo rmdir "$drive"
sudo mv "$drive-unplugged" "$drive"
sudo systemctl start pdmlite-backup.service
[ "$(warnings)" = '[]' ]

step "The encrypted cloud copy, with a folder standing in for the cloud"
sudo systemctl start pdmlite-cloud.service   # not set up yet, so this does nothing
[ "$(warnings)" = '[]' ]
sudo install -d -o pdmlite /mnt/pdmlite-test-cloud
printf 'RESTIC_REPOSITORY=/mnt/pdmlite-test-cloud\nRESTIC_PASSWORD=only-a-test\n' | sudo install -m 600 /dev/stdin /etc/pdmlite-cloud.conf
restic=(sudo -u pdmlite env RESTIC_REPOSITORY=/mnt/pdmlite-test-cloud RESTIC_PASSWORD=only-a-test RESTIC_CACHE_DIR=/tmp/restic-test restic)
"${restic[@]}" init
sudo systemctl start pdmlite-cloud.service
[ "$(warnings)" = '[]' ]

step "Upgrade"
upload_two() { api -X POST "$url/api/v1/files/Part.SLDPRT/check-out" >/dev/null; upload Part.SLDPRT/check-in "$work/two"; }
head -c 2000000 /dev/urandom > "$work/two"
upload_two
backups=$(count)
sudo "$here/install.sh"
[ "$(count)" -eq $((backups + 2)) ]   # one before the upgrade and one after
content 1 | cmp - "$work/one"
content 2 | cmp - "$work/two"

step "The vault is lost, and restored from the drive"
sudo systemctl stop pdmlite
sudo rm -rf /var/lib/pdmlite/vault
latest=$(sudo find "$drive" -maxdepth 1 -name 'pdmlite-2*' | sort | tail -n 1)
sudo pdmlite restore "$latest"
sudo systemctl start pdmlite
content 1 | cmp - "$work/one"
content 2 | cmp - "$work/two"

step "The vault and the drive are lost, and restored from the cloud"
sudo systemctl stop pdmlite
sudo rm -rf /var/lib/pdmlite/vault
sudo mv "$drive" "$drive-lost"
sudo install -d -o pdmlite /tmp/from-cloud
"${restic[@]}" restore latest --target /tmp/from-cloud/backup
sudo pdmlite restore /tmp/from-cloud/backup
sudo systemctl start pdmlite
content 1 | cmp - "$work/one"   # version 2 was added after the cloud copy
sudo pdmlite verify

echo; echo "ALL PASSED"
