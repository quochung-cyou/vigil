//! The gateway's side of Vigil Cloud's device protocol
//! (vigil-contract `cloud.rs`, served by vigil-cloud `device.rs`):
//! - `POST /device/v1/bootstrap` with the factory identity (`X-Vigil-Serial`,
//!   `Authorization: Factory <secret>`) until a tenant has claimed the device;
//!   the reply carries the device credential once;
//! - `POST /device/v1/uplink` with `Authorization: Device <credential>` and an
//!   `UplinkBatch`; the reply is an `UplinkAck`.
//!
//! HTTPS uses rustls with the Mozilla root store (webpki-roots), so the
//! gateway trusts the same public CAs as a browser and nothing else.

use std::time::Duration;
use vigil_contract::{BootstrapReply, MapUpload, MapVersionView, UplinkAck, UplinkBatch};

/// Timeouts [D]: a site uplink is a broadband or LTE link; 5 s to connect and
/// 20 s for a whole batch round trip keep a stalled link from holding alarms.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub enum CallError {
    /// The cloud rejected the credential: re-run bootstrap.
    Unauthorized(String),
    /// The cloud refused the request as malformed or too large (do not resend as is).
    Rejected(u16, String),
    /// Network failure, timeout or 5xx: resend later.
    Transient(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Unauthorized(m) => write!(f, "unauthorized: {m}"),
            CallError::Rejected(c, m) => write!(f, "rejected ({c}): {m}"),
            CallError::Transient(m) => write!(f, "transient: {m}"),
        }
    }
}

impl std::error::Error for CallError {}

pub struct CloudClient {
    base: String,
    agent: ureq::Agent,
}

/// An HTTP `Date` (IMF-fixdate, e.g. "Thu, 12 Nov 2026 21:40:07 GMT") in ms since the Unix epoch.
pub fn date_ms(header: &str) -> Option<i64> {
    let t = httpdate::parse_http_date(header).ok()?;
    let d = t.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

fn classify(e: ureq::Error) -> CallError {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            match code {
                401 | 403 => CallError::Unauthorized(body),
                408 | 429 => CallError::Transient(format!("{code}: {body}")),
                c if c >= 500 => CallError::Transient(format!("{c}: {body}")),
                c => CallError::Rejected(c, body),
            }
        }
        ureq::Error::Transport(t) => CallError::Transient(t.to_string()),
    }
}

/// The cloud's origin as the client uses it (no trailing `/`), if it may be
/// reached: over `https://`, or plain `http://` only on a loopback address
/// (local runs and tests). Pure, so the uplink's command line checks it too.
pub fn cloud_base(base: &str) -> Result<String, String> {
    let base = base.trim_end_matches('/').to_string();
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|p| base.starts_with(p));
    if !base.starts_with("https://") && !loopback {
        return Err(format!("{base}: the cloud must be reached over https (plain http only on loopback)"));
    }
    Ok(base)
}

impl CloudClient {
    /// `base` is the cloud's origin, e.g. `https://vigil-care-blue.vercel.app`
    /// ([`cloud_base`]: plain `http://` only on loopback).
    pub fn new(base: &str) -> Result<CloudClient, String> {
        let base = cloud_base(base)?;
        let agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout(REQUEST_TIMEOUT).build();
        Ok(CloudClient { base, agent })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn bootstrap(&self, serial: &str, factory_secret: &str) -> Result<BootstrapReply, CallError> {
        let resp = self
            .agent
            .post(&format!("{}/device/v1/bootstrap", self.base))
            .set("X-Vigil-Serial", serial)
            .set("Authorization", &format!("Factory {factory_secret}"))
            .call()
            .map_err(classify)?;
        resp.into_json::<BootstrapReply>().map_err(|e| CallError::Transient(format!("bootstrap reply: {e}")))
    }

    pub fn uplink(&self, credential: &str, batch: &UplinkBatch) -> Result<UplinkAck, CallError> {
        self.uplink_dated(credential, batch).map(|(ack, _)| ack)
    }

    /// `uplink`, with the cloud's clock from the answer's `Date` header (RFC 9110
    /// section 6.6.1, one-second resolution), ms since the Unix epoch, if it has one.
    pub fn uplink_dated(&self, credential: &str, batch: &UplinkBatch) -> Result<(UplinkAck, Option<i64>), CallError> {
        let resp = self
            .agent
            .post(&format!("{}/device/v1/uplink", self.base))
            .set("Authorization", &format!("Device {credential}"))
            .send_json(batch)
            .map_err(classify)?;
        let date = resp.header("Date").and_then(date_ms);
        let ack = resp.into_json::<UplinkAck>().map_err(|e| CallError::Transient(format!("uplink reply: {e}")))?;
        Ok((ack, date))
    }

    /// `POST /device/v1/maps`: a robot of this site's SiteMap; the cloud keeps it as a map version for review.
    pub fn upload_map(&self, credential: &str, map: &MapUpload) -> Result<MapVersionView, CallError> {
        let resp = self
            .agent
            .post(&format!("{}/device/v1/maps", self.base))
            .set("Authorization", &format!("Device {credential}"))
            .send_json(map)
            .map_err(classify)?;
        resp.into_json::<MapVersionView>().map_err(|e| CallError::Transient(format!("map reply: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_refused_except_on_loopback() {
        assert!(CloudClient::new("http://vigil.example.com").is_err());
        assert!(CloudClient::new("http://127.0.0.1:8080").is_ok());
        assert!(CloudClient::new("https://vigil-care-blue.vercel.app/").unwrap().base().ends_with(".app"));
    }
}
