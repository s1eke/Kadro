//! Serves a folder over a bad connection.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

use kadro_origin::{Conditions, Files, LoginKind, Origin, nfs};

const HELP: &str = "\
Serves a folder over HTTP and WebDAV as badly as you say.

Usage: kadro-origin [OPTIONS] <FOLDER>

  --listen <ADDRESS>     where to listen [127.0.0.1:8099]
  --secure               speak HTTPS, with a certificate nobody vouches for
  --handshake <MS>       added to every new connection
  --delay <MS>           added to every request
  --per-connection <N>   bytes a second for each connection (2M, 500K, …)
  --total <N>            bytes a second for all connections together
  --most-requests <N>    answer 503 to more at once
  --break-off <N>        break every N-th answer off after 1 MB
  --redirect <N>         send requests on to addresses good for N of them
  --no-ranges            ignore Range
  --login <KIND>         basic or digest, always kadro / sesame
  --nfs <ADDRESS>        share the folder over NFS there too, as /films and well
  --tell                 print every part of a file that was sent
";

fn main() {
    let mut conditions = Conditions::default();
    let mut listen: SocketAddr = ([127, 0, 0, 1], 8099).into();
    let mut shared: Option<SocketAddr> = None;
    let mut folder = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--listen" => listen = parse(&value()),
            "--nfs" => shared = Some(parse(&value())),
            "--secure" => conditions.secure = true,
            "--handshake" => conditions.handshake = Duration::from_millis(parse(&value())),
            "--delay" => conditions.delay = Duration::from_millis(parse(&value())),
            "--per-connection" => conditions.per_connection = Some(bytes(&value())),
            "--total" => conditions.total = Some(bytes(&value())),
            "--most-requests" => conditions.most_requests = Some(parse(&value())),
            "--break-off" => conditions.break_off = Some((parse(&value()), 1_000_000)),
            "--redirect" => conditions.redirect = Some(parse(&value())),
            "--no-ranges" => conditions.no_ranges = true,
            "--tell" => conditions.tell = true,
            "--login" => {
                conditions.login = Some(match value().as_str() {
                    "basic" => LoginKind::Basic,
                    "digest" => LoginKind::Digest,
                    other => fail(&format!("no login of the kind {other}")),
                })
            }
            "--help" | "-h" => {
                print!("{HELP}");
                return;
            }
            path if folder.is_none() && !path.starts_with('-') => {
                folder = Some(PathBuf::from(path));
            }
            other => fail(&format!("what is {other}?")),
        }
    }
    let folder = folder.unwrap_or_else(|| fail("which folder?"));
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        if let Some(listen) = shared {
            let share = nfs::share(&folder, listen).await;
            share.unwrap_or_else(|error| fail(&format!("{listen}: {error}")));
            println!("nfs://{listen}/films/");
        }
        let origin = Origin::listen(Files::Folder(folder), conditions, listen).await;
        let origin = origin.unwrap_or_else(|error| fail(&format!("{listen}: {error}")));
        println!("{}", origin.url("/"));
        let _ = tokio::signal::ctrl_c().await;
    });
}

fn parse<T: std::str::FromStr>(text: &str) -> T {
    text.parse().unwrap_or_else(|_| fail(&format!("what is {text}?")))
}

fn bytes(text: &str) -> u64 {
    let (number, unit) = match text.to_ascii_uppercase().chars().last() {
        Some('K') => (&text[..text.len() - 1], 1e3),
        Some('M') => (&text[..text.len() - 1], 1e6),
        _ => (text, 1.0),
    };
    (parse::<f64>(number) * unit) as u64
}

fn fail(why: &str) -> ! {
    eprintln!("{why}\n\n{HELP}");
    std::process::exit(2);
}
