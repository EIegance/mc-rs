"""S3 mutants, re-check of the one that survived the first campaign (stacked glass bottles in a brewing stand pulled by a hopper)."""
MUTS = [
    ('crates/mc-core/src/world/hoppers.rs', 'Some(_) if kind == Kind::Brewing => slot.take(),', 'Some(_) if false => slot.take(),'),
]
