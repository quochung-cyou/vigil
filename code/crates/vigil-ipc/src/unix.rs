//! Linux backend: Unix stream sockets with QNX send/receive/reply semantics.
//!
//! One reader thread per client connection forwards framed messages into a
//! single queue, so `receive` sees every client like a QNX channel does.
//! Frames: u32 little-endian length, then the message (header + payload).

use crate::codec::{check_header, header, HEADER_LEN, MAX_MSG};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug)]
pub struct ReceiptInner {
    client: u64,
}

type Clients = Arc<Mutex<HashMap<u64, UnixStream>>>;

pub struct ServerInner {
    rx: Receiver<(u64, Vec<u8>)>,
    clients: Clients,
    path: PathBuf,
}

fn socket_path(name: &str, dir: Option<&Path>) -> PathBuf {
    let base = match dir {
        Some(d) => d.to_path_buf(),
        None => std::env::var_os("VIGIL_IPC_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("vigil-ipc")),
    };
    base.join(format!("{}.sock", name.replace('/', "_")))
}

fn read_frame(s: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_MSG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut buf = vec![0u8; n];
    s.read_exact(&mut buf)?;
    Ok(buf)
}

fn write_frame(s: &mut UnixStream, payload: &[u8]) -> io::Result<()> {
    let n = (HEADER_LEN + payload.len()) as u32;
    s.write_all(&n.to_le_bytes())?;
    s.write_all(&header())?;
    s.write_all(payload)
}

impl ServerInner {
    pub fn attach(name: &str, dir: Option<&Path>) -> io::Result<Self> {
        let path = socket_path(name, dir);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if path.exists() {
            // A socket left by a previous run; only one server may own a name.
            match UnixStream::connect(&path) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("{name} already attached"),
                    ))
                }
                Err(_) => std::fs::remove_file(&path)?,
            }
        }
        let listener = UnixListener::bind(&path)?;
        let (tx, rx) = channel();
        let clients: Clients = Arc::new(Mutex::new(HashMap::new()));
        let cl = clients.clone();
        thread::spawn(move || accept_loop(listener, tx, cl));
        Ok(ServerInner { rx, clients, path })
    }

    pub fn receive(&mut self, buf: &mut Vec<u8>) -> io::Result<ReceiptInner> {
        let (client, msg) = self
            .rx
            .recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "server channel closed"))?;
        buf.clear();
        buf.extend_from_slice(check_header(&msg)?);
        Ok(ReceiptInner { client })
    }

    pub fn reply(&mut self, r: ReceiptInner, payload: &[u8]) -> io::Result<()> {
        let mut map = self.clients.lock().expect("clients lock");
        let s = map
            .get_mut(&r.client)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "client gone"))?;
        write_frame(s, payload)
    }
}

impl Drop for ServerInner {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn accept_loop(listener: UnixListener, tx: Sender<(u64, Vec<u8>)>, clients: Clients) {
    let mut next_id = 1u64;
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let id = next_id;
        next_id += 1;
        let Ok(writer) = stream.try_clone() else {
            continue;
        };
        clients.lock().expect("clients lock").insert(id, writer);
        let tx = tx.clone();
        let cl = clients.clone();
        thread::spawn(move || {
            let mut s = stream;
            while let Ok(msg) = read_frame(&mut s) {
                if tx.send((id, msg)).is_err() {
                    break;
                }
            }
            cl.lock().expect("clients lock").remove(&id);
        });
    }
}

pub struct ClientInner {
    stream: UnixStream,
}

impl ClientInner {
    pub fn open(name: &str, dir: Option<&Path>) -> io::Result<Self> {
        Ok(ClientInner {
            stream: UnixStream::connect(socket_path(name, dir))?,
        })
    }

    pub fn send(&mut self, payload: &[u8], reply: &mut Vec<u8>) -> io::Result<()> {
        write_frame(&mut self.stream, payload)?;
        let msg = read_frame(&mut self.stream)?;
        reply.clear();
        reply.extend_from_slice(check_header(&msg)?);
        Ok(())
    }
}
