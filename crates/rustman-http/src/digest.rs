use md5::Md5;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Md5,
    Md5Session,
    Sha256,
    Sha256Session,
}

impl Algorithm {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "" | "MD5" => Some(Self::Md5),
            "MD5-SESS" => Some(Self::Md5Session),
            "SHA-256" => Some(Self::Sha256),
            "SHA-256-SESS" => Some(Self::Sha256Session),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Md5Session => "MD5-sess",
            Self::Sha256 => "SHA-256",
            Self::Sha256Session => "SHA-256-sess",
        }
    }

    fn is_session(self) -> bool {
        matches!(self, Self::Md5Session | Self::Sha256Session)
    }

    fn hash(self, text: &str) -> String {
        self.hash_bytes(text.as_bytes())
    }

    fn hash_bytes(self, bytes: &[u8]) -> String {
        let digest = match self {
            Self::Md5 | Self::Md5Session => Md5::digest(bytes).to_vec(),
            Self::Sha256 | Self::Sha256Session => Sha256::digest(bytes).to_vec(),
        };
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// What a `WWW-Authenticate: Digest` header asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Challenge {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    algorithm: Algorithm,
    qop: Qop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Qop {
    None,
    Auth,
    AuthInt,
}

/// The first Digest challenge of `headers` that uses an algorithm Rustman
/// can compute. SHA-256 is taken over MD5 when a server offers both.
pub(crate) fn parse_challenge<'a>(headers: impl IntoIterator<Item = &'a str>) -> Option<Challenge> {
    let mut best: Option<Challenge> = None;
    for header in headers {
        for challenge in digest_challenges(header) {
            let better = best
                .as_ref()
                .is_none_or(|b| strength(challenge.algorithm) > strength(b.algorithm));
            if better {
                best = Some(challenge);
            }
        }
    }
    best
}

fn strength(algorithm: Algorithm) -> u8 {
    match algorithm {
        Algorithm::Sha256 | Algorithm::Sha256Session => 1,
        Algorithm::Md5 | Algorithm::Md5Session => 0,
    }
}

fn digest_challenges(header: &str) -> Vec<Challenge> {
    let mut found = Vec::new();
    let mut rest = header;
    while let Some(at) = find_scheme(rest) {
        let (params, after) = parse_params(&rest[at..]);
        if let Some(challenge) = challenge_from(&params) {
            found.push(challenge);
        }
        rest = after;
    }
    found
}

fn find_scheme(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(offset) = lower[from..].find("digest ") {
        let at = from + offset;
        let boundary = at == 0 || matches!(lower.as_bytes()[at - 1], b' ' | b',' | b'\t');
        if boundary {
            return Some(at + "digest ".len());
        }
        from = at + 1;
    }
    None
}

/// The `key=value` pairs from the start of `text`, unquoted, and what
/// follows them (the next scheme, if the header holds several).
fn parse_params(text: &str) -> (Vec<(String, String)>, &str) {
    let mut params = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', ',', '\t']);
        let key_end = rest
            .find(|c: char| c == '=' || c == ',' || c.is_whitespace())
            .unwrap_or(rest.len());
        if key_end == 0 || !rest[key_end..].starts_with('=') {
            return (params, rest);
        }
        let key = rest[..key_end].to_ascii_lowercase();
        let value_part = &rest[key_end + 1..];
        let (value, after) = if let Some(quoted) = value_part.strip_prefix('"') {
            read_quoted(quoted)
        } else {
            let end = value_part.find(',').unwrap_or(value_part.len());
            (value_part[..end].trim().to_owned(), &value_part[end..])
        };
        params.push((key, value));
        rest = after;
    }
}

fn read_quoted(text: &str) -> (String, &str) {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                if let Some((_, escaped)) = chars.next() {
                    value.push(escaped);
                }
            }
            '"' => return (value, &text[index + 1..]),
            c => value.push(c),
        }
    }
    (value, "")
}

fn challenge_from(params: &[(String, String)]) -> Option<Challenge> {
    let get = |key: &str| {
        params
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    let nonce = get("nonce")?.to_owned();
    let algorithm = Algorithm::parse(get("algorithm").unwrap_or_default())?;
    let offered: Vec<String> = get("qop")
        .unwrap_or_default()
        .split(',')
        .map(|q| q.trim().to_ascii_lowercase())
        .collect();
    let qop = if offered.iter().any(|q| q == "auth") {
        Qop::Auth
    } else if offered.iter().any(|q| q == "auth-int") {
        Qop::AuthInt
    } else {
        Qop::None
    };
    Some(Challenge {
        realm: get("realm").unwrap_or_default().to_owned(),
        nonce,
        opaque: get("opaque").map(str::to_owned),
        algorithm,
        qop,
    })
}

/// The `Authorization` header value answering `challenge` for a request to
/// `uri` (path and query), as of the first use of `cnonce`.
pub(crate) fn authorization(
    challenge: &Challenge,
    user: &str,
    pass: &str,
    method: &str,
    uri: &str,
    body: &[u8],
    cnonce: &str,
) -> String {
    let algorithm = challenge.algorithm;
    let nc = "00000001";
    let mut ha1 = algorithm.hash(&format!("{user}:{}:{pass}", challenge.realm));
    if algorithm.is_session() {
        ha1 = algorithm.hash(&format!("{ha1}:{}:{cnonce}", challenge.nonce));
    }
    let ha2 = match challenge.qop {
        Qop::AuthInt => algorithm.hash(&format!("{method}:{uri}:{}", algorithm.hash_bytes(body))),
        Qop::Auth | Qop::None => algorithm.hash(&format!("{method}:{uri}")),
    };
    let (response, qop) = match challenge.qop {
        Qop::None => (
            algorithm.hash(&format!("{ha1}:{}:{ha2}", challenge.nonce)),
            None,
        ),
        Qop::Auth => (
            algorithm.hash(&format!(
                "{ha1}:{}:{nc}:{cnonce}:auth:{ha2}",
                challenge.nonce
            )),
            Some("auth"),
        ),
        Qop::AuthInt => (
            algorithm.hash(&format!(
                "{ha1}:{}:{nc}:{cnonce}:auth-int:{ha2}",
                challenge.nonce
            )),
            Some("auth-int"),
        ),
    };
    let mut header = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\"",
        quote(user),
        quote(&challenge.realm),
        quote(&challenge.nonce),
        quote(uri),
    );
    if let Some(qop) = qop {
        header.push_str(&format!(
            ", qop={qop}, nc={nc}, cnonce=\"{}\"",
            quote(cnonce)
        ));
    }
    if let Some(opaque) = &challenge.opaque {
        header.push_str(&format!(", opaque=\"{}\"", quote(opaque)));
    }
    if algorithm != Algorithm::Md5 {
        header.push_str(&format!(", algorithm={}", algorithm.name()));
    }
    header
}

fn quote(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_2617_HEADER: &str = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
        nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";

    #[test]
    fn the_rfc_2617_example_computes_its_published_response() {
        let challenge = parse_challenge([RFC_2617_HEADER]).unwrap();
        let header = authorization(
            &challenge,
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            b"",
            "0a4f113b",
        );
        assert!(
            header.contains("response=\"6629fae49393a05397450978507c4ef1\""),
            "{header}"
        );
        assert!(
            header.contains("qop=auth, nc=00000001, cnonce=\"0a4f113b\""),
            "{header}"
        );
        assert!(
            header.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""),
            "{header}"
        );
        assert!(
            !header.contains("algorithm="),
            "MD5 is the default and left unnamed: {header}"
        );
    }

    #[test]
    fn the_rfc_7616_sha_256_example_computes_its_published_response() {
        let challenge = parse_challenge([
            "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=SHA-256, \
             nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
             opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\"",
        ])
        .unwrap();
        let header = authorization(
            &challenge,
            "Mufasa",
            "Circle of Life",
            "GET",
            "/dir/index.html",
            b"",
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(
            header.contains(
                "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
            ),
            "{header}"
        );
        assert!(header.contains("algorithm=SHA-256"), "{header}");
    }

    #[test]
    fn a_challenge_without_qop_uses_the_rfc_2069_response() {
        let challenge = parse_challenge(["Digest realm=\"r\", nonce=\"n\""]).unwrap();
        let header = authorization(&challenge, "u", "p", "GET", "/", b"", "c");
        assert!(!header.contains("qop="), "{header}");
        assert!(!header.contains("cnonce"), "{header}");
        let ha1 = Md5::digest(b"u:r:p");
        let ha1: String = ha1.iter().map(|b| format!("{b:02x}")).collect();
        let ha2 = Md5::digest(b"GET:/");
        let ha2: String = ha2.iter().map(|b| format!("{b:02x}")).collect();
        let expected = Md5::digest(format!("{ha1}:n:{ha2}").as_bytes());
        let expected: String = expected.iter().map(|b| format!("{b:02x}")).collect();
        assert!(
            header.contains(&format!("response=\"{expected}\"")),
            "{header}"
        );
    }

    #[test]
    fn sha_256_is_preferred_and_unknown_algorithms_are_skipped() {
        let both = parse_challenge([
            "Digest realm=\"r\", nonce=\"a\", algorithm=MD5",
            "Digest realm=\"r\", nonce=\"b\", algorithm=SHA-256",
        ])
        .unwrap();
        assert_eq!(both.nonce, "b");
        let skipped = parse_challenge([
            "Digest realm=\"r\", nonce=\"a\", algorithm=SHA-512-256",
            "Digest realm=\"r\", nonce=\"b\"",
        ])
        .unwrap();
        assert_eq!(skipped.nonce, "b");
        assert!(
            parse_challenge(["Digest realm=\"r\", nonce=\"a\", algorithm=SHA-512-256"]).is_none()
        );
    }

    #[test]
    fn only_a_digest_challenge_counts_even_beside_basic() {
        assert!(parse_challenge(["Basic realm=\"r\""]).is_none());
        assert!(
            parse_challenge(["Digest realm=\"r\""]).is_none(),
            "a nonce is required"
        );
        let mixed =
            parse_challenge(["Basic realm=\"x\", Digest realm=\"d\", nonce=\"n\", qop=\"auth\""])
                .unwrap();
        assert_eq!(mixed.realm, "d");
        assert_eq!(mixed.qop, Qop::Auth);
    }

    #[test]
    fn quoted_values_keep_commas_and_escaped_quotes() {
        let challenge = parse_challenge(["Digest realm=\"a, \\\"b\\\"\", nonce=\"n\""]).unwrap();
        assert_eq!(challenge.realm, "a, \"b\"");
        let header = authorization(&challenge, "us\"er", "p", "GET", "/", b"", "c");
        assert!(header.contains("username=\"us\\\"er\""), "{header}");
        assert!(header.contains("realm=\"a, \\\"b\\\"\""), "{header}");
    }

    #[test]
    fn auth_int_hashes_the_body() {
        let challenge =
            parse_challenge(["Digest realm=\"r\", nonce=\"n\", qop=\"auth-int\""]).unwrap();
        let one = authorization(&challenge, "u", "p", "POST", "/", b"one", "c");
        let two = authorization(&challenge, "u", "p", "POST", "/", b"two", "c");
        assert!(one.contains("qop=auth-int"));
        assert_ne!(one, two);
    }

    #[test]
    fn the_session_variants_fold_the_nonces_into_the_first_hash() {
        let plain = parse_challenge(["Digest realm=\"r\", nonce=\"n\", qop=\"auth\""]).unwrap();
        let session =
            parse_challenge(["Digest realm=\"r\", nonce=\"n\", qop=\"auth\", algorithm=MD5-sess"])
                .unwrap();
        let plain = authorization(&plain, "u", "p", "GET", "/", b"", "c");
        let session = authorization(&session, "u", "p", "GET", "/", b"", "c");
        assert_ne!(
            plain.split("response=").nth(1),
            session.split("response=").nth(1)
        );
        assert!(session.contains("algorithm=MD5-sess"));
    }
}
