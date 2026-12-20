use super::*;

const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut directory = Vec::new();
    for (name, body) in parts {
        let pos = data.len() as u32;
        let len = body.len() as u32;
        let crc = !body.bytes().fold(!0u32, |crc, b| {
            (0..8).fold(crc ^ u32::from(b), |crc, _| {
                (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 }
            })
        });
        data.extend_from_slice(b"PK\x03\x04");
        data.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for n in [crc, len, len] {
            data.extend_from_slice(&n.to_le_bytes());
        }
        data.extend_from_slice(&(name.len() as u16).to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(name.as_bytes());
        data.extend_from_slice(body.as_bytes());

        directory.extend_from_slice(b"PK\x01\x02");
        directory.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for n in [crc, len, len] {
            directory.extend_from_slice(&n.to_le_bytes());
        }
        directory.extend_from_slice(&(name.len() as u16).to_le_bytes());
        directory.extend_from_slice(&[0; 12]);
        directory.extend_from_slice(&pos.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = data.len() as u32;
    let size = directory.len() as u32;
    data.extend(directory);
    data.extend_from_slice(b"PK\x05\x06");
    data.extend_from_slice(&[0; 4]);
    for _ in 0..2 {
        data.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    }
    data.extend_from_slice(&size.to_le_bytes());
    data.extend_from_slice(&start.to_le_bytes());
    data.extend_from_slice(&[0, 0]);
    data
}

fn rels(items: &[(&str, &str, &str)]) -> String {
    format!(
        "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>{}</Relationships>",
        items
            .iter()
            .map(|(id, kind, target)| format!(
                "<Relationship Id='{id}' Type='{OFFICE_REL}/{kind}' Target='{target}'/>"
            ))
            .collect::<String>()
    )
}

fn word_fixture() -> Vec<u8> {
    let root = rels(&[("rId1", "officeDocument", "word/document.xml")]);
    zip(&[
        ("_rels/.rels", &root),
        (
            "word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Requirements</w:t></w:r></w:p>
    <w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Deadline is May 5.</w:t></w:r></w:p>
    <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Owner</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Microsoft</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
    </w:body></w:document>"#,
        ),
    ])
}

fn workbook_fixture() -> Vec<u8> {
    let root = rels(&[("root", "officeDocument", "xl/workbook.xml")]);
    let workbook = rels(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "sharedStrings", "sharedStrings.xml"),
    ]);
    let sheet_rels = rels(&[("tbl", "table", "../tables/table1.xml")]);
    zip(&[
        ("_rels/.rels", &root),
        ("xl/_rels/workbook.xml.rels", &workbook),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Revenue" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
            <sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>January</t></is></c></row>
            <row r="2"><c r="A2" t="inlineStr"><is><t>Microsoft</t></is></c><c r="B2"><v>100.25</v></c>
            <c r="C2"><f>B2*2</f><v>200.5</v></c><c r="D2"><f>SUM(A2:C2)</f></c></row></sheetData>
            <tableParts><tablePart r:id="tbl"/></tableParts></worksheet>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><t>Customer</t></si></sst>"#,
        ),
        ("xl/worksheets/_rels/sheet1.xml.rels", &sheet_rels),
        (
            "xl/tables/table1.xml",
            r#"<table displayName="Receipts" ref="A1:B2"><tableColumns><tableColumn name="Customer"/><tableColumn name="January"/></tableColumns></table>"#,
        ),
    ])
}

fn pdf_fixture() -> Vec<u8> {
    let page = "BT /F1 12 Tf 20 100 Td (Microsoft deadline) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << >> /Contents 7 0 R >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{page}endstream",page.len()),
        "<< /Length 1 >>\nstream\n\nendstream".to_owned(),
    ];
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str("xref\n0 8\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

fn permissions() -> Permissions {
    let permissions = Permissions::default();
    permissions.enable();
    permissions
}

pub(super) async fn decide(permissions: &Permissions, allow: bool, amount: usize) {
    let mut notices = permissions.notices();
    for _ in 0..amount {
        let notice = loop {
            if let Some(notice) = notices.borrow_and_update().clone() {
                break notice;
            }
            tokio::time::timeout(Duration::from_secs(6), notices.changed())
                .await
                .unwrap()
                .unwrap();
        };
        assert!(permissions.foreground_pending(notice.code));
        assert_eq!(
            notice.permission.as_ref().unwrap().capability,
            Capability::DocumentContent
        );
        assert!(permissions.decide(notice.code, allow));
    }
}

#[tokio::test]
async fn pdf_text_pages_and_empty_image_only_output_are_distinct() {
    let stop = ToolCancellation::default();
    let parsed = extract::pdf(
        vec![
            "A contract\n".into(),
            String::new(),
            "Deadline May 5\n".into(),
        ],
        &stop,
    )
    .unwrap();
    assert_eq!(parsed.details.pages, Some(3));
    assert_eq!(parsed.blocks[1].location.label(), "p. 3");
    let scanned = extract::pdf(vec![String::new(), String::new()], &stop).unwrap();
    assert_eq!(scanned.details.pages, Some(2));
    assert!(
        scanned.blocks.is_empty() && scanned.details.warnings[0].contains("OCR is unavailable")
    );
    assert!(
        extract_fixture(Format::Pdf, b"invalid".to_vec())
            .await
            .is_err()
    );
}

#[tokio::test]
#[ignore = "requires JARVIS_PDF_PYTHON with pypdf"]
async fn pypdf_reads_synthetic_pdf_from_stdin() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("synthetic.pdf");
    std::fs::write(&path, pdf_fixture()).unwrap();
    let documents = Documents::default();
    let permissions = permissions();
    let mut docs = documents.turn(&permissions, 4096);
    let inspect = json!({"path":path}).to_string();
    let read = json!({"path":path,"start":1,"end":1}).to_string();
    let mut trace = |_| {};
    let (metadata, ()) = tokio::join!(
        docs.call(INSPECT, &inspect, &mut trace),
        decide(&permissions, true, 1)
    );
    assert_eq!(metadata["output"]["details"]["pages"], 2, "{metadata}");
    assert_eq!(metadata["output"]["text_available"], true);
    let read = docs.call(READ, &read, &mut trace).await;
    let pages = read["output"]["results"]
        .as_array()
        .expect("read_document returned PDF page excerpts");
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["location"]["page"], 1);
    assert!(
        pages[0]["text"]
            .as_str()
            .unwrap()
            .contains("Microsoft deadline")
    );
    let citation = pages[0]["citation"].as_str().unwrap();
    assert_eq!(docs.render(citation), "[synthetic.pdf, p. 1]");
}

#[tokio::test]
async fn office_workers_extract_real_packages_and_prohibit_external_xml() {
    let word = extract_fixture(Format::Docx, word_fixture()).await.unwrap();
    assert_eq!(word.details.paragraphs, Some(2));
    assert_eq!(word.details.tables, Some(1));
    assert_eq!(word.blocks.len(), 3);
    assert_eq!(word.blocks[2].fields.as_ref().unwrap()[1], "Microsoft");
    let excel = extract_fixture(Format::Xlsx, workbook_fixture())
        .await
        .unwrap();
    assert_eq!(excel.details.sheets[0].name, "Revenue");
    assert_eq!(excel.details.sheets[0].columns, 4);
    assert_eq!(excel.details.sheets[0].tables[0]["headers"][0], "Customer");
    assert_eq!(excel.blocks[4].location.label(), "Revenue!C2");
    assert_eq!(excel.blocks[4].value, Some(json!(200.5)));
    assert_eq!(excel.blocks[4].formula.as_deref(), Some("B2*2"));
    assert!(excel.blocks[5].value.is_none() && excel.blocks[5].formula.is_some());
    let root = rels(&[("r", "officeDocument", "word/document.xml")]);
    let invalid = zip(&[
        ("_rels/.rels", &root),
        (
            "word/document.xml",
            "<!DOCTYPE x SYSTEM 'file:///C:/Windows/win.ini'><x/>",
        ),
    ]);
    assert!(matches!(
        extract_fixture(Format::Docx, invalid).await,
        Err(ToolError::Document(_))
    ));
}

#[tokio::test]
async fn text_markdown_and_csv_preserve_structure_and_reject_malformed_files() {
    let plain = extract_fixture(Format::Txt, b"First line\nSecond line".to_vec())
        .await
        .unwrap();
    assert_eq!(plain.blocks[0].location.label(), "lines 1–2");
    let markdown = extract_fixture(
        Format::Markdown,
        b"# Specs\n- one\n| A | B |\n## Deadlines\n- May 5\n".to_vec(),
    )
    .await
    .unwrap();
    assert_eq!(markdown.blocks.len(), 2);
    assert!(
        markdown.blocks[0].text.contains("| A | B |") && markdown.blocks[1].text.contains("May 5")
    );
    let csv = extract_fixture(
        Format::Csv,
        b"Customer,Note\r\nMicrosoft,\"2, then\n3\"\n".to_vec(),
    )
    .await
    .unwrap();
    assert_eq!(csv.details.headers, ["Customer", "Note"]);
    assert_eq!(csv.blocks[1].location.label(), "row 2");
    assert_eq!(csv.blocks[1].fields.as_ref().unwrap()[1], "2, then\n3");
    assert!(
        extract_fixture(Format::Csv, b"\"no end".to_vec())
            .await
            .is_err()
    );
    assert!(
        extract_fixture(Format::Txt, b"".to_vec())
            .await
            .unwrap()
            .blocks
            .is_empty()
    );
    assert!(
        extract_fixture(
            Format::Txt,
            b"authorization: bearer fixture-secret".to_vec(),
        )
        .await
        .is_err()
    );
    assert!(
        extract_fixture(Format::Txt, vec![b'a'; 13000])
            .await
            .is_err()
    );
}

async fn extract_fixture(format: Format, bytes: Vec<u8>) -> ToolResult<Extracted> {
    extract::run(format, bytes, &Documents::default().worker, None).await
}

#[tokio::test]
async fn exact_local_approval_denial_revocation_and_cache_revalidation() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("notes.txt");
    std::fs::write(&path, "Microsoft due Friday").unwrap();
    let documents = Documents::default();
    let permissions = permissions();
    let args = json!({"path":path}).to_string();
    let mut trace = |_| {};
    {
        let mut docs = documents.turn(&permissions, 4096);
        let (result, ()) = tokio::join!(
            docs.call(READ, &args, &mut trace),
            decide(&permissions, false, 1)
        );
        assert_eq!(result["error"]["code"], "approval_denied");
        assert!(documents.cache.lock().unwrap().is_empty());
    }
    let mut events = Vec::new();
    let mut trace = |line| events.push(line);
    {
        let unauthorized = Permissions::default();
        let mut docs = documents.turn(&unauthorized, 4096);
        assert_eq!(
            docs.call(READ, &args, &mut trace).await["error"]["code"],
            "permission_denied"
        );
    }
    {
        let mut docs = documents.turn(&permissions, 4096);
        let (result, ()) = tokio::join!(
            docs.call(READ, &args, &mut trace),
            decide(&permissions, true, 1)
        );
        assert_eq!(
            result["output"]["results"][0]["text"],
            "Microsoft due Friday"
        );
        assert_eq!(permissions.revoke(None).0, 1);
        assert!(!docs.recheck());
        assert_eq!(
            docs.call(READ, &args, &mut trace).await["error"]["code"],
            "permission_revoked"
        );
    }
    {
        let mut docs = documents.turn(&permissions, 4096);
        let (result, ()) = tokio::join!(
            docs.call(READ, &args, &mut trace),
            decide(&permissions, true, 1)
        );
        assert_eq!(
            result["output"]["results"][0]["text"],
            "Microsoft due Friday"
        );
    }
    std::fs::write(&path, "Microsoft due Monday this week").unwrap();
    {
        let mut docs = documents.turn(&permissions, 4096);
        let (result, ()) = tokio::join!(
            docs.call(READ, &args, &mut trace),
            decide(&permissions, true, 1)
        );
        assert_eq!(
            result["output"]["results"][0]["text"],
            "Microsoft due Monday this week"
        );
    }
    assert!(events.iter().any(|line| line.contains("reused verified")));
    assert!(!events.join(" ").contains("Microsoft"));
}

#[tokio::test]
async fn search_preserves_cross_format_locations_and_excel_sum_uses_only_stored_values() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let book = temp.path().join("numbers.xlsx");
    let doc = temp.path().join("requirements.docx");
    std::fs::write(&book, workbook_fixture()).unwrap();
    std::fs::write(&doc, word_fixture()).unwrap();
    let permissions = permissions();
    let documents = Documents::default();
    let mut docs = documents.turn(&permissions, 12_000);
    let search = json!({"paths":[book,doc],"query":"Microsoft"}).to_string();
    let mut trace = |_| {};
    let mut notices = permissions.notices();
    let mut expected_paths = [&book, &doc].into_iter();
    let output = {
        let mut lookup = std::pin::pin!(docs.call(SEARCH, &search, &mut trace));
        loop {
            tokio::select! {
                result = &mut lookup => break result,
                changed = notices.changed() => {
                    changed.unwrap();
                    let notice = notices.borrow_and_update().clone();
                    if let Some(notice) = notice {
                        assert!(permissions.foreground_pending(notice.code));
                        let prompt = notice.permission.unwrap();
                        assert_eq!(prompt.capability, Capability::DocumentContent);
                        assert_eq!(&prompt.path, expected_paths.next().expect("unexpected extra approval"));
                        assert!(permissions.decide(notice.code, true));
                    }
                }
            }
        }
    };
    assert!(
        expected_paths.next().is_none(),
        "missing document approval: {output}"
    );
    assert_eq!(output["output"]["matching_items"], 2, "{output}");
    assert_eq!(output["output"]["results"][0]["location"]["cell"], "A2");
    assert_eq!(
        output["output"]["results"][1]["location"]["section"],
        "Requirements"
    );
    let sum = json!({"path":book,"sheet":"Revenue","cells":"B2:C2","sum":true}).to_string();
    assert_eq!(
        docs.call(READ, &sum, &mut trace).await["output"]["calculation"]["total"],
        300.75
    );
    let missing = json!({"path":book,"sheet":"Revenue","cells":"B2:D2","sum":true}).to_string();
    let data = docs.call(READ, &missing, &mut trace).await;
    assert_eq!(
        data["output"]["calculation"]["formula_values_unavailable"],
        1
    );
    assert!(data["output"]["calculation"]["total"].is_null());
}

#[tokio::test]
async fn oversized_traversal_and_unsupported_documents_fail_without_extraction() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("oversized.txt");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_FILE as u64 + 1)
        .unwrap();
    let documents = Documents::default();
    let permissions = permissions();
    let mut docs = documents.turn(&permissions, 4096);
    let mut trace = |_| {};
    let traversal = json!({"path":temp.path().join(r"..\sibling.txt")}).to_string();
    assert_eq!(
        docs.call(READ, &traversal, &mut trace).await["error"]["code"],
        "permission_denied"
    );
    let unsupported = json!({"path":temp.path().join("legacy.doc")}).to_string();
    assert_eq!(
        docs.call(READ, &unsupported, &mut trace).await["error"]["code"],
        "unavailable"
    );
    let args = json!({"path":path}).to_string();
    let (output, ()) = tokio::join!(
        docs.call(INSPECT, &args, &mut trace),
        decide(&permissions, true, 1)
    );
    assert_eq!(output["error"]["code"], "tool_limit");
    assert!(documents.cache.lock().unwrap().is_empty());
}

#[tokio::test]
async fn large_text_reads_are_paginated_and_search_returns_late_lines() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("long-report.txt");
    let mut content = "Ordinary source material wraps within the bounded chunks.\n".repeat(4_000);
    content.push_str("A distinctive late deadline is June 21.\n");
    std::fs::write(&path, &content).unwrap();
    let documents = Documents::default();
    let permissions = permissions();
    let mut docs = documents.turn(&permissions, 3000);
    let mut trace = |_| {};
    let read = json!({"path":path,"max_items":1}).to_string();
    let (first, ()) = tokio::join!(
        docs.call(READ, &read, &mut trace),
        decide(&permissions, true, 1)
    );
    assert_eq!(first["output"]["next_offset"], 1);
    assert!(first.to_string().len() < 3000 && !first.to_string().contains("June 21"));
    let query = json!({"paths":[path],"query":"June 21"}).to_string();
    let output = docs.call(SEARCH, &query, &mut trace).await;
    assert_eq!(output["output"]["matching_items"], 1);
    assert_eq!(output["output"]["results"][0]["location"]["end"], 4001);
    assert!(
        output["output"]["results"][0]["excerpt"]
            .as_str()
            .unwrap()
            .contains("June 21")
    );
}

#[tokio::test]
#[ignore = "requires Windows symbolic-link privileges"]
async fn document_symlink_stays_denied_even_after_local_approval() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let real = temp.path().join("other.txt");
    let link = temp.path().join("report.txt");
    std::fs::write(&real, "Unapproved linked file text").unwrap();
    std::os::windows::fs::symlink_file(&real, &link).unwrap();
    let documents = Documents::default();
    let permissions = permissions();
    let mut docs = documents.turn(&permissions, 4096);
    let args = json!({"path":link}).to_string();
    let mut trace = |_| {};
    let (output, ()) = tokio::join!(
        docs.call(READ, &args, &mut trace),
        decide(&permissions, true, 1)
    );
    assert_eq!(output["error"]["code"], "permission_denied");
    assert!(!output.to_string().contains("linked file text"));
}
