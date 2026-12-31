use std::io;
use std::process;

use sim::{describe_frame, SimServer};

fn main() -> io::Result<()> {
    let mut listen = String::from("127.0.0.1:8080");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" | "-l" => {
                listen = args.next().unwrap_or_else(|| {
                    eprintln!("--listen needs an address");
                    process::exit(2);
                });
            }
            "--help" | "-h" => {
                println!("usage: sim [--listen 127.0.0.1:8080]");
                return Ok(());
            }
            other => {
                eprintln!("unknown argument: {other}");
                process::exit(2);
            }
        }
    }

    let mut server = SimServer::bind(&listen)?;
    println!("listening on http://{}", server.local_addr()?);
    loop {
        server.serve_one()?;
        for frame in server.drain_relayed() {
            println!("uart: {}", describe_frame(&frame));
        }
    }
}
