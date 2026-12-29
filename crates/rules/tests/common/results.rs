//! Results of a run of many hours, saved one by one, so that it can continue after
//! a crash.
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

/// A file with a header, and one line with a number for each result.
pub struct Results {
    path: PathBuf,
    file: Mutex<fs::File>,
}

impl Results {
    /// Opens the file of the run that `header` describes, or creates it. Returns
    /// what is saved there already. Refuses the results of any other run, and a
    /// file that another run has open. The lock ends with the process, also after a
    /// crash.
    pub fn open(path: &Path, header: &str) -> Result<(Self, BTreeMap<usize, String>), String> {
        let name = path.display();
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .map_err(|error| format!("{name}: {error}"))?;
        // Before reading, so that no other run adds a result in between.
        file.try_lock()
            .map_err(|error| format!("{name} is in use by another run: {error}"))?;
        let mut text = String::new();
        file.read_to_string(&mut text)
            .map_err(|error| format!("{name}: {error}"))?;
        // A crash can leave a part of the last line.
        let complete = text.rfind('\n').map_or(0, |end| end + 1);
        let mut lines = text[..complete].lines();
        let found = lines.next();
        if found.is_some_and(|found| found != header) {
            return Err(format!(
                "{name} has the results of another run:\n{}\ninstead of\n{header}",
                found.unwrap_or_default()
            ));
        }
        let saved = lines.map(|line| {
            let (index, result) = line.split_once('\t')?;
            Some((index.parse().ok()?, result.to_owned()))
        });
        let saved: Option<BTreeMap<_, _>> = saved.collect();
        let saved = saved.ok_or_else(|| format!("{name} has a line that is no result"))?;

        let shortened = file.set_len(complete as u64);
        shortened.map_err(|error| format!("{name}: {error}"))?;
        let results = Self {
            path: path.to_owned(),
            file: Mutex::new(file),
        };
        if found.is_none() {
            results.write(header);
        }
        Ok((results, saved))
    }

    pub fn save(&self, index: usize, result: &str) {
        self.write(&format!("{index}\t{result}"));
    }

    /// Writes a whole line, and waits until it is on the disk.
    fn write(&self, line: &str) {
        let mut file = self.file.lock().unwrap();
        let line = format!("{}\n", line.replace('\n', " "));
        let written = file.write_all(line.as_bytes());
        let written = written.and_then(|()| file.sync_data());
        written.unwrap_or_else(|error| panic!("{}: {error}", self.path.display()));
    }
}

/// The commit of the sources. Refuses sources that differ from it.
pub fn commit() -> String {
    let git = |arguments: &[&str]| {
        let output = Command::new("git").args(arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let changed = git(&["status", "--porcelain"]);
    assert!(changed.is_empty(), "commit these files first:\n{changed}");
    git(&["rev-parse", "HEAD"]).trim().to_owned()
}
