S = 'crates/mc-core/src/world/spawner.rs'
MUTS = [
    (S, '                    let edge = dx == -r || dx == r || dz == -r || dz == r;', '                    let edge = dx == -r || dx == r;'),
    (S, '                    let edge = dx == -r || dx == r || dz == -r || dz == r;', '                    let edge = dx == -r || dx == r || dz == -r;'),
]
