# PDMLite

A personal, SOLIDWORKS PDM-style vault: a Rust server for Linux, a web page and a SOLIDWORKS add-in.

- [Vault, command line, server and web page](crates/README.md): how to run and use them.
- [Linux server and backups](deploy/README.md): how to install the server so that it runs by itself.
- [SOLIDWORKS add-in](addin/README.md): how to install and use it.
- [Spec](docs/spec.md): what it will do, how it is put together and the build order (draft).
- [Charts](docs/architecture.md): project workflow, hardware and software architecture, and check-in.
- [Decisions](docs/decisions.md): what is settled and what is still open.
- [CLAUDE.md](CLAUDE.md): the context Claude Code loads when this folder is open.

## Open it in VS Code with Claude

You need [VS Code](https://code.visualstudio.com/) 1.94 or later, [Git](https://git-scm.com/downloads),
and a paid Claude plan or a Claude Console account.

1. In VS Code, press `Ctrl+Shift+P`, run **Git: Clone**, and paste
   `https://github.com/kkstr/PDMLite.git`. Sign in to GitHub if asked, because the repository is private.
2. Choose **Open** when the clone finishes.
3. Accept the recommended extensions, or install
   [Claude Code](https://marketplace.visualstudio.com/items?itemName=anthropic.claude-code) yourself.
4. Open any file, click the Claude icon at the top right of the editor, and sign in.
5. To check that it has the context, ask: *"What is still undecided in this project?"* It should
   list the questions in `docs/decisions.md`.

Pull before you start and push when you finish, so that work done here and in the claude.ai project
stays in step.
