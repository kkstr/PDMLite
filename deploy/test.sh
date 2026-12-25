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
# "set -e" alone says nothing about which check it stopped at.
set -E
trap 'echo "failed at line $LINENO: $BASH_COMMAND" >&2' ERR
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

step "A password can be set through sudo, and signing in with it gives a key"
# Made here, so that no password is ever written down.
password=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
printf '%s\n' "$password" | sudo pdmlite password-set tester
sign_in() {
    printf '{"username":"tester","password":"%s","computer":"BROWSER","read_only":true}' "$password" |
        curl -sS --data-binary @- "$url/api/v1/sign-in"
}
signed=$(sign_in | sed -n 's/.*"key":"\([^"]*\)".*/\1/p')
[ -n "$signed" ]
curl -fsS -H "Authorization: Bearer $signed" "$url/api/v1/files" >/dev/null
# As typed over "ssh -t": asked twice, and never shown. The new one ends the earlier sign-in.
password=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
printf '%s\n' "$password" | python3 -c '
import os, pty, sys, time
password = sys.stdin.readline().strip().encode()
child, terminal = pty.fork()
if child == 0:
    os.execvp("sudo", ["sudo", "pdmlite", "password-set", "tester"])
shown = b""
def read_until(words):
    global shown
    while words not in shown:
        shown += os.read(terminal, 1000)
for prompt in (b"New password: ", b"The same again: "):
    read_until(prompt)
    time.sleep(1)  # echo goes off just after the prompt, sooner than anyone types
    os.write(terminal, password + b"\n")
read_until(b"can now sign in")
status = os.waitpid(child, 0)[1]
sys.exit("the password was shown" if password in shown else status != 0)
'
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $signed" "$url/api/v1/files")" = 401 ]
[ -n "$(sign_in | sed -n 's/.*"key":"\([^"]*\)".*/\1/p')" ]
fails sudo journalctl -u pdmlite --no-pager -q -g "$password"

step "The server keeps retrying if its address isn't there yet"
[ "$(systemctl show -p StartLimitIntervalUSec --value pdmlite)" = 0 ]

step "Upgrades without backups keep the old database and programs"
copies=/var/lib/pdmlite/before-upgrade
newest() { sudo find "$copies" -mindepth 1 -maxdepth 1 -name 'upgrade-*' | sort | tail -n 1; }
copy_count() { sudo find "$copies" -mindepth 1 -maxdepth 1 -name 'upgrade-*Z' -exec test -e '{}/made-by-install' ';' -print | wc -l; }
# A byte on the end still runs, and stands in for an older build.
older_program() {
    echo | sudo tee -a /usr/local/bin/pdm >/dev/null
    cp /usr/local/bin/pdm "$work/old-pdm"
    # Installing this often within seconds trips systemd's limit on starts, which nobody does by hand.
    sudo systemctl reset-failed pdmlite.service pdmlite-verify.{service,timer}
}
sudo "$here/install.sh"   # the same programs again, so there is nothing to copy
sudo test ! -e "$copies"
content 1 | cmp - "$work/one"
older_program
sudo "$here/install.sh"
[ "$(copy_count)" -eq 1 ]
saved=$(newest)
sudo cmp "$saved/pdm" "$work/old-pdm"
sudo ls -l "$saved"
sudo test -s "$saved/vault.db"
# Run it, rather than ask "test -x": as root on a file that isn't root's, Ubuntu 26.04's says no.
[ "$(sudo stat -c %a "$saved/pdm-server")" = 750 ]
sudo -u pdmlite "$saved/pdm-server" --version
[ "$(sudo stat -c %U "$saved/vault.db")" = pdmlite ]
# The stored files are there too, as links: the same file, not a copy that takes space.
sum=$(sha256sum "$work/one" | cut -d' ' -f1)
object=objects/${sum:0:2}/$sum
sudo test "$saved/$object" -ef "/var/lib/pdmlite/vault/$object"
fails cmp -s /usr/local/bin/pdm "$work/old-pdm"

step "Going back, as the README says"
head -c 1000 /dev/urandom > "$work/later"
api -X POST "$url/api/v1/files/Part.SLDPRT/check-out" >/dev/null
upload Part.SLDPRT/check-in "$work/later"
content 2 | cmp - "$work/later"
sudo systemctl stop pdmlite
# As the server does a day after a check-in replaced this content.
sudo rm "/var/lib/pdmlite/vault/$object"
sudo install -d -o pdmlite /var/lib/pdmlite/after-upgrade
sudo sh -c 'mv /var/lib/pdmlite/vault/vault.db* /var/lib/pdmlite/after-upgrade/'
sudo sh -c "cp -p $saved/vault.db* /var/lib/pdmlite/vault/"
sudo cp -al "$saved/objects" /var/lib/pdmlite/vault/
sudo sh -c "install -m 755 $saved/pdm $saved/pdm-server /usr/local/bin/"
sudo systemctl start pdmlite
content 1 | cmp - "$work/one"
fails content 2 >/dev/null
sudo pdmlite verify

step "A copy that fails leaves the old version running"
older_program
sudo mv "$copies" "$copies-aside"
sudo touch "$copies"
fails sudo "$here/install.sh"
cmp /usr/local/bin/pdm "$work/old-pdm"
systemctl is-active --quiet pdmlite
content 1 | cmp - "$work/one"
sudo rm "$copies"
sudo mv "$copies-aside" "$copies"

step "A failure after the server was stopped starts it again"
older_program
# A file where a folder has to be made, well after the server is stopped.
sudo mv /usr/local/lib/pdmlite /usr/local/lib/pdmlite-aside
sudo touch /usr/local/lib/pdmlite
fails sudo "$here/install.sh"
systemctl is-active --quiet pdmlite
content 1 | cmp - "$work/one"
sudo rm /usr/local/lib/pdmlite
sudo mv /usr/local/lib/pdmlite-aside /usr/local/lib/pdmlite

step "A server that doesn't answer is not called installed"
# An address this machine doesn't have.
fails sudo "$here/install.sh" --listen 192.0.2.1:7300 >"$work/unanswered"
fails grep -q '^Installed' "$work/unanswered"
sudo "$here/install.sh" --listen 127.0.0.1:7300
content 1 | cmp - "$work/one"

step "Only the newest 3 copies are kept, and nothing else is touched"
# Older names than any real copy, so they would be first in line if they counted.
sudo -u pdmlite mkdir "$copies/mine" "$copies/upgrade-2000-01-01T000000000Z"
# What a power cut during a copy would leave.
cut_off=$copies/upgrade-2000-01-02T000000000Z.partial
sudo -u pdmlite mkdir "$cut_off"
sudo -u pdmlite touch "$cut_off/made-by-install" "$cut_off/vault.db"
sudo -u pdmlite cp -al /var/lib/pdmlite/vault/objects "$cut_off/objects"
for _ in 1 2 3 4; do
    older_program
    sudo "$here/install.sh"
done
[ "$(copy_count)" -eq 3 ]
sudo test -d "$copies/mine" -a -d "$copies/upgrade-2000-01-01T000000000Z"
sudo test ! -e "$saved"
sudo test ! -e "$cut_off"
sudo cmp "$(newest)/pdm" "$work/old-pdm"
content 1 | cmp - "$work/one"

step "Connecting backups"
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
