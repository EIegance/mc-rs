"""D199: the D195 survivor that the third player of ridelogin is meant to kill (the vehicle keeps `teleporting`)."""
MUTS = [
    ('crates/mc-server/src/lib.rs', '                        ve.base_mut().teleporting = false;', '                        ve.base_mut().teleporting = true;'),
]
