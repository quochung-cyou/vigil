//! The receiver LaunchPad's UART on the Room Compute Unit: RP1 UART2,
//! `/dev/ser3` on QNX (vigil_hw::room's wiring), 115200 baud, 8 data bits,
//! no parity, 1 stop bit, no flow control, raw bytes.
//!
//! The termios flags are set one by one (POSIX.1-2017 <termios.h>) rather
//! than with cfmakeraw, which is not POSIX, so the same code serves QNX's
//! devc-ser driver and a Linux tty (the tests use a pseudo-terminal).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;

/// Open `path` as the modem link: raw, 115200 8N1, reads block until at least one byte.
pub fn open(path: &Path) -> io::Result<File> {
    let f = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(path)?;
    configure(&f)?;
    Ok(f)
}

/// Put an open tty into the modem link's mode.
pub fn configure(f: &File) -> io::Result<()> {
    let fd = f.as_raw_fd();
    // SAFETY: tcgetattr/tcsetattr/cfset*speed on a valid descriptor and a zeroed termios.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) != 0 {
            return Err(io::Error::last_os_error());
        }
        t.c_iflag &= !(libc::IGNBRK | libc::BRKINT | libc::PARMRK | libc::ISTRIP | libc::INLCR | libc::IGNCR | libc::ICRNL | libc::IXON | libc::IXOFF);
        t.c_oflag &= !libc::OPOST;
        t.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
        t.c_cflag &= !(libc::CSIZE | libc::PARENB | libc::CSTOPB);
        t.c_cflag |= libc::CS8 | libc::CREAD | libc::CLOCAL;
        t.c_cc[libc::VMIN] = 1;
        t.c_cc[libc::VTIME] = 0;
        if libc::cfsetispeed(&mut t, libc::B115200) != 0 || libc::cfsetospeed(&mut t, libc::B115200) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
            return Err(io::Error::last_os_error());
        }
        libc::tcflush(fd, libc::TCIOFLUSH);
    }
    Ok(())
}

/// Seconds on the monotonic clock (since boot on QNX and Linux): the time base the
/// bridge gives the receiver for frames and supervision ticks alike.
pub fn monotonic_s() -> f64 {
    // SAFETY: clock_gettime with a valid clock id and an out-pointer to a zeroed timespec.
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::io::FromRawFd;

    #[test]
    fn a_pseudo_terminal_carries_every_byte_value_unchanged() {
        let (mut master, mut slave) = (0, 0);
        // SAFETY: openpty with out-pointers; null name, termios and winsize are allowed.
        let r = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
        assert_eq!(r, 0, "openpty");
        // SAFETY: openpty returned two fresh descriptors we now own.
        let (mut m, s) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
        configure(&s).unwrap();
        let all: Vec<u8> = (0..=255u8).collect();
        m.write_all(&all).unwrap();
        let mut got = vec![0u8; all.len()];
        let mut s = s;
        s.read_exact(&mut got).unwrap();
        assert_eq!(got, all, "raw mode: no CR/LF mapping, no flow-control bytes eaten");
    }
}
