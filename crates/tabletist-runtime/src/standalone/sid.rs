//! A Windows security identifier, as bytes and as text, and which of them a
//! profile may name. Pure: the same on every system, so that it is tested
//! on each.

/// The most subauthorities a SID has.
const MAX_PARTS: usize = 15;

/// The most users a profile names.
const MOST: usize = 64;

/// A security identifier of revision 1.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sid {
    authority: u64,
    /// The subauthorities; those past `count` are 0.
    parts: [u32; MAX_PARTS],
    count: usize,
}

/// `S-1-5-18`, the operating system's own account.
pub const SYSTEM: Sid = Sid::nt(&[18]);

/// `S-1-5-32-544`, the computer's administrators.
pub const ADMINISTRATORS: Sid = Sid::nt(&[32, 544]);

/// The service that owns Windows' own files.
pub const TRUSTED_INSTALLER: Sid = Sid::nt(&[
    80,
    956_008_885,
    3_418_522_649,
    1_831_038_044,
    1_853_292_631,
    2_271_478_464,
]);

impl Sid {
    /// One of the NT authority's, `S-1-5-...`.
    const fn nt(of: &[u32]) -> Self {
        let mut parts = [0; MAX_PARTS];
        let mut at = 0;
        while at < of.len() {
            parts[at] = of[at];
            at += 1;
        }
        Self {
            authority: 5,
            parts,
            count: of.len(),
        }
    }

    fn parts(&self) -> &[u32] {
        &self.parts[..self.count]
    }

    /// The SID at the start of `bytes`, and how many bytes it takes; `None`
    /// where there is no whole SID of revision 1.
    pub fn read(bytes: &[u8]) -> Option<(Self, usize)> {
        let (head, rest) = bytes.split_at_checked(8)?;
        let count = usize::from(head[1]);
        if head[0] != 1 || count > MAX_PARTS {
            return None;
        }
        let mut parts = [0; MAX_PARTS];
        let (fours, _) = rest.get(..count * 4)?.as_chunks();
        for (part, four) in parts.iter_mut().zip(fours) {
            *part = u32::from_le_bytes(*four);
        }
        let authority = head[2..]
            .iter()
            .fold(0, |whole, byte| whole << 8 | u64::from(*byte));
        let sid = Self {
            authority,
            parts,
            count,
        };
        Some((sid, 8 + count * 4))
    }

    /// The SID `text` writes in the one form Windows writes it in:
    /// `S-1-`, the authority and the subauthorities in plain decimal.
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = text.strip_prefix("S-1-")?.split('-');
        let authority = u64::from(numbers.next()?.parse::<u32>().ok()?);
        let mut parts = [0; MAX_PARTS];
        let mut count = 0;
        for number in numbers {
            *parts.get_mut(count)? = number.parse().ok()?;
            count += 1;
        }
        let sid = Self {
            authority,
            parts,
            count,
        };
        // `+5`, `05` and the like read as numbers and are not that form.
        (sid.to_string() == text).then_some(sid)
    }

    /// Whether it may be one user's, as far as its form tells: a local or
    /// domain account, a Microsoft Entra one, a service's or an application
    /// pool's. A group of a domain has the form of an account; a profile
    /// that names one admits nobody, since only a token's user is compared.
    pub fn may_be_a_user(&self) -> bool {
        if *self == TRUSTED_INSTALLER {
            return false;
        }
        matches!(
            (self.authority, self.parts()),
            (5, [21, _, _, _, _] | [80 | 82, _, _, _, _, _]) | (12, [1, _, _, _, _])
        )
    }
}

impl std::fmt::Display for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Windows writes an authority of 2^32 or more in hexadecimal.
        if self.authority > u64::from(u32::MAX) {
            write!(f, "S-1-0x{:012X}", self.authority)?;
        } else {
            write!(f, "S-1-{}", self.authority)?;
        }
        self.parts()
            .iter()
            .try_for_each(|part| write!(f, "-{part}"))
    }
}

impl std::fmt::Debug for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

/// The users a profile's `allowed_sids` names, or what is wrong with it. No
/// message repeats what is written there.
pub fn allowed(written: &[String]) -> Result<Vec<Sid>, String> {
    if written.is_empty() || written.len() > MOST {
        return Err(format!("allowed_sids holds 1 to {MOST} user SIDs"));
    }
    let mut allowed = Vec::with_capacity(written.len());
    for (at, text) in written.iter().enumerate() {
        let nth = at + 1;
        let sid = Sid::parse(text).ok_or_else(|| {
            format!("allowed_sids: entry {nth} is not a SID as Windows writes it")
        })?;
        if !sid.may_be_a_user() {
            return Err(format!(
                "allowed_sids: entry {nth} is not a user's: the command line runs as the \
                 workload's own user"
            ));
        }
        if allowed.contains(&sid) {
            return Err(format!("allowed_sids: entry {nth} is there twice"));
        }
        allowed.push(sid);
    }
    Ok(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1007";

    fn bytes(count: u8) -> Vec<u8> {
        let mut bytes = vec![1, count, 0, 0, 0, 0, 0, 5];
        for part in 1..=u32::from(count) {
            bytes.extend(part.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_sid_is_read_from_bytes_at_every_count() {
        for count in [0_u8, 1, 15] {
            let whole = bytes(count);
            let (sid, taken) = Sid::read(&whole).unwrap();
            assert_eq!(taken, whole.len());
            assert_eq!(sid.parts().len(), usize::from(count));
            for short in 0..whole.len() {
                assert_eq!(Sid::read(&whole[..short]), None, "{count} parts, {short}");
            }
        }
        assert_eq!(Sid::read(&bytes(16)), None);
        let mut revision = bytes(1);
        revision[0] = 2;
        assert_eq!(Sid::read(&revision), None);
    }

    #[test]
    fn the_well_known_ones_are_what_windows_writes() {
        assert_eq!(SYSTEM.to_string(), "S-1-5-18");
        assert_eq!(ADMINISTRATORS.to_string(), "S-1-5-32-544");
        let written = [
            1, 2, 0, 0, 0, 0, 0, 5, 0x20, 0, 0, 0, 0x20, 2, 0, 0, // then more
            0xff,
        ];
        assert_eq!(Sid::read(&written), Some((ADMINISTRATORS, 16)));
        let long = Sid::read(&[1, 1, 1, 0, 0, 0, 0, 0, 7, 0, 0, 0]).unwrap().0;
        assert_eq!(long.to_string(), "S-1-0x010000000000-7");
    }

    #[test]
    fn only_the_canonical_text_is_a_sid() {
        assert_eq!(Sid::parse(USER).unwrap().to_string(), USER);
        for text in [
            "",
            "S-1-",
            "S-1-5-",
            "s-1-5-18",
            "S-2-5-18",
            "S-1-05-18",
            "S-1-5-+18",
            "S-1-5-018",
            " S-1-5-18",
            "S-1-5-18 ",
            "S-1-5-4294967296",
            "S-1-0x5-18",
            "S-1-5-1-2-3-4-5-6-7-8-9-10-11-12-13-14-15-16",
            "BA",
            "ci",
        ] {
            assert_eq!(Sid::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_profile_names_users_and_nothing_wider() {
        for user in [
            USER,
            "S-1-12-1-1-2-3-4",
            "S-1-5-80-1-2-3-4-5",
            "S-1-5-82-1-2-3-4-5",
        ] {
            assert_eq!(allowed(&[user.into()]).unwrap().len(), 1, "{user}");
        }
        for wider in [
            "S-1-1-0",
            "S-1-5-11",
            "S-1-5-18",
            "S-1-5-19",
            "S-1-5-20",
            "S-1-5-32-544",
            "S-1-5-32-545",
            "S-1-5-80-0",
            "S-1-3-0",
            &TRUSTED_INSTALLER.to_string(),
        ] {
            let why = allowed(&[wider.into()]).unwrap_err();
            assert!(why.contains("not a user's"), "{wider}: {why}");
        }
        assert!(allowed(&[]).is_err());
        assert!(allowed(&[USER.into(), USER.into()]).is_err());
        let many = |count: u32| -> Vec<String> {
            (0..count)
                .map(|id| format!("S-1-5-21-1-2-3-{id}"))
                .collect()
        };
        assert!(allowed(&many(64)).is_ok());
        assert!(allowed(&many(65)).is_err());
        let why = allowed(&["zz-sentinel".into()]).unwrap_err();
        assert!(!why.contains("zz-sentinel"), "{why}");
    }
}
