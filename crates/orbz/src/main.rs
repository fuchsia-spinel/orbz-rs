// A window program on Windows: no console window (orbz::winconsole sends the text output to the terminal it was started from,
// or to console.log). The command-line tools of this package that print are the server (Python) and the tests, not this program.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    orbz::winconsole::init();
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
