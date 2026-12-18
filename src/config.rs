use std::env::VarError;
use std::path::PathBuf;

use anyhow::{bail, Result};

use crate::paths::Paths;

const LEGACY_ADDRESS_VARIABLES: [&str; 3] = ["MEMOCAP_ADDR", "MEMOCAP_URL", "MEMOCAP_ADDRESS"];
const LEGACY_REMOTE_ERROR: &str =
    "legacy remote configuration is unsupported; unset MEMOCAP_ADDR, MEMOCAP_URL, and MEMOCAP_ADDRESS";

#[must_use]
pub fn normalize_opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

pub fn reject_legacy_remote_configuration() -> Result<()> {
    if LEGACY_ADDRESS_VARIABLES
        .iter()
        .any(|variable| legacy_address_is_configured(std::env::var(variable)))
    {
        bail!(LEGACY_REMOTE_ERROR);
    }
    Ok(())
}

fn legacy_address_is_configured(value: Result<String, VarError>) -> bool {
    match value {
        Ok(value) => !value.trim().is_empty(),
        Err(VarError::NotPresent) => false,
        Err(VarError::NotUnicode(_)) => true,
    }
}

pub fn resolve_local_target_from(address: Option<&str>, database: PathBuf) -> Result<PathBuf> {
    if normalize_opt(address).is_some() {
        bail!(LEGACY_REMOTE_ERROR);
    }
    Ok(database)
}

pub fn resolve_target() -> Result<PathBuf> {
    reject_legacy_remote_configuration()?;
    Ok(Paths::discover()?.database)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_legacy_address_is_not_treated_as_missing() {
        assert!(legacy_address_is_configured(Err(VarError::NotUnicode(
            "placeholder".into(),
        ))));
        assert!(!legacy_address_is_configured(Err(VarError::NotPresent)));
        assert!(!legacy_address_is_configured(Ok(" \t".into())));
        assert!(legacy_address_is_configured(Ok("configured".into())));
    }

    #[test]
    fn token_only_stays_local() {
        let database = PathBuf::from("/tmp/memocap.db");
        assert_eq!(
            resolve_local_target_from(None, database.clone()).unwrap(),
            database
        );
    }

    #[test]
    fn empty_address_stays_local() {
        let database = PathBuf::from("/tmp/memocap.db");
        assert_eq!(
            resolve_local_target_from(Some("  "), database.clone()).unwrap(),
            database
        );
    }

    #[test]
    fn nonempty_legacy_address_is_rejected_without_echoing_values() {
        let error = resolve_local_target_from(
            Some("http://legacy-address-secret.invalid/secret-marker"),
            PathBuf::from("/tmp/memocap.db"),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("legacy remote"));
        assert!(!error.contains("legacy-address-secret"));
        assert!(!error.contains("secret-marker"));
    }
}
