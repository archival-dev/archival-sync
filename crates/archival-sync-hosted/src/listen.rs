//! Word from the service over a socket a machine holds open: that a plan its folders sync under
//! has changed.

use crate::{unavailable, Error, Service};
use futures_util::{SinkExt, StreamExt};
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::{header::AUTHORIZATION, HeaderValue, StatusCode},
        Error as SocketError, Message,
    },
    Connector,
};

/// Must match what the service sends.
const PLAN_CHANGED: &str = "plan";
/// How often the socket is pinged, so an idle one stays open and a dead one is noticed.
const PING: Duration = Duration::from_secs(30);
/// How long the socket may go unheard, pongs included, before it is given up for dead.
const SILENT: Duration = Duration::from_secs(75);

/// What the service said.
pub enum Heard {
    /// The socket is open; anything said while it was not has been missed.
    Opened,
    PlanChanged,
}

/// How listening ended.
#[derive(Debug)]
pub enum Stopped {
    /// The service refused the device, or has nothing to say, and would again.
    Refused,
    /// The socket closed or failed; listening again may work.
    Lost(Error),
}

impl Service {
    /// Tells `heard` what the service says to the device holding `token`, until the socket closes.
    pub async fn listen(&self, token: &str, mut heard: impl FnMut(Heard) + Send) -> Stopped {
        let url = format!("{}/api/events", self.base().replacen("http", "ws", 1));
        let mut request = match url.into_client_request() {
            Ok(request) => request,
            Err(error) => return Stopped::Lost(unavailable(error)),
        };
        match HeaderValue::from_str(&format!("Bearer {token}")) {
            Ok(bearer) => request.headers_mut().insert(AUTHORIZATION, bearer),
            Err(error) => return Stopped::Lost(unavailable(error)),
        };
        let tls = match tls() {
            Ok(tls) => tls,
            Err(error) => return Stopped::Lost(error),
        };
        let socket = match connect_async_tls_with_config(request, None, false, Some(tls)).await {
            Ok((socket, _)) => socket,
            Err(SocketError::Http(response))
                if matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
                ) =>
            {
                return Stopped::Refused
            }
            Err(error) => return Stopped::Lost(unavailable(error)),
        };
        heard(Heard::Opened);
        let (mut sink, mut stream) = socket.split();
        let mut ping = tokio::time::interval(PING);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last = Instant::now();
        loop {
            tokio::select! {
                message = stream.next() => match message {
                    Some(Ok(message)) => {
                        last = Instant::now();
                        if matches!(&message, Message::Text(text) if text.as_str() == PLAN_CHANGED) {
                            heard(Heard::PlanChanged);
                        }
                    }
                    Some(Err(error)) => return Stopped::Lost(unavailable(error)),
                    None => return Stopped::Lost(Error("the service closed the socket".into())),
                },
                _ = ping.tick() => {
                    if last.elapsed() > SILENT {
                        return Stopped::Lost(Error("the socket went silent".into()));
                    }
                    if let Err(error) = sink.send(Message::Ping(Default::default())).await {
                        return Stopped::Lost(unavailable(error));
                    }
                }
            }
        }
    }
}

/// TLS as the rest of the service is reached with: the platform's own certificate checks.
fn tls() -> Result<Connector, Error> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(unavailable)?
        .with_platform_verifier()
        .map_err(unavailable)?
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(config)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::AsyncWriteExt, net::TcpListener};
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    #[tokio::test]
    async fn hears_plan_changes_until_closed_or_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = Service::new(&format!("http://{}", listener.local_addr().unwrap()));
        let serving = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let check = |request: &Request, response: Response| {
                assert_eq!(request.uri().path(), "/api/events");
                assert_eq!(request.headers()[AUTHORIZATION], "Bearer token");
                Ok(response)
            };
            let mut socket = tokio_tungstenite::accept_hdr_async(stream, check)
                .await
                .unwrap();
            socket.send(Message::text(PLAN_CHANGED)).await.unwrap();
            socket.send(Message::text("other")).await.unwrap();
            socket.close(None).await.unwrap();
            let (mut refused, _) = listener.accept().await.unwrap();
            refused
                .write_all(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        let mut heard = Vec::new();
        let stopped = service.listen("token", |said| heard.push(said)).await;
        assert!(matches!(stopped, Stopped::Lost(_)));
        assert!(matches!(heard[..], [Heard::Opened, Heard::PlanChanged]));
        let refused = service.listen("token", |_| {}).await;
        assert!(matches!(refused, Stopped::Refused));
        serving.await.unwrap();
    }
}
