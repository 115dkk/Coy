use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::Signer as _;
use mixdog_reach_wire::pairing::AssociationId;
use mixdog_reach_wire::pairing::HostSide;
use mixdog_reach_wire::pairing::MAX_MESSAGE_BYTES;
use mixdog_reach_wire::pairing::PairingError;
use mixdog_reach_wire::pairing::PhoneDescription;
use mixdog_reach_wire::pairing::PhoneSide;
use mixdog_reach_wire::pairing::RefusedReason;
use mixdog_reach_wire::pairing::refused;
use serde_json::Value;

use crate::support::Noise;
use crate::support::invitation;
use crate::support::key;

struct Ends {
    invitation: Invitation,
    host: HostSide,
    phone: PublicKey,
}

fn ends() -> Ends {
    let invitation = invitation(&*key());
    Ends { host: HostSide::new(&invitation), invitation, phone: key().public_key() }
}

fn described() -> PhoneDescription {
    PhoneDescription::new("내 휴대폰", "SM-F966N").unwrap()
}

/// `text` with the member `name` replaced, or removed for `None`.
fn with(text: &str, name: &str, value: Option<Value>) -> String {
    let mut message: serde_json::Map<String, Value> = serde_json::from_str(text).unwrap();
    match value {
        Some(value) => message.insert(name.to_owned(), value),
        None => message.shift_remove(name),
    };
    serde_json::to_string(&message).unwrap()
}

#[test]
fn both_ends_show_the_same_digits_and_the_phone_hears_the_answer() {
    let mut ends = ends();
    let (phone, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    let host = ends.host.hello(&ends.phone, &hello).unwrap();
    let phone = phone.challenge(&host.challenge()).unwrap();
    let host = host.reveal(&phone.reveal()).unwrap();
    let phone = phone.sent();
    assert_eq!(phone.code().as_str(), host.code().as_str());
    assert!(host.code().as_str().len() == 6 && host.code().as_str().bytes().all(|digit| digit.is_ascii_digit()));
    assert_eq!((host.phone().name(), host.phone().model()), ("내 휴대폰", "SM-F966N"));
    assert_eq!(format!("{:?}", host.code()), "ComparisonCode(..)");

    let association = AssociationId::random().unwrap();
    let paired = phone.answer(&host.paired(&association, "서재 PC\u{202e}")).unwrap();
    assert_eq!((paired.association_id, paired.host_name.as_deref()), (association, Some("서재 PC")));
}

/// The names of the fields are what a phone in another language relies on.
#[test]
fn the_messages_are_fixed() {
    let mut ends = ends();
    let fields = |text: &str| serde_json::from_str::<serde_json::Map<String, Value>>(text).unwrap().keys().cloned().collect::<Vec<_>>().join(" ");
    let (phone, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    assert_eq!(fields(&hello), "type version secret commitment phone");
    let host = ends.host.hello(&ends.phone, &hello).unwrap();
    assert_eq!(fields(&host.challenge()), "type random");
    let phone = phone.challenge(&host.challenge()).unwrap();
    assert_eq!(fields(&phone.reveal()), "type reveal");
    let host = host.reveal(&phone.reveal()).unwrap();
    assert_eq!(fields(&host.paired(&AssociationId::random().unwrap(), "PC")), "type associationId hostName");
    assert_eq!(refused(RefusedReason::Different), r#"{"type":"refused","reason":"different"}"#);
}

/// A host in the middle with a key of its own, which has read the real code and shows the phone one of its own. It speaks
/// to both ends as the other. What it can do is choose its random value and its reveal, and neither helps: the digits differ.
#[test]
fn a_host_in_the_middle_cannot_make_the_digits_match() {
    let mut same = 0;
    for _ in 0..40 {
        let Ends { invitation: real, mut host, phone: victim } = ends();
        let middle = key().public_key();
        let fake = Invitation::new(middle.digest(), real.secret().clone(), 22690, vec!["192.168.0.66".parse().unwrap()]).unwrap();

        let (phone, hello) = PhoneSide::begin(&fake, &victim, &described()).unwrap();
        // The victim's hello cannot be handed on: its commitment names the wrong keys, and the real host sees that at the reveal.
        let (as_phone, own_hello) = PhoneSide::begin(&real, &middle, &described()).unwrap();
        assert_ne!(hello, own_hello);
        let host = host.hello(&middle, &own_hello).unwrap();
        let challenge = host.challenge();
        let as_phone = as_phone.challenge(&challenge).unwrap();
        // It passes the real host's random value on, the best it can do to make both ends work with the same values.
        let phone = phone.challenge(&challenge).unwrap();
        let host = host.reveal(&as_phone.reveal()).unwrap();
        same += u32::from(phone.sent().code() == host.code());
    }
    assert_eq!(same, 0);
}

/// The same, but the one in the middle hands the phone's own messages on to the real host.
#[test]
fn a_hello_that_was_made_for_another_host_or_key_does_not_open() {
    let Ends { invitation: real, mut host, phone: victim } = ends();
    let middle = key().public_key();
    let fake = Invitation::new(middle.digest(), real.secret().clone(), 22690, vec!["192.168.0.66".parse().unwrap()]).unwrap();
    let (phone, hello) = PhoneSide::begin(&fake, &victim, &described()).unwrap();
    let host = host.hello(&middle, &hello).unwrap();
    let phone = phone.challenge(&host.challenge()).unwrap();
    assert_eq!(host.reveal(&phone.reveal()).err(), Some(PairingError::Commitment));
}

#[test]
fn a_stranger_changes_nothing_and_one_phone_has_one_try() {
    let mut ends = ends();
    let stranger = key().public_key();
    let other = invitation(&*key());
    let guess = Invitation::new(ends.invitation.host(), other.secret().clone(), 1, vec!["10.0.0.1".parse().unwrap()]).unwrap();
    let (_, wrong) = PhoneSide::begin(&guess, &stranger, &described()).unwrap();
    for _ in 0..3 {
        assert_eq!(ends.host.hello(&stranger, &wrong).err(), Some(PairingError::Secret));
        assert!(!ends.host.is_spent());
    }

    let (_, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    assert!(ends.host.hello(&ends.phone, &hello).is_ok());
    assert!(ends.host.is_spent());
    // The phone that was right did not go on; there is no second try, not for it and not for another that read the code.
    assert_eq!(ends.host.hello(&ends.phone, &hello).err(), Some(PairingError::Spent));
    let (_, second) = PhoneSide::begin(&ends.invitation, &stranger, &described()).unwrap();
    assert_eq!(ends.host.hello(&stranger, &second).err(), Some(PairingError::Spent));
}

#[test]
fn a_changed_or_missing_reveal_is_the_end() {
    let begin = || {
        let mut ends = ends();
        let (phone, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
        let host = ends.host.hello(&ends.phone, &hello).unwrap();
        let reveal = phone.challenge(&host.challenge()).unwrap().reveal();
        (host, hello, reveal)
    };
    let (host, _, reveal) = begin();
    assert!(host.reveal(&reveal).is_ok(), "unchanged, it opens");

    let (_, _, anothers) = begin();
    let (host, _, reveal) = begin();
    assert_ne!(reveal, anothers);
    assert_eq!(host.reveal(&anothers).err(), Some(PairingError::Commitment));
    let (host, hello, _) = begin();
    assert_eq!(host.reveal(&hello).err(), Some(PairingError::OutOfOrder));
    let (host, _, _) = begin();
    let own_challenge = host.challenge();
    assert_eq!(host.reveal(&own_challenge).err(), Some(PairingError::OutOfOrder));
    let (host, _, _) = begin();
    assert_eq!(host.reveal("").err(), Some(PairingError::Malformed));
}

#[test]
fn a_message_out_of_turn_is_the_end_on_the_phone_too() {
    let begin = || {
        let mut ends = ends();
        let (phone, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
        let challenge = ends.host.hello(&ends.phone, &hello).unwrap().challenge();
        (phone, challenge)
    };
    let paired = r#"{"type":"paired","associationId":"0123456789abcdef0123456789abcdef","hostName":"PC"}"#;
    let (phone, _) = begin();
    assert_eq!(phone.challenge(paired).err(), Some(PairingError::OutOfOrder), "no pairing without the digits");
    let (phone, _) = begin();
    assert_eq!(phone.challenge(&refused(RefusedReason::Used)).err(), Some(PairingError::Refused(RefusedReason::Used)));
    let (phone, challenge) = begin();
    let phone = phone.challenge(&challenge).unwrap().sent();
    assert_eq!(phone.answer(&challenge).err(), Some(PairingError::OutOfOrder), "no second challenge");
    let (phone, challenge) = begin();
    let phone = phone.challenge(&challenge).unwrap().sent();
    assert_eq!(phone.answer(&refused(RefusedReason::Different)).err(), Some(PairingError::Refused(RefusedReason::Different)));
    let (phone, challenge) = begin();
    assert!(phone.challenge(&challenge).unwrap().sent().answer(paired).is_ok());
}

#[test]
fn a_message_is_read_strictly() {
    let mut ends = ends();
    let (_, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    let mut wrong: Vec<(String, PairingError)> = vec![
        (String::new(), PairingError::Malformed),
        ("null".to_owned(), PairingError::Malformed),
        ("[]".to_owned(), PairingError::Malformed),
        (format!("{hello}{hello}"), PairingError::Malformed),
        (hello.replacen('{', r#"{"type":"hello","#, 1), PairingError::Malformed),
        (with(&hello, "extra", Some(1.into())), PairingError::Malformed),
        (with(&hello, "phone", Some(serde_json::json!({ "name": "a", "model": "b", "admin": true }))), PairingError::Malformed),
        (with(&hello, "phone", Some(serde_json::json!({ "name": "\u{200b}", "model": " " }))), PairingError::Malformed),
        (with(&hello, "phone", Some("a".into())), PairingError::Malformed),
        (with(&hello, "type", Some("Hello".into())), PairingError::Malformed),
        (with(&hello, "type", Some("reveal".into())), PairingError::Malformed),
        (with(&hello, "version", Some(2.into())), PairingError::Version),
        (with(&hello, "version", Some("1".into())), PairingError::Malformed),
        (with(&with(&hello, "version", Some(2.into())), "extra", Some(1.into())), PairingError::Version),
        (refused(RefusedReason::Failed), PairingError::OutOfOrder),
    ];
    for name in ["type", "version", "secret", "commitment", "phone"] {
        wrong.push((with(&hello, name, None), PairingError::Malformed));
    }
    for (name, right) in [("secret", 22), ("commitment", 43)] {
        for length in [0, right - 1, right + 1, right + 4] {
            wrong.push((with(&hello, name, Some("A".repeat(length).into())), PairingError::Malformed));
        }
        wrong.push((with(&hello, name, Some("=".repeat(right).into())), PairingError::Malformed));
    }
    for (text, error) in wrong {
        assert_eq!(ends.host.hello(&ends.phone, &text).err(), Some(error), "{text}");
        assert!(!ends.host.is_spent(), "{text}");
    }
    assert!(ends.host.hello(&ends.phone, &hello).is_ok());
}

/// A message that is right but for its length is refused before it is parsed.
#[test]
fn a_message_has_a_longest_length() {
    let padded = |text: &str, length: usize| format!("{text}{}", " ".repeat(length - text.len()));
    let mut ends = ends();
    let (phone, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    assert_eq!(ends.host.hello(&ends.phone, &padded(&hello, MAX_MESSAGE_BYTES + 1)).err(), Some(PairingError::TooLong));
    let host = ends.host.hello(&ends.phone, &padded(&hello, MAX_MESSAGE_BYTES)).unwrap();
    let challenge = host.challenge();
    let phone = phone.challenge(&padded(&challenge, MAX_MESSAGE_BYTES)).unwrap();
    let reveal = phone.reveal();
    assert_eq!(host.reveal(&padded(&reveal, MAX_MESSAGE_BYTES + 1)).err(), Some(PairingError::TooLong));

    let (phone, _) = PhoneSide::begin(&ends.invitation, &ends.phone, &described()).unwrap();
    assert_eq!(phone.challenge(&padded(&challenge, MAX_MESSAGE_BYTES + 1)).err(), Some(PairingError::TooLong));

    // The longest names a phone can give, in the longest way JSON has to write them, still fit.
    let longest = PhoneDescription::new(&"🦀".repeat(90), &"🦀".repeat(90)).unwrap();
    let (_, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &longest).unwrap();
    assert!(hello.replace('🦀', r"\ud83e\udd80").len() <= MAX_MESSAGE_BYTES);
}

#[test]
fn a_host_does_not_pair_with_its_own_key() {
    let host = key();
    let invitation = invitation(&*host);
    assert_eq!(PhoneSide::begin(&invitation, &host.public_key(), &described()).err(), Some(PairingError::SameKey));
    let (_, hello) = PhoneSide::begin(&invitation, &key().public_key(), &described()).unwrap();
    assert_eq!(HostSide::new(&invitation).hello(&host.public_key(), &hello).err(), Some(PairingError::SameKey));
}

/// What a stranger can send: it ends in an error, and never in a try that is spent, unless the secret in it was right.
#[test]
fn garbage_never_panics_and_never_spends_the_try() {
    let mut noise = Noise::new(5);
    let mut ends = ends();
    let (_, hello) = PhoneSide::begin(&ends.invitation, &ends.phone, &PhoneDescription::new("Pixel", "9").unwrap()).unwrap();
    let secret = serde_json::from_str::<Value>(&hello).unwrap()["secret"].as_str().unwrap().to_owned();
    let other = with(&hello, "secret", Some("A".repeat(22).into()));
    for _ in 0..30_000 {
        let text = noise.damage(&other);
        assert!(!text.contains(&secret));
        assert!(ends.host.hello(&ends.phone, &text).is_err(), "{text}");
        assert!(!ends.host.is_spent(), "{text}");
    }
}
