//! Sigstore on this computer, with roots of its own: an authority that gives certificates to runs of workflows, the log that certificates are
//! written to, and the public log of signatures. What it makes is checked by the same code with the same rules as the real ones, so a proof can
//! be wrong in one thing alone here.
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD as BASE64;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, CustomExtension, ExtendedKeyUsagePurpose, IsCa, KeyUsagePurpose, SanType, SerialNumber};
use serde_json::{Value, json};
use sigstore_verify::crypto::{KeyPair, sha256};
use sigstore_verify::trust_root::TrustedRoot;
use sigstore_verify::types::pae;

const IN_TOTO: &str = "application/vnd.in-toto+json";

/// What a run of a workflow says about itself and its files.
#[derive(Clone, Debug)]
pub struct Run {
    pub workflow: String,
    pub issuer: &'static str,
    pub repository: &'static str,
    /// GitHub's number of the repository, which no other one ever gets.
    pub number: &'static str,
    pub branch: &'static str,
    pub kind: &'static str,
    pub files: Vec<(String, Value)>,
    pub signed_at: i64,
    pub logged_at: i64,
}

impl Run {
    /// A run of Coy's release workflow that made this file a minute ago.
    pub fn that_made(name: &str, bytes: &[u8]) -> Self {
        let then = coy_home::now() as i64 - 60;
        Self {
            workflow: "https://github.com/115dkk/Coy/.github/workflows/release.yml@refs/heads/main".into(),
            issuer: "https://token.actions.githubusercontent.com",
            repository: "https://github.com/115dkk/Coy",
            number: "1476114460",
            branch: "refs/heads/main",
            kind: "https://slsa.dev/provenance/v1",
            files: vec![(name.into(), json!({ "sha256": sha256(bytes).to_hex() }))],
            signed_at: then,
            logged_at: then + 1,
        }
    }
}

pub struct Sigstore {
    authority: CertifiedIssuer<'static, rcgen::KeyPair>,
    certificates: KeyPair,
    signatures: KeyPair,
}

impl Sigstore {
    pub fn new() -> Self {
        let mut authority = CertificateParams::new([]).unwrap();
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        authority.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let key = || KeyPair::generate_ecdsa_p256().unwrap();
        Self { authority: CertifiedIssuer::self_signed(authority, rcgen::KeyPair::generate().unwrap()).unwrap(), certificates: key(), signatures: key() }
    }

    /// The roots, as text for a test that runs as a program of its own.
    pub fn roots_as_text(&self) -> String {
        let since = json!({ "start": "2021-01-01T00:00:00Z" });
        let log = |address: &str, key: &KeyPair| {
            let public = key.public_key_der().unwrap();
            json!([{
                "baseUrl": address,
                "hashAlgorithm": "SHA2_256",
                "publicKey": { "rawBytes": BASE64.encode(public.as_bytes()), "keyDetails": "PKIX_ECDSA_P256_SHA_256", "validFor": since },
                "logId": { "keyId": BASE64.encode(sha256(public.as_bytes()).as_bytes()) },
            }])
        };
        json!({
            "mediaType": "application/vnd.dev.sigstore.trustedroot+json;version=0.1",
            "tlogs": log("https://log.test", &self.signatures),
            "ctlogs": log("https://certificates.test", &self.certificates),
            "certificateAuthorities": [{
                "subject": { "organization": "test", "commonName": "test" },
                "uri": "https://authority.test",
                "certChain": { "certificates": [{ "rawBytes": BASE64.encode(self.authority.der()) }] },
                "validFor": since,
            }],
        })
        .to_string()
    }

    pub fn roots(&self) -> TrustedRoot {
        TrustedRoot::from_json(&self.roots_as_text()).unwrap()
    }

    /// The proof that this run leaves beside its files.
    pub fn prove(&self, run: &Run) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().unwrap();
        let certificate = self.certificate(run, &key);
        let files: Vec<_> = run.files.iter().map(|(name, digest)| json!({ "name": name, "digest": digest })).collect();
        let statement = json!({ "_type": "https://in-toto.io/Statement/v1", "subject": files, "predicateType": run.kind, "predicate": {} }).to_string();
        let signature = BASE64.encode(rcgen::SigningKey::sign(&key, &pae(IN_TOTO, statement.as_bytes())).unwrap());
        let envelope = json!({ "payload": BASE64.encode(&statement), "payloadType": IN_TOTO, "signatures": [{ "sig": signature }] });

        // The log's entry, which is the only one in a tree of its own.
        let pem = format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", wrapped(&BASE64.encode(&certificate)));
        let digest = |bytes: &[u8]| json!({ "algorithm": "sha256", "value": sha256(bytes).to_hex() });
        let body = json!({ "apiVersion": "0.0.1", "kind": "dsse", "spec": {
            "envelopeHash": digest(envelope.to_string().as_bytes()),
            "payloadHash": digest(statement.as_bytes()),
            "signatures": [{ "signature": signature, "verifier": BASE64.encode(pem) }],
        } })
        .to_string();
        let log = sha256(self.signatures.public_key_der().unwrap().as_bytes());
        let promise = json!({ "body": BASE64.encode(&body), "integratedTime": run.logged_at, "logID": log.to_hex(), "logIndex": 0 }).to_string();
        let promise = self.signatures.sign(promise.as_bytes()).unwrap();
        let root = BASE64.encode(sha256(&[&[0], body.as_bytes()].concat()).as_bytes());
        let tree = format!("log.test - 1\n1\n{root}\n");
        let signed = [&log.as_bytes()[..4], self.signatures.sign(tree.as_bytes()).unwrap().as_bytes()].concat();
        json!({
            "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
            "verificationMaterial": {
                "certificate": { "rawBytes": BASE64.encode(&certificate) },
                "tlogEntries": [{
                    "logIndex": "0",
                    "logId": { "keyId": BASE64.encode(log.as_bytes()) },
                    "kindVersion": { "kind": "dsse", "version": "0.0.1" },
                    "integratedTime": run.logged_at.to_string(),
                    "inclusionPromise": { "signedEntryTimestamp": BASE64.encode(promise.as_bytes()) },
                    "inclusionProof": {
                        "logIndex": "0",
                        "rootHash": root,
                        "treeSize": "1",
                        "hashes": [],
                        "checkpoint": { "envelope": format!("{tree}\n\u{2014} log.test {}\n", BASE64.encode(signed)) },
                    },
                    "canonicalizedBody": BASE64.encode(&body),
                }],
                "timestampVerificationData": {},
            },
            "dsseEnvelope": envelope,
        })
        .to_string()
        .into_bytes()
    }

    /// A certificate for ten minutes, with the receipt of the log that certificates are written to.
    fn certificate(&self, run: &Run, key: &rcgen::KeyPair) -> Vec<u8> {
        let at = |seconds| time::OffsetDateTime::from_unix_timestamp(seconds).unwrap();
        let mut params = CertificateParams::new([]).unwrap();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params.serial_number = Some(SerialNumber::from(4711_u64));
        (params.not_before, params.not_after) = (at(run.signed_at), at(run.signed_at + 600));
        params.subject_alt_names = vec![SanType::URI(run.workflow.as_str().try_into().unwrap())];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::CodeSigning];
        let says = |number, text: &str| CustomExtension::from_oid_content(&[1, 3, 6, 1, 4, 1, 57264, 1, number], der(0x0c, text.as_bytes()));
        params.custom_extensions = vec![says(8, run.issuer), says(12, run.repository), says(14, run.branch), says(15, run.number)];
        let without = params.signed_by(key, &self.authority).unwrap();

        // RFC 6962: the log signs what the certificate says without the receipt itself.
        let content = inside(inside(without.der()).0);
        let content = der(0x30, content.0);
        let time = (run.signed_at as u64 * 1000).to_be_bytes();
        let authority = sha256(&rcgen::PublicKeyData::subject_public_key_info(self.authority.key()));
        let signed = [&[0, 0], &time[..], &[0, 1], authority.as_bytes(), &(content.len() as u32).to_be_bytes()[1..], &content, &[0, 0]].concat();
        let signature = self.certificates.sign(&signed).unwrap();
        let log = sha256(self.certificates.public_key_der().unwrap().as_bytes());
        let receipt = [&[0][..], log.as_bytes(), &time[..], &[0, 0, 4, 3], &sized(signature.as_bytes())].concat();
        let receipts = der(0x04, &sized(&sized(&receipt)));
        params.custom_extensions.push(CustomExtension::from_oid_content(&[1, 3, 6, 1, 4, 1, 11129, 2, 4, 2], receipts));
        params.signed_by(key, &self.authority).unwrap().der().to_vec()
    }
}

/// With its length before it, in two bytes, as TLS writes it.
fn sized(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u16).to_be_bytes(), bytes].concat()
}

fn der(tag: u8, bytes: &[u8]) -> Vec<u8> {
    let length = bytes.len();
    let head = match length {
        0..0x80 => vec![tag, length as u8],
        0x80..0x100 => vec![tag, 0x81, length as u8],
        _ => vec![tag, 0x82, (length >> 8) as u8, length as u8],
    };
    [&head, bytes].concat()
}

/// What is in the first DER element, and what comes after it.
fn inside(bytes: &[u8]) -> (&[u8], &[u8]) {
    let (head, length) = match bytes[1] {
        0x81 => (3, usize::from(bytes[2])),
        0x82 => (4, usize::from(bytes[2]) << 8 | usize::from(bytes[3])),
        short => (2, usize::from(short)),
    };
    bytes[head..].split_at(length)
}

fn wrapped(base64: &str) -> String {
    base64.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect::<Vec<_>>().join("\n")
}
