//! The site uplink process.
//!
//! usage: vigil-uplink --cloud https://… (--serial SERIAL | --serial-file FILE) --factory-secret-file FILE
//!                     --dir /data/vigil/uplink [--ns DIR]
//!                     [--site-listen ADDR --site-key FILE --site-allow FILE]
//!        vigil-uplink --check     self-test: outbox round trip and policy in a temp dir
//!
//! The factory secret is provisioned at manufacture (file mode 0600); the
//! device credential the cloud issues on claim is stored under `--dir`.
//! `--site-listen` opens the site link (docs/devices/UPLINK.md): the site's
//! devices connect with Noise IK; `--site-key` is this gateway's private key
//! (hex, mode 0600) and `--site-allow` the site's `SERIAL HEXKEY` list.
//! Any other flag is refused (vigil_uplink::cli).

use vigil_uplink::cli::{self, Args};
use vigil_uplink::{service, CloudClient, Identity, Limits, Outbox, Policy, Uplinker};

fn check() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("vigil-uplink-check-{}", std::process::id()));
    let mut ob = Outbox::open(&dir, Limits::default()).map_err(|e| e.to_string())?;
    let body = vigil_contract::UplinkBody::Heartbeat { firmware: env!("CARGO_PKG_VERSION").into(), uptime_s: 0.0, os: std::env::consts::OS.into() };
    let seq = ob.enqueue("self-check", vigil_contract::MonoS::default(), service::now_ms(), body).map_err(|e| e.to_string())?;
    let batch = ob.batch(10, u64::MAX);
    if batch.len() != 1 || batch[0].seq != seq {
        return Err("outbox did not return the enqueued message".into());
    }
    ob.ack(&batch).map_err(|e| e.to_string())?;
    if ob.pending_len() != 0 {
        return Err("ack did not clear the outbox".into());
    }
    CloudClient::new("http://insecure.example.com").err().ok_or("plain http to a remote host was accepted")?;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    println!("check: OK");
    Ok(())
}

fn fail(m: String) -> ! {
    eprintln!("vigil-uplink: {m}");
    std::process::exit(2)
}

fn main() {
    let a = match cli::or_exit("vigil-uplink", cli::parse(&cli::args())) {
        Args::Check => {
            if let Err(e) = check() {
                eprintln!("check: FAIL: {e}");
                std::process::exit(1);
            }
            return;
        }
        Args::Run(run) => run,
    };
    // The serial is printed on the device and stored in the identity partition at manufacture.
    let serial = a.serial.read().unwrap_or_else(|e| fail(e.to_string()));
    let factory_secret = std::fs::read_to_string(&a.factory_secret_file)
        .unwrap_or_else(|e| fail(format!("{}: {e}", a.factory_secret_file.display())));
    let client = CloudClient::new(&a.cloud).unwrap_or_else(|e| fail(e));
    let outbox = Outbox::open(&a.dir.join("outbox"), Limits::default()).expect("outbox");
    let identity = Identity { serial, factory_secret: factory_secret.trim().to_string() };
    let uplinker = Uplinker::new(client, identity, Policy::default(), &a.dir).expect("uplinker");
    let site = a.site.map(|s| {
        let private = vigil_link::secure::load_private(&s.key).unwrap_or_else(|e| fail(format!("{}: {e}", s.key.display())));
        let text = std::fs::read_to_string(&s.allow).unwrap_or_else(|e| fail(format!("{}: {e}", s.allow.display())));
        let allow = vigil_link::site::parse_allow_list(&text).unwrap_or_else(|e| fail(format!("{}: {e}", s.allow.display())));
        service::SiteConfig { listen: s.listen, private, allow }
    });
    eprintln!("vigil-uplink: {} as {} ", a.cloud, service::SERVICE);
    if let Err(e) = service::run_with_site(outbox, uplinker, a.ns.as_deref(), site) {
        eprintln!("vigil-uplink: {e}");
        std::process::exit(1);
    }
}
