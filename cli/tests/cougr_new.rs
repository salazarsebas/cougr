//! End-to-end tests that drive the compiled `cougr` binary.
//!
//! The fast tests assert on the generated tree and the CLI's exit codes. The
//! `#[ignore]`d `generated_projects_pass_cargo_test` compiles all four templates
//! against the published `cougr-core` - it is the real definition-of-done check,
//! run in CI and locally with:
//!
//! ```bash
//! cargo test -p cougr-cli -- --ignored --nocapture
//! ```

use std::path::Path;
use std::process::{Command, Output};

const TEMPLATES: [&str; 5] = [
    "starter",
    "turn-based",
    "hidden-info",
    "session-auth",
    "checkpoint",
];

fn cougr(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(args)
        .output()
        .expect("run the cougr binary")
}

fn generate(name: &str, template: &str, parent: &Path) -> Output {
    cougr(&[
        "new",
        name,
        "--template",
        template,
        "--path",
        parent.to_str().expect("utf-8 temp path"),
    ])
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn every_template_generates_a_complete_project() {
    for template in TEMPLATES {
        let dir = tempfile::tempdir().unwrap();
        let output = generate("demo", template, dir.path());
        assert!(
            output.status.success(),
            "`--template {template}` failed: {}",
            stderr(&output)
        );

        let project = dir.path().join("demo");
        for expected in [
            "Cargo.toml",
            "README.md",
            ".gitignore",
            "src/lib.rs",
            "src/components.rs",
            "src/systems.rs",
            "src/test.rs",
        ] {
            assert!(
                project.join(expected).is_file(),
                "`{template}` did not generate `{expected}`"
            );
        }
    }
}

#[test]
fn thruput_target_generates_the_thruput_starter() {
    let dir = tempfile::tempdir().unwrap();
    let output = cougr(&[
        "new",
        "demo",
        "--target",
        "thruput",
        "--path",
        dir.path().to_str().expect("utf-8 temp path"),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("thruput build"), "{stdout}");
    assert!(stdout.contains("thruput test"), "{stdout}");
    assert!(!stdout.contains("stellar contract build"), "{stdout}");

    let project = dir.path().join("demo");
    for expected in [
        "Cargo.toml",
        "Cargo.lock",
        "README.md",
        ".gitignore",
        "rust-toolchain.toml",
        "thruput.toml",
        ".cargo/config.toml",
        ".cargo/contract.toml",
        "build.rs",
        "src/lib.rs",
        "src/main.rs",
        "src/implementation.rs",
        "tests/test.rs",
        "tests/test_rv32.rs",
        "tests/common/mod.rs",
    ] {
        assert!(project.join(expected).is_file(), "missing {expected}");
    }
    let manifest = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("thruput-sdk = { version = \"=0.67.0\" }"));
    assert!(!manifest.contains("cougr-core"));
    assert!(!manifest.contains("soroban-sdk"));
}

#[test]
fn a_soroban_template_with_thruput_target_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let output = cougr(&[
        "new",
        "demo",
        "--target",
        "thruput",
        "--template",
        "turn-based",
        "--path",
        dir.path().to_str().expect("utf-8 temp path"),
    ]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("turn-based"), "{message}");
    assert!(message.contains("thruput"), "{message}");
    assert!(!dir.path().join("demo").exists());
}

#[test]
fn published_package_contains_the_thruput_template_files() {
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["package", "--list", "-p", "cougr-cli", "--allow-dirty"])
        .output()
        .expect("run cargo package --list");
    assert!(
        output.status.success(),
        "cargo package --list failed: {}",
        stderr(&output)
    );
    let listing = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "templates/thruput-starter/.cargo/config.toml",
        "templates/thruput-starter/.cargo/contract.toml",
        "templates/thruput-starter/rust-toolchain.toml",
        "templates/thruput-starter/thruput.toml",
        "templates/thruput-starter/build.rs",
        "templates/thruput-starter/Cargo.lock",
        "templates/thruput-starter/Cargo.toml.tmpl",
        "templates/thruput-starter/gitignore",
    ] {
        assert!(
            listing
                .lines()
                .any(|line| line.trim().replace('\\', "/") == expected),
            "package is missing {expected}:\n{listing}"
        );
    }
}

#[test]
fn starter_is_the_default_template() {
    let dir = tempfile::tempdir().unwrap();
    let output = cougr(&[
        "new",
        "demo",
        "--path",
        dir.path().to_str().expect("utf-8 temp path"),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));

    let readme = std::fs::read_to_string(dir.path().join("demo/README.md")).unwrap();
    assert!(readme.contains("--template starter"));
}

#[test]
fn success_output_names_the_next_commands() {
    let dir = tempfile::tempdir().unwrap();
    let output = generate("demo", "starter", dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);

    let target = dir.path().join("demo");
    let expected_cd = if target.display().to_string().contains(' ') {
        format!("cd \"{}\"", target.display())
    } else {
        format!("cd {}", target.display())
    };
    assert!(stdout.contains(&expected_cd));
    assert!(stdout.contains("cargo test"));
    assert!(stdout.contains("stellar contract build"));
}

#[test]
fn success_output_without_path_uses_bare_crate_name() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .current_dir(dir.path())
        .args(["new", "demo"])
        .output()
        .expect("run the cougr binary");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("cd demo"));
    assert!(stdout.contains("cargo test"));
    assert!(stdout.contains("stellar contract build"));
}

#[test]
fn an_unknown_template_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let output = generate("demo", "roguelike", dir.path());

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("roguelike"), "{message}");
    assert!(
        message.contains("starter"),
        "expected the valid values: {message}"
    );
    assert!(!dir.path().join("demo").exists());
}

#[test]
fn an_invalid_name_is_reported_without_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let output = generate("2fast", "starter", dir.path());

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.starts_with("error:"), "{message}");
    assert!(!message.contains("panicked"), "{message}");
    assert!(message.contains("help:"), "expected a hint: {message}");
}

#[test]
fn an_existing_directory_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("demo");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("keep.txt"), "mine").unwrap();

    let output = generate("demo", "starter", dir.path());

    assert!(!output.status.success());
    assert!(stderr(&output).contains("already exists"));
    assert_eq!(
        std::fs::read_to_string(project.join("keep.txt")).unwrap(),
        "mine"
    );
    assert!(!project.join("Cargo.toml").exists());
}

#[test]
fn add_list_shows_the_v1_pieces() {
    let output = cougr(&["add", "--list"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let listing = String::from_utf8_lossy(&output.stdout);
    for piece in ["session-auth", "hidden-hand", "standards/pausable"] {
        assert!(listing.contains(piece), "missing {piece}: {listing}");
    }
}

#[test]
fn add_list_rejects_a_piece_name_at_parse_time() {
    let output = cougr(&["add", "--list", "session-auth"]);

    assert!(!output.status.success());
    assert_eq!(
        output.status.code(),
        Some(2),
        "--list with a piece name should be a clap usage error"
    );
    let message = stderr(&output);
    assert!(message.contains("cannot be used with"), "{message}");
}

#[test]
fn add_wires_a_piece_and_refuses_to_overwrite_it() {
    let dir = tempfile::tempdir().unwrap();
    let generated = generate("demo", "starter", dir.path());
    assert!(generated.status.success(), "{}", stderr(&generated));
    let project = dir.path().join("demo");

    let added = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .arg("add")
        .arg("session-auth")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(added.status.success(), "{}", stderr(&added));
    assert!(project.join("src/session_auth.rs").is_file());
    assert!(std::fs::read_to_string(project.join("src/lib.rs"))
        .unwrap()
        .contains("pub mod session_auth;"));

    let second = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["add", "session-auth"])
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert!(stderr(&second).contains("src/session_auth.rs"));
}

#[test]
fn add_outside_a_project_reports_the_error_and_a_hint() {
    let dir = tempfile::tempdir().unwrap();

    // Run `cougr add session-auth` in a directory that contains no Cargo.toml
    // or src/lib.rs - simulates the common mistake of running from the repo
    // root instead of the generated project subdirectory.
    let output = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["add", "session-auth"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.starts_with("error:"), "{message}");
    assert!(!message.contains("panicked"), "{message}");
    assert!(
        message.contains("is not a Cougr project"),
        "expected the InvalidProject message: {message}"
    );
    assert!(message.contains("help:"), "expected a hint: {message}");
    assert!(
        message.contains("cougr new"),
        "expected the hint to mention `cougr new`: {message}"
    );
}

#[test]
fn add_reports_an_unknown_piece_and_a_hint() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["add", "unknown-piece"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown piece `unknown-piece`"), "{stderr}");
    assert!(stderr.contains("help: run `cougr add --list`"), "{stderr}");
}

#[test]
fn add_with_path_from_outside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let generated = generate("demo", "starter", dir.path());
    assert!(generated.status.success(), "{}", stderr(&generated));
    let project = dir.path().join("demo");

    // `--path` lets `cougr add` target the generated project while the process
    // runs from outside it: `current_dir` is the tempdir that holds `demo`.
    let added = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["add", "session-auth", "--path"])
        .arg(&project)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(added.status.success(), "{}", stderr(&added));
    assert!(project.join("src/session_auth.rs").is_file());
    assert!(std::fs::read_to_string(project.join("src/lib.rs"))
        .unwrap()
        .contains("pub mod session_auth;"));
}

/// Compile every template against the published `cougr-core`.
///
/// Ignored by default because it downloads and compiles the Soroban SDK.
#[test]
#[ignore = "compiles four Soroban projects; run with --ignored"]
fn generated_projects_pass_cargo_test() {
    for template in TEMPLATES {
        let dir = tempfile::tempdir().unwrap();
        let output = generate("demo", template, dir.path());
        assert!(output.status.success(), "{}", stderr(&output));

        let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .arg("test")
            .current_dir(dir.path().join("demo"))
            .status()
            .expect("run cargo test in the generated project");

        assert!(status.success(), "`{template}` failed `cargo test`");
    }
}

/// Generate the Thruput template and run its full check set.
///
/// Ignored by default. `cli.yml` runs every ignored test without the
/// Thruput CLI installed, so a missing `thruput` binary prints a skip
/// notice and passes instead of failing.
#[test]
#[ignore = "needs the thruput CLI; run with --ignored"]
fn generated_thruput_project_passes_thruput_checks() {
    let thruput_available = Command::new("thruput")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !thruput_available {
        println!("skipping: `thruput` is not on PATH");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let output = cougr(&[
        "new",
        "demo",
        "--target",
        "thruput",
        "--path",
        dir.path().to_str().expect("utf-8 temp path"),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let project = dir.path().join("demo");

    for args in [
        vec!["cargo", "test"],
        vec!["thruput", "build"],
        vec!["thruput", "test"],
    ] {
        let status = Command::new(args[0])
            .args(&args[1..])
            .current_dir(&project)
            .status()
            .unwrap_or_else(|err| panic!("run {}: {err}", args.join(" ")));
        assert!(status.success(), "`{}` failed", args.join(" "));
    }
}

// ---------------------------------------------------------------------------
// cougr check - cdylib crate-type tests
// ---------------------------------------------------------------------------

/// Helper: generate a fresh project and return its path inside the TempDir.
/// Also returns the TempDir so it is kept alive for the duration of the test.
fn generate_project(template: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let out = generate("demo", template, dir.path());
    assert!(
        out.status.success(),
        "generate failed for {template}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = dir.path().join("demo");
    (dir, project)
}

/// `cougr check --path <project>` must pass for every template as generated.
#[test]
fn check_passes_for_every_template_with_default_cargo_toml() {
    for template in TEMPLATES {
        let (_dir, project) = generate_project(template);

        let out = Command::new(env!("CARGO_BIN_EXE_cougr"))
            .args(["check", "--path"])
            .arg(&project)
            .output()
            .unwrap();

        assert!(
            out.status.success(),
            "`cougr check` failed for template `{template}` (unmodified Cargo.toml):\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// `cougr check` must fail with a clear message when crate-type is removed from [lib].
#[test]
fn check_fails_when_cdylib_crate_type_is_removed() {
    let (_dir, project) = generate_project("starter");
    let cargo_toml_path = project.join("Cargo.toml");

    // Remove the crate-type line so [lib] exists but has no cdylib.
    let original = std::fs::read_to_string(&cargo_toml_path).unwrap();
    let patched = original
        .lines()
        .filter(|l| !l.contains("crate-type"))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&cargo_toml_path, patched).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["check", "--path"])
        .arg(&project)
        .output()
        .unwrap();

    assert!(
        !out.status.success(),
        "`cougr check` should have failed after removing crate-type but it succeeded"
    );

    let message = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        message.contains("cdylib"),
        "error message must mention `cdylib`; got: {message}"
    );
    assert!(
        message.contains("stellar contract build") || message.contains(".wasm"),
        "error message should explain why cdylib is needed; got: {message}"
    );
}

/// `cougr check` must fail with a clear message when the entire [lib] section is removed.
#[test]
fn check_fails_when_lib_section_is_removed_entirely() {
    let (_dir, project) = generate_project("starter");
    let cargo_toml_path = project.join("Cargo.toml");

    // Strip out the [lib] section and its crate-type line.
    let original = std::fs::read_to_string(&cargo_toml_path).unwrap();
    let patched = original
        .lines()
        .filter(|l| !l.trim_start().starts_with("[lib]") && !l.contains("crate-type"))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&cargo_toml_path, patched).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_cougr"))
        .args(["check", "--path"])
        .arg(&project)
        .output()
        .unwrap();

    assert!(
        !out.status.success(),
        "`cougr check` should have failed after removing [lib] section but it succeeded"
    );

    let message = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        message.contains("cdylib"),
        "error message must mention `cdylib`; got: {message}"
    );
}
