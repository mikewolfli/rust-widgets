// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Hand-written argument parsing (BLUE31 §2.11: no `clap`).
//!
//! Only the commands this stage implements are accepted. A command the plan lists for a later
//! stage is *unknown* here rather than a silent no-op, which is the difference between "the tool
//! cannot do this yet" and "the tool did it and produced nothing".

use crate::bundle::Overrides;
use crate::create::ProjectProfile;
use rust_widgets::designer::TargetProfile;
use std::path::PathBuf;

/// What the caller asked for.
#[derive(Debug, Clone)]
pub enum Command {
    /// Validate a bundle; write nothing.
    Check {
        /// The bundle directory or document file.
        input: PathBuf,
    },
    /// Generate Rust from the document.
    Json2Rust {
        /// The bundle directory or document file.
        input: PathBuf,
        /// `--css` / `-o` overrides.
        overrides: Overrides,
        /// Explicit `--target` values; empty means "the manifest's, else both".
        targets: Vec<TargetProfile>,
        /// Compare against the committed files instead of writing.
        check: bool,
    },
    /// Rewrite the document with stable key order and indentation.
    Fmt {
        /// The document to normalise.
        input: PathBuf,
        /// Where to write; `None` means stdout.
        output: Option<PathBuf>,
    },
    /// Reconstruct the project document from generated Rust (the reverse of `json2rust`).
    Rust2Json {
        /// The generated `.rs` file to read.
        input: PathBuf,
        /// Where to write the document; `None` means stdout.
        output: Option<PathBuf>,
    },
    /// Scaffold a runnable project for one device profile.
    Create {
        /// The project (and Cargo package) name.
        name: String,
        /// The profile the project is created for.
        profile: ProjectProfile,
        /// The directory the project directory is created under.
        output_root: PathBuf,
        /// A path dependency on the library (a checkout); `None` means a version dependency.
        rust_widgets_path: Option<PathBuf>,
    },
    /// Print the usage text.
    Help,
}

/// The parsed command line.
#[derive(Debug, Clone)]
pub struct Options {
    /// The command to run.
    pub command: Command,
    /// Emit NDJSON diagnostics instead of text.
    pub json: bool,
    /// Treat gap warnings as errors.
    pub strict: bool,
}

/// The usage text.
pub const USAGE: &str = "\
rwui — the rust_widgets designer CLI

Usage:
  rwui check <bundle-or-json> [--json] [--strict]
  rwui json2rust <bundle-or-json> [-o <dir>] [--css <file>]... [--target default|stripped]
                                  [--check] [--json] [--strict]
  rwui fmt <document.json> [-o <file>]
  rwui rust2json <input.rs> [-o <out.json>]
  rwui create <name> [--profile desktop|tablet|mobile|embedded|mini]
                     [-o <parent-dir>] [--rust-widgets-path <dir>] [--json]

A bundle is a directory containing `ui.json` (or the `document` named by `rwui.json`),
optionally `theme.css`, `rwui.json` and `assets/`.

`create` writes a runnable project: `ui/app.json` + `ui/app.css` (same base name), a
`src/main.rs` entry stub and `src/app.rs` for the chosen profile.

Exit status:
  0  no errors
  1  diagnostics reported an error (or `--strict` promoted a gap to one)
  2  the tool could not run (bad arguments, unreadable input)";

/// The flags shared by `check` and `json2rust`.
#[derive(Default)]
struct Shared {
    json: bool,
    strict: bool,
    overrides: Overrides,
    targets: Vec<TargetProfile>,
    check: bool,
}

/// Parses `args` (without the program name).
pub fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut args = args.into_iter().peekable();
    let mut shared = Shared::default();

    // Global flags are accepted before the command as well as after it.
    let command_name = loop {
        match args.next() {
            Some(flag) if flag == "--json" => shared.json = true,
            Some(flag) if flag == "--strict" => shared.strict = true,
            Some(flag) if flag == "--help" || flag == "-h" => break String::from("help"),
            Some(name) if name.starts_with('-') => return Err(format!("unknown flag `{name}`")),
            Some(name) => break name,
            None => return Err(String::from("no command given")),
        }
    };

    let command = match command_name.as_str() {
        "help" => Command::Help,
        "check" => {
            let input = first_positional(&mut args)?;
            // `check` writes nothing, so the generate-only flags are rejected there rather than
            // accepted and dropped (DM6-02).
            parse_flags(args, &mut shared, false, false)?;
            Command::Check { input }
        }
        "json2rust" => {
            let input = first_positional(&mut args)?;
            parse_flags(args, &mut shared, true, true)?;
            Command::Json2Rust {
                input,
                overrides: shared.overrides,
                targets: shared.targets,
                check: shared.check,
            }
        }
        "fmt" => {
            let input = first_positional(&mut args)?;
            let mut output = None;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "-o" | "--output" => {
                        output = Some(PathBuf::from(args.next().ok_or("-o needs a file path")?));
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Command::Fmt { input, output }
        }
        "rust2json" => {
            let input = first_positional(&mut args)?;
            let mut output = None;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "-o" | "--output" => {
                        output = Some(PathBuf::from(args.next().ok_or("-o needs a file path")?));
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Command::Rust2Json { input, output }
        }
        "create" => {
            let name = args.next().ok_or("create needs a project name")?;
            if name.starts_with('-') {
                return Err(format!("expected a project name, got the flag `{name}`"));
            }
            let mut profile = ProjectProfile::Desktop;
            let mut output_root = PathBuf::from(".");
            let mut rust_widgets_path = None;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--profile" | "-p" => {
                        let token = args.next().ok_or("--profile needs a name")?;
                        profile = ProjectProfile::parse(&token).ok_or_else(|| {
                            format!(
                                "unknown profile `{token}`; expected one of desktop, tablet, mobile, \
                                 embedded, mini"
                            )
                        })?;
                    }
                    "-o" | "--output" => {
                        output_root = PathBuf::from(args.next().ok_or("-o needs a directory")?);
                    }
                    "--rust-widgets-path" => {
                        rust_widgets_path = Some(PathBuf::from(
                            args.next().ok_or("--rust-widgets-path needs a directory")?,
                        ));
                    }
                    "--json" => shared.json = true,
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Command::Create { name, profile, output_root, rust_widgets_path }
        }
        other => return Err(format!("unknown command `{other}`")),
    };

    Ok(Options { command, json: shared.json, strict: shared.strict })
}

fn first_positional(args: &mut impl Iterator<Item = String>) -> Result<PathBuf, String> {
    let value = args.next().ok_or("the command needs an input path")?;
    if value.starts_with('-') {
        return Err(format!("expected an input path, got the flag `{value}`"));
    }
    Ok(PathBuf::from(value))
}

fn parse_flags(
    mut args: impl Iterator<Item = String>,
    shared: &mut Shared,
    allow_targets: bool,
    allow_generate: bool,
) -> Result<(), String> {
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--json" => shared.json = true,
            "--strict" => shared.strict = true,
            // `--check`, `--css` and `-o` are generate-only: they decide what `json2rust` writes.
            // `check` writes nothing, so accepting them there was a promise it could not keep —
            // `rwui check x.ui --css theme.css` looked as if the command line took part in the
            // validation while only the manifest's own sheets were read (DM6-02). A flag this
            // command cannot honour falls through to the same “unknown argument” path `--target`
            // already takes, because the crate's contract is “unknown things are reported, not
            // silently ignored”.
            "--check" if allow_generate => shared.check = true,
            "--css" if allow_generate => shared
                .overrides
                .stylesheets
                .push(PathBuf::from(args.next().ok_or("--css needs a file path")?)),
            "-o" | "--output" if allow_generate => {
                shared.overrides.output_dir =
                    Some(PathBuf::from(args.next().ok_or("-o needs a directory")?));
            }
            "--target" if allow_targets => {
                let name = args.next().ok_or("--target needs a name")?;
                shared.targets.push(match name.as_str() {
                    "default" => TargetProfile::Default,
                    "stripped" => TargetProfile::Stripped,
                    other => {
                        return Err(format!(
                            "unknown target `{other}`; expected `default` or `stripped`"
                        ))
                    }
                });
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|arg| String::from(*arg)))
    }

    #[test]
    fn check_accepts_its_shared_flags_before_or_after_the_command() {
        let options = parse_args(&["--json", "check", "ui.json", "--strict"]).unwrap();
        assert!(options.json && options.strict);
        assert!(matches!(
            options.command,
            Command::Check { ref input } if input == &PathBuf::from("ui.json")
        ));
    }

    #[test]
    fn check_rejects_the_generate_only_flags_instead_of_dropping_them() {
        for flag in ["--check", "--css", "--target"] {
            let error = parse_args(&["check", "ui.json", flag]).unwrap_err();
            assert!(error.contains("unknown argument"), "{flag}: {error}");
        }
    }

    #[test]
    fn json2rust_collects_every_generation_flag() {
        let options = parse_args(&[
            "json2rust",
            "ui.json",
            "-o",
            "out",
            "--css",
            "a.css",
            "--css",
            "b.css",
            "--target",
            "default",
            "--target",
            "stripped",
            "--check",
        ])
        .unwrap();
        match options.command {
            Command::Json2Rust { input, overrides, targets, check } => {
                assert_eq!(input, PathBuf::from("ui.json"));
                assert_eq!(overrides.output_dir, Some(PathBuf::from("out")));
                assert_eq!(
                    overrides.stylesheets,
                    vec![PathBuf::from("a.css"), PathBuf::from("b.css")]
                );
                assert_eq!(targets, vec![TargetProfile::Default, TargetProfile::Stripped]);
                assert!(check);
            }
            other => panic!("expected json2rust, got {other:?}"),
        }
    }

    #[test]
    fn rust2json_parses_its_optional_output() {
        let stdout = parse_args(&["rust2json", "ui_default.rs"]).unwrap();
        assert!(matches!(
            stdout.command,
            Command::Rust2Json { ref input, output: None }
                if input == &PathBuf::from("ui_default.rs")
        ));

        let to_file = parse_args(&["rust2json", "ui_default.rs", "-o", "ui.json"]).unwrap();
        assert!(matches!(
            to_file.command,
            Command::Rust2Json { ref input, ref output }
                if input == &PathBuf::from("ui_default.rs")
                    && output == &Some(PathBuf::from("ui.json"))
        ));

        assert!(parse_args(&["rust2json"]).unwrap_err().contains("needs an input path"));
        assert!(parse_args(&["rust2json", "x", "--nope"])
            .unwrap_err()
            .contains("unknown argument"));
    }

    #[test]
    fn fmt_and_create_parse_their_own_flags() {
        let fmt = parse_args(&["fmt", "ui.json", "-o", "pretty.json"]).unwrap();
        assert!(matches!(
            fmt.command,
            Command::Fmt { ref input, ref output }
                if input == &PathBuf::from("ui.json")
                    && output == &Some(PathBuf::from("pretty.json"))
        ));

        let create = parse_args(&[
            "create",
            "demo",
            "--profile",
            "mobile",
            "-o",
            "projects",
            "--rust-widgets-path",
            "../lib",
        ])
        .unwrap();
        match create.command {
            Command::Create { name, profile, output_root, rust_widgets_path } => {
                assert_eq!(name, "demo");
                assert_eq!(profile, ProjectProfile::Mobile);
                assert_eq!(output_root, PathBuf::from("projects"));
                assert_eq!(rust_widgets_path, Some(PathBuf::from("../lib")));
            }
            other => panic!("expected create, got {other:?}"),
        }
    }

    #[test]
    fn help_forms_and_parse_errors_are_reported() {
        assert!(matches!(parse_args(&["help"]).unwrap().command, Command::Help));
        assert!(matches!(parse_args(&["-h"]).unwrap().command, Command::Help));
        assert!(matches!(parse_args(&["--help"]).unwrap().command, Command::Help));

        assert_eq!(parse_args(&[]).unwrap_err(), "no command given");
        assert!(parse_args(&["frobnicate"]).unwrap_err().contains("unknown command"));
        assert!(parse_args(&["check"]).unwrap_err().contains("needs an input path"));
        assert!(parse_args(&["check", "--json"]).unwrap_err().contains("expected an input path"));
        assert!(parse_args(&["--nope", "check", "x"]).unwrap_err().contains("unknown flag"));
        assert!(parse_args(&["json2rust", "x", "--target", "wide"])
            .unwrap_err()
            .contains("unknown target"));
        assert!(parse_args(&["create", "x", "--profile", "watch"])
            .unwrap_err()
            .contains("unknown profile"));
        assert!(parse_args(&["create", "--profile"]).unwrap_err().contains("project name"));
    }
}
