//! A hash of everything that a crate is built from: its own source code, and all
//! crates that it uses.
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use crate::{Hash, hash};

/// The crates of a workspace and all that they use, as Cargo has chosen them.
pub struct Packages {
    /// By Cargo's identifier.
    packages: BTreeMap<String, Package>,
}

struct Package {
    name: String,
    version: String,
    /// `None` for a folder on this computer.
    source: Option<String>,
    folder: PathBuf,
    features: Vec<String>,
    /// Identifiers. Leaves out those that only tests use.
    uses: Vec<String>,
}

impl Packages {
    /// Asks Cargo, from a build script. Cargo changes nothing and loads nothing.
    pub fn of_build_script() -> Result<Self, String> {
        let variable = |name| env::var(name).map_err(|error| format!("{name}: {error}"));
        let folder = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
        Self::of(
            &folder,
            variable("CARGO")?.into(),
            Some(&variable("TARGET")?),
        )
    }

    fn of(folder: &Path, cargo: OsString, platform: Option<&str>) -> Result<Self, String> {
        let mut command = Command::new(cargo);
        command.args(["metadata", "--format-version=1", "--frozen"]);
        if let Some(platform) = platform {
            // Cargo has loaded only the crates for this platform.
            command.args(["--filter-platform", platform]);
        }
        let output = command.current_dir(folder).output();
        let output = output.map_err(|error| format!("cargo metadata: {error}"))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!("cargo metadata: {error}"));
        }
        Self::read(&output.stdout)
    }

    /// Reads the output of `cargo metadata`.
    fn read(metadata: &[u8]) -> Result<Self, String> {
        let metadata: Value = serde_json::from_slice(metadata).map_err(|e| e.to_string())?;
        let mut packages = BTreeMap::new();
        for node in list(&metadata["resolve"]["nodes"])? {
            let id = text(&node["id"])?;
            let mut known = list(&metadata["packages"])?.iter();
            let package = known.find(|package| package["id"] == node["id"]);
            let package = package.ok_or_else(|| format!("no package {id}"))?;
            let manifest = PathBuf::from(text(&package["manifest_path"])?);
            let mut features = vec![];
            for feature in list(&node["features"])? {
                features.push(text(feature)?);
            }
            features.sort();
            let mut uses = vec![];
            for used in list(&node["deps"])? {
                let kinds = list(&used["dep_kinds"])?;
                if kinds.iter().any(|kind| kind["kind"] != "dev") {
                    uses.push(text(&used["pkg"])?);
                }
            }
            let package = Package {
                name: text(&package["name"])?,
                version: text(&package["version"])?,
                source: match &package["source"] {
                    Value::Null => None,
                    source => Some(text(source)?),
                },
                folder: manifest.parent().ok_or("a manifest has no folder")?.into(),
                features,
                uses,
            };
            packages.insert(id, package);
        }
        Ok(Self { packages })
    }

    /// The names of the crates that use `name` directly.
    pub fn users(&self, name: &str) -> Vec<&str> {
        let is_used = |id: &String| self.packages.get(id).is_some_and(|p| p.name == name);
        let users = self
            .packages
            .values()
            .filter(|p| p.uses.iter().any(is_used));
        users.map(|package| &*package.name).collect()
    }

    /// Whether `name` uses `other`, directly or through others.
    pub fn uses(&self, name: &str, other: &str) -> Result<bool, String> {
        Ok(self.names(name)?.contains(&other))
    }

    /// The names of the crate and all that it uses, sorted.
    pub fn names(&self, name: &str) -> Result<Vec<&str>, String> {
        Ok(self.all_of(name)?.iter().map(|p| &*p.name).collect())
    }

    /// The crate and all that it uses, sorted by name and version.
    fn all_of(&self, name: &str) -> Result<Vec<&Package>, String> {
        let mut same = self.packages.iter().filter(|(_, p)| p.name == name);
        let (Some((id, _)), None) = (same.next(), same.next()) else {
            return Err(format!("there is not exactly one crate {name}"));
        };
        let mut found = BTreeMap::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            let package = self.packages.get(id);
            let package = package.ok_or_else(|| format!("Cargo names no crate {id}"))?;
            if found.insert(id, package).is_none() {
                open.extend(&package.uses);
            }
        }
        let mut found: Vec<_> = found.into_values().collect();
        found.sort_by_key(|p| (&p.name, &p.version, &p.source));
        Ok(found)
    }

    /// The hash of a crate and all that it uses. A published crate never changes, so
    /// its version counts. For all others, the content of the folder does, without
    /// `tests`, and not where the folder is.
    pub fn hash(&self, name: &str) -> Result<String, String> {
        let mut all = Hash::default();
        for package in self.all_of(name)? {
            all.add(package.name.as_bytes());
            all.add(package.version.as_bytes());
            all.add(package.features.join(" ").as_bytes());
            match package.published() {
                Some(source) => all.add(source.as_bytes()),
                None => {
                    let files = files(&package.folder)?;
                    let content = hash(&package.folder, &files);
                    let content = content.map_err(|error| in_folder(&package.folder, &error))?;
                    all.add(content.as_bytes());
                }
            }
        }
        Ok(all.text())
    }

    /// Tells Cargo to run the build script again when the hash of a crate can change
    /// because of its files. [`watch_choice`] has the rest.
    pub fn watch(&self, name: &str) -> Result<(), String> {
        for package in self.all_of(name)? {
            if package.published().is_none() {
                // Also the folder itself, for new files.
                println!("cargo::rerun-if-changed={}", package.folder.display());
            }
        }
        Ok(())
    }
}

/// Tells Cargo to run the build script again when Cargo can choose other crates or
/// features. `workspace` is the folder with `Cargo.lock`.
pub fn watch_choice(workspace: &Path) {
    let home = env::var_os("CARGO_HOME").map(PathBuf::from);
    // Cargo's own default.
    let home = home.or_else(|| Some(env::home_dir()?.join(".cargo")));
    let files = ["Cargo.lock", "Cargo.toml"].map(|file| workspace.join(file));
    for file in files.into_iter().chain(configuration(workspace, home)) {
        println!("cargo::rerun-if-changed={}", file.display());
    }
}

/// The files with Cargo's configuration for a folder. With `paths`, they can replace a
/// crate by a folder, and `Cargo.lock` stays the same. Names only those that exist: Cargo
/// would run the build script every time for a missing file.
fn configuration(folder: &Path, home: Option<PathBuf>) -> Vec<PathBuf> {
    let folders = folder.ancestors().map(|folder| folder.join(".cargo"));
    let files = folders
        .chain(home)
        .flat_map(|folder| ["config.toml", "config"].map(|name| folder.join(name)));
    files.filter(|file| file.exists()).collect()
}

impl Package {
    fn published(&self) -> Option<&String> {
        let source = self.source.as_ref();
        source.filter(|source| source.starts_with("registry+"))
    }
}

/// What is in the folder of a crate, without its tests.
fn files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = vec![];
    for entry in fs::read_dir(folder).map_err(|error| in_folder(folder, &error))? {
        let name = entry
            .map_err(|error| in_folder(folder, &error))?
            .file_name();
        if name != "tests" {
            files.push(PathBuf::from(name));
        }
    }
    Ok(files)
}

fn in_folder(folder: &Path, error: &dyn std::fmt::Display) -> String {
    format!("{}: {error}", folder.display())
}

fn list(value: &Value) -> Result<&Vec<Value>, String> {
    let list = value.as_array();
    list.ok_or_else(|| format!("cargo metadata: expected a list, found {value}"))
}

fn text(value: &Value) -> Result<String, String> {
    let text = value.as_str().map(str::to_owned);
    text.ok_or_else(|| format!("cargo metadata: expected a text, found {value}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// `tool` uses `shared` and `library`. Its tests use `isa`, which uses `shared`.
    fn metadata(root: &Path) -> Value {
        let registry = "registry+https://example.org";
        let package = |name: &str, source: Value| {
            let manifest = root.join(name).join("Cargo.toml");
            json!({"id": name, "name": name, "version": "1.0.0", "source": source,
                   "manifest_path": manifest})
        };
        let uses = |name: &str, kind: Value| json!({"pkg": name, "dep_kinds": [{"kind": kind}]});
        let normal = |name: &str| uses(name, Value::Null);
        let node = |name: &str, deps: Vec<Value>| json!({"id": name, "features": [], "deps": deps});
        json!({
            "packages": [
                package("tool", Value::Null),
                package("shared", json!("git+https://example.org#1")),
                package("isa", json!("git+https://example.org#1")),
                package("library", json!(registry)),
                package("builder", json!(registry)),
            ],
            "resolve": {"nodes": [
                node("tool", vec![normal("shared"), normal("library"), uses("isa", json!("dev")),
                                  uses("builder", json!("build"))]),
                node("shared", vec![]),
                node("isa", vec![normal("shared")]),
                node("library", vec![]),
                node("builder", vec![]),
            ]},
        })
    }

    #[test]
    fn only_what_a_crate_uses_counts() {
        let root = env::temp_dir().join(format!("packages-{}", std::process::id()));
        let write = |root: &Path, file: &str, content: &str| {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        };
        let fill = |root: &Path| {
            for name in ["tool", "shared", "isa"] {
                write(root, &format!("{name}/src/lib.rs"), name);
                write(root, &format!("{name}/tests/test.rs"), name);
            }
        };
        fill(&root);
        let read = |metadata: &Value| Packages::read(metadata.to_string().as_bytes()).unwrap();
        let hashes = |metadata: &Value| {
            let packages = read(metadata);
            ["tool", "isa"].map(|name| packages.hash(name).unwrap())
        };
        let known = metadata(&root);
        let first = hashes(&known);
        assert_ne!(first[0], first[1]);
        assert_eq!(hashes(&known), first);
        assert_eq!(read(&known).users("shared"), ["isa", "tool"]);
        assert!(read(&known).uses("tool", "builder").unwrap());
        assert!(!read(&known).uses("tool", "isa").unwrap());
        assert!(read(&known).hash("unknown").is_err());

        // The file, its new content, and whether `tool` and `isa` change.
        for (file, changed) in [
            ("tool/src/lib.rs", [true, false]),
            ("tool/data", [true, false]),
            ("shared/src/lib.rs", [true, true]),
            ("isa/src/abi.rs", [false, true]),
            ("isa/tests/test.rs", [false, false]),
            ("tool/tests/new.rs", [false, false]),
        ] {
            write(&root, file, "changed");
            let now = hashes(&known);
            assert_eq!([now[0] != first[0], now[1] != first[1]], changed, "{file}");
            fs::remove_dir_all(&root).unwrap();
            fill(&root);
        }

        // The version, the source and the features of a library.
        let library = 3;
        for (key, value) in [("version", "1.0.1"), ("source", "registry+https://b.org")] {
            let mut other = known.clone();
            other["packages"][library][key] = json!(value);
            assert_ne!(hashes(&other)[0], first[0], "{key}");
            assert_eq!(hashes(&other)[1], first[1], "{key}");
        }
        let mut other = known.clone();
        other["resolve"]["nodes"][library]["features"] = json!(["fast"]);
        assert_ne!(hashes(&other)[0], first[0]);
        // A folder instead of the published library: now its content counts.
        write(&root, "library/src/lib.rs", "a");
        let mut other = known.clone();
        other["packages"][library]["source"] = Value::Null;
        let replaced = hashes(&other)[0].clone();
        assert_ne!(replaced, first[0]);
        write(&root, "library/src/lib.rs", "b");
        assert_ne!(hashes(&other)[0], replaced);

        // Another place on the disk is no change, and a missing folder is an error.
        let moved = root.with_extension("moved");
        fill(&moved);
        assert_eq!(hashes(&metadata(&moved)), first);
        for root in [root, moved] {
            fs::remove_dir_all(root).unwrap();
        }
        assert!(read(&known).hash("tool").is_err());
    }

    /// Cargo itself, with a crate that its configuration replaces. Nothing is loaded:
    /// both crates are folders.
    #[test]
    fn a_crate_that_the_configuration_replaces_counts() {
        let root = env::temp_dir().join(format!("override-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |file: &str, content: &str| {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        };
        let package = |name: &str| {
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n")
        };
        let tool = "[dependencies]\nlibrary = { path = \"../library\" }\n[workspace]\n";
        write("tool/Cargo.toml", &(package("tool") + tool));
        write("tool/src/lib.rs", "");
        for folder in ["library", "other"] {
            write(&format!("{folder}/Cargo.toml"), &package("library"));
            write(&format!("{folder}/src/lib.rs"), folder);
        }
        let folder = root.join("tool");
        let hash = || {
            let packages = Packages::of(&folder, env::var_os("CARGO").unwrap(), None).unwrap();
            packages.hash("tool").unwrap()
        };
        let lock = || {
            let mut command = Command::new(env::var_os("CARGO").unwrap());
            command.args(["generate-lockfile", "--offline", "--quiet"]);
            assert!(command.current_dir(&folder).status().unwrap().success());
            fs::read(folder.join("Cargo.lock")).unwrap()
        };
        let locked = lock();
        let first = hash();
        let own = |home| -> Vec<_> {
            let files = configuration(&folder, home).into_iter();
            files.filter(|file| file.starts_with(&root)).collect()
        };
        assert_eq!(own(None), [] as [PathBuf; 0]);

        let other = root.join("other");
        write("tool/.cargo/config.toml", &format!("paths = [{other:?}]\n"));
        let replaced = hash();
        assert_ne!(replaced, first);
        assert_eq!(fs::read(folder.join("Cargo.lock")).unwrap(), locked);
        write("other/src/lib.rs", "changed");
        assert_ne!(hash(), replaced);

        // From the folder up to the root of the disk, and Cargo's own folder.
        write(".cargo/config", "");
        write("home/config.toml", "");
        let expected = [
            "tool/.cargo/config.toml",
            ".cargo/config",
            "home/config.toml",
        ];
        let expected = expected.map(|file| root.join(file));
        assert_eq!(own(Some(root.join("home"))), expected);
        fs::remove_dir_all(&root).unwrap();
    }
}
