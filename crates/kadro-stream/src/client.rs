//! The HTTP client, made anew when its connections have died.
//!
//! It speaks HTTP/1.1, whatever else a server offers. There every request under
//! way has a connection to itself, and a film comes over several at once: more
//! than the line gives to one, and when a packet is lost only one of them waits
//! for it. With HTTP/2 all requests share one, and what the server has sent
//! already for a place nobody wants any more comes before anything else.
//!
//! When a network is left for another, connections die without a word. The next
//! request would take one of those that are kept for it, and wait again.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::{StreamExt, stream, stream::BoxStream};
use reqwest::Response;

use crate::{Error, Result};

/// No answer for this long counts as none at all.
const PATIENCE: Duration = Duration::from_secs(15);
const CONNECT: Duration = Duration::from_secs(10);
/// Nobody gives a request up sooner because nothing comes.
const SILENT: Duration = Duration::from_secs(1);

/// What servers see. Nothing about the user or their machine.
const USER_AGENT: &str = concat!("Kadro/", env!("CARGO_PKG_VERSION"));

pub(crate) struct Client {
    tls: rustls::ClientConfig,
    /// The one in use, and how many there were before it.
    now: Mutex<(u32, reqwest::Client)>,
}

impl Client {
    pub fn new(any_certificate: bool) -> Result<Arc<Self>> {
        let tls = tls(any_certificate)?;
        let now = Mutex::new((0, build(&tls)?));
        Ok(Arc::new(Client { tls, now }))
    }

    /// For one request.
    pub fn exchange(self: &Arc<Self>) -> Exchange {
        let (number, http) = self.now.lock().unwrap().clone();
        Exchange {
            http,
            number,
            alive: Instant::now(),
            done: false,
            client: self.clone(),
        }
    }

    /// Uses none of the connections any more that were there for `number`.
    /// Requests under way go on.
    fn renew(&self, number: u32) {
        let mut now = self.now.lock().unwrap();
        if now.0 == number
            && let Ok(http) = build(&self.tls)
        {
            *now = (number + 1, http);
        }
    }
}

fn build(tls: &rustls::ClientConfig) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls.clone())
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT)
        .read_timeout(PATIENCE)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_nodelay(true)
        .build()
        .map_err(Error::from)
}

/// A request, from before it is sent until all of the answer is here.
pub(crate) struct Exchange {
    http: reqwest::Client,
    number: u32,
    /// When the last sign of life came.
    alive: Instant,
    /// Nothing is to come any more.
    done: bool,
    client: Arc<Client>,
}

impl Exchange {
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The server answers.
    pub fn answer(mut self, response: Response) -> Answer {
        self.alive = Instant::now();
        Answer {
            response,
            exchange: self,
        }
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        if !self.done && self.alive.elapsed() > SILENT {
            self.client.renew(self.number);
        }
    }
}

/// What a server answers.
pub(crate) struct Answer {
    response: Response,
    exchange: Exchange,
}

impl Answer {
    pub fn head(&self) -> &Response {
        &self.response
    }

    /// The next part of its body.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>> {
        let data = self.response.chunk().await?;
        self.exchange.alive = Instant::now();
        self.exchange.done = data.is_none();
        Ok(data)
    }

    pub fn body(self) -> BoxStream<'static, Result<Bytes>> {
        let parts = stream::unfold(Some(self), |answer| async {
            let mut answer = answer?;
            let data = answer.chunk().await.transpose()?;
            let next = data.is_ok().then_some(answer);
            Some((data, next))
        });
        parts.boxed()
    }
}

fn tls(any_certificate: bool) -> Result<rustls::ClientConfig> {
    // Deprecated for want of post-quantum algorithms. The provider that has
    // them needs a C++ toolchain and CMake for every mobile target.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let broken = |error: rustls::Error| Error::Certificate(error.to_string());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(broken)?;
    let mut config = if any_certificate {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth()
    } else {
        #[cfg(not(target_os = "android"))]
        {
            let verifier = rustls_platform_verifier::Verifier::new(provider).map_err(broken)?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth()
        }
        #[cfg(target_os = "android")]
        {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            builder.with_root_certificates(roots).with_no_client_auth()
        }
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// Takes any certificate, but still has the server prove it holds its key.
#[derive(Debug)]
struct AnyCertificate(Arc<rustls::crypto::CryptoProvider>);

mod any_certificate {
    use rustls::{
        DigitallySignedStruct, Error, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{verify_tls12_signature, verify_tls13_signature},
        pki_types::{CertificateDer, ServerName, UnixTime},
    };

    impl ServerCertVerifier for super::AnyCertificate {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let schemes = &self.0.signature_verification_algorithms;
            verify_tls12_signature(message, certificate, signed, schemes)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let schemes = &self.0.signature_verification_algorithms;
            verify_tls13_signature(message, certificate, signed, schemes)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }
}
