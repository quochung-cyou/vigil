//! TCP keepalive on the host↔gateway link. The gateway serves one host
//! connection at a time, so a connection whose far end vanished without a FIN
//! or RST (a half-open link) would keep a reconnecting host waiting in the
//! accept queue until the kernel gave up on it, hours by default. With
//! keepalive both ends notice a dead link within `IDLE_S + PROBES * INTERVAL_S`
//! seconds, and TcpBus's reconnect (exactly once, `HostReq::Once`) takes over.
//!
//! Timings [D]: probes after 60 s without traffic, every 10 s, the link dropped
//! after 6 unanswered probes: 120 s.
//!
//! Constants: Linux from libc. QNX 8.0 (io-sock) from the SDP's own headers,
//! ~/qnx800/target/qnx/usr/include: sys/socket.h:203 SO_KEEPALIVE 0x0008 and
//! :292 SOL_SOCKET 0xffff (both as libc has them), netinet/in.h:52 IPPROTO_TCP 6,
//! netinet/tcp.h:215-217 TCP_KEEPIDLE 256, TCP_KEEPINTVL 512, TCP_KEEPCNT 1024.
//! libc 0.2.191 does not define the three TCP_KEEP* options for QNX.

use std::io;
use std::net::TcpStream;
use std::os::fd::AsRawFd;

/// Seconds without traffic before the first probe [D].
pub const IDLE_S: i32 = 60;
/// Seconds between probes [D].
pub const INTERVAL_S: i32 = 10;
/// Unanswered probes before the link is dropped [D].
pub const PROBES: i32 = 6;

#[cfg(any(target_os = "nto", target_os = "qnx"))]
mod opt {
    pub const TCP_KEEPIDLE: libc::c_int = 256;
    pub const TCP_KEEPINTVL: libc::c_int = 512;
    pub const TCP_KEEPCNT: libc::c_int = 1024;
}
#[cfg(not(any(target_os = "nto", target_os = "qnx")))]
mod opt {
    pub use libc::{TCP_KEEPCNT, TCP_KEEPIDLE, TCP_KEEPINTVL};
}

fn set(stream: &TcpStream, level: libc::c_int, name: libc::c_int, value: libc::c_int) -> io::Result<()> {
    // SAFETY: a valid socket fd, a pointer to a live c_int and its size.
    let r = unsafe {
        libc::setsockopt(
            stream.as_raw_fd(),
            level,
            name,
            (&value as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn get(stream: &TcpStream, level: libc::c_int, name: libc::c_int) -> io::Result<libc::c_int> {
    let mut value: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: a valid socket fd, a pointer to a live c_int and its size.
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), level, name, (&mut value as *mut libc::c_int).cast(), &mut len) };
    if r == 0 {
        Ok(value)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Turn keepalive on with the timings above.
pub fn enable(stream: &TcpStream) -> io::Result<()> {
    set(stream, libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1)?;
    set(stream, libc::IPPROTO_TCP, opt::TCP_KEEPIDLE, IDLE_S)?;
    set(stream, libc::IPPROTO_TCP, opt::TCP_KEEPINTVL, INTERVAL_S)?;
    set(stream, libc::IPPROTO_TCP, opt::TCP_KEEPCNT, PROBES)
}

/// Turn keepalive on, or say on stderr why not. A socket that refuses an
/// option still carries the link; it only loses the early half-open detection.
pub fn enable_or_warn(stream: &TcpStream, who: &str) {
    if let Err(e) = enable(stream) {
        eprintln!("{who}: TCP keepalive not set ({e}); a half-open link is noticed only by the kernel's own timeout");
    }
}

/// (on, idle s, interval s, probes) as the socket reports them.
pub fn read(stream: &TcpStream) -> io::Result<(bool, i32, i32, i32)> {
    Ok((
        get(stream, libc::SOL_SOCKET, libc::SO_KEEPALIVE)? != 0,
        get(stream, libc::IPPROTO_TCP, opt::TCP_KEEPIDLE)?,
        get(stream, libc::IPPROTO_TCP, opt::TCP_KEEPINTVL)?,
        get(stream, libc::IPPROTO_TCP, opt::TCP_KEEPCNT)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn both_ends_of_a_link_report_the_timings() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        assert_eq!(read(&client).unwrap().0, false, "off by default");
        for s in [&client, &server] {
            enable(s).unwrap();
            assert_eq!(read(s).unwrap(), (true, IDLE_S, INTERVAL_S, PROBES));
        }
        assert_eq!(IDLE_S + PROBES * INTERVAL_S, 120, "a dead link is noticed within two minutes");
    }
}
