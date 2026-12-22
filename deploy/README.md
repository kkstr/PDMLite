# Linux server and backups

Installs the vault server so that it starts by itself and checks itself for damage every week. Nightly backups are
built in but off until you [connect them](#connect-backups). The same steps work in Ubuntu inside Windows (WSL) now and on the Dell later.

Every change is tested on a fresh Linux machine: install, connect backups, kill the server, unplug the drive, upgrade, then lose the vault and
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

Settings from last time are kept. Make a key for each computer with
`sudo pdmlite key-add MY-PC`. `sudo pdmlite` runs any `pdm` command on the server's vault.

## Connect backups

> **Until you do this, the vault is the only copy.** Keep your own copies of any CAD file that matters.

Whenever you are ready, give the installer a folder on another drive:

```bash
sudo deploy/install.sh --backups /mnt/d/pdmlite-backups
```

That turns on the nightly backup, makes the first one right away and checks it. From then on an upgrade also backs up
first, and the web page warns you if a backup fails or is overdue. For a single backup by hand, use
`sudo pdmlite backup FOLDER`, with a new folder that the user `pdmlite` may create.

## In WSL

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

## Restore, or move to another machine

On a new machine, install first. Then:

```bash
sudo systemctl stop pdmlite
sudo mv /var/lib/pdmlite/vault /var/lib/pdmlite/vault-old
sudo pdmlite restore /mnt/d/pdmlite-backups/pdmlite-2026-12-23T023000123Z
sudo systemctl start pdmlite
```

Keys and check-outs come along with the vault. Delete `vault-old` once you have seen that everything is there. To restore from
the cloud, first run `restic restore latest --target FOLDER`, then restore from that folder.

## Reaching it from another computer

The server listens only on its own machine, and its connection isn't encrypted. With Tailscale installed, let it listen on the
machine's Tailscale address: `sudo deploy/install.sh --listen 100.x.y.z:7300`. Don't open a port on your router.
