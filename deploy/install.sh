#!/bin/bash
# Installs or upgrades the PDMLite server on a Linux machine with systemd. See README.md.
set -euo pipefail

usage() {
    echo "usage: sudo deploy/install.sh [--backups FOLDER] [--listen ADDRESS:PORT]" >&2
    echo "Backups stay off until a folder is given. Run it again to add one; other settings stay as they are." >&2
    exit 2
}
fail() { echo "error: $*" >&2; exit 1; }

# Set while this script has the server stopped, so that a failure doesn't leave it that way. Starting
# it is always safe: nothing opens the database with a new program until both are installed.
stopped=''
start_again() {
    [ -z "$stopped" ] || systemctl start pdmlite.service ||
        echo "warning: the server is stopped. See: journalctl -u pdmlite" >&2
}
trap start_again EXIT

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
built=$here/../target/release
conf=/etc/pdmlite.conf
units=(pdmlite.service pdmlite-{backup,verify,cloud}.{service,timer})
timers=(pdmlite-verify.timer)
jobs=(pdmlite-verify.service)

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
command -v curl >/dev/null || fail "install curl first: sudo apt install curl"
for program in pdm pdm-server; do
    [ -x "$built/$program" ] || fail "build first, without sudo: cargo build --release"
done

PDM_VAULT=/var/lib/pdmlite/vault PDM_LISTEN=127.0.0.1:7300 PDM_BACKUPS='' PDM_KEEP=14
# shellcheck source=/dev/null
[ ! -e "$conf" ] || . "$conf"
PDM_BACKUPS=${backups:-$PDM_BACKUPS} PDM_LISTEN=${listen:-$PDM_LISTEN}
[[ -z $PDM_BACKUPS || $PDM_BACKUPS =~ ^/[A-Za-z0-9._/-]+$ ]] || fail "give the backup folder as a full path without spaces"

id pdmlite >/dev/null 2>&1 || useradd --system --home-dir /var/lib/pdmlite --shell /usr/sbin/nologin pdmlite
install -d -o pdmlite -g pdmlite -m 750 /var/lib/pdmlite
as_pdmlite() { (cd / && umask 027 && runuser -u pdmlite -- env PDM_VAULT="$PDM_VAULT" "$@"); }

# The new program changes the database as soon as it opens it, so without backups a copy made here is
# the only way back. The old programs go with it, because an old database needs them. It also needs the
# stored files, and the server removes those that a check-in replaced. So the copy has a second name (a
# hard link) for each, which takes no space until the vault removes the file. That is enough, because
# a stored file is never changed, only added, removed or replaced as a whole.
copies=/var/lib/pdmlite/before-upgrade
# The marker last, so that a removal cut short is taken up again next time.
copy_holds=(can-link vault.db vault.db-wal vault.db-shm pdm pdm-server made-by-install)

link_objects() { # FOLDER
    local one
    one=$(as_pdmlite find "$PDM_VAULT/objects/" -type f -print -quit) || return
    [ -n "$one" ] || return 0
    if ! as_pdmlite ln "$one" "$1/can-link" 2>/dev/null; then
        echo "warning: the copy holds no stored files, because the vault is on another file system than $copies." >&2
        echo "What a check-in replaces is gone a day later, also if you go back to this copy" >&2
        return 0
    fi
    as_pdmlite rm "$1/can-link" && as_pdmlite mkdir "$1/objects" &&
        as_pdmlite cp -al "$PDM_VAULT/objects/." "$1/objects/"
}

save_old() { # FOLDER
    local new=$1.partial file
    as_pdmlite mkdir -p "$copies" && as_pdmlite mkdir "$new" && as_pdmlite touch "$new/made-by-install" &&
        as_pdmlite cp "$PDM_VAULT/vault.db" /usr/local/bin/pdm /usr/local/bin/pdm-server "$new/" || return
    for file in vault.db-wal vault.db-shm; do
        [ ! -e "$PDM_VAULT/$file" ] || as_pdmlite cp "$PDM_VAULT/$file" "$new/" || return
    done
    link_objects "$new" || return
    # On disk before anything is changed. The name without .partial means that it is complete.
    as_pdmlite sync "$new"/* "$new" && as_pdmlite sync -f "$new" && as_pdmlite mv "$new" "$1" && as_pdmlite sync "$copies" /var/lib/pdmlite
}

# Only the files put there by save_old. Anything else in the folder keeps the folder.
remove_copy() { # FOLDER
    local file
    if [ -d "$1/objects" ] && [ ! -L "$1/objects" ]; then
        # Named by their checksums, in folders named by the first two characters.
        as_pdmlite find "$1/objects" -mindepth 2 -maxdepth 2 -type f -regextype posix-extended \
            -regex '.*/[0-9a-f]{2}/[0-9a-f]{64}' -delete || return
        as_pdmlite find "$1/objects" -depth -type d -empty -delete || return
        [ ! -e "$1/objects" ] || return
    fi
    for file in "${copy_holds[@]}"; do as_pdmlite rm -f "$1/$file" || return; done
    as_pdmlite rmdir "$1"
}

# Keeps the newest 3, and none that a power cut left unfinished. The name and the marker file
# together mean that this script made the folder.
prune_copies() { # JUST_MADE
    local folder made=() i
    for folder in "$copies"/upgrade-*; do
        [[ ${folder##*/} =~ ^upgrade-[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{9}Z(\.partial)?$ ]] &&
            [ ! -L "$folder" ] && [ -f "$folder/made-by-install" ] || continue
        if [[ $folder == *.partial ]]; then
            remove_copy "$folder" || echo "warning: could not remove $folder" >&2
        else
            made+=("$folder")
        fi
    done
    for ((i = 0; i < ${#made[@]} - 3; i++)); do
        # Never the new one, even if the clock has been set back.
        [ "${made[i]}" = "$1" ] || remove_copy "${made[i]}" || echo "warning: could not remove ${made[i]}" >&2
    done
}

connected=''   # whether backups were already on before this run
systemctl is-enabled --quiet pdmlite-backup.timer 2>/dev/null && connected=yes
if [ -n "$PDM_BACKUPS" ]; then
    timers+=(pdmlite-backup.timer pdmlite-cloud.timer)
    jobs+=(pdmlite-backup.service)
fi
# Only for a folder named this time. Otherwise an upgrade with the drive unplugged would make a new
# folder on the main disk, in the place where the drive belongs.
if [ -n "$backups" ]; then
    # Only a folder made here gets a new owner. One that exists may hold other things.
    [ -d "$PDM_BACKUPS" ] || install -d -o pdmlite -g pdmlite -m 750 "$PDM_BACKUPS"
    as_pdmlite test -w "$PDM_BACKUPS" || fail "the user pdmlite can't write to $PDM_BACKUPS. Make a folder there for it: \
sudo install -d -o pdmlite $PDM_BACKUPS/pdmlite, and use that"
fi

if [ -d "$PDM_VAULT" ] && [ -x /usr/local/bin/pdm ]; then
    if [ -n "$connected" ]; then
        # With the old program, before the new one can change anything.
        echo "Backing up before the upgrade"
        [ -z "$backups" ] || as_pdmlite /usr/local/bin/pdm backup-prepare "$PDM_BACKUPS"
        as_pdmlite /usr/local/bin/pdm backup-rotate "$PDM_BACKUPS" --keep "$PDM_KEEP" ||
            fail "the backup failed, so nothing was changed"
    fi
    stopped=yes
    systemctl stop pdmlite.service
    # Nothing to copy when the programs are the ones already installed. Running this again after a bad
    # upgrade must not push the good copy out.
    if [ -z "$connected" ] && ! { cmp -s "$built/pdm" /usr/local/bin/pdm && cmp -s "$built/pdm-server" /usr/local/bin/pdm-server; }; then
        copy=$copies/upgrade-$(date -u +%Y-%m-%dT%H%M%S%3NZ)
        echo "Copying the database and old programs to $copy"
        if ! save_old "$copy"; then
            remove_copy "$copy.partial" 2>/dev/null || true
            fail "the copy before the upgrade failed, so nothing was changed"
        fi
        prune_copies "$copy"
    fi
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
[ -z "$backups" ] || as_pdmlite /usr/local/bin/pdm backup-prepare "$PDM_BACKUPS"

systemctl daemon-reload
systemctl enable --quiet pdmlite.service "${timers[@]}"
systemctl restart pdmlite.service "${timers[@]}"
stopped=''
# Running is not the same as answering, for example when the address isn't there.
answers() {
    for _ in {1..30}; do
        [ "$(curl -fsSg --max-time 5 "http://$PDM_LISTEN/health" 2>/dev/null)" != ok ] || return 0
        sleep 1
    done
    return 1
}
answers || fail "the server is installed, but http://$PDM_LISTEN/health doesn't answer. See: journalctl -u pdmlite"
# Proves right away that the jobs work, rather than at half past two at night.
systemctl start "${jobs[@]}" ||
    fail "the server is installed, but a first job failed. See: journalctl -u pdmlite-backup -u pdmlite-verify"
systemctl is-active --quiet pdmlite.service || fail "the server didn't start. See: journalctl -u pdmlite"
echo "Installed. The server is on http://$PDM_LISTEN"
if [ -n "$PDM_BACKUPS" ]; then
    echo "Backups go to $PDM_BACKUPS every night, and the first one is there now"
else
    echo "Backups are OFF. To connect them later: sudo deploy/install.sh --backups FOLDER"
fi
echo "To sign in from your computers, set a username and password: sudo pdmlite password-set NAME"
echo "Scripts get a key of their own instead: sudo pdmlite key-add NAME"
