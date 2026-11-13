## x87-host-independent: Math.sin / Math.cos below pi/4 run the software model on every host (2026-11-12)

**Found.** `oracle_java_math` failed on the Intel VM `ibm` (IBM VPC bx2d, Xeon Cascade Lake) with 2 "SOFT MISMATCH" lines
(`msin(3fe16b0e955aff63)`, `mcos(bfd5753c2ad080e7)`). The software model was not the host-dependent part: an exact
Python re-run of `soft_math` gives the canonical golden's bits (`...d9ae`, `...d591`; the true values lie 0.008 / 0.014
extended ulps below an extended tie). The test had read an **Intel recapture** of `javamath2.golden` (sha 34331ceb..., capture
job `capture-1112-093400` on ibm wrote it into the shared `~/mc-rs/oracle/golden`; the canonical e532cf90... was restored there at
19:07 UTC, after the test). That capture holds `...d9af` / `...d592`, and the port's `java_math::sin` / `cos`, which ran the
real `fsin` / `fcos` instructions on x86_64, matched it: Intel and AMD x87 microcode differ by 1 ulp on rare inputs. So the
game's `Math.sin` / `Math.cos` (MathHelper's SIN_TABLE, trees, boats, mob AI ...) depended on the CPU vendor of the server.

**Decision.** `java_math::sin` / `cos` use `soft_math::fsin` / `fcos` for |x| < pi/4 on every Linux host (x86_64 too), so the
bits are the AMD-recorded goldens' everywhere (the model reproduces all 62328 x87-range records of the canonical golden).
The asm moved to `soft_math::hardware` (measurement test only). Pinned by
`java_math::tests::the_x87_range_is_host_independent`. Goldens recaptured on an Intel host must not replace the canonical
x87 records (javamath2 is an AMD recording).

**Other host-dependent spots (not fixed here).** Platform libm calls outside the worldgen determinism branch
(`det_math`, unmerged): `bp_ext/fishing.rs` sin/cos, `dmd_ext/aim.rs` sin/cos/tan, `bedrock_ext/mod.rs` powf,
`mc-server commands/modern.rs` atan2 (all extension code, server-side). Vanilla paths use `java_math` / `strict_*` only.
