//! HTTPS, with a certificate nobody vouches for.
//!
//! It is good for `localhost` until 2126, and came with its key from
//!
//! ```sh
//! openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
//!     -days 36500 -subj /CN=kadro-origin \
//!     -addext subjectAltName=DNS:localhost,IP:127.0.0.1
//! ```

use std::{io, sync::Arc};

use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, crypto::ring, pki_types::PrivatePkcs8KeyDer},
    server::TlsStream,
};

pub(crate) async fn accept<S>(socket: S) -> io::Result<TlsStream<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let certificate = include_bytes!("secure/certificate.der").as_slice();
    let key = include_bytes!("secure/key.der").as_slice();
    // Deprecated for want of post-quantum algorithms: Kadro has them not either.
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|builder| builder.with_no_client_auth())
        .and_then(|builder| {
            let key = PrivatePkcs8KeyDer::from(key);
            builder.with_single_cert(vec![certificate.into()], key.into())
        });
    let config = config.map_err(io::Error::other)?;
    TlsAcceptor::from(Arc::new(config)).accept(socket).await
}
