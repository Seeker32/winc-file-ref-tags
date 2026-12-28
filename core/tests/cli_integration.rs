use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_winc-file-ref-tags")
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("winc-ref-tags-it-{label}-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_cli(args: &[&str], stdin_data: Option<&str>, envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("failed to spawn binary");
    if let Some(data) = stdin_data {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn first_choice_id(ws: &Path, storage: &str, envs: &[(&str, &str)]) -> String {
    let out = run_cli(
        &[
            "list-choices",
            "--workspace",
            ws.to_str().unwrap(),
            "--storage",
            storage,
        ],
        None,
        envs,
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .next()
        .expect("at least one choice")
        .split('\t')
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn end_to_end_workspace_flow_including_drift_relocation_and_problems() {
    let ws = temp_dir("e2e");
    fs::create_dir_all(ws.join("src")).unwrap();
    let auth_file = ws.join("src/auth.rs");
    fs::write(
        &auth_file,
        "\
// auth module
pub fn verify_token(tok: &str) -> bool {
    !tok.is_empty()
}
",
    )
    .unwrap();

    // 1. Add File
    let out = run_cli(
        &[
            "add-file",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            auth_file.to_str().unwrap(),
            "--title",
            "Auth Entry",
        ],
        None,
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Added [File] Auth Entry"));

    // 2. Add File + Snippet via stdin (like Winc stdin: "selection")
    let out = run_cli(
        &[
            "add-snippet",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            auth_file.to_str().unwrap(),
            "--start-line",
            "2",
            "--start-col",
            "1",
            "--end-line",
            "4",
            "--end-col",
            "2",
            "--title",
            "Verify Token",
        ],
        Some("pub fn verify_token(tok: &str) -> bool {\n    !tok.is_empty()\n}"),
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 3. Add Global Snippet + Comment
    let out = run_cli(
        &[
            "add-global",
            "--workspace",
            ws.to_str().unwrap(),
            "--title",
            "Global Verify",
        ],
        Some("!tok.is_empty()"),
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run_cli(
        &[
            "add-comment",
            "--workspace",
            ws.to_str().unwrap(),
            "--title",
            "Read auth before session",
        ],
        None,
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 4. Verify list-choices has 4 items in order
    let out = run_cli(
        &["list-choices", "--workspace", ws.to_str().unwrap()],
        None,
        &[],
    );
    assert!(out.status.success());
    let choices: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(ToString::to_string)
        .collect();
    assert_eq!(choices.len(), 4);
    let snippet_id = choices[1].split('\t').next().unwrap().to_string();
    let global_id = choices[2].split('\t').next().unwrap().to_string();

    // 5. Simulate line drift by inserting 10 lines at top of auth.rs
    fs::write(
        &auth_file,
        "\
// line 1
// line 2
// line 3
// line 4
// line 5
// line 6
// line 7
// line 8
// line 9
// line 10
// auth module
pub fn verify_token(tok: &str) -> bool {
    !tok.is_empty()
}
",
    )
    .unwrap();

    // 6. Jump (dry-run) must relocate snippet to lines 12-14
    let out = run_cli(
        &[
            "jump",
            "--workspace",
            ws.to_str().unwrap(),
            "--id",
            &snippet_id,
            "--dry-run",
        ],
        None,
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(":12-14"),
        "expected relocated range :12-14, got: {stdout}"
    );

    // 7. Global snippet jump locates line 13
    let out = run_cli(
        &[
            "jump",
            "--workspace",
            ws.to_str().unwrap(),
            "--id",
            &global_id,
            "--dry-run",
        ],
        None,
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains(":13"));

    // 8. list-problems outputs parseable lines for non-comment tags
    let out = run_cli(
        &["list-problems", "--workspace", ws.to_str().unwrap()],
        None,
        &[],
    );
    assert!(out.status.success());
    let problems = String::from_utf8_lossy(&out.stdout);
    assert!(problems.contains("src/auth.rs:12:1-14:"));
    assert!(problems.contains(": info: [Snippet] Verify Token"));

    // 9. copy-link and copy-tag-link
    let out = run_cli(
        &[
            "copy-link",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            auth_file.to_str().unwrap(),
            "--start-line",
            "12",
            "--end-line",
            "14",
            "--format",
            "markdown",
        ],
        None,
        &[],
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "[src/auth.rs:12-14](src/auth.rs#L12-L14)"
    );

    // 10. Move up, rename, delete
    let out = run_cli(
        &[
            "move",
            "--workspace",
            ws.to_str().unwrap(),
            "--id",
            &snippet_id,
            "--direction",
            "up",
        ],
        None,
        &[],
    );
    assert!(out.status.success());
    assert_eq!(first_choice_id(&ws, "workspace", &[]), snippet_id);

    let out = run_cli(
        &[
            "rename",
            "--workspace",
            ws.to_str().unwrap(),
            "--id",
            &snippet_id,
            "--title",
            "Renamed Verify",
        ],
        None,
        &[],
    );
    assert!(out.status.success());

    let out = run_cli(
        &[
            "delete",
            "--workspace",
            ws.to_str().unwrap(),
            "--id",
            &snippet_id,
        ],
        None,
        &[],
    );
    assert!(out.status.success());

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn local_storage_mode_isolates_from_workspace() {
    let ws = temp_dir("local-ws");
    let local_dir = temp_dir("local-cfg");
    let sample = ws.join("hello.txt");
    fs::write(&sample, "hello world\n").unwrap();

    let envs = [("FILE_REF_TAGS_LOCAL_DIR", local_dir.to_str().unwrap())];
    let out = run_cli(
        &[
            "add-file",
            "--workspace",
            ws.to_str().unwrap(),
            "--storage",
            "local",
            "--file",
            sample.to_str().unwrap(),
        ],
        None,
        &envs,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !ws.join(".winc").exists(),
        "local mode must not touch .winc"
    );

    let out = run_cli(
        &[
            "open-storage",
            "--workspace",
            ws.to_str().unwrap(),
            "--storage",
            "local",
            "--dry-run",
        ],
        None,
        &envs,
    );
    assert!(out.status.success());
    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(path_str.starts_with(local_dir.to_str().unwrap()));
    assert!(Path::new(&path_str).exists());

    let _ = fs::remove_dir_all(&ws);
    let _ = fs::remove_dir_all(&local_dir);
}

#[test]
fn serve_subcommand_speaks_winc_code_plugin_rpc() {
    let ws = temp_dir("serve-rpc");
    let sample = ws.join("lib.rs");
    fs::write(&sample, "pub fn answer() -> i32 {\n    42\n}\n").unwrap();

    // Seed one snippet tag via CLI
    let out = run_cli(
        &[
            "add-snippet",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            sample.to_str().unwrap(),
            "--start-line",
            "1",
            "--end-line",
            "3",
            "--title",
            "Answer fn",
        ],
        Some("pub fn answer() -> i32 {\n    42\n}"),
        &[],
    );
    assert!(out.status.success());

    let frame = |body: &str| format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
    let init_body = format!(
        r#"{{"jsonrpc":"2.0","method":"winc/initialize","params":{{"locale":"en-US","workspace":"{}","settings":{{"storageMode":"workspace","defaultLinkFormat":"path-line"}}}}}}"#,
        ws.to_string_lossy().replace('\\', "\\\\")
    );
    let open_sidebar =
        r#"{"jsonrpc":"2.0","method":"winc/pageOpened","params":{"page":"sidebar"}}"#;
    let open_board = r#"{"jsonrpc":"2.0","method":"winc/pageOpened","params":{"page":"board"}}"#;
    let exit_msg = r#"{"jsonrpc":"2.0","method":"winc/exit"}"#;
    let input = format!(
        "{}{}{}{}",
        frame(&init_body),
        frame(open_sidebar),
        frame(open_board),
        frame(exit_msg)
    );

    let out = run_cli(&["serve", "--dry-run"], Some(&input), &[]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Content-Length:"));
    assert!(stdout.contains(r#""method":"winc/render""#));
    assert!(stdout.contains(r#""page":"sidebar""#));
    assert!(stdout.contains(r#""page":"board""#));
    assert!(stdout.contains(r#""type":"tree""#));
    assert!(stdout.contains("Answer fn"));
    assert!(stdout.contains(r#""method":"winc/setBadge""#));

    // Also verify zero-arg piped invocation (used by Winc main.command) auto-enters serve mode.
    let out_zero = run_cli(&[], Some(&input), &[]);
    assert!(
        out_zero.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_zero.stderr)
    );
    let stdout_zero = String::from_utf8_lossy(&out_zero.stdout);
    assert!(stdout_zero.contains(r#""method":"winc/render""#));
    assert!(stdout_zero.contains("Answer fn"));

    let _ = fs::remove_dir_all(&ws);
}
