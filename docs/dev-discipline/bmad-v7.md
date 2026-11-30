# BMad v7 in a developer worktree

Run these commands from the worktree root. Install `uv` and Node.js 22.20 or newer. Restore the committed `skills-lock.json` for your agent (replace `<agent>` with its skills CLI name; `zed` installs into `.agents/skills`, which the commands below assume):

```sh
npx skills experimental_install -a <agent> --frozen-lockfile
```

If the system Node is older, use the Node 22 package instead:

```sh
npx -y -p node@22 -p skills@latest -c 'skills experimental_install -a <agent> --frozen-lockfile'
```

Set up BMad's local runtime, first listing any configuration questions, then running setup after supplying the answers requested by the BMad skill:

```sh
uv run --no-cache .agents/skills/bmad/scripts/setup.py --project-root "$PWD" --skill "$PWD/.agents/skills/bmad" --root "$PWD/.agents/skills" --list-config-questions
uv run --no-cache .agents/skills/bmad/scripts/setup.py --project-root "$PWD" --skill "$PWD/.agents/skills/bmad" --root "$PWD/.agents/skills" --module-answers <answers.toml>
```

Omit `--module-answers <answers.toml>` when there are no questions. The BMad setup skill explains the answers file format and removes that temporary file after setup. The repo store is the default when `_bmad/custom/ticketing-store-config.toml` is absent. In the gitignored `_bmad/custom/config.user.toml`, set the initiative relative to the configured output folder:

```toml
[core]
active_initiative = "initiative-maos"
```

## Daily loop

1. Ask Sofia (`bmad-agent-po`) to create or refine a ticket in `_bmad-output/initiative-maos/`; refer to it as `23.1`, for example.
2. Run `bmad-build` for the ticket. It stops at `built`; the ticket's plan frontmatter holds its status.
3. Run `bmad-code-review`, record evidence, and have a human authorize marking the plan `done`.
4. Run `bmad-retrospective` at the epic's close. Check the committed tree with `cargo run -p xtask -- check-ticket-tree` (CI runs the same gate).

The 2026-11-30 cutover leaves E0–E22 status frozen in `_bmad-output/implementation-artifacts/sprint-status.yaml`; E23+ status lives in the v7 ticket tree. Follow [the proof contract](../testing/proof-contract.md) for tests and evidence.
