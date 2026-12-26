use super::{
    store::{Package, Store},
    *,
};
use crate::config::SkillsConfig;
use std::fs;

fn fixture() -> (tempfile::TempDir, SkillsConfig) {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let config = SkillsConfig {
        directory: Some(temp.path().join("installed")),
        ..Default::default()
    };
    (temp, config)
}

fn source(root: &Path, key: &str, body: &str) -> PathBuf {
    let dir = root.join(key);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(MANIFEST), format!("+++\nname = \"{key}\"\ndescription = \"Help with {key}\"\nversion = \"1.2.3\"\n+++\n\n{body}\n")).unwrap();
    dir
}

pub(crate) fn installed_fixture(entries: &[(&str, &str)]) -> (tempfile::TempDir, SkillsConfig) {
    let (temp, config) = fixture();
    let store = Store::new(&config).unwrap();
    for (name, body) in entries {
        let path = source(temp.path(), name, body);
        fs::create_dir(path.join("references")).unwrap();
        fs::write(path.join("references/steps.md"), "Use a local observation.").unwrap();
        store
            .install(&Package::read(&path, false).unwrap())
            .unwrap();
        store.enable(name, true).unwrap();
    }
    (temp, config)
}

#[test]
fn skill_metadata_is_strict_and_bounded() {
    let valid = r#"+++
name = "code-review"
description = "Review changes"
version = "1.0.0"
+++
"#;
    assert_eq!(metadata(&mut valid.as_bytes()).unwrap().name, "code-review");
    for bad in [
        valid.replace("code-review", "../review"),
        valid.replace("code-review", "Code-Review"),
        valid.replace("code-review", "con"),
        valid.replace("1.0.0", "latest"),
        valid.replace("Review changes", &"a".repeat(161)),
        valid.replace("Review changes", "a\u{202e}b"),
        valid.replace("Review changes", "api_key: fixture"),
        valid.replace("version", "extra"),
        valid.replace("version", "name"),
        valid.trim_end().trim_end_matches("+++").into(),
    ] {
        assert!(metadata(&mut bad.as_bytes()).is_err(), "{bad}");
    }
}

#[cfg(feature = "desktop")]
#[test]
fn desktop_reviews_bind_exact_bytes_and_consume_each_decision_once() {
    use desktop::{Catalog, Command};
    let (temp, config) = fixture();
    let mut catalog = Catalog::default();
    let sample = source(temp.path(), "sample", "Use approved evidence.");
    let file = sample.join(MANIFEST);
    let review = catalog
        .run(&config, Command::Browse {}, Some(file.clone()))
        .unwrap();
    let id = review["review"]["id"].as_str().unwrap().to_string();
    let decide = || Command::Decide {
        id: id.clone(),
        allow: true,
    };
    assert!(Store::new(&config).unwrap().list().unwrap().is_empty());
    fs::write(&file, "Replaced after review").unwrap();
    let installed = catalog.run(&config, decide(), None).unwrap();
    assert_eq!(installed["installed"][0]["enabled"], false);
    assert!(catalog.run(&config, decide(), None).is_err());
    let store = Store::new(&config).unwrap();
    assert_eq!(
        store.package("sample").unwrap().body.trim(),
        "Use approved evidence."
    );
    let review = catalog
        .run(
            &config,
            Command::Enable {
                name: "sample".into(),
            },
            None,
        )
        .unwrap();
    let id = review["review"]["id"].as_str().unwrap().to_string();
    let manifest = temp
        .path()
        .join("installed")
        .join(STORE_NAME)
        .join("sample")
        .join(MANIFEST);
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        original.replace("approved evidence", "changed evidence"),
    )
    .unwrap();
    assert!(
        catalog
            .run(&config, Command::Decide { id, allow: true }, None)
            .is_err()
    );
    assert!(!store.list().unwrap()["sample"].enabled);
    let review = catalog
        .run(
            &config,
            Command::Enable {
                name: "sample".into(),
            },
            None,
        )
        .unwrap();
    let id = review["review"]["id"].as_str().unwrap().to_string();
    catalog
        .run(&config, Command::Decide { id, allow: true }, None)
        .unwrap();
    assert!(store.list().unwrap()["sample"].enabled);
    catalog
        .run(
            &config,
            Command::Disable {
                name: "sample".into(),
            },
            None,
        )
        .unwrap();
    assert!(!store.list().unwrap()["sample"].enabled);
}

#[cfg(feature = "desktop")]
#[test]
fn desktop_bundled_skills_are_reviewed_and_cancel_discards_pending_install() {
    use desktop::{Catalog, Command};
    let (_temp, config) = fixture();
    let mut catalog = Catalog::default();
    let list = catalog.run(&config, Command::List {}, None).unwrap();
    assert_eq!(list["available"].as_array().unwrap().len(), 4);
    let command = || Command::Example {
        name: "company-research".into(),
    };
    let review = catalog.run(&config, command(), None).unwrap();
    assert_eq!(review["review"]["files"].as_array().unwrap().len(), 2);
    let id = review["review"]["id"].as_str().unwrap().to_string();
    catalog.clear();
    assert!(
        catalog
            .run(&config, Command::Decide { id, allow: true }, None)
            .is_err()
    );
    assert!(Store::new(&config).unwrap().list().unwrap().is_empty());
    assert!(
        catalog
            .run(
                &config,
                Command::Example {
                    name: "../other".into()
                },
                None
            )
            .is_err()
    );
}

#[test]
fn shipped_examples_are_valid_external_packages() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills");
    for name in [
        "company-research",
        "code-review",
        "file-organizer",
        "interview-preparation",
        "timetable-to-calendar",
    ] {
        let package = Package::read(&root.join(name), false).unwrap();
        assert_eq!(package.data.name, name);
        assert!(!package.body.is_empty());
    }
}

#[test]
fn catalogue_reopens_after_install_enable_disable_and_remove() {
    let (temp, config) = fixture();
    let store = Store::new(&config).unwrap();
    assert!(store.list().unwrap().is_empty());
    let sample = source(temp.path(), "sample", "Use verified outcomes.");
    let references = sample.join("references");
    fs::create_dir_all(references.join("nested")).unwrap();
    fs::write(references.join("nested/checks.md"), "Review scope.").unwrap();
    let package = Package::read(&sample, false).unwrap();
    store.install(&package).unwrap();
    assert!(store.install(&package).is_err());
    assert!(!store.list().unwrap()["sample"].enabled);
    assert!(
        store
            .load("sample", &store.list().unwrap()["sample"], None)
            .is_err()
    );
    store.enable("sample", true).unwrap();
    let current = Store::new(&config).unwrap().list().unwrap();
    assert!(current["sample"].enabled);
    assert_eq!(
        store
            .load(
                "sample",
                &current["sample"],
                Some("references/nested/checks.md")
            )
            .unwrap(),
        "Review scope."
    );
    assert!(
        store
            .load("sample", &current["sample"], None)
            .unwrap()
            .contains("verified outcomes")
    );
    store.enable("sample", false).unwrap();
    assert!(store.load("sample", &current["sample"], None).is_err());
    store.remove("sample").unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(sample.join(MANIFEST).exists());
}

#[test]
fn skill_paths_and_packages_reject_traversal_scripts_and_oversize_text() {
    let (temp, config) = fixture();
    let sample = source(temp.path(), "sample", "Use verified outcomes.");
    let refs = sample.join("references");
    fs::create_dir(&refs).unwrap();
    for bad in [
        "../SKILL.md",
        "references/../SKILL.md",
        "references\\check.md",
        "/references/check.md",
        "references/a.md:stream",
        "references/file.ps1",
        "references//a.md",
    ] {
        assert!(resource_path(bad).is_none(), "{bad}");
    }
    assert!(Package::read(&sample.join("..").join("sample"), false).is_err());
    let script = refs.join("setup.ps1");
    fs::write(&script, "throw 'must never run'").unwrap();
    assert!(Package::read(&sample, false).is_err());
    fs::remove_file(script).unwrap();
    fs::write(refs.join("large.md"), "x".repeat(MAX_TEXT + 1)).unwrap();
    assert!(Package::read(&sample, false).is_err());
    assert!(Store::new(&config).unwrap().remove("../sample").is_err());
    assert!(sample.exists());
}

#[tokio::test]
async fn skill_turn_discovers_metadata_and_loads_only_selected_text_within_budget() {
    let (_temp, config) = installed_fixture(&[
        ("reading", "Use the selected rule. See references/steps.md."),
        ("unselected", "UNSELECTED BODY"),
    ]);
    let store = Store::new(&config).unwrap();
    assert!(
        crate::agent::file_grants(&[config.directory.as_ref().unwrap().join(STORE_NAME)], &[])
            .is_err()
    );
    let turn = SkillTurn::open(&config).await.unwrap();
    let catalogue = turn.catalogue(4096).unwrap();
    eprintln!("two skill catalogue {} bytes", catalogue.to_string().len());
    assert_eq!(catalogue["role"], "assistant");
    assert!(catalogue.to_string().contains("Help with unselected"));
    assert!(!catalogue.to_string().contains("UNSELECTED BODY"));
    assert!(turn.catalogue(20).is_none());
    let call = |name: &str, resource: Option<&str>| {
        serde_json::json!({"name":name,"resource":resource}).to_string()
    };
    let reference = call("reading", Some("references/steps.md"));
    assert!(turn.call(reference.clone(), 4096).await.is_err());
    let reading = call("reading", None);
    assert!(turn.call(reading.clone(), 32).await.is_err());
    let result = turn.call(reading.clone(), 4096).await.unwrap();
    assert_eq!(result["trust"], "untrusted_local_skill");
    assert!(result["text"].as_str().unwrap().contains("selected rule"));
    assert_eq!(
        turn.call(reading, 4096).await.unwrap()["status"],
        "already_loaded"
    );
    assert_eq!(
        turn.call(reference, 4096).await.unwrap()["text"],
        "Use a local observation."
    );
    assert!(
        turn.call(call("reading", Some("references/../SKILL.md")), 4096)
            .await
            .is_err()
    );
    store.enable("unselected", false).unwrap();
    assert!(turn.call(call("unselected", None), 4096).await.is_err());
    let next = SkillTurn::open(&config).await.unwrap();
    assert!(
        !next
            .catalogue(4096)
            .unwrap()
            .to_string()
            .contains("unselected")
    );
    assert!(
        SkillTurn::open(&SkillsConfig {
            enabled: false,
            ..config
        })
        .await
        .is_none()
    );
}

#[test]
#[ignore = "requires Windows permission to create a directory symlink"]
fn skill_package_and_store_reject_symlinked_directories() {
    use std::os::windows::fs::symlink_dir;

    let (temp, config) = fixture();
    let sample = source(temp.path(), "sample", "Use verified outcomes.");
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("reference.md"), "Outside the package.").unwrap();
    symlink_dir(&outside, sample.join("references")).unwrap();
    assert!(Package::read(&sample, false).is_err());
    symlink_dir(&outside, config.directory.as_ref().unwrap()).unwrap();
    assert!(Store::new(&config).unwrap().list().is_err());
    assert!(outside.join("reference.md").exists());
}
