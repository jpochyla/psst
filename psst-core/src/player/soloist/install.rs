//! Getting Soloist from Spotify.  It must not be redistributed, so everybody
//! has to download it on their own.
//!
//! <https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates>

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use crate::{error::Error, util::default_ureq_agent_builder};

const DOWNLOAD_URL: &str = "https://soloist-builds.spotifycdn.com";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const BINARY: &str = if cfg!(windows) {
    "soloist.exe"
} else {
    "soloist"
};

pub fn installed_binary(root: &Path) -> PathBuf {
    root.join("bin").join(BINARY)
}

/// Spotify's archive for this system, if there is one.
pub fn archive_name() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => Some("soloist_release_osx_arm64.tar.gz"),
        ("windows", "x86_64") => Some("soloist_release_windows_x86_64.zip"),
        ("linux", "x86_64") => Some("soloist_release_x86_64.tar.gz"),
        ("linux", "aarch64") => Some("soloist_release_arm64.tar.gz"),
        ("linux", "arm") => Some("soloist_release_arm32.tar.gz"),
        _ => None,
    }
}

/// Download the current build, replacing an older one.  Returns its version.
pub fn install(root: &Path, proxy_url: Option<&str>) -> Result<String, Error> {
    let archive_name = archive_name().ok_or_else(|| {
        Error::SoloistError("Spotify Soloist is not available for this system.".into())
    })?;
    let binary = installed_binary(root);
    let bin_dir = root.join("bin");
    fs::create_dir_all(&bin_dir)?;
    // On the same file system, so the finished binary can be moved in place.
    let staging = tempfile::tempdir_in(root)?;

    let url = format!("{DOWNLOAD_URL}/{archive_name}");
    log::info!("soloist: downloading {url}");
    let agent = default_ureq_agent_builder(proxy_url)
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build();
    let archive = staging.path().join(archive_name);
    io::copy(
        &mut ureq::Agent::from(agent)
            .get(&url)
            .call()?
            .body_mut()
            .as_reader(),
        &mut fs::File::create(&archive)?,
    )?;

    let version = unpack(&archive, staging.path())?;
    fs::rename(staging.path().join(BINARY), &binary)?;
    log::info!("soloist: installed {version}");
    Ok(version)
}

/// Unpack the archive and make sure the binary runs.  Returns its version.
fn unpack(archive: &Path, target: &Path) -> Result<String, Error> {
    // Reads both kinds of archives on the systems they are made for.
    let status = Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(target)
        .status()?;
    if !status.success() {
        return Err(Error::SoloistError(
            "Cannot unpack the Spotify Soloist download.".into(),
        ));
    }
    let output = Command::new(target.join(BINARY))
        .arg("--version")
        .output()?;
    if !output.status.success() {
        return Err(Error::SoloistError(format!(
            "The downloaded Spotify Soloist does not run ({}).",
            output.status
        )));
    }
    let version = String::from_utf8_lossy(&output.stdout);
    Ok(version_number(&version).into())
}

/// The number in e.g. `soloist 2.0.0.41 build 1797811283 (20261221)`.
fn version_number(output: &str) -> &str {
    let line = output.lines().next().unwrap_or_default().trim();
    line.split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::version_number;

    #[test]
    fn finds_the_version_number() {
        let output = "soloist 2.0.0.41 build 1797811283 (20261221) (macos/aarch64)\n";
        assert_eq!(version_number(output), "2.0.0.41");
        assert_eq!(version_number("unknown\n"), "unknown");
    }
}
