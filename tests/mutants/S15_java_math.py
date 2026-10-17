"""S15: the java_math survivors of D240 (lib unit tests `java_math::tests`; the Windows NaN rule is a function of a flag now).
Not here: `out = 0.0` -> `0.1` (the literal is gone: the x87 result is written into a MaybeUninit) and `<` -> `<=` at pi/4 (equivalent:
x87 and fdlibm give the same bits there, pinned by `the_pi_over_4_boundary_is_strict`)."""
F = 'crates/mc-jvm/src/java_math.rs'
MUTS = [
    # the sin / cos boundary: the double just below pi/4 is the x87 path
    (F, '    if x.abs() < std::f64::consts::FRAC_PI_4 {\n        // HotSpot', '    if x.abs() < std::f64::consts::FRAC_PI_4 - 1e-15 {\n        // HotSpot'),
    (F, '    if x.abs() < std::f64::consts::FRAC_PI_4 {\n        return x87::fcos(x);', '    if x.abs() < std::f64::consts::FRAC_PI_4 - 1e-15 {\n        return x87::fcos(x);'),
    # the Windows rule: the sign only for a -infinity dividend
    (F, '        f32::from_bits(if a == f32::NEG_INFINITY { 0xffc0_0000 } else { 0x7fc0_0000 })', '        f32::from_bits(if a != f32::NEG_INFINITY { 0xffc0_0000 } else { 0x7fc0_0000 })'),
    (F, '        f64::from_bits(if a == f64::NEG_INFINITY { 0xfff8_0000_0000_0000 } else { 0x7ff8_0000_0000_0000 })', '        f64::from_bits(if a != f64::NEG_INFINITY { 0xfff8_0000_0000_0000 } else { 0x7ff8_0000_0000_0000 })'),
    # the platform flag
    (F, 'fn invalid_nan32(a: f32, x87: bool) -> f32 {\n    if x87 {', 'fn invalid_nan32(a: f32, x87: bool) -> f32 {\n    if !x87 {'),
    (F, 'fn invalid_nan64(a: f64, x87: bool) -> f64 {\n    if x87 {', 'fn invalid_nan64(a: f64, x87: bool) -> f64 {\n    if !x87 {'),
    (F, '        invalid_nan32(a, LINUX_X87)', '        invalid_nan32(a, !LINUX_X87)'),
    (F, '        invalid_nan64(a, LINUX_X87)', '        invalid_nan64(a, !LINUX_X87)'),
    # the Linux rule: always the sign
    (F, '        f32::from_bits(0xffc0_0000)\n    } else {', '        f32::from_bits(0x7fc0_0000)\n    } else {'),
    (F, '        f64::from_bits(0xfff8_0000_0000_0000)\n    } else {', '        f64::from_bits(0x7ff8_0000_0000_0000)\n    } else {'),
]
