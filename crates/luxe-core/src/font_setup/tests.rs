use super::*;
use std::path::PathBuf;

fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<PathBuf> {
    move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| PathBuf::from(value))
}

fn text_env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
}

/// Each platform's faces land in the reader's own font folder. Breaks if Linux stops giving luxe a
/// folder of its own, or a platform reads the wrong variable.
#[test]
fn each_platform_installs_into_the_users_own_font_folder() {
    let home = Some(PathBuf::from("/home").join("ada"));
    let linux = InstallPlan::new(FontPlatform::Linux, &env_of(&[]), home.clone()).unwrap();
    assert_eq!(
        linux.folder,
        PathBuf::from("/home").join("ada").join(".local").join("share").join("fonts").join("luxe")
    );
    let mac = InstallPlan::new(FontPlatform::MacOs, &env_of(&[]), home.clone()).unwrap();
    assert_eq!(mac.folder, PathBuf::from("/home").join("ada").join("Library").join("Fonts"));
    let windows_env = env_of(&[("LOCALAPPDATA", "/appdata")]);
    let windows = InstallPlan::new(FontPlatform::Windows, &windows_env, home).unwrap();
    assert_eq!(
        windows.folder,
        PathBuf::from("/appdata").join("Microsoft").join("Windows").join("Fonts")
    );
}

/// `XDG_DATA_HOME` moves the Linux folder, but only when it's absolute, as the spec says. Breaks if
/// a relative value is taken, which would install under whatever folder luxe started in. Unix only:
/// `/data` has no drive, so Windows doesn't call it absolute.
#[cfg(unix)]
#[test]
fn linux_follows_an_absolute_xdg_data_home_only() {
    let home = Some(PathBuf::from("/home").join("ada"));
    let moved = env_of(&[("XDG_DATA_HOME", "/data")]);
    let plan = InstallPlan::new(FontPlatform::Linux, &moved, home.clone()).unwrap();
    assert_eq!(plan.folder, PathBuf::from("/data").join("fonts").join("luxe"));
    let relative = env_of(&[("XDG_DATA_HOME", "data")]);
    let plan = InstallPlan::new(FontPlatform::Linux, &relative, home).unwrap();
    assert_eq!(
        plan.folder,
        PathBuf::from("/home").join("ada").join(".local").join("share").join("fonts").join("luxe")
    );
}

/// No home and no variable is an error, not a folder made up. Breaks if a missing home falls back
/// to a relative path.
#[test]
fn no_home_means_no_plan() {
    let plan = InstallPlan::new(FontPlatform::MacOs, &env_of(&[]), None);
    assert!(matches!(plan, Err(FontSetupError::NoFontFolder)));
    let plan = InstallPlan::new(FontPlatform::Windows, &env_of(&[]), Some("/home/ada".into()));
    assert!(matches!(plan, Err(FontSetupError::NoFontFolder)));
}

/// The archive comes from the latest release, the line with the brand marks, and Windows gets the
/// zip its `tar` reads. Breaks if the URL pins an older release or the archives swap.
#[test]
fn the_archive_is_the_latest_release_in_a_format_each_tar_reads() {
    let home = Some(PathBuf::from("/home").join("ada"));
    let linux = InstallPlan::new(FontPlatform::Linux, &env_of(&[]), home).unwrap();
    assert_eq!(
        linux.archive_url,
        "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/JetBrainsMono.tar.xz"
    );
    let windows_env = env_of(&[("LOCALAPPDATA", "/appdata")]);
    let windows = InstallPlan::new(FontPlatform::Windows, &windows_env, None).unwrap();
    assert!(windows.archive_url.ends_with("/latest/download/JetBrainsMono.zip"));
}

/// The download refuses to leave HTTPS, even through a redirect. Breaks if `--proto` goes.
#[test]
fn the_download_stays_on_https() {
    let args = download_args("https://example.test/font.zip", Path::new("/tmp/font.zip"));
    let args: Vec<String> = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let proto = args.iter().position(|arg| arg == "--proto").unwrap();
    assert_eq!(args[proto + 1], "=https");
    assert_eq!(args[0], "-fsSL", "an HTTP error fails the download");
    assert_eq!(args.last().map(String::as_str), Some("https://example.test/font.zip"));
}

/// Unpacking names the four faces, so nothing else in the archive is written. Breaks if the
/// member list goes and `tar` writes the whole archive, paths and all.
#[test]
fn unpacking_names_only_the_faces() {
    let args = unpack_args(Path::new("/tmp/a.tar.xz"), Path::new("/tmp/out"));
    let members: Vec<String> =
        args[4..].iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    assert_eq!(members.len(), 4);
    assert!(members.iter().all(|member| member.starts_with("JetBrainsMonoNerdFontMono-")));
}

/// Windows registers each face per user, under the name its own installer uses. Breaks if the key
/// moves to the machine hive, which needs admin.
#[test]
fn windows_registers_each_face_for_this_user() {
    let args = register_args(Path::new(r"C:\fonts\a.ttf"), "Bold Italic");
    let args: Vec<String> = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    assert!(args[1].starts_with(r"HKCU\"));
    assert!(args.contains(&"JetBrainsMono NFM Bold Italic (TrueType)".to_string()));
    assert!(args.contains(&r"C:\fonts\a.ttf".to_string()));
}

/// The faces are copied in, and a missing one is named rather than leaving a partial family.
/// Breaks if a missing face is skipped quietly.
#[test]
fn placing_copies_every_face_and_names_a_missing_one() {
    let staging = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("fonts");
    for (file, _) in FACES {
        std::fs::write(staging.path().join(file), b"font").unwrap();
    }
    let placed = place_faces(staging.path(), &target).unwrap();
    assert_eq!(placed.len(), 4);
    assert!(placed.iter().all(|path| path.is_file()));

    std::fs::remove_file(staging.path().join(FACES[2].0)).unwrap();
    let missing = place_faces(staging.path(), &target);
    assert!(matches!(missing, Err(FontSetupError::MissingFace(face)) if face == FACES[2].0));
}

/// A terminal's own variable wins over a multiplexer's `TERM_PROGRAM`. Breaks if detection reads
/// `TERM_PROGRAM` first, which names tmux or herdr instead of the terminal.
#[test]
fn a_terminals_own_variable_beats_the_multiplexer() {
    let env = text_env(&[("TERM_PROGRAM", "tmux"), ("ALACRITTY_WINDOW_ID", "1")]);
    let hint = terminal_hint(&env);
    assert_eq!(hint.terminal, Some("Alacritty"));
    assert_eq!(hint.setting, "In alacritty.toml: font.normal.family = \"JetBrainsMono NFM\"");
}

/// A terminal known only by `TERM_PROGRAM` gets its picker path. Breaks if the table misses iTerm2.
#[test]
fn iterm_is_known_by_its_program() {
    let hint = terminal_hint(&text_env(&[("TERM_PROGRAM", "iTerm.app")]));
    assert_eq!(hint.terminal, Some("iTerm2"));
    assert!(hint.setting.contains("JetBrainsMono Nerd Font Mono"));
}

/// An unknown terminal still gets the font's name. Breaks if an empty variable counts as a match.
#[test]
fn an_unknown_terminal_gets_the_font_name() {
    let hint = terminal_hint(&text_env(&[("WT_SESSION", ""), ("TERM", "xterm-256color")]));
    assert_eq!(hint.terminal, None);
    assert_eq!(hint.setting, "Set your terminal's font to JetBrainsMono Nerd Font Mono");
}
