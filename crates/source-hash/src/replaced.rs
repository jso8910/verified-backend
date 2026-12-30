//! Finds crates that a folder on this computer replaces. With `paths` in Cargo's
//! configuration, `Cargo.lock` does not show this.
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

/// Whether a folder outside the workspace replaces any crate that Cargo uses. Tells Cargo
/// to run the build script again when its configuration changes.
pub fn for_build_script(workspace: &Path) -> Result<bool, String> {
    let home = env::var_os("CARGO_HOME").map(PathBuf::from);
    // Cargo's own default.
    let home = home.or_else(|| Some(env::home_dir()?.join(".cargo")));
    for file in configuration(workspace, home) {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    // Cargo has loaded only the crates for this platform.
    let platform = env::var("TARGET").map_err(|error| format!("TARGET: {error}"))?;
    let cargo = Command::new(env::var_os("CARGO").ok_or("Cargo sets CARGO")?);
    is_any_replaced(cargo, workspace, &["--filter-platform", &platform])
}

/// The files with Cargo's configuration for a folder. Names only those that exist: Cargo
/// would run the build script every time for a missing file.
fn configuration(folder: &Path, home: Option<PathBuf>) -> Vec<PathBuf> {
    let folders = folder.ancestors().map(|folder| folder.join(".cargo"));
    let files = folders
        .chain(home)
        .flat_map(|folder| ["config.toml", "config"].map(|name| folder.join(name)));
    files.filter(|file| file.exists()).collect()
}

/// Asks Cargo, which changes nothing and loads nothing.
fn is_any_replaced(mut cargo: Command, workspace: &Path, options: &[&str]) -> Result<bool, String> {
    cargo.args(["metadata", "--format-version=1", "--frozen"]);
    let output = cargo.args(options).current_dir(workspace).output();
    let output = output.map_err(|error| format!("cargo metadata: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo metadata: {error}"));
    }
    let metadata: Value =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    let list = |key: &str| {
        let list = metadata[key].as_array();
        list.ok_or_else(|| format!("cargo metadata: no list `{key}`"))
    };
    let (packages, members) = (list("packages")?, list("workspace_members")?);
    let is_folder = |package: &&Value| package["source"].is_null();
    let mut folders = packages.iter().filter(is_folder);
    Ok(folders.any(|package| !members.contains(&package["id"])))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Like `isa-spec`, the library comes from a repository of Git.
    #[test]
    fn a_crate_that_the_configuration_replaces_is_noticed() {
        let root = env::temp_dir().join(format!("replaced-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |file: &str, content: &str| {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        };
        let package = |name: &str| {
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n")
        };
        for folder in ["library", "other"] {
            write(&format!("{folder}/Cargo.toml"), &package("library"));
            write(&format!("{folder}/src/lib.rs"), "");
        }
        let library = root.join("library");
        let succeeds = |command: &mut Command| assert!(command.status().unwrap().success());
        for arguments in [
            &["init", "--quiet"][..],
            &["add", "."],
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--message=test",
            ],
        ] {
            succeeds(Command::new("git").args(arguments).current_dir(&library));
        }
        let tool = format!(
            "[dependencies]\nlibrary = {{ git = \"file://{}\" }}\nmember = {{ path = \"member\" }}\n\
             [workspace]\n",
            library.display()
        );
        write("tool/Cargo.toml", &(package("tool") + &tool));
        write("tool/src/lib.rs", "");
        write("tool/member/Cargo.toml", &package("member"));
        write("tool/member/src/lib.rs", "");
        let workspace = root.join("tool");
        // With a folder of its own for what it loads.
        let cargo = || {
            let mut command = Command::new(env::var_os("CARGO").unwrap());
            command.env("CARGO_HOME", root.join("home"));
            command
        };
        succeeds(cargo().args(["fetch", "--quiet"]).current_dir(&workspace));
        let lock = || fs::read(workspace.join("Cargo.lock")).unwrap();
        let locked = lock();
        let is_replaced = || is_any_replaced(cargo(), &workspace, &[]);
        assert_eq!(is_replaced(), Ok(false));

        let other = root.join("other");
        write("tool/.cargo/config.toml", &format!("paths = [{other:?}]\n"));
        assert_eq!(is_replaced(), Ok(true));
        assert_eq!(lock(), locked);

        // From the folder up to the root of the disk, and Cargo's own folder.
        write(".cargo/config", "");
        write("home/config.toml", "");
        let files = configuration(&workspace, Some(root.join("home")));
        let own: Vec<_> = files.iter().filter(|f| f.starts_with(&root)).collect();
        let expected = [
            "tool/.cargo/config.toml",
            ".cargo/config",
            "home/config.toml",
        ];
        assert_eq!(own, expected.map(|file| root.join(file)).each_ref());

        fs::write(workspace.join("Cargo.toml"), "wrong").unwrap();
        assert!(is_replaced().is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
