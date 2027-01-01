use std::io;
use std::process;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use heapless::String as HString;
use protocol::{Command, Envelope, PROTOCOL_VERSION};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tui::app::{parse_slides_script, App};
use tui::client::{Endpoint, HttpClient};

enum Mode {
    Interactive {
        host: Option<String>,
        start_setup: bool,
    },
    Status {
        host: String,
    },
    Ping {
        host: String,
    },
    Text {
        host: String,
        text: String,
    },
    Slides {
        host: String,
        script: String,
        repeat: bool,
        repeat_count: u32,
        interval_ms: Option<u32>,
    },
    SetupDevice {
        host: String,
        ssid: String,
        password: String,
        baud: Option<u32>,
    },
}

fn main() {
    let mode = match parse_args() {
        Ok(Some(mode)) => mode,
        Ok(None) => return,
        Err(msg) => {
            eprintln!("{msg}");
            process::exit(2);
        }
    };

    let result = match mode {
        Mode::Interactive { host, start_setup } => {
            run_interactive(host, start_setup).map_err(|e| e.to_string())
        }
        Mode::Status { host } => headless_status(&host),
        Mode::Ping { host } => headless_send(&host, Command::Ping),
        Mode::Text { host, text } => {
            let mut value = HString::<64>::new();
            if value.push_str(&text).is_err() {
                eprintln!("text is longer than 64 bytes");
                process::exit(2);
            }
            headless_send(&host, Command::Text(value))
        }
        Mode::Slides {
            host,
            script,
            repeat,
            repeat_count,
            interval_ms,
        } => (|| -> Result<(), String> {
            let slides = match parse_slides_script(&script) {
                Ok(slides) => slides,
                Err(err) => {
                    eprintln!("slides error: {err}");
                    process::exit(2);
                }
            };
            let default_interval: u32 = slides
                .iter()
                .map(|s| {
                    if s.hold_ms == 0 {
                        3000
                    } else {
                        s.hold_ms as u32
                    }
                })
                .sum::<u32>()
                .max(1);
            let interval = interval_ms.unwrap_or(default_interval);
            let command = Command::Slides {
                slides: slides.clone(),
                repeat,
            };
            for index in 0..repeat_count {
                headless_send(&host, command.clone())?;
                if index + 1 < repeat_count {
                    std::thread::sleep(std::time::Duration::from_millis(interval as u64));
                }
            }
            Ok(())
        })(),
        Mode::SetupDevice {
            host,
            ssid,
            password,
            baud,
        } => headless_setup(&host, &ssid, &password, baud),
    };

    if let Err(err) = result {
        eprintln!("error: {err}");
        process::exit(1);
    }
}

fn parse_args() -> Result<Option<Mode>, String> {
    let mut host: Option<String> = None;
    let mut setup = false;
    let mut status = false;
    let mut ping = false;
    let mut text: Option<String> = None;
    let mut slides: Option<String> = None;
    let mut loop_forever = false;
    let mut repeat_count: u32 = 1;
    let mut interval_ms: Option<u32> = None;
    let mut setup_device: Option<(String, String, Option<u32>)> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "usage: tui [--host HOST] [--setup]\n\
                     \x20      tui --host HOST --status\n\
                     \x20      tui --host HOST --ping\n\
                     \x20      tui --host HOST --text TEXT\n\
                     \x20      tui --host HOST --slides \"TOP|BOTTOM|MS;...\" [--loop | --repeat N [--interval MS]]\n\
                     \x20      tui --host HOST --setup-device SSID PASSWORD [BAUD]"
                );
                return Ok(None);
            }
            "--host" => {
                host = Some(args.next().ok_or("--host needs a value")?);
            }
            "--setup" => setup = true,
            "--status" => status = true,
            "--ping" => ping = true,
            "--text" => {
                text = Some(args.next().ok_or("--text needs a value")?);
            }
            "--slides" => {
                slides = Some(args.next().ok_or("--slides needs a value")?);
            }
            "--repeat" => {
                let value = args.next().ok_or("--repeat needs a count")?;
                let count = value
                    .parse::<u32>()
                    .map_err(|_| format!("bad repeat count: {value}"))?;
                if count == 0 {
                    return Err("--repeat count must be at least 1".into());
                }
                repeat_count = count;
            }
            "--interval" => {
                let value = args.next().ok_or("--interval needs milliseconds")?;
                let ms = value
                    .parse::<u32>()
                    .map_err(|_| format!("bad interval: {value}"))?;
                if ms == 0 {
                    return Err("--interval must be at least 1 ms".into());
                }
                interval_ms = Some(ms);
            }
            "--loop" => loop_forever = true,
            "--setup-device" => {
                let ssid = args.next().ok_or("--setup-device needs SSID")?;
                let password = args.next().ok_or("--setup-device needs PASSWORD")?;
                let baud = match args.next() {
                    Some(value) => Some(
                        value
                            .parse::<u32>()
                            .map_err(|_| format!("bad baud: {value}"))?,
                    ),
                    None => None,
                };
                setup_device = Some((ssid, password, baud));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let modes = [
        status,
        ping,
        text.is_some(),
        slides.is_some(),
        setup_device.is_some(),
    ]
    .into_iter()
    .filter(|v| *v)
    .count();
    if modes > 1 {
        return Err("choose one of --status, --ping, --text, --slides, --setup-device".into());
    }
    if (loop_forever || repeat_count > 1 || interval_ms.is_some()) && slides.is_none() {
        return Err("--repeat/--interval/--loop are only valid with --slides".into());
    }
    if loop_forever && repeat_count > 1 {
        return Err("choose either --loop or --repeat N".into());
    }
    if interval_ms.is_some() && repeat_count <= 1 {
        return Err("--interval needs --repeat N with N > 1".into());
    }

    if status {
        return Ok(Some(Mode::Status {
            host: host.ok_or("--status needs --host")?,
        }));
    }
    if ping {
        return Ok(Some(Mode::Ping {
            host: host.ok_or("--ping needs --host")?,
        }));
    }
    if let Some(text) = text {
        return Ok(Some(Mode::Text {
            host: host.ok_or("--text needs --host")?,
            text,
        }));
    }
    if let Some(script) = slides {
        return Ok(Some(Mode::Slides {
            host: host.ok_or("--slides needs --host")?,
            script,
            repeat: loop_forever,
            repeat_count,
            interval_ms,
        }));
    }
    if let Some((ssid, password, baud)) = setup_device {
        return Ok(Some(Mode::SetupDevice {
            host: host.ok_or("--setup-device needs --host")?,
            ssid,
            password,
            baud,
        }));
    }

    Ok(Some(Mode::Interactive {
        host,
        start_setup: setup,
    }))
}

fn client_for(host: &str) -> Result<HttpClient, String> {
    let endpoint = Endpoint::parse(host).map_err(|e| e.to_string())?;
    Ok(HttpClient::new(endpoint))
}

fn headless_status(host: &str) -> Result<(), String> {
    let client = client_for(host)?;
    let status = client.status().map_err(|e| e.to_string())?;
    println!(
        "mode={} ip={} sta_error={} uart_baud={}",
        status.mode,
        status.ip.as_deref().unwrap_or("-"),
        status.sta_error.as_deref().unwrap_or("-"),
        status
            .uart_baud
            .map(|b| b.to_string())
            .unwrap_or_else(|| "-".to_string())
    );
    Ok(())
}

fn headless_send(host: &str, command: Command) -> Result<(), String> {
    let client = client_for(host)?;
    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        seq: 1,
        payload: command,
    };
    let response = client.relay(&envelope).map_err(|e| e.to_string())?;
    println!("ok bytes={}", response.bytes);
    Ok(())
}

fn headless_setup(host: &str, ssid: &str, password: &str, baud: Option<u32>) -> Result<(), String> {
    let client = client_for(host)?;
    let response = client
        .setup(ssid, password, baud)
        .map_err(|e| e.to_string())?;
    if let Some(ip) = response.sta_ip {
        println!("sta_ip={ip}");
    } else if response.rebooting {
        println!("rebooting=true (check serial monitor for station IP)");
    }
    Ok(())
}

fn run_interactive(host: Option<String>, start_setup: bool) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(host.as_deref(), start_setup);
    let result = (|| -> io::Result<()> {
        while !app.quit {
            terminal.draw(|frame| tui::ui::draw(frame, &app))?;
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.on_key(key);
                }
            }
        }
        Ok(())
    })();

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}
