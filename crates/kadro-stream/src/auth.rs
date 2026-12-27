//! Logging in to a server: HTTP's Basic and Digest schemes.

use std::sync::Mutex;

use base64::{Engine, engine::general_purpose::STANDARD};
use md5::{Digest as _, Md5};
use sha2::Sha256;

/// A user name and password, and what the server said about using them.
pub struct Login {
    user: String,
    password: String,
    scheme: Mutex<Scheme>,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Scheme {
    /// The server has not said yet.
    #[default]
    Unknown,
    Basic,
    Digest(Challenge, u32),
}

/// What a Digest server asks the answer to be made from (RFC 7616).
#[derive(Clone, Debug, PartialEq)]
struct Challenge {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    /// The server takes `qop=auth`; older ones name none.
    auth: bool,
    hash: Hash,
    /// The session variant (`MD5-sess`).
    session: bool,
    /// The algorithm as the server wrote it, to be sent back.
    algorithm: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hash {
    Md5,
    Sha256,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login(…)")
    }
}

impl Login {
    pub fn new(user: impl Into<String>, password: impl Into<String>) -> Self {
        Login {
            user: user.into(),
            password: password.into(),
            scheme: Mutex::default(),
        }
    }

    /// The `Authorization` header for a request, when one can be made.
    ///
    /// Before the server has asked, the password goes along only where nobody
    /// can listen: over `http:` the server is asked first, as it may want
    /// Digest, which never sends it.
    pub fn header(&self, method: &str, uri: &str, encrypted: bool) -> Option<String> {
        match &mut *self.scheme.lock().unwrap() {
            Scheme::Unknown if encrypted => Some(self.basic()),
            Scheme::Unknown => None,
            Scheme::Basic => Some(self.basic()),
            Scheme::Digest(challenge, count) => {
                *count += 1;
                Some(challenge.answer(&self.user, &self.password, method, uri, *count, &nonce()))
            }
        }
    }

    /// Takes in the `WWW-Authenticate` headers of a refusal. Returns whether
    /// there is a new way to try.
    pub fn challenged<'a>(&self, headers: impl Iterator<Item = &'a str>) -> bool {
        let headers: Vec<&str> = headers.collect();
        let digest = headers
            .iter()
            .filter_map(|header| Challenge::parse(header))
            .max_by_key(|challenge| challenge.hash == Hash::Sha256);
        let basic = headers.iter().any(|h| {
            h.trim_start()
                .get(..5)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("basic"))
        });
        let mut scheme = self.scheme.lock().unwrap();
        let next = match digest {
            Some(challenge) => Scheme::Digest(challenge, 0),
            None if basic => Scheme::Basic,
            None => return false,
        };
        // The same question again means the answer was wrong: only a new
        // nonce for a digest that has been in use is worth another try.
        let again = match (&*scheme, &next) {
            (Scheme::Basic, Scheme::Basic) => false,
            (Scheme::Digest(old, used), Scheme::Digest(new, _)) => {
                old.nonce != new.nonce && *used > 1
            }
            _ => true,
        };
        *scheme = next;
        again
    }

    fn basic(&self) -> String {
        let pair = format!("{}:{}", self.user, self.password);
        format!("Basic {}", STANDARD.encode(pair))
    }
}

impl Challenge {
    fn parse(header: &str) -> Option<Self> {
        let header = header.trim();
        if !header.get(..7)?.eq_ignore_ascii_case("digest ") {
            return None;
        }
        let mut challenge = Challenge {
            realm: String::new(),
            nonce: String::new(),
            opaque: None,
            auth: false,
            hash: Hash::Md5,
            session: false,
            algorithm: None,
        };
        for (name, value) in parameters(&header[7..]) {
            match name.to_ascii_lowercase().as_str() {
                "realm" => challenge.realm = value,
                "nonce" => challenge.nonce = value,
                "opaque" => challenge.opaque = Some(value),
                "qop" => {
                    challenge.auth = value.split(',').any(|q| q.trim() == "auth");
                    if !challenge.auth {
                        // Only `auth-int`, which signs bodies.
                        return None;
                    }
                }
                "algorithm" => {
                    let upper = value.to_ascii_uppercase();
                    challenge.session = upper.ends_with("-SESS");
                    challenge.hash = match upper.trim_end_matches("-SESS") {
                        "MD5" => Hash::Md5,
                        "SHA-256" => Hash::Sha256,
                        _ => return None,
                    };
                    challenge.algorithm = Some(value);
                }
                _ => {}
            }
        }
        (!challenge.nonce.is_empty()).then_some(challenge)
    }

    fn answer(
        &self,
        user: &str,
        password: &str,
        method: &str,
        uri: &str,
        count: u32,
        client_nonce: &str,
    ) -> String {
        let hash = |text: String| match self.hash {
            Hash::Md5 => hex(&Md5::digest(text)),
            Hash::Sha256 => hex(&Sha256::digest(text)),
        };
        let (realm, nonce) = (&self.realm, &self.nonce);
        let mut secret = hash(format!("{user}:{realm}:{password}"));
        if self.session {
            secret = hash(format!("{secret}:{nonce}:{client_nonce}"));
        }
        let request = hash(format!("{method}:{uri}"));
        let response = if self.auth {
            hash(format!(
                "{secret}:{nonce}:{count:08x}:{client_nonce}:auth:{request}"
            ))
        } else {
            hash(format!("{secret}:{nonce}:{request}"))
        };
        let mut header = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{nonce}\", uri=\"{uri}\", \
             response=\"{response}\"",
            escape(user),
            escape(realm),
        );
        if self.auth {
            header += &format!(", qop=auth, nc={count:08x}, cnonce=\"{client_nonce}\"");
        }
        if let Some(algorithm) = &self.algorithm {
            header += &format!(", algorithm={algorithm}");
        }
        if let Some(opaque) = &self.opaque {
            header += &format!(", opaque=\"{}\"", escape(opaque));
        }
        header
    }
}

/// `name=value` and `name="value"` pairs, separated by commas.
fn parameters(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut rest = text;
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim_matches([' ', ',', '\t']).to_owned();
        let after = after.trim_start();
        if let Some(quoted) = after.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => value.extend(chars.next().map(|(_, c)| c)),
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    c => value.push(c),
                }
            }
            pairs.push((name, value));
            rest = &quoted[end..];
        } else {
            let end = after.find(',').unwrap_or(after.len());
            pairs.push((name, after[..end].trim().to_owned()));
            rest = &after[end..];
        }
    }
    pairs
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Sixteen random hexadecimal digits.
fn nonce() -> String {
    hex(&crate::random::<8>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 7616, section 3.9.1.
    #[test]
    fn answers_as_the_standard_says() {
        let nonce = "7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v";
        let client = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        for (algorithm, response) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            (
                "SHA-256",
                "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1",
            ),
        ] {
            let header = format!(
                "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", \
                 algorithm={algorithm}, nonce=\"{nonce}\", \
                 opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
            );
            let challenge = Challenge::parse(&header).unwrap();
            let answer = challenge.answer(
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                1,
                client,
            );
            assert!(answer.contains(&format!("response=\"{response}\"")), "{answer}");
            assert!(answer.contains("nc=00000001"));
        }
    }

    #[test]
    fn asks_before_sending_a_password_in_the_open() {
        let login = Login::new("me", "secret");
        assert_eq!(login.header("GET", "/", false), None);
        assert_eq!(
            login.header("GET", "/", true).as_deref(),
            Some("Basic bWU6c2VjcmV0")
        );
        assert!(login.challenged(["Basic realm=\"files\""].into_iter()));
        assert!(login.header("GET", "/", false).unwrap().starts_with("Basic "));
        // Asked again, the password is wrong.
        assert!(!login.challenged(["Basic realm=\"files\""].into_iter()));
    }

    #[test]
    fn prefers_digest_and_tells_a_stale_nonce_from_a_wrong_password() {
        let login = Login::new("me", "secret");
        let ask = |nonce: &str| format!("Digest realm=\"r\", qop=\"auth\", nonce=\"{nonce}\"");
        assert!(login.challenged(["Basic realm=\"r\"", &ask("one")].into_iter()));
        let first = login.header("GET", "/a", false).unwrap();
        assert!(first.starts_with("Digest ") && first.contains("nc=00000001"));
        // Refused at once: wrong password, whatever the nonce.
        assert!(!login.challenged([ask("two").as_str()].into_iter()));
        login.header("GET", "/a", false).unwrap();
        login.header("GET", "/b", false).unwrap();
        // Refused after it worked: the nonce ran out.
        assert!(login.challenged([ask("three").as_str()].into_iter()));
        // No password in what a debug print shows.
        assert_eq!(format!("{login:?}"), "Login(…)");
    }

    #[test]
    fn reads_quoted_parameters() {
        let pairs = parameters(r#"realm="a, \"b\"", stale=false , nonce="x=y""#);
        let pairs: Vec<_> = pairs.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        assert_eq!(
            pairs,
            [("realm", "a, \"b\""), ("stale", "false"), ("nonce", "x=y")]
        );
    }
}
