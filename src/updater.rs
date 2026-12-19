use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::time::Duration;

const RELEASE_URL: &str =
    "https://api.github.com/repos/Dofunities/dofunities-window-switcher/releases/latest";
const MAX_BINARY_SIZE: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Available {
    pub version: Version,
    url: String,
    digest: String,
    size: u64,
}

#[cfg(test)]
impl Available {
    pub(crate) fn for_test() -> Self {
        Self {
            version: Version::new(1, 2, 3),
            url: String::new(),
            digest: String::new(),
            size: 0,
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("dofunities/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| error.to_string())
}

fn asset_name() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("dofunities-windows-x86_64.exe"),
        ("macos", "x86_64") => Ok("dofunities-macos-x86_64"),
        ("macos", "aarch64") => Ok("dofunities-macos-aarch64"),
        _ => Err("Cette plateforme ne dispose pas de mise à jour automatique.".into()),
    }
}

fn select_release(
    release: Release,
    current: &Version,
    name: &str,
) -> Result<Option<Available>, String> {
    let version = Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    )
    .map_err(|error| format!("Version publiée invalide : {error}"))?;
    if version <= *current {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name)
        .ok_or("La nouvelle version ne contient pas de fichier pour cette plateforme.")?;
    let digest = asset
        .digest
        .and_then(|digest| digest.strip_prefix("sha256:").map(str::to_owned))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("La somme de contrôle SHA-256 de la mise à jour est absente ou invalide.")?;
    if asset.size == 0 || asset.size > MAX_BINARY_SIZE {
        return Err("La taille du fichier de mise à jour est invalide.".into());
    }
    let expected_prefix =
        "https://github.com/Dofunities/dofunities-window-switcher/releases/download/";
    if !asset.browser_download_url.starts_with(expected_prefix) {
        return Err("L’adresse du fichier de mise à jour est invalide.".into());
    }
    Ok(Some(Available {
        version,
        url: asset.browser_download_url,
        digest,
        size: asset.size,
    }))
}

pub fn check() -> Result<Option<Available>, String> {
    let response = client()?
        .get(RELEASE_URL)
        .send()
        .map_err(|error| error.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("Aucune version publiée ou dépôt inaccessible.".into());
    }
    let release = response
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json::<Release>()
        .map_err(|error| format!("Réponse GitHub invalide : {error}"))?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())?;
    select_release(release, &current, asset_name()?)
}

pub fn install(update: &Available) -> Result<(), String> {
    let response = client()?
        .get(&update.url)
        .send()
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?;
    let mut file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    verify_download(response, &mut file, update)?;
    file.flush().map_err(|error| error.to_string())?;
    self_replace::self_replace(file.path())
        .map_err(|error| format!("Installation impossible : {error}"))
}

fn verify_download(
    mut response: impl Read,
    mut file: impl Write,
    update: &Available,
) -> Result<(), String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let count = response
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        size += count as u64;
        if size > update.size || size > MAX_BINARY_SIZE {
            return Err("Le fichier téléchargé dépasse la taille annoncée.".into());
        }
        let chunk = buffer
            .get(..count)
            .ok_or("Lecture du téléchargement invalide.")?;
        hash.update(chunk);
        file.write_all(chunk).map_err(|error| error.to_string())?;
    }
    let digest = hex_digest(&hash.finalize());
    if size != update.size || digest != update.digest.to_ascii_lowercase() {
        return Err("La vérification du fichier téléchargé a échoué.".into());
    }
    Ok(())
}

fn hex_digest(digest: &[u8]) -> String {
    use std::fmt::Write as _;
    digest
        .iter()
        .fold(String::with_capacity(digest.len() * 2), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            tag_name: version.into(),
            assets: vec![Asset {
                name: "test".into(),
                browser_download_url: "https://github.com/Dofunities/dofunities-window-switcher/releases/download/v1/test".into(),
                digest: Some(format!("sha256:{}", "a".repeat(64))),
                size: 12,
            }],
        }
    }

    #[test]
    fn selects_only_newer_compatible_release() {
        let current = Version::parse("1.0.0").unwrap();
        assert!(
            select_release(release("v1.0.0"), &current, "test")
                .unwrap()
                .is_none()
        );
        assert!(
            select_release(release("v0.9.0"), &current, "test")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            select_release(release("v1.1.0"), &current, "test")
                .unwrap()
                .unwrap()
                .version,
            Version::parse("1.1.0").unwrap()
        );
        assert!(select_release(release("v1.1.0"), &current, "other").is_err());
    }

    #[test]
    fn rejects_missing_digest_oversized_file_and_untrusted_url() {
        let current = Version::parse("1.0.0").unwrap();
        let mut bad = release("v1.1.0");
        bad.assets[0].digest = None;
        assert!(select_release(bad, &current, "test").is_err());
        let mut bad = release("v1.1.0");
        bad.assets[0].size = MAX_BINARY_SIZE + 1;
        assert!(select_release(bad, &current, "test").is_err());
        let mut bad = release("v1.1.0");
        bad.assets[0].browser_download_url = "https://example.com/test".into();
        assert!(select_release(bad, &current, "test").is_err());
    }

    #[test]
    fn download_must_match_size_and_digest() {
        let content = b"valid binary";
        let mut update =
            select_release(release("v1.1.0"), &Version::parse("1.0.0").unwrap(), "test")
                .unwrap()
                .unwrap();
        update.size = content.len() as u64;
        update.digest = hex_digest(&Sha256::digest(content));
        let mut output = Vec::new();
        assert!(verify_download(&content[..], &mut output, &update).is_ok());
        assert_eq!(output, content);
        assert!(verify_download(&b"invalid data"[..], Vec::new(), &update).is_err());
        assert!(verify_download(&content[..content.len() - 1], Vec::new(), &update).is_err());
        assert!(verify_download(&b"valid binary extra"[..], Vec::new(), &update).is_err());
    }
}
