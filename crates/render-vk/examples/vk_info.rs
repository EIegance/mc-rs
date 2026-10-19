//! `cargo run -p render-vk --example vk_info [-- --validation]`: prints the capability probe of the chosen device as JSON
//! (all enumerated devices, the selected one, `Caps`, `minimum_met`, `missing`, `tier`). `MC_VK_DEVICE=<index>` picks the
//! device. Exit code 1 (with the error on stderr) when Vulkan is unavailable.

use render_vk::Instance;
use serde_json::json;

fn main() {
    let validation = std::env::args().any(|a| a == "--validation");
    let instance = match Instance::new(validation) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("vk_info: {e}");
            std::process::exit(1);
        }
    };
    let caps = instance.caps();
    let devices: Vec<_> = instance
        .device_list()
        .into_iter()
        .map(|(i, name, ty)| json!({ "index": i, "name": name, "type": ty }))
        .collect();
    let out = json!({
        "devices": devices,
        "selected": instance.selected_index(),
        "caps": caps,
        "minimum_met": caps.minimum_met(),
        "missing": caps.missing(),
        "tier": caps.tier(),
        "validation": validation.then(|| json!({
            "errors": instance.validation_errors(),
            "warnings": instance.validation_warnings(),
        })),
    });
    println!("{}", serde_json::to_string_pretty(&out).expect("json"));
}
