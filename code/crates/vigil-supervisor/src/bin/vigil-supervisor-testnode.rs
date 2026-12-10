//! Test fixture for the supervisor's own tests: a process that serves a
//! service name like a Vigil node and can be made to hang.
//!
//! usage: vigil-supervisor-testnode --name NAME --ns DIR
//! While the file DIR/hang-NAME exists it stops replying (a hung receive loop).

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let name = get("--name").expect("--name");
    let ns = std::path::PathBuf::from(get("--ns").expect("--ns"));
    let mut server = vigil_ipc::Server::attach_in(&ns, &name)?;
    let hang = ns.join(format!("hang-{name}"));
    let mut buf = Vec::new();
    loop {
        let r = match server.receive(&mut buf) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => continue,
            Err(e) => return Err(e),
        };
        while hang.exists() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        server.reply(r, b"alive")?;
    }
}
