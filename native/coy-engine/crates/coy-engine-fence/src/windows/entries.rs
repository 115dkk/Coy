//! The list of who may do what to a file (an ACL), as the bytes that Windows keeps: one entry for the person's session at the computer is put in,
//! and the ones that this program has put in for earlier sessions are taken out. It asks the system nothing, so it is tried on every system.
//!
//! A list is a head of eight bytes and its entries. An entry is its kind, how it is passed on, its length, the rights and the name.

/// How an entry is passed on. A folder hands it to the files and to the folders in it, and there it is marked as handed down.
pub const TO_ALL_WITHIN: u8 = 0x3;
pub const HANDED_DOWN: u8 = 0x10;
/// It does not count for the folder itself.
const FOR_THOSE_WITHIN_ALONE: u8 = 0x8;

const ALLOWS: u8 = 0;
/// The plain one, and those for parts of an object and with a condition.
const DENIES: [u8; 4] = [1, 6, 10, 12];

const HEAD: usize = 8;

/// `S-1-5-5-`, the beginning of every session's name, which two numbers follow.
const OF_A_SESSION: [u8; 12] = [1, 3, 0, 0, 0, 0, 0, 5, 5, 0, 0, 0];
/// `S-1-1-0`, everybody, and `S-1-5-32-545`, the users of the computer.
const ALL: [&[u8]; 2] = [&[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0], &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x21, 2, 0, 0]];

/// The name of a session, from its written form.
pub fn session(written: &str) -> Option<Vec<u8>> {
    let (first, second) = written.strip_prefix("S-1-5-5-")?.split_once('-')?;
    let numbers = [first.parse::<u32>().ok()?, second.parse::<u32>().ok()?];
    Some(OF_A_SESSION.into_iter().chain(numbers.into_iter().flat_map(u32::to_le_bytes)).collect())
}

struct Entry<'a> {
    kind: u8,
    passed_on: u8,
    rights: u32,
    name: &'a [u8],
    all: &'a [u8],
}

/// None for a list that is not one.
fn entries(list: &[u8]) -> Option<Vec<Entry<'_>>> {
    let count = u16::from_le_bytes(*list.get(4..)?.first_chunk()?);
    let mut rest = list.get(HEAD..)?;
    (0..count)
        .map(|_| {
            let &[kind, passed_on, low, high] = rest.first_chunk()?;
            let (all, others) = rest.split_at_checked(u16::from_le_bytes([low, high]).into())?;
            rest = others;
            Some(Entry { kind, passed_on, rights: u32::from_le_bytes(*all.get(4..)?.first_chunk()?), name: all.get(8..)?, all })
        })
        .collect()
}

/// Keep the rest of the list intact. A denial must precede the session's grant.
pub fn with_denial(list: &[u8], deny: &[u8]) -> Option<Vec<u8>> {
    let old = entries(list)?;
    if old.iter().any(|entry| entry.all == deny) {
        return Some(list.to_vec());
    }
    let count = u16::try_from(old.len() + 1).ok()?;
    let mut bytes = list.get(..HEAD)?.to_vec();
    bytes.extend_from_slice(deny);
    for entry in old {
        bytes.extend_from_slice(entry.all);
    }
    let length = u16::try_from(bytes.len()).ok()?;
    bytes[2..4].copy_from_slice(&length.to_le_bytes());
    bytes[4..6].copy_from_slice(&count.to_le_bytes());
    Some(bytes)
}

/// The list with an entry that gives `rights` to `session`, passed on as `passed_on` says. The entries that are just like it but for an earlier
/// session go. All others stay as they are and in their order. None if there is nothing to change: the entry is there already, everybody has these
/// rights anyway, or there is no making sense of the list.
pub fn with_session(list: &[u8], rights: u32, passed_on: u8, session: &[u8]) -> Option<Vec<u8>> {
    let entries = entries(list)?;
    let is_ours = |entry: &Entry| (entry.kind, entry.passed_on, entry.rights) == (ALLOWS, passed_on, rights) && entry.name.starts_with(&OF_A_SESSION);
    let lets_all_in = |entry: &Entry| {
        let reaches = entry.passed_on & FOR_THOSE_WITHIN_ALONE == 0 && entry.passed_on & TO_ALL_WITHIN == passed_on & TO_ALL_WITHIN;
        entry.kind == ALLOWS && reaches && entry.rights & rights == rights && ALL.contains(&entry.name)
    };
    if entries.iter().any(|entry| is_ours(entry) && entry.name == session || lets_all_in(entry)) {
        return None;
    }
    let mut kept: Vec<&[u8]> = Vec::new();
    // Windows wants what was set for the thing itself first and what was handed down behind it, and in each part what denies before what allows. What
    // was handed down comes nearest folder first, and this one's is the nearest. So it goes before the first of its part that allows, which is where
    // the system has it too when it hands it down itself.
    let mut at = None;
    let is_handed_down = |entry: &Entry| entry.passed_on & HANDED_DOWN != 0;
    for entry in entries.iter().filter(|entry| !is_ours(entry)) {
        let is_behind = if passed_on & HANDED_DOWN == 0 {
            is_handed_down(entry) || !DENIES.contains(&entry.kind)
        } else {
            is_handed_down(entry) && !DENIES.contains(&entry.kind)
        };
        if is_behind {
            at.get_or_insert(kept.len());
        }
        kept.push(entry.all);
    }
    let length = u16::try_from(HEAD + session.len()).ok()?;
    let new: Vec<u8> = [ALLOWS, passed_on].into_iter().chain(length.to_le_bytes()).chain(rights.to_le_bytes()).chain(session.iter().copied()).collect();
    kept.insert(at.unwrap_or(kept.len()), &new);

    let (count, body) = (u16::try_from(kept.len()).ok()?, kept.concat());
    let length = u16::try_from(HEAD + body.len()).ok()?;
    // The version of the list stays.
    Some([[list[0], 0], length.to_le_bytes(), count.to_le_bytes(), [0, 0]].concat().into_iter().chain(body).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: u32 = 0x12_0089;
    const PERSON: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 77, 0, 0, 0];

    fn entry(kind: u8, passed_on: u8, rights: u32, name: &[u8]) -> Vec<u8> {
        [&[kind, passed_on, (HEAD + name.len()) as u8, 0], rights.to_le_bytes().as_slice(), name].concat()
    }

    fn list(entries: &[Vec<u8>]) -> Vec<u8> {
        let body = entries.concat();
        [&[2, 0], ((HEAD + body.len()) as u16).to_le_bytes().as_slice(), &(entries.len() as u16).to_le_bytes(), &[0, 0], &body].concat()
    }

    #[test]
    fn adding_a_denial_preserves_session_access_and_rejects_a_broken_list() {
        let grant = entry(0, TO_ALL_WITHIN, READ, &of(1));
        let deny = entry(1, TO_ALL_WITHIN, READ, PERSON);
        let old = list(std::slice::from_ref(&grant));
        let amended = list(&[deny.clone(), grant]);
        assert_eq!(with_denial(&old, &deny), Some(amended.clone()));
        assert_eq!(with_denial(&amended, &deny), Some(amended));
        assert_eq!(with_denial(&old[..9], &deny), None);
    }

    fn of(number: u32) -> Vec<u8> {
        session(&format!("S-1-5-5-0-{number}")).unwrap()
    }

    #[test]
    fn the_name_of_a_session_is_read_and_no_other() {
        assert_eq!(session("S-1-5-5-1-258").unwrap(), [1, 3, 0, 0, 0, 0, 0, 5, 5, 0, 0, 0, 1, 0, 0, 0, 2, 1, 0, 0]);
        for other in ["S-1-5-32-545", "S-1-5-5-1", "S-1-5-5-1-2-3", "S-1-5-5-1-x", ""] {
            assert_eq!(session(other), None, "{other}");
        }
    }

    #[test]
    fn the_entry_goes_to_where_windows_wants_it() {
        let (denied, allowed) = (|by| entry(1, by, READ, PERSON), |by| entry(0, by, READ, PERSON));
        // Set for a folder itself: behind what denies there, and before what was handed down.
        let before = [denied(3), allowed(3), denied(0x13), allowed(0x13)];
        let after = with_session(&list(&before), READ, TO_ALL_WITHIN, &of(7)).unwrap();
        assert_eq!(after, list(&[denied(3), entry(0, 3, READ, &of(7)), allowed(3), denied(0x13), allowed(0x13)]));
        // Handed down to a file: behind what denies, for that comes from the same folder.
        let before = [denied(0), allowed(0), denied(0x10), allowed(0x10)];
        let after = with_session(&list(&before), READ, HANDED_DOWN, &of(7)).unwrap();
        assert_eq!(after, list(&[denied(0), allowed(0), denied(0x10), entry(0, 0x10, READ, &of(7)), allowed(0x10)]));
        // With nothing else in its part.
        let after = with_session(&list(&[denied(0), denied(0x10)]), READ, 0, &of(7)).unwrap();
        assert_eq!(after, list(&[denied(0), entry(0, 0, READ, &of(7)), denied(0x10)]));
        for passed_on in [0, HANDED_DOWN] {
            let alone = list(&[entry(0, passed_on, READ, &of(7))]);
            assert_eq!(with_session(&list(&[]), READ, passed_on, &of(7)).unwrap(), alone);
        }
    }

    #[test]
    fn only_what_this_program_put_in_for_earlier_sessions_goes() {
        let others = [
            entry(0, 3, READ | 0x20, &of(1)),
            entry(0, 0, READ, &of(1)),
            entry(1, 3, READ, &of(1)),
            entry(0, 3, READ, PERSON),
            entry(5, 3, READ, &of(1)),
            entry(0, 0x13, READ, &of(1)),
        ];
        let before = [vec![entry(0, 3, READ, &of(1))], others[..5].to_vec(), vec![entry(0, 3, READ, &of(2))], others[5..].to_vec()].concat();
        let after = with_session(&list(&before), READ, TO_ALL_WITHIN, &of(7)).unwrap();
        assert_eq!(after, list(&[vec![entry(0, 3, READ, &of(7))], others.to_vec()].concat()));
        // However many sessions there were, the list has one entry of them.
        let mut grows = list(&others);
        for number in 10..100 {
            grows = with_session(&grows, READ, TO_ALL_WITHIN, &of(number)).unwrap();
        }
        assert_eq!(grows.len(), after.len());
    }

    #[test]
    fn nothing_is_written_where_nothing_is_missing() {
        let ours = entry(0, 3, READ, &of(7));
        assert_eq!(with_session(&list(&[ours, entry(0, 3, READ, &of(1))]), READ, TO_ALL_WITHIN, &of(7)), None);
        for all in ALL {
            assert_eq!(with_session(&list(&[entry(0, 0x13, READ | 0x20, all)]), READ, TO_ALL_WITHIN, &of(7)), None);
            assert_eq!(with_session(&list(&[entry(0, 0x10, READ, all)]), READ, HANDED_DOWN, &of(7)), None);
            // Not for this folder, not for what is in it, and not all that is needed.
            for (passed_on, rights) in [(0xb, READ), (0, READ), (3, 0x20)] {
                assert!(with_session(&list(&[entry(0, passed_on, rights, all)]), READ, TO_ALL_WITHIN, &of(7)).is_some());
            }
        }
    }

    #[test]
    fn a_list_that_is_none_is_left_alone() {
        let whole = list(&[entry(0, 0, READ, PERSON)]);
        for end in 0..whole.len() {
            assert_eq!(with_session(&whole[..end], READ, 0, &of(7)), None, "{end}");
        }
        let mut short = whole.clone();
        short[HEAD + 2] = 3;
        assert_eq!(with_session(&short, READ, 0, &of(7)), None);
        // What lies behind the last entry is room that nobody uses.
        let roomy = [whole.as_slice(), &[0; 12]].concat();
        assert_eq!(with_session(&roomy, READ, 0, &of(7)), with_session(&whole, READ, 0, &of(7)));
    }
}
