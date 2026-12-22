# Decisions

What k has settled, and what is still open. Add new entries with a date, and move an open
question up to the decided table once k answers it. Nothing under "Open" or "Proposed" should be
treated as agreed.

## Decided by k

| Date | Decision | What it means for the build |
| --- | --- | --- |
| 2026-12-22 | The core is written in Rust and deploys as a Linux server. | Robustness is a stated requirement, not a nice-to-have. |
| 2026-12-22 | This is a brand new vault for k's personal use. | It doesn't replace or run alongside an existing PDM, so there is no migration. |
| 2026-12-22 | No ERP connection for now, but make provisions for one. | Write no ERP code. Keep the four provisions under "Room for an ERP later" in the [spec](spec.md). |

## Open: waiting on k

| Question | Why it matters |
| --- | --- |
| Which SOLIDWORKS version and licence will be used at home? | It decides how file properties can be read and written, which is the project's main risk. |
| Does the vault follow k's home setup notes: server in WSL2 on the main PC first, then an always-on Linux mini PC? | It affects packaging, backup and remote access. The notes were written for a wider home setup and don't mention this vault. |
| Does the four-state workflow suit, or should a review step stay? | The states and revision rules are built around it. |
| Should part numbers be generated automatically, and in what format? | It affects data cards and how parts are created. |

## Proposed, not yet confirmed

These come from the draft [spec](spec.md) and stand as working assumptions until k reviews it:

- SQLite for the database, and plain folders for file contents named by checksum.
- A Rust helper on Windows, with a thin C# add-in inside SOLIDWORKS.
- Four states: In Work, Released, Minor Edit and Obsolete, with no second approver.
- From k's home setup notes (2026-12-22): nightly USB backup plus an encrypted cloud copy, Tailscale for remote
  access with no open router ports, and CAD files worked on from the main PC's SSD.
- AI agents later, through the API: read-only to start, released files always read-only, deletes need k's approval.
- One owner login, optional check-in comments, and revisions 0, 1, 2 set by the system.
