//! Model-proposed pictures are presentation data only. No markup, scripts or actions.
use super::{Event, VIEW};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const TOOL: &str = "draw_explanation";
pub(crate) const MODEL_BYTES: usize = 64 * 1024;
const MODEL_STAGE: usize = 64;
const MODEL_TOTAL: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Diagram {
    title: String,
    layout: Layout,
    steps: Vec<Part>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Layout {
    Flow,
    Cycle,
    Sketch,
    Model,
    Math,
    Guide,
    Quiz,
    Mindmap,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    label: String,
    caption: String,
    #[serde(default)]
    marks: Vec<Mark>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mark {
    kind: Kind,
    ink: Ink,
    xy: Vec<f64>,
    #[serde(default)]
    text: String,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ink {
    Chalk,
    Sky,
    Mint,
    Amber,
    Coral,
    Iris,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Line,
    Curve,
    Arrow,
    Ellipse,
    Area,
    Label,
    Sphere,
    Rod,
    Box,
    Ellipsoid,
    Cylinder,
    Ring,
    Lathe,
    Extrude,
    Tube,
    Loft,
    Mesh,
    Formula,
    Target,
    Choice,
    Correct,
    Leaf,
    Rationale,
    Spin,
    Orbit,
    Slide,
    Pulse,
    Piston,
    Link,
    RightTriangle,
    CircleArea,
    Quadratic,
    Graph,
}

fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= max
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Mark {
    // Convert normalized crop coordinates to the existing Sketch viewBox.
    pub(super) fn map_to_crop(&mut self) -> bool {
        use Kind::*;
        if !matches!(self.kind, Line | Curve | Arrow | Ellipse | Area)
            || !self.text.is_empty()
            || matches!(self.ink, Ink::Chalk)
            || self.xy.len() > 32
            || !self.xy.iter().all(|x| (0.0..=1000.0).contains(x))
        {
            return false;
        }
        for [x, y] in self.xy.as_chunks_mut::<2>().0 {
            *x = *x * 660.0 / 1000.0;
            *y = *y * 300.0 / 1000.0;
        }
        self.valid()
    }
    // Presentation only. A mapped arrow tip or ellipse center can suggest a UIA lookup.
    pub(super) fn hint_point(&self) -> Option<[f64; 2]> {
        let (x, y) = match (self.kind, self.xy.as_slice()) {
            (Kind::Arrow, [.., x, y]) | (Kind::Ellipse, [x, y, _, _]) => (x, y),
            _ => return None,
        };
        Some([x / 660., y / 300.])
    }

    fn motion(&self) -> bool {
        use Kind::*;
        matches!(self.kind, Spin | Orbit | Slide | Pulse | Piston | Link)
    }

    fn valid_motion(&self) -> bool {
        use Kind::*;
        let [period, phase, x, y, z, rest @ ..] = &self.xy[..] else {
            return false;
        };
        if !plain(&self.text, 32)
            || !(0.8..=60.).contains(period)
            || !(-360.0..=360.).contains(phase)
            || ![x, y, z].iter().all(|n| n.abs() <= 100.)
        {
            return false;
        }
        match (self.kind, rest) {
            (Spin, [axis]) => [1., 2., 3.].contains(axis),
            (Orbit, [axis, cx, cy, cz]) => {
                [1., 2., 3.].contains(axis) && [cx, cy, cz].iter().all(|v| v.abs() <= 100.)
            }
            (Pulse, [amount]) => (0.01..=0.4).contains(amount),
            (Slide, []) => x.abs() + y.abs() + z.abs() > 0.,
            (Piston | Link, [radius, length]) => {
                (0.1..=50.).contains(radius) && radius < length && *length <= 100.
            }
            _ => false,
        }
    }

    fn exercise(&self) -> bool {
        use Kind::*;
        if !self.text.is_empty() || !self.xy.iter().all(|v| v.fract() == 0. && v.abs() <= 50.) {
            return false;
        }
        match (self.kind, &self.xy[..]) {
            (RightTriangle, [a, b]) => *a > 0. && *b > 0.,
            (CircleArea, [r]) => *r > 0.,
            (Quadratic, [a, _, _]) => *a != 0.,
            (Graph, [_, _]) => true,
            _ => false,
        }
    }

    fn solid(&self) -> bool {
        use Kind::*;
        let p = &self.xy[..];
        if !(self.text.is_empty() || plain(&self.text, 32))
            || !p.iter().all(|n| n.is_finite() && n.abs() <= 360.)
        {
            return false;
        }
        let coords = |s: &[f64]| s.iter().all(|v| v.abs() <= 100.);
        let size = |v: f64| (0.1..=100.).contains(&v);
        let pose = || p.len() >= 6 && coords(&p[..3]);
        let path = |s: &[f64], stride: usize, min: usize| {
            (min * stride..=16 * stride).contains(&s.len())
                && s.len().is_multiple_of(stride)
                && coords(s)
                && s.chunks_exact(stride)
                    .zip(s.chunks_exact(stride).skip(1))
                    .all(|(a, b)| a != b)
        };
        match self.kind {
            Sphere => p.len() == 4 && coords(p) && (1.0..=60.).contains(&p[3]),
            Rod => p.len() == 6 && coords(p) && p[..3] != p[3..],
            Box | Ellipsoid => p.len() == 9 && pose() && p[6..].iter().all(|&n| size(n)),
            Ring => p.len() == 8 && pose() && size(p[6]) && size(p[7]) && p[6] > p[7],
            Cylinder => {
                p.len() == 8
                    && coords(p)
                    && p[..3] != p[3..6]
                    && p[6].min(p[7]) >= 0.
                    && size(p[6].max(p[7]))
            }
            Tube => p.len() >= 7 && size(p[0]) && path(&p[1..], 3, 2),
            Lathe => {
                p.len() >= 11
                    && pose()
                    && (1.0..=360.).contains(&p[6])
                    && path(&p[7..], 2, 2)
                    && p[7..].iter().step_by(2).all(|r| *r >= 0.)
                    && p[7..].iter().step_by(2).any(|&r| size(r))
            }
            Extrude => {
                p.len() >= 13 && pose() && size(p[6]) && path(&p[7..], 2, 3) && {
                    let (points, _) = p[7..].as_chunks::<2>();
                    points
                        .iter()
                        .zip(points.iter().cycle().skip(1))
                        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
                        .sum::<f64>()
                        .abs()
                        > 1e-6
                }
            }
            Loft => {
                p.len() >= 10
                    && path(p, 5, 2)
                    && p.as_chunks::<5>()
                        .0
                        .iter()
                        .all(|s| size(s[3]) && size(s[4]))
                    && p.windows(10).step_by(5).all(|s| s[2] < s[7])
            }
            Mesh => {
                (9..=144).contains(&p.len())
                    && p.len().is_multiple_of(9)
                    && coords(p)
                    && p.as_chunks::<9>().0.iter().all(|t| {
                        (0..3).any(|i| {
                            let j = (i + 1) % 3;
                            ((t[i + 3] - t[i]) * (t[j + 6] - t[j])
                                - (t[i + 6] - t[i]) * (t[j + 3] - t[j]))
                                .abs()
                                > 1e-8
                        })
                    })
            }
            _ => false,
        }
    }

    fn valid(&self) -> bool {
        let p = &self.xy;
        let (points, remainder) = p.as_chunks::<2>();
        if !remainder.is_empty()
            || points.len() > 32
            || !points
                .iter()
                .all(|[x, y]| (0.0..=660.).contains(x) && (0.0..=300.).contains(y))
        {
            return false;
        }
        if matches!(self.kind, Kind::Label) {
            return p.len() == 2 && plain(&self.text, 24);
        }
        if !self.text.is_empty() {
            return false;
        }
        let distinct = || points.iter().any(|point| point != &points[0]);
        match self.kind {
            Kind::Ellipse | Kind::Target => {
                p.len() == 4
                    && p[2] >= 1.
                    && p[3] >= 1.
                    && p[0] >= p[2]
                    && p[1] >= p[3]
                    && p[0] + p[2] <= 660.
                    && p[1] + p[3] <= 300.
            }
            Kind::Area => p.len() >= 6 && distinct(),
            Kind::Line | Kind::Curve | Kind::Arrow => p.len() >= 4 && distinct(),
            _ => false,
        }
    }
}

pub(crate) fn definition() -> Option<Value> {
    let kinds: &[&str] = &[
        "line",
        "curve",
        "arrow",
        "ellipse",
        "area",
        "label",
        "sphere",
        "rod",
        "box",
        "ellipsoid",
        "cylinder",
        "ring",
        "lathe",
        "extrude",
        "tube",
        "loft",
        "mesh",
        "formula",
        "target",
        "choice",
        "correct",
        "leaf",
        "rationale",
        "spin",
        "orbit",
        "slide",
        "pulse",
        "piston",
        "link",
        "right_triangle",
        "circle_area",
        "quadratic",
        "graph",
    ];
    VIEW.try_with(|_| json!({
        "type":"function","name": TOOL,"strict": true,
        "description":"When asked for a diagram, drawing, quiz, mind map, illustrated guide, 3D model or visual explanation, call alone to open a floating step-by-step illustration. For physical objects, anatomy, mechanisms or 3D requests use layout model. Design the specific subject from scratch in one shared frame. Match the silhouette and proportions first. For detailed models add shaped surfaces, joints, openings and repeating features specific to the subject. Group pieces by part name. Keep simple subjects concise. Reveal internals with partial shells. Otherwise use sketch for drawings. Use flow or cycle only for requested node charts. Plain text captions. No commands, secrets, live UI or actions.",
        "parameters":{"type":"object","additionalProperties":false,"required":["title","layout","steps"],
            "properties":{
                "title":{"type":"string","description":"Up to 64 characters"},
                "layout":{"type":"string","enum":["sketch","flow","cycle","model","math","guide","quiz","mindmap"]},
                "steps":{"type":"array","description":"2 to 6 stages in order","items":{
                    "type":"object","additionalProperties":false,"required":["label","caption","marks"],
                    "properties":{
                        "label":{"type":"string","description":"Stage name up to 25 characters"},
                        "caption":{"type":"string","description":"Explain the new details in up to 210 characters"},
                        "marks":{"type":"array","description":format!("model: 1-{MODEL_STAGE} marks/stage, {MODEL_TOTAL} total including motion, 64 KiB JSON. Other layouts: up to 24 marks/stage, 80 total. flow/cycle empty. sketch: accumulate strokes on 660x300, origin top left. math: same plus one formula per stage. guide: each stage standalone sketch plus one target ellipse to click in the illustration. model: accumulate 3D parts, Y up, +Z toward viewer, coords -100..100, sizes 0.1..100. P=xyz, T=xyz then XYZ rotations in degrees (-360..360). Arrays flat. box [T,width,height,depth], ellipsoid [T,rx,ry,rz], ring in XY [T,radius,thicknessRadius], cylinder [P,P,startRadius,endRadius] (zero tip allowed), tube [radius,P,P,...] curved, lathe around local Y [T,sweepDegrees,radius,y,radius,y,...], extrude [T,depth,x,y,x,y,x,y,...] simple polygon centred in Z, loft [x,y,z,rx,ry,...] join 2-16 elliptical sections in increasing Z, mesh [P,P,P,...] independent triangles (max 16), sphere [P,r] r=1..60, rod [P,P]. Max 16 profile points. model: optionally animate each named group once, by adding one mark with identical text in same stage. H=[period seconds 0.8..60,phase degrees, pivot x,y,z]. spin [H,axis] axis 1=X 2=Y 3=Z; orbit [H,axis,initialCentreX,Y,Z] preserves orientation; slide [period,phase,dx,dy,dz]; pulse [H,amount 0.01..0.4]; piston & link [H,crankRadius,rodLength] for vertical slider-crank around Z, pose at top dead centre. All share clock. Editable math instead: 3 stages, first has ONLY right_triangle [a,b], circle_area [r], quadratic [a,b,c] or graph [m,b] for y=mx+b. Integer inputs -50..50, positive lengths, quadratic a nonzero. text empty, stages 2-3 marks empty. Local app calculates geometry and equations. quiz: label=topic, caption=question, 2-5 answers (one correct, rest choice), then a rationale mark (xy empty, text explains answer in 160 chars max). mindmap: label=branch, 1-5 leaf marks each."),
                            "items":{"type":"object","additionalProperties":false,"required":["kind","ink","xy","text"],"properties":{
                                "kind":{"type":"string","enum":kinds},
                                "ink":{"type":"string","enum":["chalk","sky","mint","amber","coral","iris"]},
                                "xy":{"type":"array","items":{"type":"number"},"description":"For model follow 3D arrays above. 2D: flat [x,y,...] pairs (2–32 points). line=polyline, curve/arrow=smooth through points, area=shaded polygon (3+). ellipse=[cx,cy,rx,ry] inside canvas. label=[centerX,centerY]."},
                                "text":{"type":"string","description":"model: short part name <=32 (same name groups related pieces). label <=24. With xy=[] use formula (Unicode math, ^ powers, / fractions), choice, correct or leaf with text <=72 chars. Otherwise empty string."}
                            }}
                        }
                    }
                }}
            }
        }
    })).ok()
}

impl Diagram {
    fn valid_marks(&self, marks: &[Mark]) -> bool {
        use Kind::*;
        let words = |m: &Mark| m.xy.is_empty() && plain(&m.text, 72);
        let stroke = |m: &Mark| !matches!(m.kind, Target) && m.valid();
        match self.layout {
            Layout::Cycle | Layout::Flow => marks.is_empty(),
            Layout::Sketch => {
                marks.iter().any(|m| !matches!(m.kind, Label)) && marks.iter().all(stroke)
            }
            Layout::Math => {
                marks.iter().filter(|m| matches!(m.kind, Formula)).count() == 1
                    && marks.iter().all(|m| {
                        if matches!(m.kind, Formula) {
                            words(m)
                        } else {
                            stroke(m)
                        }
                    })
            }
            Layout::Guide => {
                marks.iter().filter(|m| matches!(m.kind, Target)).count() == 1
                    && marks.iter().all(|m| {
                        m.valid()
                            && (!matches!(m.kind, Target) || (m.xy[2] >= 12. && m.xy[3] >= 12.))
                    })
            }
            Layout::Model => {
                !marks.is_empty()
                    && marks.iter().enumerate().all(|(i, m)| {
                        if !m.motion() {
                            return m.solid();
                        }
                        m.valid_motion()
                            && marks.iter().any(|p| !p.motion() && p.text == m.text)
                            && !marks[..i].iter().any(|p| p.motion() && p.text == m.text)
                    })
            }
            Layout::Quiz => {
                let marks = match marks {
                    [options @ .., m] if matches!(m.kind, Rationale) => {
                        if !m.xy.is_empty() || !plain(&m.text, 160) {
                            return false;
                        }
                        options
                    }
                    _ => marks,
                };
                (2..=5).contains(&marks.len())
                    && marks.iter().filter(|m| matches!(m.kind, Correct)).count() == 1
                    && marks.iter().enumerate().all(|(i, m)| {
                        matches!(m.kind, Correct | Choice)
                            && words(m)
                            && !marks[..i]
                                .iter()
                                .any(|prev| prev.text.trim().eq_ignore_ascii_case(m.text.trim()))
                    })
            }
            Layout::Mindmap => {
                (1..=5).contains(&marks.len())
                    && marks.iter().all(|m| matches!(m.kind, Leaf) && words(m))
            }
        }
    }

    pub(crate) fn valid(&self) -> bool {
        let (per_stage, total) = match self.layout {
            Layout::Model => (MODEL_STAGE, MODEL_TOTAL),
            _ => (24, 80),
        };
        if self.steps.iter().map(|s| s.marks.len()).sum::<usize>() > total {
            return false;
        }
        let exercise = matches!(self.layout, Layout::Math)
            && self.steps.len() == 3
            && matches!(&self.steps[0].marks[..], [m] if m.exercise())
            && self.steps[1..].iter().all(|s| s.marks.is_empty());
        plain(&self.title, 64)
            && (2..=6).contains(&self.steps.len())
            && self.steps.iter().all(|s| {
                plain(&s.label, 25)
                    && plain(&s.caption, 210)
                    && s.marks.len() <= per_stage
                    && (exercise || self.valid_marks(&s.marks))
            })
    }
}

pub(crate) fn present(arguments: &str) -> Option<String> {
    use std::fmt::Write;
    if arguments.len() > MODEL_BYTES {
        return None;
    }
    let diagram: Diagram = serde_json::from_str(arguments).ok()?;
    if (arguments.len() > 16 * 1024 && !matches!(diagram.layout, Layout::Model)) || !diagram.valid()
    {
        return None;
    }
    let mut text = diagram.title.clone();
    for (i, step) in diagram.steps.iter().enumerate() {
        let _ = write!(text, "\n\n{}. {} — {}", i + 1, step.label, step.caption);
    }
    VIEW.try_with(|view| view(Event::Diagram { diagram }))
        .ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_animated_examples_and_rejects_unsafe_or_unbound_motions() {
        for raw in [
            include_str!("../../desktop/src/molecule.json"),
            include_str!("../../desktop/src/piston.json"),
            include_str!("../../desktop/src/lunar.json"),
        ] {
            assert!(raw.len() <= 16 * 1024);
            assert!(serde_json::from_str::<Diagram>(raw).unwrap().valid());
        }
        let original: Diagram =
            serde_json::from_str(include_str!("../../desktop/src/piston.json")).unwrap();
        for run in [
            vec![],
            vec![0., 0., 0., 0., 0., 3.],
            vec![2., 0., 0., 0., 0., 4.],
            vec![2., 0., 101., 0., 0., 3.],
        ] {
            let mut d = original.clone();
            d.steps[0].marks.last_mut().unwrap().xy = run;
            assert!(!d.valid());
        }
        let mut d = original.clone();
        d.steps[0].marks.last_mut().unwrap().text = "Unknown".into();
        assert!(!d.valid());
        let mut d = original.clone();
        let m = d.steps[0].marks.last().unwrap().clone();
        d.steps[0].marks.push(m);
        assert!(!d.valid());
        let mut d = original;
        d.steps[1].marks.last_mut().unwrap().xy[6] = 1.;
        assert!(!d.valid());
    }

    #[test]
    fn bounds_numeric_exercises_and_quiz_rationales() {
        let mut samples: Vec<Diagram> =
            serde_json::from_str(include_str!("../../desktop/src/math-examples.json")).unwrap();
        assert!(samples.iter().all(Diagram::valid));
        for s in &mut samples {
            s.steps[0].marks[0].xy[0] = 51.;
            assert!(!s.valid());
        }
        samples[2].steps[0].marks[0].xy[0] = 0.;
        assert!(!samples[2].valid());
        let samples: Vec<Diagram> =
            serde_json::from_str(include_str!("../../desktop/src/lessons.json")).unwrap();
        let mut quiz = samples
            .into_iter()
            .find(|s| matches!(s.layout, Layout::Quiz))
            .unwrap();
        let m = quiz.steps[0].marks.last().unwrap().clone();
        assert!(matches!(m.kind, Kind::Rationale));
        assert!(quiz.valid());
        quiz.steps[0].marks.push(m);
        assert!(!quiz.valid());
    }

    #[test]
    fn procedural_models_accept_profiles_and_reject_unsafe_or_degenerate_geometry() {
        let example = include_str!("../../desktop/src/jet-engine.json");
        assert!(example.len() <= 16 * 1024);
        let model: Diagram = serde_json::from_str(example).unwrap();
        assert!(model.valid());
        let ok = |kind, xy: Vec<i32>| {
            serde_json::from_value::<Mark>(json!({"kind":kind,"ink":"sky","xy":xy,"text":"Body"}))
                .is_ok_and(|m| m.solid())
        };
        assert!(ok("box", vec![0, 0, 0, 180, 30, 0, 10, 20, 30]));
        assert!(ok("loft", vec![0, 0, -10, 10, 6, 0, 5, 5, 3, 8]));
        assert!(ok("mesh", vec![0, 0, 0, 0, 1, 0, 1, 0, 0]));
        for (kind, p) in [
            ("box", vec![0, 0, 0, 361, 0, 0, 2, 2, 2]),
            ("ring", vec![0, 0, 0, 0, 0, 0, 2, 4]),
            ("ellipsoid", vec![0, 0, 0, 0, 0, 0, 1, -1, 3]),
            ("cylinder", vec![0; 8]),
            ("loft", vec![0, 0, 5, 2, 3, 1, 2, 4, 2, 3]),
            ("mesh", vec![1; 9]),
            ("mesh", vec![1; 153]),
            ("extrude", vec![0, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 3, 3]),
            ("lathe", vec![0, 0, 0, 0, 0, 0, 180, -1, 1, 2, 2]),
            ("tube", vec![2, 0, 1, 3, 0, 1, 3]),
            ("tube", vec![1; 52]),
            ("script", vec![]),
        ] {
            assert!(!ok(kind, p), "{kind}");
        }
    }

    #[test]
    fn interactive_lesson_examples_and_invalid_mark_combinations() {
        let examples: Vec<Diagram> =
            serde_json::from_str(include_str!("../../desktop/src/lessons.json")).unwrap();
        assert_eq!(examples.len(), 5);
        for mut d in examples {
            assert!(d.valid());
            d.steps[0].marks.clear();
            assert!(!d.valid());
        }
        let mut d: Vec<Diagram> =
            serde_json::from_str(include_str!("../../desktop/src/lessons.json")).unwrap();
        let quiz = d
            .iter_mut()
            .find(|d| matches!(d.layout, Layout::Quiz))
            .unwrap();
        quiz.steps[0]
            .marks
            .iter_mut()
            .for_each(|m| m.kind = Kind::Correct);
        assert!(!quiz.valid());
        let model = d
            .iter_mut()
            .find(|d| matches!(d.layout, Layout::Model))
            .unwrap();
        model.steps[0].marks[0].xy[0] = 1e20;
        assert!(!model.valid());
    }

    #[tokio::test]
    async fn sketch_preview_uses_the_same_validation_as_a_model_reply() {
        let example = include_str!("../../desktop/src/water-cycle.json");
        VIEW.scope(
            std::sync::Arc::new(|event| {
                let Event::Diagram { diagram } = event else {
                    panic!("unexpected event")
                };
                assert!(diagram.valid());
                assert_eq!(diagram.steps.len(), 4);
                assert!(diagram.steps[0].marks.len() > 5);
            }),
            async {
                assert!(present(example).unwrap().contains("4. Collection"));
            },
        )
        .await;
        let mut d: Diagram = serde_json::from_str(example).unwrap();
        d.layout = Layout::Cycle;
        assert!(!d.valid());
        d.layout = Layout::Sketch;
        let mark = d.steps[0].marks[0].clone();
        d.steps[0].marks.resize(25, mark);
        assert!(!d.valid());
    }

    #[test]
    fn sketch_requires_bounded_geometry_and_rejects_active_content() {
        let check = |m: Value| {
            let step = json!({"label":"Lens","caption":"Light bends.","marks":[m]});
            serde_json::from_value::<Diagram>(
                json!({"title":"Ray","layout":"sketch","steps":[step,step]}),
            )
            .is_ok_and(|d| d.valid())
        };
        let line = json!({"kind":"curve","ink":"sky","xy":[2.5,3,24,40,56,90],"text":""});
        assert!(check(line.clone()));
        for field in [
            json!({"xy":[1,2,3]}),
            json!({"xy":[1,1,3,301]}),
            json!({"xy":[1,1,1,1]}),
            json!({"xy":vec![1;66]}),
            json!({"kind":"svg"}),
            json!({"kind":"ellipse","xy":[4,10,11,2]}),
            json!({"ink":"url(#bad)"}),
            json!({"text":"unexpected"}),
            json!({"onclick":"run"}),
        ] {
            let mut bad = line.clone();
            bad.as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(!check(bad));
        }
        assert!(!check(
            json!({"kind":"label","ink":"chalk","xy":[1,1],"text":"only labels"})
        ));
    }

    #[tokio::test]
    async fn only_models_have_a_larger_stage_and_payload_budget() {
        let mut model: Diagram =
            serde_json::from_str(include_str!("../../desktop/src/jet-engine.json")).unwrap();
        let part = model.steps[0].marks[0].clone();
        model.steps[0].marks = vec![part.clone(); 64];
        model.steps = vec![model.steps[0].clone(); 4];
        assert!(model.valid());
        model.steps.push(Part {
            marks: vec![part.clone()],
            ..model.steps[0].clone()
        });
        assert!(!model.valid());
        model.steps.truncate(2);
        model.steps[0].marks.push(part);
        assert!(!model.valid());

        let sketch = include_str!("../../desktop/src/water-cycle.json");
        let mut drawing: Diagram = serde_json::from_str(sketch).unwrap();
        let stroke = drawing.steps[0].marks[0].clone();
        for stage in &mut drawing.steps {
            stage.marks.resize(20, stroke.clone());
        }
        assert!(drawing.valid());
        drawing.steps[0].marks.push(stroke);
        assert!(!drawing.valid());
        VIEW.scope(
            std::sync::Arc::new(|_| panic!("oversized drawing dispatched")),
            async {
                assert!(present(&format!("{sketch:16385}")).is_none());
            },
        )
        .await;
    }

    #[tokio::test]
    async fn diagram_bounds_and_no_executable_fields() {
        let part = json!({"label":"Light","caption":"Plants capture energy."});
        let mut d = json!({"layout":"cycle","title":"Cycles","steps":[part,part]});
        assert!(definition().is_none());
        assert!(present(&d.to_string()).is_none());
        VIEW.scope(
            std::sync::Arc::new(|_| panic!("invalid diagram dispatched")),
            async {
                d["steps"] = json!(vec![part.clone(); 7]);
                assert!(present(&d.to_string()).is_none());
                d["steps"] = json!([part, part]);
                for (k, v) in [
                    ("label", json!("x".repeat(26))),
                    ("caption", json!("\n")),
                    ("action", json!("open")),
                ] {
                    let mut invalid = d.clone();
                    invalid["steps"][1][k] = v;
                    assert!(present(&invalid.to_string()).is_none());
                }
                d["layout"] = json!("html");
                assert!(present(&d.to_string()).is_none());
                assert!(present(&" ".repeat(8193)).is_none());
            },
        )
        .await;
    }
}
