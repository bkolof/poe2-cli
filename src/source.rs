//! Turns what the user names as a build into build XML.
//!
//! A source is read in two steps. `Source::read` handles everything local
//! (files, stdin) and must run before PoB starts, because PoB changes the
//! working directory. `Source::fetch` then downloads what is remote; links to
//! build sites are resolved with PoB's own list of sites.

use std::io::Read;
use std::path::Path;
use std::{fs, io};

use anyhow::{Context, Result, bail};

use crate::ninja;
use crate::pob::{self, Pob};

#[derive(Debug, PartialEq)]
pub enum Source {
    /// A build code or build XML.
    Text(String),
    Link(String),
}

pub struct LoadedBuild {
    pub xml: String,
}

impl Source {
    /// Accepts a link to a build site, a file with a build code or XML, `-`
    /// for stdin, or a build code. A poe.ninja profile URL and
    /// `account/character`, which poe2 read from poe.ninja before it closed
    /// them to other programs, say so and what to pass instead.
    pub fn read(arg: &str) -> Result<Self> {
        let arg = arg.trim();

        if arg == "-" {
            let mut text = String::new();
            io::stdin().read_to_string(&mut text)?;
            return Ok(Self::Text(text));
        }

        if arg.contains("poe.ninja/poe2/profile/") {
            bail!("cannot read {arg}: {}.\n{}", ninja::CLOSED, ninja::INSTEAD);
        }

        if arg.starts_with("http://") || arg.starts_with("https://") {
            return Ok(Self::Link(arg.to_string()));
        }

        if Path::new(arg).is_file() {
            let text = fs::read_to_string(arg).with_context(|| format!("cannot read {arg}"))?;
            return Ok(Self::Text(text));
        }

        if looks_like_path(arg) {
            bail!("no such file: {arg}");
        }

        if let Some((account, character)) = arg.split_once('/')
            && !account.is_empty()
            && !character.is_empty()
            && !character.contains('/')
        {
            bail!(
                "cannot read the character {character} of {account}: {}.\n{}",
                ninja::CLOSED,
                ninja::INSTEAD
            );
        }

        Ok(Self::Text(arg.to_string()))
    }

    pub fn fetch(self, pob: &Pob) -> Result<LoadedBuild> {
        match self {
            Self::Text(text) => Ok(LoadedBuild {
                xml: code_or_xml(&text)?,
            }),
            Self::Link(link) => {
                let Some(url) = pob.build_site_url(&link)? else {
                    bail!(
                        "unsupported link: {link}\n\
                         use a link to a build site PoB can import from, a file or a build code"
                    );
                };

                // PoB's list of build sites has poe.ninja's build pastes, which
                // poe.ninja keeps to itself like its characters.
                if url.starts_with("https://poe.ninja/") {
                    bail!(
                        "cannot read {link}: {}.\n\
                         Open the link in a browser or in Path of Building, and pass the \
                         build code or the saved build file instead",
                        ninja::CLOSED
                    );
                }

                let text = ninja::agent()
                    .get(&url)
                    .call()
                    .with_context(|| format!("downloading {url}"))?
                    .body_mut()
                    .read_to_string()?;
                Ok(LoadedBuild {
                    xml: code_or_xml(&text)?,
                })
            }
        }
    }
}

/// Paths the user meant as files, as opposed to `account/character` or a
/// build code: relative or absolute paths, or a name with a file extension.
fn looks_like_path(arg: &str) -> bool {
    let has_extension = Path::new(arg).extension().is_some_and(|e| {
        (1..=4).contains(&e.len()) && e.to_string_lossy().chars().all(char::is_alphanumeric)
    });

    arg.starts_with(['.', '/', '~']) || arg.contains('\\') || has_extension
}

fn code_or_xml(text: &str) -> Result<String> {
    let text = text.trim();

    if text.starts_with('<') {
        return Ok(text.to_string());
    }

    pob::decode_build_code(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_sources() {
        assert_eq!(
            Source::read("https://pobb.in/abc").unwrap(),
            Source::Link("https://pobb.in/abc".into())
        );
        assert_eq!(
            Source::read(" eNrtPW1z2 ").unwrap(),
            Source::Text("eNrtPW1z2".into())
        );
    }

    #[test]
    fn refuses_characters_on_poe_ninja() {
        for arg in [
            "https://poe.ninja/poe2/profile/a-1/std/character/b",
            "https://poe.ninja/poe2/profile/a-1/character/b",
            "Name#1234/Character",
        ] {
            let error = Source::read(arg).unwrap_err().to_string();
            assert!(error.contains("economy data only"), "{error}");
        }
    }

    #[test]
    fn reports_missing_files() {
        for arg in ["./nope.pob", "builds/nope.xml", "/tmp/nope", "nope.txt"] {
            let error = Source::read(arg).unwrap_err().to_string();
            assert_eq!(error, format!("no such file: {arg}"));
        }
    }

    #[test]
    fn reads_files() {
        let path = std::env::temp_dir().join(format!("poe2-source-{}.xml", std::process::id()));
        fs::write(&path, "<PathOfBuilding2/>").unwrap();

        let source = Source::read(path.to_str().unwrap());

        fs::remove_file(&path).unwrap();
        assert_eq!(source.unwrap(), Source::Text("<PathOfBuilding2/>".into()));
    }
}
