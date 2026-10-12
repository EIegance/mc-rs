//! A server the original 1.6.4 client can join: `mc_serve [--host H] [--seed N] [--port P] [--view D] [--max N] [--motd TEXT]`.
//! Offline accounts only (online-mode=false). Packets whose handling is not ported are ignored; features that are not
//! ported panic (the server stops, with the reason).

use mc_core::biome_layer::WorldGeneratorType;
use mc_server::netio::Listener;
use mc_server::Server;
use std::time::{Duration, Instant};

fn main() {
    let mut seed: i64 = 3;
    let mut port: u16 = 25565;
    let mut view = 10;
    let mut max = 20;
    let mut motd = "A Minecraft Server".to_string();
    // loopback by default (no firewall prompt); --host 0.0.0.0 for LAN players
    let mut host = "127.0.0.1".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("a value after the option");
        match a.as_str() {
            "--seed" => seed = v().parse().expect("a number"),
            "--port" => port = v().parse().expect("a port"),
            "--view" => view = v().parse().expect("a number"),
            "--max" => max = v().parse().expect("a number"),
            "--motd" => motd = v(),
            "--host" => host = v(),
            other => panic!("unknown option {other}"),
        }
    }
    eprintln!("Preparing the spawn area (seed {seed}) ...");
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    // World.randomTickLcg and the ambient sound cooldown: fresh per run in the original
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1);
    let r = mc_jvm::JavaRandom::new(t);
    world.random_tick_lcg = r.next_int();
    world.ambient_sound_cooldown = r.next_int_bounded(12000);
    world.init_weather_and_darkness();
    let mut server = Server::new(world, view, max, 16);
    server.net().net_mode = true;
    server.net().keepalive_random = mc_jvm::JavaRandom::new(t ^ 0x5DEECE66D);
    let mut listener = Listener::bind(&host, port, &motd).expect("the port is free");
    eprintln!("Done. Listening on port {port}");
    let tick = Duration::from_millis(50);
    let mut next = Instant::now();
    loop {
        listener.poll(&mut server);
        server.tick();
        listener.poll(&mut server);
        next += tick;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_secs(2) {
            eprintln!("Can't keep up! Did the system time change, or is the server overloaded?");
            next = now;
        }
    }
}
