//! QNX backend: native message passing via the C shim in `qnx/vigil_qnx_ipc.c`.
//! Compiled only for QNX targets (build cfg `vigil_qnx`: target_os "nto" or "qnx"); the shim is built by qcc.

use crate::codec::{check_header, header, HEADER_LEN, MAX_MSG};
use std::ffi::{c_int, c_long, c_void, CString};
use std::io;
use std::path::Path;

extern "C" {
    fn vq_attach(name: *const std::ffi::c_char) -> *mut c_void;
    fn vq_detach(att: *mut c_void) -> c_int;
    fn vq_receive(
        att: *mut c_void,
        buf: *mut c_void,
        cap: usize,
        len: *mut usize,
        total: *mut usize,
    ) -> i64;
    fn vq_reply(rcvid: i64, buf: *const c_void, len: usize) -> c_int;
    fn vq_reject(rcvid: i64) -> c_int;
    fn vq_open(name: *const std::ffi::c_char) -> c_int;
    fn vq_close(coid: c_int) -> c_int;
    fn vq_send(coid: c_int, s: *const c_void, slen: usize, r: *mut c_void, rcap: usize) -> c_long;
}

#[derive(Debug)]
pub struct ReceiptInner {
    rcvid: i64,
}

pub struct ServerInner {
    att: *mut c_void,
    buf: Vec<u8>,
}

// The attachment is only used from the thread that owns the server.
unsafe impl Send for ServerInner {}

impl ServerInner {
    pub fn attach(name: &str, _dir: Option<&Path>) -> io::Result<Self> {
        let c = CString::new(name).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let att = unsafe { vq_attach(c.as_ptr()) };
        if att.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(ServerInner {
            att,
            buf: vec![0u8; MAX_MSG],
        })
    }

    pub fn receive(&mut self, out: &mut Vec<u8>) -> io::Result<ReceiptInner> {
        let (mut len, mut total) = (0usize, 0usize);
        let rcvid = unsafe {
            vq_receive(
                self.att,
                self.buf.as_mut_ptr().cast(),
                self.buf.len(),
                &mut len,
                &mut total,
            )
        };
        if rcvid < 0 {
            return Err(io::Error::last_os_error());
        }
        // The shim already rejected oversize sends with EMSGSIZE.
        debug_assert!(total <= len);
        let body = match check_header(&self.buf[..len]) {
            Ok(body) => body,
            Err(e) => {
                // Not one of our messages: unblock the sender (EBADMSG) instead of leaving it
                // REPLY-blocked forever.
                unsafe { vq_reject(rcvid) };
                return Err(e);
            }
        };
        out.clear();
        out.extend_from_slice(body);
        Ok(ReceiptInner { rcvid })
    }

    pub fn reply(&mut self, r: ReceiptInner, payload: &[u8]) -> io::Result<()> {
        let mut msg = Vec::with_capacity(HEADER_LEN + payload.len());
        msg.extend_from_slice(&header());
        msg.extend_from_slice(payload);
        if unsafe { vq_reply(r.rcvid, msg.as_ptr().cast(), msg.len()) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for ServerInner {
    fn drop(&mut self) {
        unsafe { vq_detach(self.att) };
    }
}

pub struct ClientInner {
    coid: c_int,
    buf: Vec<u8>,
}

impl ClientInner {
    pub fn open(name: &str, _dir: Option<&Path>) -> io::Result<Self> {
        let c = CString::new(name).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let coid = unsafe { vq_open(c.as_ptr()) };
        if coid == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(ClientInner {
            coid,
            buf: vec![0u8; MAX_MSG],
        })
    }

    pub fn send(&mut self, payload: &[u8], reply: &mut Vec<u8>) -> io::Result<()> {
        let mut msg = Vec::with_capacity(HEADER_LEN + payload.len());
        msg.extend_from_slice(&header());
        msg.extend_from_slice(payload);
        let n = unsafe {
            vq_send(
                self.coid,
                msg.as_ptr().cast(),
                msg.len(),
                self.buf.as_mut_ptr().cast(),
                self.buf.len(),
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        reply.clear();
        reply.extend_from_slice(check_header(&self.buf[..n as usize])?);
        Ok(())
    }
}

impl Drop for ClientInner {
    fn drop(&mut self) {
        unsafe { vq_close(self.coid) };
    }
}
