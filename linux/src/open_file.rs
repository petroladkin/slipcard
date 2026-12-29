//! Opens a file in its default application. GLib does this too, but for an
//! editor that runs in a terminal it looks for a fixed list of terminals, and
//! the usual ones on Sway (foot, Alacritty, kitty) are not on it.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use gtk::gio::{self, prelude::*};
use gtk::glib;

/// What other terminals need before a command, when `$TERMINAL` names one.
const OTHER_TERMINALS: [(&str, &[&str]); 5] = [
    ("terminator", &["-x"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
];

/// Terminals to try after `$TERMINAL`, and what each needs before a command.
const TERMINALS: [(&str, &[&str]); 5] =
    [("foot", &[]), ("alacritty", &["-e"]), ("kitty", &[]), ("wezterm", &["start", "--"]), ("ghostty", &["-e"])];

/// The error is a line for the tray.
pub fn open(path: &Path) -> Result<(), String> {
    let uri = gio::File::for_path(path).uri();
    let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) else { return Ok(()) };
    let (kind, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
    // Only for an editor that needs a terminal; anything else failed for a
    // reason that a terminal does not mend.
    let app = gio::AppInfo::default_for_type(&kind, false).filter(needs_terminal);
    let command = app.and_then(|app| app.commandline());
    let terminal = terminal(std::env::var_os("TERMINAL"), std::env::var_os("PATH"));
    let (Some(command), Some(terminal)) = (command, terminal) else { return Err(e.message().to_string()) };
    let argv = editor_argv(&command.to_string_lossy(), path).ok_or_else(|| e.message().to_string())?;
    let child = Command::new(&terminal[0])
        .args(&terminal[1..])
        .args(argv)
        .stdin(Stdio::null())
        // Ctrl-C on Slipcard in a terminal must not close the editor.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("{}: {e}", terminal[0].to_string_lossy()))?;
    // Reaped when the editor closes, so that it does not stay as a zombie.
    std::thread::spawn(move || {
        let mut child = child;
        match child.wait() {
            Ok(status) if !status.success() => eprintln!("settings: the editor ended with {status}"),
            _ => {}
        }
    });
    Ok(())
}

fn needs_terminal(app: &gio::AppInfo) -> bool {
    let entry = glib::KeyFile::new();
    app.id().is_some_and(|id| {
        entry.load_from_data_dirs(Path::new("applications").join(id), glib::KeyFileFlags::NONE).is_ok()
            && entry.boolean("Desktop Entry", "Terminal").unwrap_or(false)
    })
}

/// The first terminal that is installed, with its arguments before a command.
fn terminal(preferred: Option<OsString>, path: Option<OsString>) -> Option<Vec<OsString>> {
    let dirs: Vec<PathBuf> = path.map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let installed = |name: &Path| dirs.iter().any(|d| d.join(name).is_file());
    if let Some(name) = preferred.filter(|n| !n.is_empty() && installed(Path::new(n))) {
        let base = Path::new(&name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // -e is what most terminals take.
        let args = TERMINALS.iter().chain(&OTHER_TERMINALS).find(|(t, _)| *t == base).map_or(&["-e"][..], |(_, a)| a);
        return Some(std::iter::once(name).chain(args.iter().map(OsString::from)).collect());
    }
    let (name, args) = TERMINALS.iter().find(|(t, _)| installed(Path::new(t)))?;
    Some(std::iter::once(name).chain(args.iter()).map(OsString::from).collect())
}

/// A desktop entry's Exec line as arguments, with the file in place of its
/// field code, or at the end when it has none.
fn editor_argv(exec: &str, file: &Path) -> Option<Vec<OsString>> {
    let mut argv = Vec::new();
    let mut placed = false;
    for arg in glib::shell_parse_argv(exec).ok()? {
        let mut out = Vec::new();
        let mut bytes = arg.as_bytes().iter();
        while let Some(&b) = bytes.next() {
            match (b, if b == b'%' { bytes.next() } else { None }) {
                (b'%', Some(b'%')) => out.push(b'%'),
                (b'%', Some(b'f' | b'F' | b'u' | b'U')) => {
                    out.extend(file.as_os_str().as_bytes());
                    placed = true;
                }
                // The icon, the name and codes no longer in use.
                (b'%', _) => {}
                _ => out.push(b),
            }
        }
        if !out.is_empty() || arg.is_empty() {
            argv.push(OsString::from_vec(out));
        }
    }
    if argv.is_empty() {
        return None;
    }
    if !placed {
        argv.push(file.into());
    }
    Some(argv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_takes_the_place_of_the_field_code() {
        let file = Path::new("/a b/settings.json");
        for exec in ["ed %F", "ed %u", "ed", "ed %i %f"] {
            assert_eq!(editor_argv(exec, file).unwrap(), ["ed", "/a b/settings.json"], "{exec}");
        }
        assert_eq!(editor_argv("\"/my ed\" -n %f --", file).unwrap(), ["/my ed", "-n", "/a b/settings.json", "--"]);
        assert_eq!(editor_argv("ed --file=%f %m 100%%", file).unwrap(), ["ed", "--file=/a b/settings.json", "100%"]);
        assert_eq!(editor_argv("", file), None);
        assert_eq!(editor_argv("ed \"", file), None);
    }

    #[test]
    fn the_terminal_is_the_preferred_one_or_the_first_installed() {
        let dir = std::env::temp_dir().join(format!("slipcard-terminals-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["kitty", "alacritty", "myterm", "terminator"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let find = |preferred: Option<&str>| terminal(preferred.map(OsString::from), Some(dir.clone().into()));
        assert_eq!(find(None).unwrap(), ["alacritty", "-e"]);
        assert_eq!(find(Some("")).unwrap(), ["alacritty", "-e"]);
        assert_eq!(find(Some("kitty")).unwrap(), ["kitty"]);
        assert_eq!(find(Some("myterm")).unwrap(), ["myterm", "-e"]);
        assert_eq!(find(Some("terminator")).unwrap(), ["terminator", "-x"]);
        assert_eq!(find(Some("gone")).unwrap(), ["alacritty", "-e"]);
        assert_eq!(terminal(None, None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
