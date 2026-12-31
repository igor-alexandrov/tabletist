//! The preset is explicit. Recognizing a saved host never changes its settings.
use super::ConnectionForm;
use crate::i18n::{Msgid, msgid};
use tabletist_db::{ChannelBinding, Driver, NeonEndpoint, ParsedUrl, TlsMode};

const SECURITY: Msgid = msgid(
    "The Neon preset requires verify-full and channel binding. Choose PostgreSQL to use other settings.",
);

fn endpoint(driver: Driver, host: &str) -> Result<(), Msgid> {
    match NeonEndpoint::of(driver, host) {
        Some(NeonEndpoint::Direct | NeonEndpoint::Pooled) => Ok(()),
        None => Err(msgid(
            "Enter a Neon endpoint or choose PostgreSQL for another host.",
        )),
    }
}

impl ConnectionForm {
    pub fn choose_neon(&mut self) {
        self.forget_test();
        self.message = None;
        self.neon = true;
        self.url_mode = false;
        if self.host == "localhost" && self.editing.is_none() {
            self.host.clear();
            self.password.clear();
        }
        self.tls = TlsMode::VerifyFull;
        self.channel_binding = ChannelBinding::Require;
    }

    pub fn check_neon(&self) -> Result<(), Msgid> {
        if self.neon {
            endpoint(self.driver, self.host.trim())?;
            if self.tls != TlsMode::VerifyFull || self.channel_binding != ChannelBinding::Require {
                return Err(SECURITY);
            }
        }
        Ok(())
    }

    pub fn neon_url(&self) -> Result<ParsedUrl, Msgid> {
        let invalid = msgid(
            "Paste a PostgreSQL URL from the Neon Console. Check the TLS and channel binding options.",
        );
        let mut parsed = ParsedUrl::parse(&self.url).map_err(|_| invalid)?;
        let spec = &mut parsed.spec;
        match spec.driver {
            Driver::Postgres => {}
            Driver::MySql
            | Driver::Sqlite
            | Driver::Files
            | Driver::BigQuery
            | Driver::ClickHouse
            | Driver::Redis => {
                return Err(invalid);
            }
        }
        endpoint(spec.driver, &spec.host)?;
        if (parsed.names_tls && !matches!(spec.tls, TlsMode::Require | TlsMode::VerifyFull))
            || (parsed.names_channel_binding && spec.channel_binding != ChannelBinding::Require)
        {
            return Err(SECURITY);
        }
        spec.tls = TlsMode::VerifyFull;
        spec.channel_binding = ChannelBinding::Require;
        parsed.names_tls = true;
        parsed.names_channel_binding = true;
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neon_rejects_other_targets() {
        let mut form = ConnectionForm::default();
        form.retype(Driver::Postgres);
        form.choose_neon();
        assert!(form.host.is_empty());
        assert!(form.to_spec().is_err());
        for url in [
            "mysql://role@ep-book.us-east-2.aws.neon.tech/shop",
            "postgres://role@other.example/shop",
            "postgres://role@ep-book-pooler.us-east-2.aws.neon.tech.example/shop",
            "sqlite:///tmp/shop.db",
        ] {
            form.url = url.into();
            assert!(form.neon_url().is_err());
        }
    }

    #[test]
    fn neon_preserves_both_endpoint_types_and_requires_secure_settings() {
        for host in [
            "ep-book.us-east-2.aws.neon.tech",
            "ep-book-pooler.c-2.us-east-2.aws.neon.tech",
        ] {
            let mut form = ConnectionForm::default();
            form.retype(Driver::Postgres);
            form.choose_neon();
            for option in [
                "sslmode=disable",
                "sslmode=prefer",
                "sslmode=verify-ca",
                "channel_binding=prefer",
                "channel_binding=disable",
            ] {
                form.url = format!("postgres://role@{host}/shop?{option}");
                assert!(form.neon_url().is_err(), "{option}");
            }
            for option in [
                "",
                "?sslmode=require",
                "?sslmode=verify-full&channel_binding=require",
            ] {
                form.url = format!("postgres://role@{host}/shop{option}");
                let parsed = form.neon_url().unwrap();
                assert_eq!(parsed.spec.host, host);
                assert_eq!(parsed.spec.tls, TlsMode::VerifyFull);
                assert_eq!(parsed.spec.channel_binding, ChannelBinding::Require);
            }
            form.host = host.into();
            form.port = "5432".into();
            form.user = "role".into();
            form.url.clear();
            assert_eq!(form.to_spec().unwrap().host, host);
            form.tls = TlsMode::Require;
            assert!(form.to_spec().is_err());
            form.tls = TlsMode::VerifyFull;
            form.channel_binding = ChannelBinding::Prefer;
            assert!(form.to_spec().is_err());
        }
    }
}
