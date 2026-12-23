use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::Signer as _;
use mixdog_reach_wire::SoftwareKey;

use crate::support::key;

#[test]
fn a_key_comes_back_from_its_text_and_from_pkcs8() {
    let key = key();
    let public = key.public_key();
    assert_eq!(public.to_string().parse::<PublicKey>().unwrap(), public);
    assert_eq!(public.digest().to_string().parse::<KeyDigest>().unwrap(), public.digest());
    assert_eq!((public.to_string().len(), public.digest().to_string().len()), (122, 43));
    assert_eq!(serde_json::from_str::<PublicKey>(&serde_json::to_string(&public).unwrap()).unwrap(), public);

    let again = SoftwareKey::from_pkcs8(key.to_pkcs8()).unwrap();
    assert_eq!(again.public_key(), public);
    let signature = again.sign(b"words").unwrap();
    assert!(public.verifies(b"words", &signature));
    assert!(!public.verifies(b"other words", &signature));
    assert!(!crate::support::key().public_key().verifies(b"words", &signature));
    assert!(SoftwareKey::from_pkcs8(b"").is_err());
    let another = crate::support::key();
    let mixed = [&key.to_pkcs8()[..key.to_pkcs8().len() - 65], &another.public_key().as_spki()[26..]].concat();
    assert!(SoftwareKey::from_pkcs8(&mixed).is_err(), "the private key of one and the public key of another");
    assert!(SoftwareKey::from_pkcs8(public.as_spki()).is_err());
}

/// One key, one form: the same point with one coordinate is refused, and so is every point off the curve.
#[test]
fn another_form_of_a_key_is_no_key() {
    let public = key().public_key();
    let spki = public.as_spki();
    let odd = spki[90] & 1;
    let compressed = [&[0x30, 0x39][..], &spki[2..23], &[0x03, 0x22, 0x00, 2 + odd], &spki[27..59]].concat();
    assert!(PublicKey::from_spki(&compressed).is_err());
    let hybrid = [&spki[..26], &[6 + odd], &spki[27..]].concat();
    assert!(PublicKey::from_spki(&hybrid).is_err());

    assert!(PublicKey::from_spki(&spki[..90]).is_err());
    assert!(PublicKey::from_spki(&[spki, &[0]].concat()).is_err());
    for at in 0..spki.len() {
        let mut changed = spki.to_vec();
        changed[at] ^= 1;
        assert!(PublicKey::from_spki(&changed).is_err(), "byte {at}: a point off the curve, or another header");
    }
}

#[test]
fn a_private_key_does_not_show_in_debug() {
    let key = key();
    let shown = format!("{key:?}");
    assert!(shown.contains(&key.public_key().digest().to_string()));
    assert_eq!(shown, format!("SoftwareKey {{ public: {:?}, .. }}", key.public_key()));
}
