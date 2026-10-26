# Parity lane: fixing a vanilla mismatch

Open this page only when a bug is a **parity bug**: with every extension off, the Rust game behaves differently from
the original 1.6.4 jar (a playtest glitch, a crash with "not ported", a divergence a test found). Extension work never
needs this page (`docs/ref/WORKFLOW.md`, feature lane).

## Rules (phase 1's hard rules, still binding for parity work)
1. The original 1.6.4 jar is the oracle; bug-for-bug. Never "fix" vanilla in core behaviour: a fix the user wants is an
   extension with a setting.
2. A parity fix is done only with a passing differential test against golden data from `oracle/`. Show the test output.
3. When unsure about vanilla, ask the original jar with a probe; never guess and never hand-code a glitch.
4. Vanilla export must load in the original client/server (`check_world_export.py`, the `--export` pass of verify).

## Pipeline
- Agent: `porter` (`.claude/agents/porter.md`, Sonnet; Haiku for a mechanical port with an existing oracle test;
  `architect` for ordering-heavy specs or a divergence a porter could not fix). Brief template:
  `.claude/skills/slice/brief.md`.
- Probe + golden: a `Scenario<Name>.java` variant and its suite (`docs/ref/ORACLE.md`, `oracle/suites/README.md`),
  captured on the AWS VM (`remote.py capture`); the branch's golden overlay is promoted by `land.py`.
- Test: `crates/mc-server/tests/oracle_<name>.rs` (template `oracle_breed.rs`), identical every tick.
- Mutants for logic that is easy to get subtly wrong: `mutgen.py` + `remote.py mutate --vm oracle -n 1` (optional; the
  coordinator asks for it in the brief when it is worth it).
- Land: `land.py --full <branch>` (whole verify incl. the export check and the screenshot gate).

## Reference
- Porting conventions and accepted deviations: `docs/ref/CONVENTIONS.md`; what is verified: `docs/FIDELITY.md`.
- Not ported (generated; verify fails on an unlisted "not ported" panic): `docs/NOT_PORTED.md` (grep, never read whole).
- Older parity decisions: `grep -n "^## D<n>" docs/DECISIONS.md`.
- Playtest glitches: QUEUE first; vanilla glitches are confirmed with oracle probes.
