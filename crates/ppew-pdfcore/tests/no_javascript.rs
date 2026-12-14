//! JavaScript を一度も実行しない（PD-M3-3c、AC-009）。見本は自作。
//! スクリプトは別の欄を "EXECUTED" に書き換える設計。どの経路でも値が保存済みのままなら実行していない。

use ppew_pdfcore::actions::{ActionKind, ActionOptions, actions};
use ppew_pdfcore::form::read_form;
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::model::Model;
use ppew_pdfcore::render::render_page;
use ppew_pdfcore::save::{save_changes, save_form_values};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

const R: &str = "/Rect [10 10 150 30] /P 3 0 R /F 4";
const JS: &str =
    "<< /S /JavaScript /JS (this.getField\\('target'\\).value='EXECUTED'; SECRETJS) >>";

fn build(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

fn sample() -> Vec<u8> {
    let o = |s: &str| s.to_string();
    build(&[
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OpenAction {JS} /AcroForm << /Fields [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] /CO [6 0 R] >> \
             /AA << /WC {JS} >> /Names << /JavaScript << /Names [(init) << /S /JavaScript /JS (SECRETJS) >>] >> >> >>"
        ),
        o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /AA << /O {JS} /C {JS} >> /Annots [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R] >>"
        ),
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (src) /V (stored) {R} >>"),
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (target) /V (SAVED) {R} >>"),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (calc) /V (kept) /AA << /C {JS} >> {R} >>"
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (valid) /V (v) /AA << /V {JS} >> {R} >>"
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (fmt) /V (f) /AA << /F {JS} /K {JS} >> {R} >>"
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (mouse) /V (m) /A {JS} /AA << /U {JS} /D {JS} >> {R} >>"
        ),
        "<< /Type /Annot /Subtype /Link /Rect [0 0 5 5] /A << /S /Launch /F (calc.exe) >> >>".into(),
        "<< /Type /Annot /Subtype /Link /Rect [0 0 5 5] /A << /S /URI /URI (https://example.com/) >> >>"
            .into(),
        "<< /Type /Annot /Subtype /Link /Rect [0 0 5 5] /A << /S /GoToR /F (other.pdf) /D [0 /Fit] >> >>"
            .into(),
    ])
}

fn values(data: &[u8]) -> Vec<(String, String)> {
    let f = read_form(data, &Limits::default()).expect("form");
    f.fields.into_iter().map(|f| (f.name, f.value)).collect()
}

fn assert_clean(data: &[u8]) {
    for (n, v) in values(data) {
        assert!(!v.contains("EXECUTED"), "field {n}");
    }
    let target = values(data).into_iter().find(|(n, _)| n == "target");
    assert_eq!(target.map(|t| t.1).as_deref(), Some("SAVED"));
}

#[test]
fn open_read_render_do_not_run_scripts() {
    let data = sample();
    let limits = Limits::default();
    let f = read_form(&data, &limits).expect("form");
    assert!(f.has_calculation && f.has_validation);
    let by = |n: &str| f.fields.iter().find(|x| x.name == n).expect("field");
    assert!(by("calc").calculated && by("valid").validated);
    assert!(by("fmt").formatted && by("fmt").keystroke);
    assert_clean(&data);

    open_lopdf(&data, "", &limits).expect("lopdf");
    let pdf = open_hayro(data.clone(), "", &limits).expect("hayro");
    render_page(&pdf, 0, 1.0, &limits).expect("render");
    assert_clean(&data);
}

#[test]
fn save_paths_keep_values_and_original_bytes() {
    let data = sample();
    let limits = Limits::default();
    let out = save_form_values(&data, &[("src", "new")], FONT, &limits).expect("save");
    assert!(out.starts_with(&data));
    let added = String::from_utf8_lossy(&out[data.len()..]).into_owned();
    assert!(!added.contains("EXECUTED") && !added.contains("SECRETJS"));
    assert_clean(&out);
    let v = values(&out);
    assert!(v.contains(&("src".into(), "new".into())));
    assert!(v.contains(&("calc".into(), "kept".into())));

    let same = save_changes(&data, &Model::empty(), &limits).expect("changes");
    assert_eq!(same, data);

    // 記入後の文書も開いて描ける
    let pdf = open_hayro(out.clone(), "", &limits).expect("hayro");
    render_page(&pdf, 0, 1.0, &limits).expect("render");
    assert!(read_form(&out, &limits).expect("form").has_calculation);
}

#[test]
fn actions_are_listed_not_run() {
    let data = sample();
    let doc = open_lopdf(&data, "", &Limits::default()).expect("lopdf");
    let items = actions(&doc, &ActionOptions::default()).expect("actions");
    let has = |k: ActionKind| items.iter().any(|i| i.kind == k);
    assert!(has(ActionKind::JavaScript));
    assert!(has(ActionKind::Launch) && has(ActionKind::Uri) && has(ActionKind::GoToR));
    assert!(
        items
            .iter()
            .any(|i| i.javascript_len.is_some_and(|n| n > 0))
    );
    // 一覧にスクリプトの中身は出ない
    assert!(!format!("{items:?}").contains("SECRETJS"));
    assert_clean(&data);
}

#[test]
fn errors_do_not_echo_script() {
    let data = sample();
    let limits = Limits::default();
    let e = save_form_values(&data, &[("nope", "x")], FONT, &limits).expect_err("no field");
    for s in [e.to_string(), format!("{e:?}")] {
        assert!(!s.contains("SECRETJS") && !s.contains("EXECUTED"));
    }
    let mut broken = data.clone();
    broken.truncate(data.len() / 2);
    if let Err(e) = read_form(&broken, &limits) {
        for s in [e.to_string(), format!("{e:?}")] {
            assert!(!s.contains("SECRETJS") && !s.contains("EXECUTED"));
        }
    }
}

#[test]
fn no_js_engine_dependency() {
    const BAN: &[&str] = &[
        "boa",
        "quickjs",
        "rquickjs",
        "v8",
        "deno",
        "js-sys",
        "mozjs",
        "duktape",
        "rusty_v8",
        "javascript",
        "rhino",
        "nova_vm",
        "starlark",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in ["Cargo.toml", "../ppew-pdf/Cargo.toml"] {
        let text = std::fs::read_to_string(root.join(rel)).expect("read manifest");
        for line in text.lines() {
            let name = line.trim().split(['=', '.', ' ']).next().unwrap_or("");
            for b in BAN {
                assert!(
                    !name.to_lowercase().starts_with(b),
                    "{rel}: 禁止の依存 {name}"
                );
            }
        }
    }
    // ソースにも JS 実行系の crate の use が無い
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).expect("dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, hits);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                for l in t.lines().filter(|l| l.trim_start().starts_with("use ")) {
                    for b in ["boa_", "rquickjs", "quick_js", "v8::", "deno_core", "mozjs"] {
                        if l.contains(b) {
                            hits.push(format!("{}: {l}", p.display()));
                        }
                    }
                }
            }
        }
    }
    let mut hits = Vec::new();
    walk(&root.join("src"), &mut hits);
    assert!(hits.is_empty(), "{hits:?}");
}
