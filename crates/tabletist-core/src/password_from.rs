//! Where a session the person opens gets its database password: what the
//! app sends the backend with a Connect, a Test or an export, and what the
//! backend makes of it as the session opens, each time anew.

use tabletist_db::{Error, OnePasswordFailure, Secrets};

use crate::connections::PasswordMode;
use crate::connections::onepassword::OnePassword;
use crate::onepassword_cli::Cli;

/// Where the password comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PasswordFrom {
    /// The secrets sent with it: typed, from the keyring, or none needed.
    #[default]
    Given,
    /// Printed by a command: its words.
    Command(Vec<String>),
    /// Read from 1Password.
    OnePassword(OnePassword),
    /// 1Password, with no place in it known: it opens nothing, never
    /// something without a password or with another one.
    Nowhere,
}

impl PasswordFrom {
    /// What `mode` says, with the command and the place kept beside it.
    pub fn of(mode: PasswordMode, command: &[String], place: Option<&OnePassword>) -> Self {
        match mode {
            PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask => Self::Given,
            PasswordMode::Command => Self::Command(command.to_vec()),
            PasswordMode::OnePassword => match place {
                Some(place) => Self::OnePassword(place.clone()),
                None => Self::Nowhere,
            },
        }
    }

    /// Whether the password is sent with it: the backend fetches any other.
    pub fn is_given(&self) -> bool {
        match self {
            Self::Given => true,
            Self::Command(_) | Self::OnePassword(_) | Self::Nowhere => false,
        }
    }

    /// Whether opening it asks 1Password.
    pub fn asks_onepassword(&self) -> bool {
        match self {
            Self::OnePassword(_) => true,
            Self::Given | Self::Command(_) | Self::Nowhere => false,
        }
    }

    /// Puts the password in `secrets`, for one session. A password sent
    /// beside another source is dropped first: a fetch that fails leaves
    /// none.
    pub(crate) async fn fill(&self, secrets: &mut Secrets, cli: &Cli) -> Result<(), Error> {
        if !self.is_given() {
            secrets.password = None;
        }
        match self {
            Self::Given => Ok(()),
            Self::Command(words) => crate::password_command::fill(secrets, Some(words)).await,
            Self::OnePassword(place) => {
                secrets.password = Some(cli.read(place).await?);
                Ok(())
            }
            Self::Nowhere => Err(OnePasswordFailure::NoPlace.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::onepassword::fixture;

    #[test]
    fn each_mode_has_its_source() {
        let command = ["token".to_owned()];
        let place = fixture();
        let of = |mode| PasswordFrom::of(mode, &command, Some(&place));
        for mode in [PasswordMode::None, PasswordMode::Keyring, PasswordMode::Ask] {
            assert_eq!(of(mode), PasswordFrom::Given);
        }
        assert_eq!(
            of(PasswordMode::Command),
            PasswordFrom::Command(command.to_vec())
        );
        assert_eq!(
            of(PasswordMode::OnePassword),
            PasswordFrom::OnePassword(place.clone())
        );
        assert_eq!(
            PasswordFrom::of(PasswordMode::OnePassword, &command, None),
            PasswordFrom::Nowhere
        );
    }

    /// A source that gives nothing leaves no password another one sent.
    #[tokio::test]
    async fn a_failed_source_never_falls_back_to_a_sent_password() {
        for (from, why) in [
            (
                PasswordFrom::OnePassword(fixture()),
                OnePasswordFailure::NotInstalled,
            ),
            (PasswordFrom::Nowhere, OnePasswordFailure::NoPlace),
        ] {
            let mut secrets = Secrets {
                password: Some("stale".into()),
                ..Secrets::default()
            };
            let failed = from.fill(&mut secrets, &Cli::installed()).await;
            assert_eq!(failed, Err(Error::OnePassword(why)));
            assert_eq!(secrets.password, None);
        }
    }

    #[tokio::test]
    async fn a_given_password_is_left_as_it_is() {
        let mut secrets = Secrets {
            password: Some("typed".into()),
            ..Secrets::default()
        };
        PasswordFrom::Given
            .fill(&mut secrets, &Cli::installed())
            .await
            .unwrap();
        assert_eq!(secrets.password.as_deref(), Some("typed"));
    }
}
