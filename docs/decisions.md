# Decisions

What k has settled, and what is still open. Add new entries with a date, and move an open
question up to the decided table once k answers it. Nothing under "Open" or "Proposed" should be
treated as agreed.

## Decided by k

| Date | Decision | What it means for the build |
| --- | --- | --- |
| 2026-12-22 | The core is written in Rust and deploys as a Linux server. | Robustness is a stated requirement, not a nice-to-have. |
| 2026-12-22 | This is a brand new vault for k's personal use. | It doesn't replace or run alongside an existing PDM, so there is no migration. |
| 2026-12-22 | SOLIDWORKS will be the 2026 student version. k is currently enrolled. | Properties are read and written through SOLIDWORKS itself, because a Document Manager key for students is unconfirmed. Test only with new parts or throwaway copies, because student saves are watermarked permanently. |
| 2026-12-22 | No ERP connection for now, but make provisions for one. | Write no ERP code. Keep the four provisions under "Room for an ERP later" in the [spec](spec.md). |
| 2026-12-22 | The planned Dell runs the vault, k's automation and the AI agents together. | The vault must share memory and disk with them. Agents still reach it only through its API. |
| 2026-12-22 | Start the Rust code now. | The vault core (build step 2) goes ahead without waiting for the SOLIDWORKS trial result. The trial was run later the same day and passed. |

## Found out by testing

| Date | Result | What it means for the build |
| --- | --- | --- |
| 2026-12-22 | The SOLIDWORKS trial passed all 92 checks on k's PC: SOLIDWORKS 2026 (34.2.1), student licence. | A C# add-in loads in the student version. It can write, change and delete properties on parts, assemblies and drawings, and list the files they use. |
| 2026-12-22 | The trial's part, assembly and drawing went through check-in, backup and restore. | They came back byte-for-byte identical. |

## Open: waiting on k

| Question | Why it matters |
| --- | --- |
| Does the four-state workflow suit, or should a review step stay? | The states and revision rules are built around it. |
| Should part numbers be generated automatically, and in what format? | It affects data cards and how parts are created. |

## Proposed, not yet confirmed

These come from the draft [spec](spec.md) and stand as working assumptions until k reviews it:

- SQLite for the database, and plain folders for file contents named by checksum.
- A Rust helper on Windows, with a thin C# add-in inside SOLIDWORKS.
- Four states: In Work, Released, Minor Edit and Obsolete, with no second approver.
- From k's home setup notes (2026-12-22): the server starts in WSL2 on the main PC and moves to an always-on Linux mini
  PC when restarts, sleep or gaming get in the way. The notes cover k's wider home setup, not this vault by name, so
  this is a working plan that is easy to change.
- Planned server hardware (2026-12-22), not bought and not called final by k: Dell OptiPlex 3070 Micro on a 1U shelf, a
  second 512 GB SSD mirrored inside it, a TP-Link 16-port switch and a 6U open rack. No NAS. No rack UPS while testing.
- From k's home setup notes: nightly USB backup plus an encrypted cloud copy, Tailscale for remote
  access with no open router ports, and CAD files worked on from the main PC's SSD.
- AI agents later, through the API: read-only to start, released files always read-only, deletes need k's approval.
- One owner login, optional check-in comments, and revisions 0, 1, 2 set by the system.
