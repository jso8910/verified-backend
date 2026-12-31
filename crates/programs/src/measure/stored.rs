//! The results of a run of the harness in a file, so that they survive a crash.
use std::{fmt::Write as _, fs, io, path::Path};

use super::{Cost, Results, Stored, hash_of};
use crate::{at, unseen};

impl Results {
    /// Reads what [`Self::write`] wrote. A file that does not exist has no results. Any other
    /// that is not complete is an error, so none of it is used.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            text => text.map_err(|error| at(path, error))?,
        };
        Self::parse(&text).ok_or_else(|| at(path, "the stored results are not complete"))
    }

    /// Writes only hashes and numbers: no names of programs, groups or files. A crash leaves
    /// the old file or the new one, and never a part.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        // The same ending, for the warning about an unseen ISA.
        let new = path.with_extension(format!("{}.{extension}", std::process::id()));
        unseen::write(&new, &self.text())?;
        fs::rename(&new, path).map_err(|error| at(path, error))
    }

    /// A line for each result, and then the hash of these lines.
    fn text(&self) -> String {
        let mut lines = String::new();
        for (key, Stored { output, cost }) in &self.0 {
            let Cost { steps, cycles } = cost;
            writeln!(lines, "{key} {output} {steps} {cycles}").expect("a text takes all");
        }
        let end = hash_of(&[&lines]);
        writeln!(lines, "end {end}").expect("a text takes all");
        lines
    }

    fn parse(text: &str) -> Option<Self> {
        // The warning about an unseen ISA.
        let text = match text.starts_with('#') {
            true => text.split_once('\n')?.1,
            false => text,
        };
        let mut results = Self::default();
        for line in text.lines().take_while(|line| !line.starts_with("end ")) {
            let parts: Vec<_> = line.split(' ').collect();
            let [key, output, steps, cycles] = parts[..] else {
                return None;
            };
            let cost = Cost {
                steps: steps.parse().ok()?,
                cycles: cycles.parse().ok()?,
            };
            let output = output.to_owned();
            results.0.insert(key.to_owned(), Stored { output, cost });
        }
        // This compares everything, also the hash at the end.
        (results.text() == text).then_some(results)
    }
}
