//! `cargo run -p render-vk --release --example microbench [-- --runs N --tiny --only fill,alu]`: runs the GPU micro-bench (MB-1) N times on the chosen
//! device (`MC_VK_DEVICE=<index>` picks it), each run with fresh resources, and prints the `gpu-profile.txt` section of the last run and one line per
//! run (the values, the clock, the setup time and the total). Exit code 1 when Vulkan is unavailable.

use std::sync::Arc;

use render_vk::microbench::{self, Plan};
use render_vk::{Device, Instance};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name);
    let runs: usize = flag("--runs").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(1);
    let plan = if flag("--tiny").is_some() { Plan::tiny() } else { Plan::reference() };
    let only: Option<Vec<String>> = flag("--only").and_then(|i| args.get(i + 1)).map(|v| v.split(',').map(str::to_string).collect());
    let instance = match Instance::new(false) {
        Ok(i) => Arc::new(i),
        Err(e) => {
            eprintln!("microbench: {e}");
            std::process::exit(1);
        }
    };
    let caps = instance.caps().clone();
    let device = match Device::new(instance, None) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("microbench: {e}");
            std::process::exit(1);
        }
    };
    println!("device: {} ({}) driver {} {}", caps.device_name, caps.device_type, caps.driver_id, caps.driver_version_raw);
    let only_refs: Option<Vec<&str>> = only.as_ref().map(|o| o.iter().map(String::as_str).collect());
    let mut last = None;
    for i in 0..runs {
        let r = microbench::run(&device, &plan, only_refs.as_deref());
        println!("run {}: {}", i + 1, r.text());
        last = Some(r);
    }
    if let Some(r) = last {
        println!("\n[section of the last run]");
        for (id, v) in &r.values {
            println!("{id}={v} v{}", microbench::version_of(id));
        }
    }
}
