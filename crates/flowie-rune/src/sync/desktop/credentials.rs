//! A single exact account per consent. The service and account contain
//! neither a notebook name nor an address. All vault I/O runs off-thread.
use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};

use super::{Fault, Op};
use crate::sync::{endpoint, valid_token};

pub(super) const SERVICE: &str = "org.flowie.rune.sync.v1";

pub(super) fn valid_remote(value: Option<&str>) -> bool {
    value
        .and_then(|key| key.strip_prefix("rune-server-v1:"))
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    pub(super) server: String,
    pub(super) token: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    account: String,
    automatic: bool,
    login: Login,
}

impl From<CredentialError> for Fault {
    fn from(value: CredentialError) -> Self {
        // Never forward backend diagnostics, which can include private data.
        match value {
            CredentialError::Denied => Self::Denied,
            CredentialError::Unsupported => Self::Unsupported,
            CredentialError::Invalid | CredentialError::Empty => Self::Invalid,
            CredentialError::Failed(_) => Self::Vault,
        }
    }
}

pub(super) fn system() -> Result<Credentials, Fault> {
    #[cfg(test)]
    {
        // Even tests with a real Runtime and a temporary SQLite database
        // must explicitly pass Credentials::memory() to exercise the vault.
        Err(Fault::Unsupported)
    }
    #[cfg(not(test))]
    {
        let vault = Credentials::system();
        vault.is_persistent().then_some(vault).ok_or(Fault::Unsupported)
    }
}

impl Saved {
    fn write(&self, vault: &Credentials) -> Result<(), Fault> {
        let mut bytes = serde_json::to_vec(self).map_err(|_| Fault::Invalid)?;
        let result = vault.write_account(SERVICE, &self.account, &bytes);
        bytes.fill(0);
        result.map_err(Into::into)
    }

    fn read(vault: &Credentials, account: &str) -> Result<Self, Fault> {
        let entry = vault.read_account(SERVICE, account)?.ok_or(Fault::Missing)?;
        let saved: Self = serde_json::from_slice(entry.secret()).map_err(|_| Fault::Invalid)?;
        if entry.account() != account
            || saved.account != account
            || endpoint(&saved.login.server).as_deref() != Some(saved.login.server.as_str())
            || !valid_token(&saved.login.token)
        {
            return Err(Fault::Invalid);
        }
        Ok(saved)
    }
}

pub(super) fn run(
    vault: &Credentials,
    account: &str,
    op: Op,
    login: Option<Login>,
    expected: Option<&str>,
) -> Result<Option<Login>, Fault> {
    if matches!(op, Op::Resume { .. } | Op::Pause) && !valid_remote(expected) {
        return Err(Fault::Changed);
    }
    match op {
        Op::Save { automatic } => {
            let login = login.ok_or(Fault::Invalid)?;
            let saved = Saved { account: account.to_owned(), automatic, login };
            saved.write(vault)?;
            Ok(Some(saved.login))
        }
        Op::Resume { automatic, startup } => {
            let mut saved = Saved::read(vault, account)?;
            if expected != Some(super::book::remote(&saved.login.server).as_str()) {
                return Err(Fault::Changed);
            }
            if startup {
                if !saved.automatic || !automatic {
                    return Err(Fault::Changed);
                }
            } else if saved.automatic != automatic {
                // Only an explicit Connect can authorize automatic startup.
                saved.automatic = automatic;
                saved.write(vault)?;
            }
            Ok(Some(saved.login))
        }
        Op::Pause => {
            let mut saved = match Saved::read(vault, account) {
                Err(Fault::Missing) => return Ok(None),
                result => result?,
            };
            if expected != Some(super::book::remote(&saved.login.server).as_str()) {
                return Err(Fault::Changed);
            }
            if saved.automatic {
                saved.automatic = false;
                saved.write(vault)?;
            }
            Ok(None)
        }
        Op::Forget => {
            vault.delete_account(SERVICE, account)?;
            Ok(None)
        }
    }
}
