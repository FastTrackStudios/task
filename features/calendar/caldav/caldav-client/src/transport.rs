//! A [`Transport`] over a real connection: reqwest, rustls. It follows no
//! redirects (the client does, so it can leave the credentials behind when
//! one leaves the server) and keeps nothing between requests.

use std::time::Duration;

use caldav_wire::http::{Request, Response, Transport, TransportError};
use reqwest::{Client, Method, redirect::Policy};

pub struct ReqwestTransport {
    client: Client,
}

impl ReqwestTransport {
    /// # Errors
    ///
    /// [`TransportError`] when the TLS setup (the platform's certificates)
    /// can't be made.
    pub fn new() -> Result<ReqwestTransport, TransportError> {
        let client = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(60))
            .user_agent("caldav-client")
            .build()
            .map_err(|why| TransportError(why.without_url().to_string()))?;
        Ok(ReqwestTransport { client })
    }
}

fn failed(why: reqwest::Error) -> TransportError {
    // Without its URL: a URL can carry a token in its query.
    TransportError(why.without_url().to_string())
}

impl Transport for ReqwestTransport {
    async fn send(&self, request: Request) -> Result<Response, TransportError> {
        let method = Method::from_bytes(request.method.as_bytes())
            .map_err(|_| TransportError(format!("{} isn't an HTTP method", request.method)))?;
        let mut sending = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            sending = sending.header(name, value);
        }
        if !request.body.is_empty() {
            sending = sending.body(request.body);
        }
        let answer = sending.send().await.map_err(failed)?;
        let status = answer.status().as_u16();
        let headers = answer
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_string(), value.to_str().ok()?.to_string())))
            .collect();
        let body = answer.bytes().await.map_err(failed)?.to_vec();
        Ok(Response { status, headers, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_can_be_made_without_a_network() {
        assert!(ReqwestTransport::new().is_ok());
    }
}
