//! libpq's connection service file: a `[name]` line begins each service,
//! and `key=value` lines under it give its connection keywords. `#` lines
//! are comments. Each service becomes a connection of its name.

use super::libpq::Keywords;
use super::{Candidate, Skipped, Trust, Why};

pub(super) fn parse(text: &str, trust: &Trust) -> (Vec<Candidate>, Vec<Skipped>) {
    let mut services: Vec<(String, Result<Keywords, Why>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            services.push((name.trim().to_owned(), Ok(Keywords::default())));
            continue;
        }
        // A line before the first service belongs to none.
        let Some((_, service)) = services.last_mut() else {
            continue;
        };
        let Ok(keywords) = service else {
            continue;
        };
        let taken = match line.split_once('=') {
            Some((key, value)) => keywords.take(key, value),
            None => Err(Why::Malformed),
        };
        if let Err(why) = taken {
            *service = Err(why);
        }
    }
    let (mut candidates, mut skipped) = (Vec::new(), Vec::new());
    for (name, service) in services {
        match service.and_then(|keywords| keywords.candidate(name.clone(), trust)) {
            Ok(candidate) => candidates.push(candidate),
            Err(why) => skipped.push(Skipped { name, why }),
        }
    }
    (candidates, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::Note;
    use tabletist_db::TlsMode;

    #[test]
    fn each_service_becomes_a_connection_of_its_name() {
        let text = "\
# Services
[bookshop]
host=db.example.com
port = 6432
dbname=bookshop
user=reader
password=hunter2
sslmode=verify-full
sslrootcert=/etc/ssl/bookshop-ca.pem

[local]
host=localhost
dbname=scratch
";
        let (found, skipped) = parse(text, &Trust::default());
        assert!(skipped.is_empty(), "{skipped:?}");
        let shop = &found[0];
        assert_eq!(shop.name, "bookshop");
        assert_eq!(shop.spec.host, "db.example.com");
        assert_eq!(shop.spec.port, 6432);
        assert_eq!(shop.spec.tls, TlsMode::VerifyFull);
        assert_eq!(
            shop.spec.ca_file.as_deref(),
            Some(std::path::Path::new("/etc/ssl/bookshop-ca.pem"))
        );
        assert_eq!(shop.notes, vec![Note::PasswordLeft]);
        assert!(!format!("{found:?}").contains("hunter2"));
        let local = &found[1];
        assert_eq!(local.spec.tls, TlsMode::Prefer);
        assert_eq!(local.notes, vec![Note::NoUser]);
    }

    #[test]
    fn a_service_keeps_channel_binding() {
        for mode in tabletist_db::ChannelBinding::ALL {
            let text = format!("[shop]\nhost=db\nchannel_binding={}\n", mode.name());
            let (found, skipped) = parse(&text, &Trust::default());
            assert!(skipped.is_empty());
            assert_eq!(found[0].spec.channel_binding, mode);
        }
    }

    #[test]
    fn a_service_that_cannot_be_reached_as_written_is_skipped() {
        let text = "\
[socket]
dbname=x
[several]
host=a,b
[nested]
service=other
[pinned]
host=db
sslmode=disable
channel_binding=require
[odd]
host=db
sslmode=maybe
[broken]
host db
";
        let (found, skipped) = parse(text, &Trust::default());
        assert!(found.is_empty(), "{found:?}");
        let whys: Vec<_> = skipped
            .iter()
            .map(|each| (each.name.as_str(), each.why.clone()))
            .collect();
        assert_eq!(
            whys,
            vec![
                ("socket", Why::Socket),
                ("several", Why::SeveralHosts),
                ("nested", Why::Service("other".into())),
                ("pinned", Why::Requirement("channel_binding=require".into())),
                ("odd", Why::TlsMode("maybe".into())),
                ("broken", Why::Malformed),
            ]
        );
    }
}
