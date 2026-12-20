use std::process::Command;

#[cfg(windows)]
fn preferences_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = dir.path().join("config.toml");
    (dir, path)
}

#[cfg(windows)]
#[test]
fn skills_cli_creates_validates_and_requires_a_local_install_approval() {
    let fixture = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let folder = fixture.path().join("custom-skills");
    let source = fixture.path().join("custom-skill");
    let config = fixture.path().join("config.toml");
    let settings = toml::Table::from_iter([(
        "skills".to_owned(),
        toml::Value::Table(toml::Table::from_iter([(
            "directory".to_owned(),
            toml::Value::String(folder.to_str().unwrap().to_owned()),
        )])),
    )]);
    std::fs::write(&config, toml::to_string(&settings).unwrap()).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_jarvis"))
            .args(["--config", config.to_str().unwrap(), "skills"])
            .args(args)
            .output()
            .unwrap()
    };
    let path = source.to_str().unwrap();
    let created = run(&[
        "create",
        "custom-skill",
        path,
        "--description",
        "Summarize fixture notes",
    ]);
    assert!(created.status.success(), "{:?}", created);
    assert!(source.join("SKILL.md").is_file());
    assert!(
        !run(&[
            "create",
            "custom-skill",
            path,
            "--description",
            "Replacement"
        ])
        .status
        .success()
    );
    assert!(run(&["validate", path]).status.success());
    let denied = run(&["install", path]);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("interactive local terminal"));
    let listed = run(&["list"]);
    assert!(listed.status.success());
    assert!(String::from_utf8_lossy(&listed.stdout).contains("No installed skills"));
    assert!(!folder.exists());
}

#[cfg(windows)]
#[test]
fn assistant_shortcuts_start_without_gemini_or_codex() {
    use std::{io::Write, process::Stdio};
    let (_preferences_dir, config) = preferences_fixture();
    let mut child = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "assistant",
            "--allow-system-details",
        ])
        .env_remove("GEMINI_API_KEY")
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"/help\n/task\n/status\n/result\n/cancel\n/exit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Type a message"));
    assert!(stdout.contains("/task <instruction>") && stdout.contains("/cancel [ID]"));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Enter a non-empty task instruction."));
    assert!(stderr.contains("No task with that ID"));
    assert!(!stderr.contains("executable unavailable") && !stderr.contains("GEMINI_API_KEY"));
}

#[cfg(windows)]
#[test]
fn assistant_worker_demo_reports_three_verified_steps() {
    let report = assistant_worker_report("/worker-demo", &[]);
    let steps = report["plan"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    for (index, (step, result)) in steps.iter().zip([8256.0, 8300.0, 83.0]).enumerate() {
        assert_eq!(step["id"], index + 1);
        assert_eq!(step["state"], "completed");
        assert_eq!(step["result"], result);
    }
}

#[cfg(windows)]
#[test]
fn assistant_worker_system_demo_reports_typed_native_observations() {
    let report = assistant_worker_report("/worker-system-demo", &["--allow-system-details"]);
    let steps = report["plan"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    for (step, tool) in steps.iter().zip([
        "get_memory_usage",
        "get_cpu_usage",
        "get_storage_usage",
        "calculate",
    ]) {
        assert_eq!(step["tool"], tool);
        assert_eq!(step["state"], "completed");
        assert!(step["observed_unix_ms"].as_u64().is_some());
    }
    assert!(steps[0]["result"]["total_physical_bytes"].is_u64());
    assert!(steps[1]["result"]["sample_ms"].is_u64());
    assert!(steps[2]["result"]["drives"].is_array());
    assert_eq!(
        steps[3]["result"].as_f64(),
        steps[0]["result"]["used_percent"]
            .as_f64()
            .map(|value| value / 100.0)
    );
}

#[cfg(windows)]
fn assistant_worker_report(shortcut: &str, options: &[&str]) -> serde_json::Value {
    use std::{
        io::{BufRead, BufReader, Write},
        process::Stdio,
        sync::mpsc,
        time::{Duration, Instant},
    };
    let (_preferences_dir, config) = preferences_fixture();
    let mut child = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .arg("--config")
        .arg(config)
        .args(["assistant", "--private"])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    writeln!(stdin, "{shortcut}").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut completed = None;
    while Instant::now() < deadline {
        if writeln!(stdin, "/result").is_err() {
            break;
        }
        let batch_deadline = Instant::now() + Duration::from_millis(50);
        while let Ok(line) =
            receiver.recv_timeout(batch_deadline.saturating_duration_since(Instant::now()))
        {
            if let Ok(report) = serde_json::from_str::<serde_json::Value>(line.trim())
                && report["state"] == "completed"
            {
                completed = Some(report);
                break;
            }
        }
        if completed.is_some() {
            break;
        }
    }
    if completed.is_some() {
        let _ = writeln!(stdin, "/exit");
    } else {
        let _ = child.kill();
    }
    drop(stdin);
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let report = completed.expect("worker demo did not publish a completed report");
    assert!(status.success());
    assert!(report["task_id"].as_str().unwrap().starts_with("task-"));
    report
}

/// Opt-in. Makes one real request against the user's signed-in Codex account.
#[test]
#[ignore = "requires a working Codex ChatGPT login and uses plan allowance"]
fn authenticated_one_turn() {
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args(["ask", "Reply with only the exact text JARVIS_OK."])
        .output()
        .expect("could not launch jarvis");
    assert!(
        output.status.success(),
        "jarvis ask exited with {}. {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "JARVIS_OK");
}

#[test]
#[ignore = "requires a working Codex ChatGPT login and uses plan allowance"]
fn authenticated_delegated_task() {
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args([
            "task",
            "run",
            "--provider",
            "codex",
            "Reply with only the exact text JARVIS_TASK_OK.",
        ])
        .output()
        .expect("could not launch jarvis");
    let status = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "delegated task exited with {}. {status}",
        output.status
    );
    assert!(status.contains("Task submitted: task-"));
    assert!(status.contains("Provider: Codex"));
    assert!(status.contains("Completed"));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "JARVIS_TASK_OK"
    );
}

#[cfg(windows)]
#[test]
#[ignore = "doctor and chatgpt status inspect the real Windows credential vault"]
fn native_chatgpt_diagnostics_are_independent_of_codex() {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args(["--config", config.to_str().unwrap(), "doctor"])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .env_remove("GEMINI_API_KEY")
        .output()
        .expect("could not launch jarvis");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("Gemini Live: GEMINI_API_KEY unavailable"));
    assert!(diagnostics.contains("Native ChatGPT: "));
    assert!(diagnostics.contains("Codex: "));
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args(["--config", config.to_str().unwrap(), "chatgpt", "status"])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .output()
        .expect("could not launch jarvis");
    let status = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(status.contains("Native ChatGPT: "));
    assert!(!status.contains("Codex"));
}

/// Opt-in. Makes one real inference request through the direct ChatGPT plan route.
#[cfg(windows)]
#[test]
#[ignore = "requires native ChatGPT login and uses ChatGPT plan allowance"]
fn authenticated_native_chatgpt() {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "chatgpt",
            "ask",
            "Return exactly JARVIS_NATIVE_OK.",
        ])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .env_remove("OPENAI_API_KEY")
        .output()
        .expect("could not launch jarvis");
    assert!(
        output.status.success(),
        "Native ChatGPT exited with {}. {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "JARVIS_NATIVE_OK"
    );
}

#[cfg(windows)]
#[test]
fn native_agent_cli_lists_tools_without_codex() {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args(["--config", config.to_str().unwrap(), "agent", "tools"])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("calculate"));
    assert!(stdout.contains(
        "read_text_file - separate content grant or explicit launch-time --allow-dir or --allow-file"
    ));
}

#[cfg(windows)]
fn authenticated_agent(args: &[&str]) -> (String, String) {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args(["--config", config.to_str().unwrap(), "agent", "run"])
        .args(args)
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "Agent exited with {}. {stderr}",
        output.status
    );
    (String::from_utf8_lossy(&output.stdout).into_owned(), stderr)
}

#[cfg(windows)]
#[test]
#[ignore = "requires native ChatGPT login and sends tool-calling requests using plan allowance"]
fn authenticated_native_agent_calculation() {
    let (output, progress) = authenticated_agent(&[
        "Use the calculate tool to multiply 172 by 48. After the tool result, return only the number.",
    ]);
    assert!(
        progress.contains("Tool completed: calculate."),
        "{progress}"
    );
    assert!(progress.contains("Model turn 2."), "{progress}");
    assert_eq!(output.trim(), "8256");
}

#[cfg(windows)]
#[test]
#[ignore = "requires native ChatGPT login and sends multiple tool-calling requests using plan allowance"]
fn authenticated_native_agent_multistep() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let (output, progress) = authenticated_agent(&[
        "--allow-file",
        manifest.to_str().unwrap(),
        "First use get_file_metadata for the single file grant. Then use read_text_file for that same grant. After both actual results, summarize the dependencies in the manifest.",
    ]);
    assert!(
        progress.contains("Tool completed: get_file_metadata."),
        "{progress}"
    );
    assert!(
        progress.contains("Tool completed: read_text_file."),
        "{progress}"
    );
    assert!(output.contains("tokio"), "{output}");
}

#[cfg(windows)]
#[test]
#[ignore = "requires native ChatGPT login and sends tool-calling requests using plan allowance"]
fn authenticated_unified_native_task() {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "task",
            "run",
            "Use calculate to multiply 172 by 48. After receiving the result, return only the number.",
        ])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap();
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{progress}");
    assert!(progress.contains("Provider: Native ChatGPT"), "{progress}");
    assert!(
        progress.contains("Tool completed: calculate."),
        "{progress}"
    );
    assert!(progress.contains("Model turn 2 started."), "{progress}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "8256");
}

#[cfg(windows)]
#[test]
#[ignore = "requires a native ChatGPT login and consumes plan usage for real Windows inspection"]
fn authenticated_windows_awareness() {
    let (_preferences_dir, config) = preferences_fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "task",
            "run",
            "--allow-system-details",
            "How long has my computer been up? Assess its physical memory headroom now and identify the three running processes with the highest resident memory. Base your answer on the current machine.",
        ])
        .env("JARVIS_CODEX", config.with_extension("nonexistent.exe"))
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap();
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{progress}");
    for tool in [
        "get_system_uptime",
        "get_memory_usage",
        "list_running_processes",
    ] {
        assert!(
            progress.contains(&format!("Tool completed: {tool}.")),
            "{progress}"
        );
    }
    assert!(progress.contains("Model turn 2 started."), "{progress}");
    assert!(!output.stdout.is_empty());
}
