## D-pending: float results identical on aarch64 and x86_64 (arm-float-parity)

**What differed** (aarch64 vs the x86_64 goldens): (1) `Math.sin/cos` for |x| < pi/4 are the x87 `fsin`/`fcos` on the Linux x86_64
oracle JVM (D240); aarch64 has no x87 and the old code fell back to fdlibm (1 ulp off). (2) NaN bits: an invalid operation is the
x86 default NaN with the sign SET (`0xFFF8...`, `0xFFC00000`); aarch64 gives the positive one (sqrt(-1) in `oracle_math`, a
`0/0` in the dragon's flight in `oracle_dragonwater`). (3) `Math.pow(2, y)` used the platform libm `powf`. (4) the sine table and
the MD5 constants used the platform libm `sin`. `oracle_cmds3` (1 ulp) was (1).

**Approach**
- `mc_jvm::soft_math` (new): double-double arithmetic (only IEEE `+ - * /`, no FMA, no libm). `fsin`/`fcos` compute the true value,
  round to a 64-bit mantissa, then to 53 (what `fld; fsin; fstp qword` does). `exp2` = correctly rounded `2^y`.
- `java_math::sin/cos` take the Linux column on aarch64 Linux too (`LINUX_X87` is now true there) and call the model; x86_64 Linux
  still runs the real instructions. `java_math::pow` = `exp2` (base 2 only; any other base panics "not ported").
- NaN helpers `java_math::{div, divf, sub, mul, sqrt, x86_nan64/32}` return the x86 default NaN for an invalid operation on
  non-NaN operands. Used at `MathHelper.sqrt_float/double`, the tree radius root, and the divisions that are 0/0 in vanilla (dragon
  climb and dist2 push, fireball/skull/small-fireball acceleration, knockback). NaN bits only show in raw-bit records: the wire and
  NBT writers already canonicalise (`floatToIntBits`). Other `/` sites are not wrapped (guarded in vanilla or inf, not NaN).
- Sine table: `java_math::sin` (as Java's static init); MD5 constants: `strict_trig::sin`.
- FMA: no `mul_add`, no fast-math, no `target-cpu` flags anywhere; Rust does not contract. Nothing to change.

**Residual (measured, not fixable without the microcode)**: the real x87 result is 1 ulp (extended) off the correctly rounded one in
~1 % of inputs, always when the true value is within 0.03 ulp of a rounding tie; after the second rounding the double differs in
~1e-5 of the calls (29 of 3 000 000 on the Oracle VM). The model reproduces all 126 000 recorded `javamath2.golden` inputs. The
x86 hardware test asserts "< 100 of 3M".

**Guard**: `crates/mc-jvm/tests/float_parity.rs` + `float_table.rs` (sampled from the goldens by `tools/scripts/gen_float_table.py`):
x87 model, fdlibm sin/cos/atan2/log, pow(2,y), NaN bits, on every architecture.

**Evidence / how it was run**: the aarch64 AWS VM vanished mid-task; the Oracle VM is x86_64. aarch64 was checked with qemu-user on
the Oracle VM (`apt install qemu-user gcc-aarch64-linux-gnu`, `rustup target add aarch64-unknown-linux-gnu`, `cargo test --release
--target aarch64-unknown-linux-gnu` with `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER="qemu-aarch64 -L /usr/aarch64-linux-gnu"`);
qemu gives the ARM positive default NaN (checked): `oracle_math`, `oracle_java_math`, `oracle_cmds3`, `oracle_dragonwater`,
`float_parity`, `oracle_strict_*` all pass there. A native Arm VM is still the better proof.
