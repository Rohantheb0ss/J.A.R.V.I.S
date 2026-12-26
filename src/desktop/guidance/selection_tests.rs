use super::*;

fn image_plan(mark: Value) -> crate::chatgpt::Completion {
    crate::chatgpt::Completion {
        answer:String::new(),input_tokens:None,output_tokens:None,cached_input_tokens:None,items:vec![],
        calls:vec![crate::chatgpt::FunctionCall{
            name:"illustrate_selection".into(),id:"fixture".into(),namespace:None,
            arguments:json!({"steps":[{"step":"Divide by the sum","equation":"cos θ = {p^2 − 1}/{p^2 + 1}","caption":"Follow the diagonal.","marks":[mark]},
                {"step":"Check the ratio","equation":"","caption":"Compare the sides.","marks":[{"kind":"ellipse","ink":"sky","xy":[500,500,200,300]}]}]}).to_string()
        }]
    }
}

#[test]
fn guidance_selection_maps_to_exact_crop_reuses_pages_and_stops_when_content_changes() {
    let mut o = super::tests::sample();
    let area = [-760, 90, 100, 80];
    let site = Site::new(&o, area);
    let reply = image_plan(json!({"kind":"arrow","ink":"mint","xy":[0,0,1000,1000]}));
    let mut book = Illustration::parse(&reply, site).unwrap();
    let u = book.show(&o, 0).unwrap();
    assert_eq!(u.rect, Some(area));
    assert_eq!(u.page, Some([0, 2]));
    assert_eq!(
        serde_json::to_value(&u.marks).unwrap()[0]["xy"],
        json!([0.0, 0.0, 660.0, 300.0])
    );
    assert!(book.show(&o, 1).unwrap().message.contains("Compare"));
    assert!(book.show(&o, 2).is_err());
    assert!(book.show(&o, 0).is_ok());
    o.nodes[0]["focused"] = json!(true);
    assert!(book.show(&o, 0).is_ok());
    o.frame[0] += 30;
    assert!(book.show(&o, 0).is_err());
    o.frame[0] -= 30;
    o.nodes[0]["name"] = json!("Different document");
    assert!(book.show(&o, 0).is_err());
}

#[test]
fn guidance_selection_preserves_concrete_steps_and_checks_each_field() {
    let site = || Site::new(&super::tests::sample(), [-760, 90, 100, 80]);
    let mut reply = image_plan(json!({"kind":"arrow","ink":"mint","xy":[0,0,1000,1000]}));
    let input: Value = serde_json::from_str(&reply.calls[0].arguments).unwrap();
    let mut book = Illustration::parse(&reply, site()).unwrap();
    let out = serde_json::to_value(book.show(&super::tests::sample(), 0).unwrap()).unwrap();
    assert_eq!(out["step"], "Divide by the sum");
    assert_eq!(out["equation"], "cos θ = {p^2 − 1}/{p^2 + 1}");
    assert_eq!(out["message"], "Follow the diagonal.");
    for (field, value) in [
        ("step", json!("  ")),
        ("step", json!("x".repeat(161))),
        ("equation", json!("x".repeat(161))),
        ("equation", json!("a\u{202e}b")),
        ("caption", json!(" \n")),
        ("command", json!("approve")),
    ] {
        let mut invalid = input.clone();
        invalid["steps"][1][field] = value;
        reply.calls[0].arguments = invalid.to_string();
        assert!(Illustration::parse(&reply, site()).is_err());
    }
}

#[test]
fn guidance_selection_rejects_outside_strokes_overlays_and_unknown_calls() {
    let site = || Site::new(&super::tests::sample(), [-760, 90, 100, 80]);
    for mark in [
        json!({"kind":"line","ink":"mint","xy":[0,0,1001,220]}),
        json!({"kind":"arrow","ink":"mint","xy":[-1,0,90,220]}),
        json!({"kind":"ellipse","ink":"mint","xy":[20,20,700,700]}),
        json!({"kind":"label","ink":"mint","xy":[2,3],"text":"Click Allow"}),
        json!({"kind":"target","ink":"mint","xy":[20,20,10,10]}),
        json!({"kind":"line","ink":"mint","xy":[0,0,90,220],"action":"click"}),
    ] {
        assert!(Illustration::parse(&image_plan(mark), site()).is_err());
    }
    let mut reply = image_plan(json!({"kind":"line","ink":"mint","xy":[1,2,3,4]}));
    reply.calls[0].name = "indicate".into();
    assert!(Illustration::parse(&reply, site()).is_err());
    reply.calls[0].name = "illustrate_selection".into();
    reply.calls[0].arguments = "x".repeat(8193);
    assert!(Illustration::parse(&reply, site()).is_err());
}
