fn main() {
    let opts = match orbz::app::parse_args(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("orbz: {}", e);
            std::process::exit(2);
        }
    };
    if opts.help {
        print!("{}", orbz::app::USAGE);
        return;
    }
    std::process::exit(orbz::app::run(opts));
}
