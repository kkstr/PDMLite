# Linux server and backups

Installs the vault server so that it starts by itself and checks itself for damage every week. Nightly backups are
built in but off until you [connect them](#connect-backups). The same steps work on a Linux machine of its own and in Ubuntu inside Windows (WSL).

Every change is tested on a fresh Linux machine: install, connect backups, kill the server, unplug the drive, upgrade and go back, then lose the vault and
restore it from the drive and from the cloud copy. WSL itself is not part of that test.

## Install

In Linux, once:

```bash
sudo apt update && sudo apt install -y build-essential git gh restic
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && . ~/.cargo/env
gh auth login
gh repo clone kkstr/PDMLite ~/PDMLite
```

Then, and again for every upgrade:

```bash
cd ~/PDMLite && git pull && cargo build --release
sudo deploy/install.sh
```

Settings from last time are kept. Before an upgrade changes anything, the database is backed up if you have
[connected backups](#connect-backups), and otherwise [copied aside](#go-back-after-a-bad-upgrade). `sudo pdmlite` runs any
`pdm` command on the server's vault.

## Sign in

Set the first username and password on the server. That makes an administrator. Later, a name that no user has is refused,
so that a slip of the hand makes nobody: add `--new-administrator` to make another one. It asks for the password twice and doesn't show it:

```bash
sudo pdmlite password-set NAME
```

From another machine, run `ssh -t USER@SERVER sudo pdmlite password-set NAME`, where `-t` is what lets it ask. The password
needs at least 8 characters. Then type the username and password into the add-in's settings or the web page. Each computer
gets a key of its own and keeps that, not the password. Setting a user's password again ends that user's sign-ins, so do
that if it is forgotten or someone else may know it. If no administrator can get in, run `sudo pdmlite admin-restore NAME`
and set the password. Other users are made with the administration program. `sudo pdmlite key-list` shows the keys, and `sudo pdmlite key-revoke COMPUTER`
ends one.

Scripts and agents don't use the password. Give each a key: `sudo pdmlite key-add NAME`, with `--read-only` if it only looks.

**The password travels as it is.** Sign in only over Tailscale or on the server itself.

## Connect backups

> **Until you do this, the vault is the only copy.** Keep your own copies of any CAD file that matters.

Whenever you are ready, give the installer a folder on another drive:

```bash
sudo deploy/install.sh --backups /mnt/d/pdmlite-backups
```

That turns on the nightly backup, makes the first one right away and checks it. From then on an upgrade also backs up
first, and the web page warns you if a backup fails or is overdue. For a single backup by hand, use
`sudo pdmlite backup FOLDER`, with a new folder that the user `pdmlite` may create.

## If it runs in WSL

- Windows stops Linux when nothing uses it. Run `deploy\windows-keep-alive.ps1` once in PowerShell to keep it running
  while you are signed in. This script has not been tried yet.
- Windows drives appear under `/mnt`, so `D:` is `/mnt/d`. A drive plugged in after Linux started needs
  `sudo mkdir -p /mnt/d && sudo mount -t drvfs D: /mnt/d`.
- A backup on `C:` survives a mistake, but not a dead disk. Use the USB drive as soon as you have it.
- Windows reaches the server at `http://127.0.0.1:7300`, for the web page and the add-in.

## What runs when

| Job | When | Does |
| --- | --- | --- |
| `pdmlite-backup` | 02:30 every night, once connected | Makes a full, checked backup and keeps the newest 14 |
| `pdmlite-cloud` | 04:00 every night | Sends the newest backup to the cloud, once that is set up |
| `pdmlite-verify` | 05:00 on Sundays | Re-reads every stored file and looks for damage |

- A job that was missed because the machine was off runs when it is back on.
- If one fails or is overdue, the web page shows a warning on every page. Details: `journalctl -u pdmlite-backup`.
- If the backup drive is missing, the backup fails. It never writes to the empty place where the drive belongs.
- Settings are in `/etc/pdmlite.conf`. Each backup is a full copy, so 14 of them need 14 times the size of the vault. Lower
  `PDM_KEEP` if the drive gets full.

## Encrypted cloud copy

Off until you have connected backups and chosen a provider. [restic](https://restic.readthedocs.io/en/stable/030_preparing_a_new_repo.html) encrypts
everything before it leaves the machine, and works with Backblaze B2, Amazon S3, an SFTP server and more. Create
`/etc/pdmlite-cloud.conf` with your provider's settings, for example for Backblaze B2:

```bash
RESTIC_REPOSITORY=b2:your-bucket:pdmlite
RESTIC_PASSWORD=a-long-password
B2_ACCOUNT_ID=...
B2_ACCOUNT_KEY=...
```

Run `sudo chmod 600 /etc/pdmlite-cloud.conf`, make the repository once with `restic init` using the same settings, then try it
with `sudo systemctl start pdmlite-cloud`.

**Keep the password somewhere other than this machine.** Without it the cloud copy can't be read by anyone, including you.

## Go back after a bad upgrade

Without connected backups, `install.sh` stops the server and copies the database and the old `pdm` and `pdm-server` into
a new folder under `/var/lib/pdmlite/before-upgrade/` before it installs new ones. It keeps the newest 3, and removes any that a power cut left unfinished.
Running it again with the same programs makes no copy.

The copy also gets a hard link to every stored file, so that content which a check-in replaces after the upgrade, and which the server
removes a day later, is still there if you go back. The links take no space themselves, but such content only leaves the drive
with the copy. Links can't reach another file system: if the vault is on one, `install.sh` warns you and copies only the database and the programs.
Then a version that was replaced since the upgrade can't be opened after going back. This is not a backup: it is on the same drive, and
a damaged stored file is damaged in both places.

**Going back loses the history of everything done after the upgrade.** Check-ins, releases, renames, check-outs and keys
made since then are gone from the vault, and part numbers given since then will be given out again. Before you go back,
download anything checked in since the upgrade.

The old database and the old programs belong together, so put back both:

```bash
sudo systemctl stop pdmlite
sudo ls /var/lib/pdmlite/before-upgrade       # choose one, usually the newest
old=/var/lib/pdmlite/before-upgrade/upgrade-...
sudo install -d -o pdmlite /var/lib/pdmlite/after-upgrade
sudo sh -c 'mv /var/lib/pdmlite/vault/vault.db* /var/lib/pdmlite/after-upgrade/'
sudo sh -c "cp -p $old/vault.db* /var/lib/pdmlite/vault/"
sudo cp -al "$old/objects" /var/lib/pdmlite/vault/
sudo sh -c "install -m 755 $old/pdm $old/pdm-server /usr/local/bin/"
sudo systemctl start pdmlite
sudo pdmlite verify
```

The line with `objects` puts back the stored files that were removed since, and leaves the others alone.
If it says "File exists" about one, the vault repaired that file meanwhile and keeps its own. A copy made by an older
`install.sh`, or of a vault on another file system, has no such folder: leave that line out.

As with [a restore](#restore-or-move-to-another-machine), keys revoked and passwords changed since then are undone, so set
the password again and check `sudo pdmlite key-list`. A database from before passwords has none, and its programs have no
`password-set`: check the keys.

Don't run `install.sh` from the new version again, or it upgrades again. With backups connected, the database from before
the upgrade is in the backup folder instead, and you [restore](#restore-or-move-to-another-machine) it with the old
programs, built from the old commit.

## Restore, or move to another machine

On a new machine, install first. Then:

```bash
sudo systemctl stop pdmlite
sudo mv /var/lib/pdmlite/vault /var/lib/pdmlite/vault-old
sudo pdmlite restore /mnt/d/pdmlite-backups/pdmlite-2026-12-23T023000123Z
sudo pdmlite password-set NAME    # see below
sudo pdmlite key-list
sudo systemctl start pdmlite
```

The users, passwords, keys and check-outs come along with the vault.

**An old database brings back old ways in.** A key revoked after the backup was made works again, and so does the password
from that time, and a user disabled since is enabled again. Before the server is started, set each user a new password, which
also ends their sign-ins, and look through `user-list` and `key-list`:
revoke with `sudo pdmlite key-revoke NAME` any key made with `key-add` that shouldn't be there. Sign in again on each computer. Delete `vault-old` once you have seen that everything is there. To restore from
the cloud, first run `restic restore latest --target FOLDER`, then restore from that folder.

## Reaching it from another computer

The server listens only on its own machine, and its connection isn't encrypted. With Tailscale installed, let it listen on the
machine's Tailscale address: `sudo deploy/install.sh --listen 100.x.y.z:7300`. Don't open a port on your router.
