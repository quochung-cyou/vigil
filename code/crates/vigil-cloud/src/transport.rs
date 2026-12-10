//! How a client of the API reaches it: through the router in this process
//! (the export, the tests) or over HTTP (the Demo bridge against a running
//! service). The same requests either way.

use axum::body::Body;
use axum::http::{Method, Request};
use axum::Router;
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use serde::Serialize;
use tower::ServiceExt;

pub enum Transport {
    InProcess(Router),
    Http { base: String, client: reqwest::Client },
}

/// A non-2xx reply.
#[derive(Debug)]
pub struct CallError {
    pub status: u16,
    pub body: String,
    pub what: String,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: HTTP {} {}", self.what, self.status, self.body)
    }
}

impl std::error::Error for CallError {}

impl Transport {
    pub fn http(base: &str) -> Self {
        Transport::Http { base: base.trim_end_matches('/').to_string(), client: reqwest::Client::new() }
    }

    /// One request; returns status and body bytes.
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>), CallError> {
        let what = format!("{method} {path}");
        match self {
            Transport::InProcess(router) => {
                let mut req = Request::builder().method(method).uri(path);
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                if body.is_some() {
                    req = req.header("content-type", "application/json");
                }
                let req = req
                    .body(body.map(Body::from).unwrap_or_else(Body::empty))
                    .map_err(|e| CallError { status: 0, body: e.to_string(), what: what.clone() })?;
                let rep = router.clone().oneshot(req).await.expect("router is infallible");
                let status = rep.status().as_u16();
                let bytes = rep
                    .into_body()
                    .collect()
                    .await
                    .map_err(|e| CallError { status, body: e.to_string(), what: what.clone() })?
                    .to_bytes()
                    .to_vec();
                Ok((status, bytes))
            }
            Transport::Http { base, client } => {
                let mut req = client.request(method, format!("{base}{path}"));
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                if let Some(b) = body {
                    req = req.header("content-type", "application/json").body(b);
                }
                let rep = req.send().await.map_err(|e| CallError { status: 0, body: e.to_string(), what: what.clone() })?;
                let status = rep.status().as_u16();
                let bytes = rep.bytes().await.map_err(|e| CallError { status, body: e.to_string(), what: what.clone() })?;
                Ok((status, bytes.to_vec()))
            }
        }
    }

    /// A JSON request expecting a 2xx JSON reply.
    pub async fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&impl Serialize>,
    ) -> Result<T, CallError> {
        let what = format!("{method} {path}");
        let bytes = body.map(|b| serde_json::to_vec(b).expect("serialisable request"));
        let (status, rep) = self.call(method, path, headers, bytes).await?;
        if !(200..300).contains(&status) {
            return Err(CallError { status, body: String::from_utf8_lossy(&rep).into_owned(), what });
        }
        serde_json::from_slice(&rep).map_err(|e| CallError { status, body: format!("reply is not the expected JSON: {e}"), what })
    }

    /// A 2xx reply's raw body.
    pub async fn bytes(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, CallError> {
        let what = format!("{method} {path}");
        let (status, rep) = self.call(method, path, headers, None).await?;
        if !(200..300).contains(&status) {
            return Err(CallError { status, body: String::from_utf8_lossy(&rep).into_owned(), what });
        }
        Ok(rep)
    }
}

/// `Authorization: Bearer <token>`.
pub fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

/// No request body.
pub const NO_BODY: Option<&()> = None;
