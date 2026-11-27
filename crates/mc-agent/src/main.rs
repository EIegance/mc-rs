fn main() {
    std::process::exit(mc_agent::cli::main(std::env::args().skip(1).collect()));
}
