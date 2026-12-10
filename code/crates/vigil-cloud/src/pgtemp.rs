//! A private, throw-away Postgres cluster for tests and exports, made with
//! the installed server binaries (Ubuntu's postgresql package:
//! /usr/lib/postgresql/<major>/bin, or $VIGIL_PG_BIN). It listens on a free
//! loopback port, needs no root and is stopped and deleted when dropped.
//!
//! The service connects as `vigil`, a role that owns its database (and may
//! create roles, like a managed database's owner) but is no
//! superuser and cannot bypass row-level security, as in production.

use sqlx::postgres::PgConnection;
use sqlx::Connection;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct TempPostgres {
    bin: PathBuf,
    root: PathBuf,
    pub port: u16,
    /// Connection URL for the service role.
    pub url: String,
}

fn err(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg)
}

/// The newest installed Postgres server's bin directory.
pub fn find_bin() -> io::Result<PathBuf> {
    if let Ok(p) = std::env::var("VIGIL_PG_BIN") {
        return Ok(PathBuf::from(p));
    }
    let base = Path::new("/usr/lib/postgresql");
    let mut majors: Vec<(u32, PathBuf)> = std::fs::read_dir(base)
        .map_err(|e| err(format!("no Postgres server installed ({}: {e}); install postgresql or set VIGIL_PG_BIN", base.display())))?
        .filter_map(|d| d.ok())
        .filter_map(|d| d.file_name().to_str()?.parse::<u32>().ok().map(|v| (v, d.path().join("bin"))))
        .filter(|(_, p)| p.join("initdb").exists())
        .collect();
    majors.sort();
    majors.pop().map(|(_, p)| p).ok_or_else(|| err(format!("no initdb under {}", base.display())))
}

fn run(cmd: &mut Command, what: &str) -> io::Result<()> {
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(err(format!(
            "{what} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// The server is started at most this many times, each on a new free port,
/// when it cannot bind the port it was given: the port is chosen free, but
/// another process can take it before the server binds it [D].
pub const START_TRIES: usize = 3;
/// Lines of server.log an error quotes.
const LOG_TAIL_LINES: usize = 20;

/// A loopback port free now.
fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// The last `n` lines of `text`.
fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// The server's log says it could not listen on its port.
fn bind_failed(log: &str) -> bool {
    log.contains("could not bind") || log.contains("Address already in use")
}

impl TempPostgres {
    /// Create and start a cluster in a new directory under `parent`.
    pub async fn start(parent: &Path) -> io::Result<TempPostgres> {
        Self::start_on(parent, None).await
    }

    /// `start`, its first try on `first` when given (a test holds that port
    /// to make the server's bind fail): a start that fails to bind its port
    /// is tried again on a new free port, `START_TRIES` times in all; any
    /// other failure, or the last, is an error that quotes server.log's tail.
    pub async fn start_on(parent: &Path, first: Option<u16>) -> io::Result<TempPostgres> {
        let bin = find_bin()?;
        std::fs::create_dir_all(parent)?;
        let root = parent.join(format!("pg-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        if root.exists() {
            return Err(err(format!("{} already exists", root.display())));
        }
        std::fs::create_dir_all(&root)?;
        // From here on, dropping `pg` stops the server (if it started) and removes the directory.
        let mut pg = TempPostgres { bin, root, port: 0, url: String::new() };
        let data = pg.root.join("data");
        run(
            Command::new(pg.bin.join("initdb"))
                .arg("-D")
                .arg(&data)
                .args(["-U", "postgres_admin", "--auth=trust", "-E", "UTF8", "--locale=C", "--no-sync", "--no-instructions"]),
            "initdb",
        )?;
        let log = pg.root.join("server.log");
        let mut port = match first {
            Some(p) => p,
            None => free_port()?,
        };
        for attempt in 1..=START_TRIES {
            // TCP on loopback only: no Unix socket (a socket path under a deep
            // build directory exceeds the 107-byte limit).
            let opts = format!(
                "-p {port} -c unix_socket_directories='' -c listen_addresses=127.0.0.1 -c fsync=off -c synchronous_commit=off -c full_page_writes=off"
            );
            let before = std::fs::read_to_string(&log).map(|t| t.len()).unwrap_or(0);
            let started = run(
                Command::new(pg.bin.join("pg_ctl"))
                    .arg("-D")
                    .arg(&data)
                    .args(["-o", &opts, "-l"])
                    .arg(&log)
                    .args(["-w", "start"]),
                "pg_ctl start",
            );
            let Err(e) = started else { break };
            // This try's own lines (pg_ctl -l appends).
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let this_try = text.get(before..).unwrap_or(&text);
            if !bind_failed(this_try) || attempt == START_TRIES {
                return Err(err(format!(
                    "{e} (try {attempt} of {START_TRIES}, port {port}); server.log's tail:\n{}",
                    tail(&text, LOG_TAIL_LINES)
                )));
            }
            port = free_port()?;
        }
        pg.port = port;
        pg.url = format!("postgres://vigil:vigil@127.0.0.1:{port}/vigil");
        let admin_url = format!("postgres://postgres_admin@127.0.0.1:{port}/postgres");
        let mut admin = PgConnection::connect(&admin_url).await.map_err(|e| err(format!("connect: {e}")))?;
        for sql in [
            // Like a managed database's owner (Neon): may create roles, may not bypass row-level security.
            "create role vigil login password 'vigil' nosuperuser nobypassrls createrole nocreatedb",
            "create database vigil owner vigil",
        ] {
            sqlx::query(sql).execute(&mut admin).await.map_err(|e| err(format!("{sql}: {e}")))?;
        }
        Ok(pg)
    }

    fn stop(&self) {
        let _ = Command::new(self.bin.join("pg_ctl"))
            .arg("-D")
            .arg(self.root.join("data"))
            .args(["-m", "immediate", "-w", "stop"])
            .output();
    }
}

impl Drop for TempPostgres {
    fn drop(&mut self) {
        self.stop();
        // The cluster's own directory, created by start().
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A start whose port is taken (a listener held here, as another process
    /// can take a port between its choice and the server's bind) is tried
    /// again on a new free port, and the cluster then serves the service role.
    #[tokio::test]
    async fn a_start_whose_port_is_taken_is_tried_again_on_a_new_port() {
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = held.local_addr().unwrap().port();
        let parent = std::env::temp_dir().join(format!("vigil-pgtemp-retry-{}", std::process::id()));
        let pg = TempPostgres::start_on(&parent, Some(taken)).await.expect("started on a later try");
        assert_ne!(pg.port, taken);
        let log = std::fs::read_to_string(pg.root.join("server.log")).unwrap();
        assert!(bind_failed(&log), "the first try's failed bind is in server.log:\n{log}");
        let mut c = PgConnection::connect(&pg.url).await.expect("the service role connects");
        let one: i32 = sqlx::query_scalar("select 1").fetch_one(&mut c).await.unwrap();
        assert_eq!(one, 1);
        drop(held);
    }

    #[test]
    fn an_error_quotes_the_logs_tail_and_tells_a_failed_bind() {
        let text = (1..=30).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let t = tail(&text, LOG_TAIL_LINES);
        assert!(t.starts_with("line 11\n") && t.ends_with("line 30"), "{t}");
        assert_eq!(tail("one\ntwo", LOG_TAIL_LINES), "one\ntwo");
        assert!(bind_failed("LOG:  could not bind IPv4 address \"127.0.0.1\": Address already in use"));
        assert!(!bind_failed("FATAL:  data directory \"/x\" has wrong ownership"));
    }
}
