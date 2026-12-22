# Workflow and architecture charts

> **Status: draft.** These charts picture the draft [spec](spec.md). Boxes marked "To decide" are waiting on k (see
> [decisions.md](decisions.md)). The technologies and the four file states are proposals.
> An editable version is on [the whiteboard](https://claude.ai/artifact/LzjaE1Y1kanDd2Ms8CayGj).
> If one changes, update the other.

## Project workflow

The build order, what has to be answered before each stage, and what finishes it.

```mermaid
flowchart TD
    Q1{{"To decide: SOLIDWORKS version and licence"}} --> S1
    Q2{{"To decide: where the server runs"}} --> S2
    Q3{{"To decide: four states or a review step, and part number format"}} --> S3
    S1["1. SOLIDWORKS trial"] -->|"real part, assembly and drawing survive the round trip"| S2["2. Vault core"]
    S2 -->|"restored backup matches the original"| S3["3. Workflow, revisions and data cards"]
    S3 -->|"release, minor edit and new revision number correctly"| S4["4. Web page"]
    S4 -->|"parts and history can be found in a browser"| S5["5. SOLIDWORKS add-in"]
    S5 --> D(["Daily use without leaving SOLIDWORKS"])
```

Use copies of CAD files only until stage 2 has passed its restore test.

## Hardware and software architecture

Each outer box is a piece of hardware. The boxes inside are the software and data on it.

```mermaid
flowchart TB
    subgraph PC["Windows PC (desktop or laptop)"]
        SW["SOLIDWORKS"] <--> ADD["Add-in, C#"]
        SW <-->|"opens, saves"| WF[("Working folder")]
        ADD -->|commands| HELP["Desktop helper, Rust"]
        HELP <--> WF
        HELP -.-> DM{{"To decide: Document Manager API, needs a licence key"}}
        WEB["Web browser"]
    end
    subgraph SRV["Linux server (to decide: home machine, NAS or rented)"]
        subgraph PROG["Vault server: one Rust program"]
            API["API: encrypted, one key per PC"] --> RULES["Vault rules: locks, versions, revisions, workflow, data cards, change log"]
            PAGE["Web page"] --> RULES
        end
        RULES --> DB[("SQLite: history, cards")]
        RULES --> FS[("File store: CAD files")]
    end
    subgraph BAK["Backup disk"]
        COPY[("Copy of database and files together")]
    end
    HELP <-->|"files, locks"| API
    WEB -->|browse| PAGE
    DB <-->|"backup, restore"| COPY
    FS <-->|"backup, restore"| COPY
    RULES -.->|"releases, bill of materials"| ERP["Later: ERP connector, no code now"]
```

The PC and server talk over the home network, or a VPN when away from home. If the trial rules out the Document Manager
API, properties are read through the add-in while SOLIDWORKS is open. A backup disk separate from the server is assumed
here; the spec doesn't say where backups are kept.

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

The file states (In Work, Released, Minor Edit, Obsolete) are charted in the
[spec](spec.md#workflow-and-revisions).
