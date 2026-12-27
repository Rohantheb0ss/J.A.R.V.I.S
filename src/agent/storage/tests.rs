use super::*;
use crate::agent::tools::Tool;

struct Mock(Option<Vec<PathBuf>>);
impl everything::Index for Mock {
    fn query(
        &self,
        _: &Path,
        _: &Filter,
        _: &ToolCancellation,
    ) -> ToolResult<everything::Response> {
        Ok(everything::Response {
            status: "mock unavailable",
            version: Some("1.4.1".into()),
            paths: self
                .0
                .as_ref()
                .map(|paths| paths.iter().map(|p| (p.clone(), Some(888))).collect()),
        })
    }
}
fn fixture() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap()
}
fn scan(path: &Path, time: Duration) -> Value {
    survey(
        path,
        None,
        &ToolCancellation::default(),
        None,
        time,
        &Mock(None),
    )
    .unwrap()
}
#[test]
fn bounded_inventory_profile_matches_full_ranking() {
    let temp = fixture();
    let root = temp.path();
    for count in [256, 2048] {
        let dir = root.join(count.to_string());
        let nested = dir.join("level/deeper");
        fs::create_dir_all(&nested).unwrap();
        for n in 0..count {
            let ext = ["zip", "mp3", "txt", "MSI"][n % 4];
            fs::File::create(nested.join(format!("sample-{n}.{ext}")))
                .unwrap()
                .set_len((n % 31) as u64)
                .unwrap();
        }
        let reference = scan(&dir, TIME);
        let signal = ToolCancellation::default();
        let mut walk = Walk {
            stats: Summary::default(),
            root: &dir,
            cancel: &signal,
            reporter: None,
            filter: None,
            deadline: Instant::now() + TIME,
            inventory_only: true,
        };
        let start = Instant::now();
        let total = walk.visit(Path::new(""), 0).unwrap();
        eprintln!("inventory {count} files {} us", start.elapsed().as_micros());
        assert_eq!(reference["summary"]["bytes"]["logical"], total.logical);
        assert_eq!(walk.stats.coverage.files as usize, count);
        assert_eq!(walk.stats.coverage.skipped(), 0);
        assert_eq!(walk.stats.categories.len(), 4);
        assert_eq!(walk.stats.largest.len(), TOP);
        for (i, row) in walk.stats.largest.iter().enumerate() {
            assert_eq!(reference["summary"]["largest_files"][i]["path"], row.path);
        }
        let meta = nested.join("sample-2.txt").metadata().unwrap();
        let start = Instant::now();
        for _ in 0..10000 {
            walk.stats
                .file(Path::new("level/deeper/small.txt"), &meta, None, true);
        }
        eprintln!("10000 aggregate updates {} us", start.elapsed().as_micros());
        assert_eq!(walk.stats.largest.len(), TOP);
        assert_eq!(walk.stats.categories.len(), 4);
        assert_eq!(
            walk.stats.categories["other"].logical,
            reference["summary"]["categories"]["other"]["logical"]
                .as_u64()
                .unwrap()
                + 20000
        );
    }
}

#[test]
fn survey_crosses_old_entry_limit_and_bounds_reasoning_request() {
    let temp = fixture();
    let dir = temp.path();
    for i in 0..40 {
        let bucket = dir.join(format!("bucket{i}"));
        fs::create_dir(&bucket).unwrap();
        for j in 0..300 {
            fs::File::create(bucket.join(format!("{j}.dat"))).unwrap();
        }
    }
    fs::create_dir_all(dir.join("target/debug")).unwrap();
    fs::write(dir.join("target/debug/tool.exe"), [1; 8192]).unwrap();
    fs::write(dir.join("bucket0/setup.msi"), [2; 256]).unwrap();
    fs::write(dir.join("bucket1/setup.msi"), [3; 256]).unwrap();
    let out = scan(dir, TIME);
    assert_eq!(out["partial"], false);
    assert_eq!(out["coverage"]["files"], 12003);
    let summary = &out["summary"];
    assert_eq!(summary["bytes"]["logical"], 8704);
    assert_eq!(summary["top_level"][0]["path"], "target");
    assert_eq!(summary["nested"][0]["logical"], 8192);
    assert_eq!(summary["largest_files"][0]["logical"], 8192);
    assert_eq!(summary["review_pool_bytes"]["logical"], 512);
    assert_eq!(
        summary["same_name_size_samples"].as_array().unwrap().len(),
        1
    );
    let bytes = out.to_string().len();
    assert!(bytes <= 14000);
    let input = [
        json!({"role":"user","content":"Analyze storage in the fixture."}),
        json!({"type":"function_call","name":"analyze_storage","call_id":"c1","arguments":r#"{"root":"C:\\fixture"}"#}),
        json!({"type":"function_call_output","call_id":"c1","output":out.to_string()}),
    ];
    let registry = Registry::new(
        files::Grants::default(),
        crate::agent::WindowsAccess::Detailed,
    );
    let defs = json!([{"type":"namespace","name":crate::chatgpt::NAMESPACE,"description":"Local tools scoped by trusted grants.","tools":[
        Tool::AnalyzeStorage.definition(&registry),
        Tool::SearchStorage.definition(&registry)
    ]}]);
    let mut body = crate::chatgpt::request_body("gpt-6.2-sol", Some("medium"), &input);
    body.tools = Some(&defs);
    println!(
        "storage fixture {} entries {} ms, {bytes} summary bytes, {} synthetic two-tool request bytes",
        out["coverage"]["entries"],
        out["elapsed_ms"],
        serde_json::to_vec(&body).unwrap().len()
    );
    let mock = Mock(Some(
        (0..128)
            .map(|j| dir.join("bucket0").join(format!("{j}.dat")))
            .collect(),
    ));
    let filter: Filter =
        serde_json::from_value(json!({"kind":"file","sort":"name","extension":"dat"})).unwrap();
    let start = Instant::now();
    let hits = survey(
        dir,
        Some(&filter),
        &ToolCancellation::default(),
        None,
        TIME,
        &mock,
    )
    .unwrap();
    println!(
        "128 mock candidates checked in {} ms, {} result bytes",
        start.elapsed().as_millis(),
        hits.to_string().len()
    );
    assert_eq!(hits["source"], "Everything CLI");
    assert_eq!(hits["matches"].as_array().unwrap().len(), TOP);
    assert_eq!(hits["matches"][0]["path"], r"bucket0\0.dat");
}

#[test]
fn review_heuristics_and_trimming_preserve_coverage() {
    let build = Path::new(r"repo\target\phase11e-system\debug\jarvis.exe");
    assert_eq!(
        category(build, "exe", 500, 30 * 86400),
        ("possible_cargo_build", true)
    );
    assert!(!category(build, "exe", 500, 0).1);
    assert_eq!(
        category(Path::new(r"Downloads\app.exe"), "exe", 1, 0),
        ("downloaded_executable", true)
    );
    assert!(!category(Path::new(r"Programs\app.exe"), "exe", 1, 0).1);
    let rows = vec!["x".repeat(512); 8];
    let out = compact(
        json!({"partial":true,"coverage":{"excluded":3},"summary":{"largest_files":rows,"nested":rows,"review_examples":rows,"top_level":rows}}),
    );
    assert!(out.to_string().len() <= 14000);
    assert_eq!(out["coverage"]["excluded"], 3);
    assert_eq!(out["output_trimmed"], true);
}

#[test]
fn partial_survey_reports_budget_denial_and_hardlinks() {
    let dir = fixture();
    let path = dir.path().join("owned.tmp");
    fs::write(&path, b"data").unwrap();
    let mut counts = Coverage::default();
    for _ in 0..2 {
        assert!(!counts.count_file(2));
    }
    assert_eq!((counts.files, counts.hardlink_names_skipped), (0, 2));
    let linked = match fs::hard_link(&path, dir.path().join("alias.tmp")) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => false,
        Err(err) => panic!("{err}"),
    };
    fs::create_dir(dir.path().join(".ssh")).unwrap();
    let out = scan(dir.path(), TIME);
    assert_eq!(out["partial"], true);
    assert_eq!(
        out["coverage"]["hardlink_names_skipped"],
        if linked { 2 } else { 0 }
    );
    assert_eq!(out["coverage"]["excluded"], 1);
    assert_eq!(
        out["summary"]["bytes"]["logical"],
        if linked { 0 } else { 4 }
    );
    assert_eq!(
        scan(dir.path(), Duration::ZERO)["coverage"]["stop"],
        "time_limit"
    );
    assert_eq!(fs::read(path).unwrap(), b"data");
    let mut walk = Walk {
        stats: Summary::default(),
        root: dir.path(),
        cancel: &ToolCancellation::default(),
        reporter: None,
        filter: None,
        deadline: Instant::now() + TIME,
        inventory_only: false,
    };
    walk.visit(Path::new("unavailable"), 1).unwrap();
    assert_eq!(walk.stats.coverage.inaccessible_directories, 1);
    assert!(skip_attributes(
        FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY
    ));
    assert!(skip_attributes(FILE_ATTRIBUTE_RECALL_ON_OPEN));
}

#[test]
fn native_filter_skips_unrelated_files_but_walks_nested_directories() {
    let dir = fixture();
    let root = dir.path();
    let nested = root.join("nested.data");
    fs::create_dir(&nested).unwrap();
    let count = if crate::agent::benchmark_enabled() {
        1024
    } else {
        16
    };
    for i in 0..count {
        fs::write(root.join(format!("unrelated-{i}.bin")), b"fixture").unwrap();
    }
    let hit = nested.join("Exam.PDF");
    fs::write(&hit, b"match").unwrap();
    fs::write(root.join("second.pdf"), b"unrelated").unwrap();
    let mut filter: Filter = serde_json::from_value(json!({
        "kind":"file", "sort":"largest", "extension":"pdf", "name":"EXAM", "path_contains":"nested"
    }))
    .unwrap();
    filter.validate().unwrap();
    let run = |paths| {
        let start = Instant::now();
        let result = survey(
            root,
            Some(&filter),
            &ToolCancellation::default(),
            None,
            TIME,
            &Mock(paths),
        )
        .unwrap();
        eprintln!(
            "filtered {} {} us",
            result["source"],
            start.elapsed().as_micros()
        );
        assert_eq!(result["matches"].as_array().unwrap().len(), 1);
        assert_eq!(result["matches"][0]["logical"], 5);
        result
    };
    run(Some(vec![hit]));
    let result = run(None);
    assert_eq!(result["partial"], false);
    assert_eq!(result["coverage"]["entries"], count + 3);
    assert_eq!(result["coverage"]["filtered_files"], count + 1);
    assert_eq!(result["coverage"]["files"], 1);
}

#[test]
fn search_verifies_mock_index_and_native_fallback() {
    let dir = fixture();
    let root = dir.path().join("approved");
    fs::create_dir(&root).unwrap();
    let inside = root.join("Report.pdf");
    let indexed_inside = dir.path().join("APPROVED").join("Report.pdf");
    let outside = dir.path().join("Report.pdf");
    for p in [&inside, &outside] {
        fs::write(p, b"fixture").unwrap();
    }
    let mut f:Filter=serde_json::from_value(json!({"name":"RepORT","path_contains":"Epo","extension":"PDF","min_bytes":7,"modified_since":1,"kind":"file","sort":"largest"})).unwrap();
    f.validate().unwrap();
    for paths in [
        Some(vec![
            outside,
            root.join("../Report.pdf"),
            root.join("missingReport.pdf"),
            indexed_inside,
        ]),
        None,
    ] {
        let indexed = paths.is_some();
        let result = survey(
            &root,
            Some(&f),
            &ToolCancellation::default(),
            None,
            TIME,
            &Mock(paths),
        )
        .unwrap();
        assert_eq!(result["partial"], indexed);
        assert_eq!(result["matches"].as_array().unwrap().len(), 1);
        assert_eq!(result["matches"][0]["path"], "Report.pdf");
        assert_eq!(result["matches"][0]["logical"], 7);
        if indexed {
            assert_eq!(result["matches"][0]["indexed_logical"], 888);
        }
    }
    f.extension = Some("pdf|exe".into());
    assert!(f.validate().is_err());
}
#[test]
fn cancelled_survey_and_unsafe_roots_fail_closed() {
    let dir = fixture();
    let cancel = ToolCancellation::for_task(tokio::sync::watch::channel(true).1);
    assert!(matches!(
        survey(dir.path(), None, &cancel, None, TIME, &Mock(None)),
        Err(ToolError::Cancelled)
    ));
    assert!(root("C:\\").is_ok());
    assert!(root("Downloads").unwrap().is_absolute());
    for p in [r"\\host\share", r"C:\ok\..\bad", r"C:\.ssh", "C:"] {
        assert!(root(p).is_err());
    }
}
