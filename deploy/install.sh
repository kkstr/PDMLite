#!/bin/bash
# Installs or upgrades the PDMLite server on a Linux machine with systemd. See README.md.
set -euo pipefail

usage() {
    echo "usage: sudo deploy/install.sh --backups FOLDER [--listen ADDRESS:PORT]" >&2
    echo "Both can be left out when upgrading, and then stay as they are." >&2
    exit 2
}
fail() { echo "error: $*" >&2; exit 1; }

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
built=$here/../target/release
conf=/etc/pdmlite.conf
units=(pdmlite.service pdmlite-{backup,verify,cloud}.{service,timer})
timers=(pdmlite-{backup,verify,cloud}.timer)

backups='' listen=''
while [ $# -gt 0 ]; do
    case $1 in
        --backups) backups=${2-}; shift 2 || usage ;;
        --listen) listen=${2-}; shift 2 || usage ;;
        *) usage ;;
    esac
done
[ "$(id -u)" -eq 0 ] || fail "run this with sudo"
[ -d /run/systemd/system ] || fail "this Linux isn't running systemd"
for program in pdm pdm-server; do
    [ -x "$built/$program" ] || fail "build first, without sudo: cargo build --release"
done

PDM_VAULT=/var/lib/pdmlite/vault PDM_LISTEN=127.0.0.1:7300 PDM_BACKUPS='' PDM_KEEP=14
# shellcheck source=/dev/null
[ ! -e "$conf" ] || . "$conf"
PDM_BACKUPS=${backups:-$PDM_BACKUPS} PDM_LISTEN=${listen:-$PDM_LISTEN}
[ -n "$PDM_BACKUPS" ] || usage
[[ $PDM_BACKUPS =~ ^/[A-Za-z0-9._/-]+$ ]] || fail "give the backup folder as a full path without spaces"

id pdmlite >/dev/null 2>&1 || useradd --system --home-dir /var/lib/pdmlite --shell /usr/sbin/nologin pdmlite
install -d -o pdmlite -g pdmlite -m 750 /var/lib/pdmlite
as_pdmlite() { (cd / && umask 027 && runuser -u pdmlite -- env PDM_VAULT="$PDM_VAULT" "$@"); }

# Only a folder made here gets a new owner. One that exists may hold other things.
[ -d "$PDM_BACKUPS" ] || install -d -o pdmlite -g pdmlite -m 750 "$PDM_BACKUPS"
as_pdmlite test -w "$PDM_BACKUPS" || fail "the user pdmlite can't write to $PDM_BACKUPS. Make a folder there for it: \
sudo install -d -o pdmlite $PDM_BACKUPS/pdmlite, and use that"

if [ -d "$PDM_VAULT" ] && [ -x /usr/local/bin/pdm ]; then
    # With the old program, before the new one can change anything.
    echo "Backing up before the upgrade"
    as_pdmlite /usr/local/bin/pdm backup-rotate "$PDM_BACKUPS" --keep "$PDM_KEEP" ||
        fail "the backup failed, so nothing was changed"
    systemctl stop pdmlite.service
fi

install -m 755 "$built/pdm" "$built/pdm-server" "$here/pdmlite" /usr/local/bin/
install -D -m 755 "$here/cloud.sh" /usr/local/lib/pdmlite/cloud.sh
for unit in "${units[@]}"; do install -m 644 "$here/$unit" /etc/systemd/system/; done
cat > "$conf.new" <<END
# Settings for the PDMLite server and its timed jobs. After a change: sudo systemctl restart pdmlite
PDM_VAULT=$PDM_VAULT
PDM_LISTEN=$PDM_LISTEN
PDM_BACKUPS=$PDM_BACKUPS
PDM_KEEP=$PDM_KEEP
END
mv "$conf.new" "$conf"

[ -d "$PDM_VAULT" ] || as_pdmlite /usr/local/bin/pdm init
as_pdmlite /usr/local/bin/pdm backup-prepare "$PDM_BACKUPS"

systemctl daemon-reload
systemctl enable --quiet pdmlite.service "${timers[@]}"
systemctl restart pdmlite.service "${timers[@]}"
# Proves right away that both jobs work, rather than at half past two at night.
systemctl start pdmlite-verify.service pdmlite-backup.service ||
    fail "the server is installed, but a first job failed. See: journalctl -u pdmlite-backup -u pdmlite-verify"
systemctl is-active --quiet pdmlite.service || fail "the server didn't start. See: journalctl -u pdmlite"
echo "Installed. The server is on http://$PDM_LISTEN and the first backup is in $PDM_BACKUPS"
echo "Make a key for each computer with: sudo pdmlite key-add NAME"
