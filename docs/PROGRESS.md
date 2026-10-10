# Progress

## Session 1 — 2026-10-09: Phase 0 (environment + reference build)

### Status: Phase 0 acceptance criteria met
"Deobfuscated reference compiles, launches client and dedicated server, and the stock client joins it."

### What changed
- Toolchain: project-local **Azul Zulu 8.0.504** in `tools/jdk/zulu8` (the user had installed Zulu 25; it is
  used only for build tools). Git repo initialised; `.gitignore` keeps all Mojang-derived material out.
- **RetroMCP does not support 1.6.4** (newest: 1.5.2). Replaced by our own pipeline,
  `tools/scripts/setup_reference.py` (Ornithe feather/raven/sparrow/nests + tiny-remapper + Vineflower). See
  DECISIONS D1–D9.
- `tools/bytecode-tools/`: `AccessWidener` (restores single-package linkage, D5) and `BytecodeDiff`
  (method-by-method fidelity report).
- `tools/scripts/run_reference.py`: runs client/server as `original`, `named` or `recompiled`; servers are forced
  to `online-mode=false`.
- `tools/dev/`: `bisect_gl.py` (finds which recompiled class causes a symptom by mixing builds) and
  `solve_narrow.py` (per-variable byte/int solver).
- 231 client / 156 server source patches in gitignored `vendor-private/patches/` (D7).
- `verify` is a default stage and gates against an accepted baseline (`vendor-private/verify-baseline/`, D12.4).
- `CLAUDE.md` moved to repo root; Commands section filled in.

### Verified (with output, see `reference/verify/`)
- Remap round-trip vs Mojang jars: client 13,264 / server 36,128 methods **identical**.
- Access widening changes nothing but access flags (same counts, identical).
- Clean rebuild from pristine decompile + patches reproduces the hand-fixed sources byte-for-byte; 0 javac errors.
- Recompiled vs original (net/minecraft): client **10,562 identical**, 1,927 flow-only, 347 ops diffs of 12,836;
  server **7,393 identical**, 1,313 flow-only, 164 ops diffs of 8,870. Bridges: 0 missing / 0 extra.
- Live oracle tests (local, offline mode):
  - original client → recompiled server: joins, 30 s, no errors;
  - named client → recompiled server: joins, 0 GL errors (same as original);
  - recompiled client → recompiled server: 60 s in-world with mobs, 0 GL errors, 0 crashes (re-run on the final
    build after the review fixes: 30 s, clean).
- Real bugs found and fixed: byte-wrapping display-list IDs (`GL ERROR 1281`, D10); byte-typed locals in
  structure generation and anvil cost (D10); a boxing change introduced by my own widening pass (server crash,
  D11); dropped bridges making cave spiders render as normal spiders, and shadowed anvil coordinates (both found by
  the adversarial reviewer, D12). None of the last two would have been caught by the original `verify`.

### Known broken / not yet verified
- **347 + 164 "ops" diffs** remain unreviewed (`reference/verify/*-recompiled.txt`). Known benign categories:
  receiver static type (`LivingEntity.x` vs `Entity.x`, `List.add` vs `ArrayList.add`), javac 8 `getClass()` null
  checks, `(byte)(flag?1:0)`, compound-assignment `DUP` patterns. Not every entry is classified.
- **1,927 + 1,313 "flow-only" diffs** are not proven equivalent; neither bucket detects swapped variables,
  reordered calls or inverted branches (D9 correction). Only Phase 1 oracle tests can establish them.
- Not yet in `verify` (reviewer suggestions): flat-vs-nested check for the nester step (it also adds an empty
  `FireworksParticles` outer class), the override-relation and member-resolution checks, hard-coded SHA-256s
  for Maven tools, pinning the tool JVM for reproducible Vineflower output.
- A few anonymous classes are still mis-paired by `BytecodeDiff` (e.g. some `Bootstrap$N` dispenser behaviours,
  `Minecraft$N` crash-report callables), inflating ops counts. Anvil breakage is fixed but not yet exercised in a
  live test.
- Skin downloads fail (`skins.minecraft.net` no longer resolves) — also true for the original client.
- Open question for the human (D7): may the source patches be committed to this private repo?

### Next 3 steps
1. **Phase 1 oracle harness (`oracle/`)**: headless driver for the ORIGINAL server jar (fixed seed, scripted
   commands via stdin, controlled tick count) that dumps chunk/region bytes and level.dat; run the same scenario
   against `named` and `recompiled` and diff. Start with world generation for a few seeds (it exercises the
   structure code touched by D10).
2. Triage the ops-diff list: script-classify the known benign categories, then hand-review what is left,
   prioritising world gen, entity AI, redstone/fluids, networking.
3. Decide with the human: patch storage (D7), and whether the bisect/oracle client tests should run windowed
   (they currently open game windows on the desktop).
