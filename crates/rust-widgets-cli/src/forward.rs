// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The forward direction: `json (+ css) → rust` (BLUE31 §2.4).
//!
//! Stage P0 covers the document path end to end: parse, size resolution, `designer::generate`
//! per target, diagnostics, and the drift comparison `--check` performs. Stage P1 adds the static
//! CSS cascade: [`resolve_stylesheets`] applies every rule it can and reports the rest as gaps, so
//! the generator sees the resolved document rather than the unthemed one.

// The cascade lives in its own file, as BLUE31 §2.4 P1 describes, and is declared here because
// `main.rs` owns the module list and this stage may not change it.
#[path = "css.rs"]
mod css;

pub use css::ResolvedStyles;

use crate::diagnostics::{
    Diagnostic, Severity, ARTIFACT_DRIFT, CAPACITY_OVERFLOW, DOCUMENT_CONTRACT,
    GENERATOR_UNSUPPORTED, JSON_PARSE_FAILED,
};
use rust_widgets::designer::{
    generate, is_generated, ArtifactPaths, GenerationGap, GenerationRequest, TargetProfile,
};
use rust_widgets::json::JsonProject;
use std::path::{Path, PathBuf};

/// The solve size used when neither the manifest nor the document states one.
///
/// These are the same fallbacks `tools/designer_generate.rs` documents and uses, so the two
/// generators cannot disagree about a document that declares no window size.
pub const FALLBACK_WIDTH: u32 = 1280;
/// See [`FALLBACK_WIDTH`].
pub const FALLBACK_HEIGHT: u32 = 800;

/// One generated target, held in memory so `--check` can compare without writing.
pub struct Generated {
    /// Which template produced it.
    pub target: TargetProfile,
    /// The source text, including the generated marker.
    pub source: String,
}

/// The result of a forward run.
pub struct ForwardOutcome {
    /// Findings, in the order they were discovered.
    pub diagnostics: Vec<Diagnostic>,
    /// One entry per target.
    pub generated: Vec<Generated>,
}

/// Parses the document, reporting JSON syntax and contract failures with their own codes.
pub fn parse_document(json: &str, file: &Path) -> Result<JsonProject, Vec<Diagnostic>> {
    let file = file.display().to_string();
    // `serde_json`'s error carries the location, which is the whole point of RWCLI-001 being a
    // separate code from RWCLI-002: a syntax error is line-addressed, a contract error is not.
    if let Err(error) = serde_json::from_str::<serde_json::Value>(json) {
        return Err(vec![Diagnostic::at(
            JSON_PARSE_FAILED,
            Severity::Error,
            &file,
            error.line() as u32,
            error.column() as u32,
            error.to_string(),
        )]);
    }
    JsonProject::parse(json)
        .map_err(|error| vec![Diagnostic::file(DOCUMENT_CONTRACT, Severity::Error, &file, error)])
}

/// Resolves the client size: manifest override, then the document, then the shared fallback.
pub fn solve_size(project: &JsonProject, width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    let declared = project.window_size();
    (
        width.or(declared.map(|(width, _)| width)).unwrap_or(FALLBACK_WIDTH),
        height.or(declared.map(|(_, height)| height)).unwrap_or(FALLBACK_HEIGHT),
    )
}

/// Generates every requested target and collects the report's gaps as diagnostics.
pub fn generate_targets(
    json: &str,
    project: &JsonProject,
    file: &Path,
    size: (u32, u32),
    function_name: &str,
    targets: &[TargetProfile],
    strict: bool,
) -> ForwardOutcome {
    let file = file.display().to_string();
    let mut diagnostics = Vec::new();
    let mut generated = Vec::with_capacity(targets.len());

    for target in targets {
        let request = GenerationRequest {
            json: String::from(json),
            target: *target,
            width: size.0,
            height: size.1,
            function_name: String::from(function_name),
        };
        match generate(&request) {
            Ok(source) => {
                collect_report(
                    &source.report.unsupported,
                    GENERATOR_UNSUPPORTED,
                    "the generator refused this node",
                    &project.root_widget,
                    &file,
                    strict,
                    &mut diagnostics,
                );
                collect_report(
                    &source.report.capacity_overflow,
                    CAPACITY_OVERFLOW,
                    "the container exceeds the target's child capacity",
                    &project.root_widget,
                    &file,
                    strict,
                    &mut diagnostics,
                );
                // Caveats are "could not settle availability under this profile": a note, never a
                // failure. The plan's code table has no dedicated code, so they travel under the
                // generator-unsupported code at note severity (recorded in the round log).
                for caveat in &source.report.cross_profile_caveats {
                    diagnostics.push(
                        Diagnostic::file(
                            GENERATOR_UNSUPPORTED,
                            Severity::Note,
                            &file,
                            format!("cross-profile caveat: {}", caveat.reason),
                        )
                        .with_node(gap_path(project, caveat)),
                    );
                }
                generated.push(Generated { target: *target, source: source.source });
            }
            Err(error) => {
                diagnostics.push(Diagnostic::file(DOCUMENT_CONTRACT, Severity::Error, &file, error))
            }
        }
    }

    ForwardOutcome { diagnostics, generated }
}

fn collect_report(
    gaps: &[GenerationGap],
    code: &'static str,
    fallback: &str,
    root_widget: &str,
    file: &str,
    strict: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for gap in gaps {
        let severity = if strict { Severity::Error } else { Severity::Warning };
        let message =
            if gap.reason.is_empty() { String::from(fallback) } else { gap.reason.clone() };
        diagnostics.push(
            Diagnostic::file(code, severity, file, message)
                .with_node(format_gap_path(root_widget, &gap.path)),
        );
    }
}

fn gap_path(project: &JsonProject, gap: &GenerationGap) -> String {
    format_gap_path(&project.root_widget, &gap.path)
}

/// Formats a tree path the way BLUE31 §2.8 spells it: `<root>/[0]/[2]`.
pub fn format_gap_path(root_widget: &str, path: &[usize]) -> String {
    let mut out = String::from(root_widget);
    for index in path {
        out.push_str(&format!("/[{index}]"));
    }
    out
}

/// Resolves the bundle's stylesheets into the document generation reads (BLUE31 §2.4 P1).
///
/// Every rule that matches a document node is applied through the property the control publishes;
/// every selector or declaration that cannot be applied is reported as an `RWCLI-006` gap, so a
/// stylesheet is never silently ignored. The returned `json` is the caller's exact input when no
/// declaration was applied, which keeps a stylesheet-free bundle byte-identical.
pub fn resolve_stylesheets(
    document: &str,
    project: &JsonProject,
    sheets: &[PathBuf],
    strict: bool,
) -> ResolvedStyles {
    css::resolve(document, project, sheets, strict)
}

/// Compares generated sources against what is committed below `root`.
///
/// Returns one `RWCLI-011` diagnostic per file that is missing, hand-written, or stale. An
/// unreadable file is an I/O failure and is returned as `Err`.
pub fn check_committed(
    generated: &[Generated],
    root: &Path,
) -> Result<Vec<Diagnostic>, std::io::Error> {
    let mut diagnostics = Vec::new();
    for artifact in generated {
        let relative = ArtifactPaths::path_for(artifact.target);
        let absolute = root.join(&relative);
        let file = absolute.display().to_string();
        match std::fs::read_to_string(&absolute) {
            Ok(committed) if committed == artifact.source => {}
            Ok(committed) if !is_generated(&committed) => diagnostics.push(
                Diagnostic::file(
                    ARTIFACT_DRIFT,
                    Severity::Error,
                    &file,
                    String::from("the file exists but is not one this generator wrote"),
                )
                .with_hint(String::from(
                    "remove the hand-written file or write the generated one in its place",
                )),
            ),
            Ok(_) => diagnostics.push(Diagnostic::file(
                ARTIFACT_DRIFT,
                Severity::Error,
                &file,
                String::from("the committed file does not match the document"),
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                diagnostics.push(Diagnostic::file(
                    ARTIFACT_DRIFT,
                    Severity::Error,
                    &file,
                    String::from("the generated file is missing"),
                ));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::JSON_PARSE_FAILED;
    use std::path::PathBuf;

    const SIMPLE: &str =
        r#"{"window":{"id":"w","width":640,"height":480,"layout":{"type":"vbox","children":[]}}}"#;
    const NO_SIZE: &str = r#"{"window":{"id":"w","layout":{"type":"vbox","children":[]}}}"#;

    #[test]
    fn the_client_size_prefers_the_caller_then_the_document_then_the_fallback() {
        let sized = JsonProject::parse(SIMPLE).unwrap();
        assert_eq!(solve_size(&sized, None, None), (640, 480));
        assert_eq!(solve_size(&sized, Some(800), Some(600)), (800, 600));
        assert_eq!(solve_size(&sized, Some(800), None), (800, 480));

        let no_size_project = JsonProject::parse(NO_SIZE).unwrap();
        assert_eq!(solve_size(&no_size_project, None, None), (FALLBACK_WIDTH, FALLBACK_HEIGHT));
        assert_eq!(solve_size(&no_size_project, None, Some(300)), (FALLBACK_WIDTH, 300));
    }

    #[test]
    fn a_gap_path_spells_every_index() {
        assert_eq!(format_gap_path("window", &[]), "window");
        assert_eq!(format_gap_path("window", &[0, 2]), "window/[0]/[2]");
    }

    #[test]
    fn a_bundle_without_stylesheets_is_resolved_to_its_exact_bytes() {
        let project = JsonProject::parse(SIMPLE).unwrap();
        let resolved = resolve_stylesheets(SIMPLE, &project, &[], false);
        assert_eq!(resolved.json, SIMPLE);
        assert!(resolved.diagnostics.is_empty());
    }

    #[test]
    fn a_syntax_error_carries_the_parser_location() {
        let file = PathBuf::from("ui.json");
        let diagnostics = parse_document("{\n  \"window\": [}", &file).unwrap_err();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, JSON_PARSE_FAILED);
        assert_eq!(diagnostics[0].severity, Severity::Error);
        assert!(diagnostics[0].line > 0, "a syntax error is line-addressed");
    }

    #[test]
    fn a_contract_error_has_its_own_code_and_no_location() {
        let file = PathBuf::from("ui.json");
        let diagnostics = parse_document("{\"window\": 3}", &file).unwrap_err();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, crate::diagnostics::DOCUMENT_CONTRACT);
        assert_eq!(diagnostics[0].line, 0);
        assert_eq!(diagnostics[0].file, "ui.json");
    }
}
