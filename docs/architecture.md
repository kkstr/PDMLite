# Workflow and architecture charts

> **Status: draft.** These charts picture the draft [spec](spec.md). What k has decided is in
> [decisions.md](decisions.md). The technologies are proposals.
> An editable version is on [the whiteboard](https://claude.ai/artifact/LzjaE1Y1kanDd2Ms8CayGj).
> If one changes, update the other.

## Project workflow

The build order, what has to be answered before each stage, and what finishes it.

```mermaid
flowchart TD
    Q1["Decided: SOLIDWORKS 2026, student version"] --> S1
    Q3["Decided: checked and approved before release, running part numbers"] --> S3
    S1["1. SOLIDWORKS trial"] -->|"real part, assembly and drawing survive the round trip"| S2["2. Vault core"]
    S2 -->|"restored backup matches the original"| S3["3. Workflow, revisions and data cards"]
    S3 -->|"release, minor edit and new revision number correctly"| S4["4. Web page"]
    S4 -->|"parts and history can be found in a browser"| S5["5. SOLIDWORKS add-in"]
    S5 --> D(["Daily use without leaving SOLIDWORKS"])
```

Use copies of CAD files only until stage 2 has passed its restore test.

## Hardware and software architecture

Each outer box is a machine or storage. The boxes inside are the software and data on it. The hosting follows k's home
setup notes: Linux started inside the main PC, under WSL2, and now runs on a small Dell that is to go in a rack.

```mermaid
flowchart TB
    subgraph PC["Main Windows PC"]
        SW["SOLIDWORKS"] <--> ADD["Add-in, C#: vault buttons, reads and writes properties"]
        SW <-->|"opens, saves"| WF[("Vault folder")]
        ADD -->|commands| HELP["Desktop helper, Rust: moves files to and from the vault"]
        HELP <--> WF
        EXP["File Explorer"] <--> WF
        BG["pdm-explorer, Rust: lists the vault, downloads files when opened"] --> WF
        HELP -.-> DM["Later, if a key is available: Document Manager API"]
        WEB["Web browser"]
    end
    subgraph SRV["Linux (the Dell)"]
        subgraph PROG["Vault server: one Rust program"]
            API["API: plain HTTP inside Tailscale, one key per PC, made by signing in"] --> RULES["Vault rules: locks, versions, revisions, workflow, data cards, change log"]
            PAGE["Web page"] --> RULES
        end
        RULES --> DB[("SQLite: history, cards")]
        RULES --> FS[("File store: CAD files")]
    end
    subgraph BAK["Backups"]
        COPY[("Nightly to 2 TB USB, plus an encrypted cloud copy")]
    end
    HELP <-->|"files, locks"| API
    BG -->|"list, download"| API
    WEB -->|browse| PAGE
    DB <-->|"backup, restore"| COPY
    FS <-->|"backup, restore"| COPY
    RULES -.->|"releases, bill of materials"| ERP["Later: ERP connector, no code now"]
    AI["Later: AI agents, read-only to start"] -.-> API
```

The PC and server talk over Tailscale, which encrypts the plain HTTP between them. Properties are read and
written through the add-in while SOLIDWORKS is open. The Document Manager API needs a key that may not be available.

## Planned server hardware

**The Dell and the switch are bought** (2026-12-23). The other parts are still planned, and k hasn't called the list final. The
server started out in WSL2 on the main PC, and the Dell's vault is now the only one (2026-12-24).

```mermaid
flowchart LR
    MAIN["Main Windows PC: runs SOLIDWORKS"] <-->|network| SWITCH
    subgraph RACK["12U open rack, planned"]
        SWITCH["1U high: TP-Link 16-port switch"] <-->|network| DELL["3U high: Dell OptiPlex 5000 SFF lying flat on a shelf, mirrored SSDs planned"]
    end
    DELL -->|nightly| USB[("2 TB USB drive")]
    DELL --> CLOUD[("Encrypted cloud copy")]
```

The Dell lies flat and is about 93 mm high, so it takes 3U. Keep two rack units free for a rack UPS.

- **Storage:** there is no NAS. The mirrored SSDs cover one failed drive, and the USB and cloud copies cover the rest.
- **Power:** the rack UPS is left out while testing, because the house has its own UPS. Before the vault holds real work,
  check that the house UPS covers this power point, switches over fast enough and can warn the server when it runs low.

## How the vault connects to the rest of the home setup

The Dell also runs k's automation and AI agents, which k has decided, and the Windows PC sleeps until it is needed. The vault only meets the rest at
the arrows into it. The read-only key is a proposal.

```mermaid
flowchart LR
    subgraph BRAIN["The Dell, always on"]
        AUTO["Automation: n8n, Claude Code, job queue"] --> MCP["MCP servers in Docker"]
        MCP -->|"read-only key"| VAULT["PDM vault API"]
        PIHOLE["Pi-hole in Docker: at most 1 CPU and 512 MB"]
    end
    subgraph SHOP["Main Windows PC, asleep until needed"]
        WORK["CAD worker, SOLIDWORKS MCP, Ollama"]
        CLIENT["PDM add-in and helper"]
    end
    AUTO -->|"Wake-on-LAN, then jobs"| WORK
    CLIENT <-->|"check-in, check-out"| VAULT
    subgraph WATCH["Raspberry Pi, always on"]
        KUMA["Uptime Kuma"]
    end
    KUMA -->|"is it up?"| VAULT
    KUMA -->|"email alerts"| K["k"]
```

- **Pi-hole:** it runs on the Dell in Docker, beside the vault, and is limited to 1 CPU and 512 MB, so the rest stays free for the
  other work. It doesn't use the vault. Its set-up belongs in VaultServer.
- **Watching:** the Pi already checks from outside and emails k. Now that PDMLite is on the Dell, it can watch the vault too. Nothing depends
  on it.
- **Memory:** 16 GB should be enough to start, though that is an estimate. Claude Code asks for
  [4 GB or more](https://code.claude.com/docs/en/setup) and n8n for
  [320 MB to 2 GB](https://docs.n8n.io/deploy/host-n8n/deploy-as-an-oem-integration/prerequisites). The Dell takes
  [up to 128 GB](https://www.laphard.pl/userdata/public/assets/QuickSpec/optiplex-5000-sff-technical-guidebook.pdf).
- **Waking:** the Windows PC should sleep or hibernate, because Microsoft
  [doesn't support network wake from a full shutdown](https://learn.microsoft.com/en-US/troubleshoot/windows-client/deployment/wake-on-lan-feature).

## What happens on check-in

A power cut or bad upload never damages a saved version, because the history is written last.

```mermaid
flowchart TD
    A["Press Check in, inside SOLIDWORKS"] --> B["Read properties and references"]
    B --> C["Warn about any missing references"]
    C --> D["Upload, and write the whole file to disk"]
    D --> E{"Checksum matches?"}
    E -->|no| F["Stop. The last version is untouched"]
    E -->|yes| G["Record the new version in the history"]
    G --> H["Release the lock and log the change"]
```

The file states (In Work, Checked, Approved, Released, Minor Edit, Obsolete) are charted in the
[spec](spec.md#workflow-and-revisions).
