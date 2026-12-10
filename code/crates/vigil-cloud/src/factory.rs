//! The factory step: when a device is built it gets a serial, a factory
//! secret (kept in its secure storage) and a claim code (printed on its
//! label under a QR code). The registry keeps only their digests.

use crate::auth::hash_secret_async;
use crate::error::{ApiError, ApiResult};
use crate::ids::{claim_code, secret_token, sha256};
use crate::views::name;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use vigil_contract::DeviceKind;

/// What leaves the factory with the device (never stored by the cloud in clear).
#[derive(Clone, Debug)]
pub struct FactoryDevice {
    pub serial: String,
    pub kind: DeviceKind,
    pub model: String,
    pub factory_secret: String,
    pub claim_code: String,
}

/// [D] The website's public origin, printed in the label's pairing link
/// (`VIGIL_SITE_ORIGIN` at the factory overrides it). Before printing real
/// labels, use a domain the product owns: the link is on the device for its
/// life. The app's scanner accepts any origin and reads only serial, code
/// and kind, so a label survives a change of domain.
pub const DEFAULT_SITE_ORIGIN: &str = "https://vigil-care-blue.vercel.app";
pub const SITE_ORIGIN_ENV: &str = "VIGIL_SITE_ORIGIN";

impl FactoryDevice {
    /// The label's QR payload: a link a phone's camera opens straight into
    /// the pairing step. The claim code is in the URL fragment, which
    /// browsers never send to a server; it is single-use (and five wrong
    /// codes lock the device).
    pub fn qr_payload(&self, origin: &str) -> String {
        format!(
            "{}/#/pair?serial={}&code={}&kind={}",
            origin.trim_end_matches('/'),
            self.serial,
            self.claim_code,
            name(&self.kind)
        )
    }
}

pub fn valid_serial(serial: &str) -> bool {
    (4..=32).contains(&serial.len()) && serial.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
}

pub async fn register(
    pool: &PgPool,
    serial: &str,
    kind: DeviceKind,
    model: &str,
    now: DateTime<Utc>,
) -> ApiResult<FactoryDevice> {
    if !valid_serial(serial) {
        return Err(ApiError::bad_request(format!("serial {serial:?}: 4-32 of A-Z, 0-9, '-'")));
    }
    let device = FactoryDevice {
        serial: serial.to_string(),
        kind,
        model: model.to_string(),
        factory_secret: secret_token(),
        claim_code: claim_code(),
    };
    let code_hash = hash_secret_async(device.claim_code.clone()).await;
    sqlx::query(
        "insert into device_registry (serial, kind, model, factory_secret_sha256, claim_code_hash, manufactured_at) \
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(serial)
    .bind(name(&kind))
    .bind(model)
    .bind(&sha256(device.factory_secret.as_bytes())[..])
    .bind(code_hash)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_are_upper_case_alphanumeric_with_dashes() {
        assert!(valid_serial("VRN-D0001"));
        assert!(!valid_serial("vrn-1"));
        assert!(!valid_serial("ABC"));
        assert!(!valid_serial("VRN D1"));
    }

    /// The pinned pairing link: web/src/pages/onboarding/claimQr.test.ts asserts the same string.
    #[test]
    fn the_label_links_into_the_pairing_step() {
        let d = FactoryDevice {
            serial: "VRN-D0001".into(),
            kind: DeviceKind::RoomNode,
            model: "room node".into(),
            factory_secret: "never printed".into(),
            claim_code: "ABCD-EFGH-JKMN-PQRS".into(),
        };
        let want = "https://vigil-care-blue.vercel.app/#/pair?serial=VRN-D0001&code=ABCD-EFGH-JKMN-PQRS&kind=RoomNode";
        assert_eq!(d.qr_payload(DEFAULT_SITE_ORIGIN), want);
        assert_eq!(d.qr_payload("https://vigil-care-blue.vercel.app/"), want, "a trailing slash is not doubled");
        assert!(!d.qr_payload(DEFAULT_SITE_ORIGIN).contains("never printed"));
    }
}
