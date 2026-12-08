//! Font setup — installing a Nerd Font for luxe's icons, and naming the setting that uses it.
//!
//! Setup's Icons step calls [`install`] when the reader asks for a font. It downloads JetBrainsMono
//! Nerd Font Mono from the latest Nerd Fonts release, the first line of releases with the OpenAI and
//! Claude marks (3.5), and copies four faces into the reader's own font folder: no admin rights and
//! no package manager, whose builds can lag a release. `curl` and `tar` do the work because every
//! supported OS ships both, which keeps an HTTP stack out of core. Installing a font doesn't make a
//! terminal draw with it, so [`terminal_hint`] names the setting that does.

mod terminal;

#[cfg(test)]
mod tests;

pub use terminal::{terminal_hint, TerminalHint};

use crate::program::{run_bounded, BoundedRunError};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The font's family name, as a font picker lists it.
pub const FONT_FAMILY: &str = "JetBrainsMono Nerd Font Mono";

/// The short family name, the one config files take.
pub const FONT_SHORT_FAMILY: &str = "JetBrainsMono NFM";

/// Where the archives are. `latest` always has the brand marks: they arrived in 3.5.
const RELEASE_URL: &str = "https://github.com/ryanoasis/nerd-fonts/releases/latest/download";

/// The faces copied, each with the style Windows registers it under. A terminal draws with these
/// four; the family's other weights are ones nobody sets.
const FACES: [(&str, &str); 4] = [
    ("JetBrainsMonoNerdFontMono-Regular.ttf", "Regular"),
    ("JetBrainsMonoNerdFontMono-Bold.ttf", "Bold"),
    ("JetBrainsMonoNerdFontMono-Italic.ttf", "Italic"),
    ("JetBrainsMonoNerdFontMono-BoldItalic.ttf", "Bold Italic"),
];

/// Longest the download may take; the Windows zip is the large one.
const DOWNLOAD_DEADLINE: Duration = Duration::from_secs(300);

/// Longest any other step may take.
const STEP_DEADLINE: Duration = Duration::from_secs(60);

/// Where per-user fonts are registered on Windows.
const WINDOWS_FONT_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts";

/// The three ways a machine keeps a user's fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontPlatform {
    /// A fontconfig folder, refreshed with `fc-cache`
    Linux,
    /// `~/Library/Fonts`, which macOS watches
    MacOs,
    /// The per-user font folder, plus a registry entry for each file
    Windows,
}

impl FontPlatform {
    /// The platform this build runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Windows' `tar` reads zip but may lack xz; everywhere else the much smaller `.tar.xz`.
    fn archive(self) -> &'static str {
        match self {
            Self::Windows => "JetBrainsMono.zip",
            Self::Linux | Self::MacOs => "JetBrainsMono.tar.xz",
        }
    }
}

/// What [`install`] fetches and where it puts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    /// How the folder is kept, which decides the last step
    pub platform: FontPlatform,
    /// The release archive
    pub archive_url: String,
    /// The folder the faces are copied into
    pub folder: PathBuf,
}

impl InstallPlan {
    /// The plan for this machine, from its environment and home folder.
    pub fn for_this_machine() -> Result<Self, FontSetupError> {
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self::new(FontPlatform::current(), &env, crate::user_dirs::home_dir())
    }

    /// The plan for `platform`, reading folders from `env` and `home`.
    pub fn new(
        platform: FontPlatform,
        env: &dyn Fn(&str) -> Option<PathBuf>,
        home: Option<PathBuf>,
    ) -> Result<Self, FontSetupError> {
        let folder = font_folder(platform, env, home).ok_or(FontSetupError::NoFontFolder)?;
        let archive_url = format!("{RELEASE_URL}/{}", platform.archive());
        Ok(Self { platform, archive_url, folder })
    }
}

/// The reader's own font folder. luxe's faces get a folder of their own on Linux, so removing them
/// is removing one folder.
fn font_folder(
    platform: FontPlatform,
    env: &dyn Fn(&str) -> Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    match platform {
        FontPlatform::Linux => env("XDG_DATA_HOME")
            .filter(|dir| dir.is_absolute())
            .or_else(|| home.map(|home| home.join(".local").join("share")))
            .map(|data| data.join("fonts").join("luxe")),
        FontPlatform::MacOs => home.map(|home| home.join("Library").join("Fonts")),
        FontPlatform::Windows => {
            env("LOCALAPPDATA").map(|dir| dir.join("Microsoft").join("Windows").join("Fonts"))
        }
    }
}

/// What an install left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFont {
    /// The folder the faces went into
    pub folder: PathBuf,
    /// Each face, by its path
    pub files: Vec<PathBuf>,
}

/// Why a font install stopped.
#[derive(Debug, thiserror::Error)]
pub enum FontSetupError {
    /// Neither the environment nor the home folder says where fonts go.
    #[error("no folder to install fonts into: the home folder is unknown")]
    NoFontFolder,
    /// A program the install runs isn't on this machine.
    ///
    /// Args: the program.
    #[error("`{0}` is needed to install the font and was not found")]
    MissingProgram(&'static str),
    /// A program couldn't be started or ran out of time.
    #[error("`{program}` didn't finish: {error}")]
    Run {
        /// The program
        program: &'static str,
        /// What went wrong
        error: BoundedRunError,
    },
    /// A program ran and failed.
    #[error("`{program}` failed ({status}): {stderr}")]
    Failed {
        /// The program
        program: &'static str,
        /// How it exited
        status: std::process::ExitStatus,
        /// What it said, trimmed
        stderr: String,
    },
    /// The release archive didn't hold a face it always has.
    ///
    /// Args: the face's file name.
    #[error("the download has no {0}")]
    MissingFace(&'static str),
    /// A file or folder couldn't be written.
    #[error("could not write {}: {error}", path.display())]
    Write {
        /// What was being written
        path: PathBuf,
        /// Why it failed
        error: std::io::Error,
    },
}

/// Download the font, unpack the four faces into `plan.folder`, and tell the system they're there.
pub async fn install(plan: &InstallPlan) -> Result<InstalledFont, FontSetupError> {
    let staging = Staging::create()?;
    let archive = staging.path.join(plan.platform.archive());
    run_step("curl", download_args(&plan.archive_url, &archive), DOWNLOAD_DEADLINE).await?;
    let files = unpack_faces(&archive, &staging.path, &plan.folder).await?;
    announce(plan, &files).await?;
    tracing::info!(folder = %plan.folder.display(), "installed the nerd font");
    Ok(InstalledFont { folder: plan.folder.clone(), files })
}

/// Pull the faces out of `archive` into `staging`, then copy them into `folder`.
async fn unpack_faces(
    archive: &Path,
    staging: &Path,
    folder: &Path,
) -> Result<Vec<PathBuf>, FontSetupError> {
    run_step("tar", unpack_args(archive, staging), STEP_DEADLINE).await?;
    place_faces(staging, folder)
}

/// `curl`, failing on an HTTP error, following the release redirect, and refusing anything but
/// HTTPS on the way.
fn download_args(url: &str, archive: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> =
        ["-fsSL", "--proto", "=https", "--retry", "2", "-o"].map(OsString::from).into();
    args.push(archive.into());
    args.push(url.into());
    args
}

/// `tar`, naming each face so nothing else in the archive is written, a path in it included.
fn unpack_args(archive: &Path, staging: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-xf".into(), archive.into(), "-C".into(), staging.into()];
    args.extend(FACES.iter().map(|(file, _)| OsString::from(file)));
    args
}

/// Copy each face from `staging` into `folder`, creating it.
fn place_faces(staging: &Path, folder: &Path) -> Result<Vec<PathBuf>, FontSetupError> {
    let written = |path: &Path| {
        let path = path.to_path_buf();
        move |error| FontSetupError::Write { path, error }
    };
    std::fs::create_dir_all(folder).map_err(written(folder))?;
    let mut files = Vec::new();
    for (file, _) in FACES {
        let unpacked = staging.join(file);
        if !unpacked.is_file() {
            return Err(FontSetupError::MissingFace(file));
        }
        let placed = folder.join(file);
        std::fs::copy(&unpacked, &placed).map_err(written(&placed))?;
        files.push(placed);
    }
    Ok(files)
}

/// The step after copying: fontconfig's cache on Linux, the registry on Windows. macOS watches its
/// font folder on its own.
async fn announce(plan: &InstallPlan, files: &[PathBuf]) -> Result<(), FontSetupError> {
    match plan.platform {
        FontPlatform::MacOs => Ok(()),
        FontPlatform::Linux => refresh_font_cache(&plan.folder).await,
        FontPlatform::Windows => {
            for (path, (_, style)) in files.iter().zip(FACES) {
                run_step("reg", register_args(path, style), STEP_DEADLINE).await?;
            }
            Ok(())
        }
    }
}

/// Without fontconfig there is no cache to refresh, and the terminal finds fonts some other way.
async fn refresh_font_cache(folder: &Path) -> Result<(), FontSetupError> {
    if program_path("fc-cache").is_none() {
        tracing::debug!("no fc-cache; skipping the font cache refresh");
        return Ok(());
    }
    run_step("fc-cache", vec!["-f".into(), folder.into()], STEP_DEADLINE).await
}

/// `reg add` for one face, under the name Windows' own installer gives it.
fn register_args(path: &Path, style: &str) -> Vec<OsString> {
    let name = format!("{FONT_SHORT_FAMILY} {style} (TrueType)");
    let mut args: Vec<OsString> = vec!["add".into(), WINDOWS_FONT_KEY.into(), "/v".into()];
    args.extend([name.into(), "/t".into(), "REG_SZ".into(), "/d".into(), path.into(), "/f".into()]);
    args
}

/// Run `program` with `args`, bounded by `deadline`; a non-zero exit is an error with its words.
async fn run_step(
    program: &'static str,
    args: Vec<OsString>,
    deadline: Duration,
) -> Result<(), FontSetupError> {
    let path = program_path(program).ok_or(FontSetupError::MissingProgram(program))?;
    let mut command = crate::program::captured_command(path, &[], &std::env::temp_dir());
    command.args(args);
    let output = run_bounded(command, deadline)
        .await
        .map_err(|error| FontSetupError::Run { program, error })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(FontSetupError::Failed { program, status: output.status, stderr })
}

/// Windows' own `curl`, `tar` and `reg` first: Git for Windows puts a GNU `tar` on `PATH` that
/// can't read zip and takes `C:` for a remote host.
fn program_path(program: &str) -> Option<PathBuf> {
    let system = std::env::var_os("SystemRoot")
        .filter(|_| cfg!(windows))
        .map(|root| PathBuf::from(root).join("System32").join(format!("{program}.exe")))
        .filter(|path| path.is_file());
    system.or_else(|| crate::program::resolve(program))
}

/// A scratch folder under luxe's cache for the archive, removed however the install ends.
struct Staging {
    path: PathBuf,
}

impl Staging {
    fn create() -> Result<Self, FontSetupError> {
        let path =
            crate::user_dirs::luxe_cache_dir().join(format!("font-setup-{}", std::process::id()));
        std::fs::create_dir_all(&path)
            .map_err(|error| FontSetupError::Write { path: path.clone(), error })?;
        Ok(Self { path })
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.path) {
            tracing::debug!(%error, path = %self.path.display(), "could not remove the font download");
        }
    }
}
