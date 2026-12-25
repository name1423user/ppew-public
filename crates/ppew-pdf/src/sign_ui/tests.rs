use super::*;
use p12_keystore::rand::TryRng;
use p12_keystore::rand::rngs::SysRng;
use p12_keystore::{
    Certificate as P12Cert, EncryptionAlgorithm, KeyStore, KeyStoreEntry, PrivateKey,
    PrivateKeyChain,
};
use p256::elliptic_curve::Generate;
use p256::pkcs8::EncodePrivateKey;
use ppew_pdfcore::sign::{SignatureStatus, verify_signatures_with_roots};
use x509_cert::builder::{Builder, CertificateBuilder, profile};
use x509_cert::der::Encode;
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::Validity;

fn geom() -> PageGeom {
    PageGeom {
        origin: [0.0, 0.0],
        width: 600.0,
        height: 800.0,
        rotation: 0,
    }
}

fn field() -> SigField {
    SigField {
        name: "sig1".into(),
        page: 0,
        rect: [50.0, 560.0, 250.0, 620.0],
    }
}

#[test]
fn sign_ui_can_start_asks_to_save_first() {
    assert_eq!(can_start(false, false, true), Ok(()));
    assert_eq!(can_start(true, false, true), Err(SAVE_FIRST_TEXT));
    assert_eq!(can_start(false, false, false), Err(NO_PATH_TEXT));
    assert_eq!(can_start(true, true, true), Err(BUSY_TEXT));
}

#[test]
fn sign_ui_field_hit_test_and_drag_rect() {
    let fs = [field()];
    assert_eq!(field_at(&fs, 0, [50.0, 560.0]), Some(0));
    assert_eq!(field_at(&fs, 0, [250.0, 620.0]), Some(0));
    assert_eq!(field_at(&fs, 0, [250.1, 600.0]), None);
    assert_eq!(field_at(&fs, 1, [100.0, 600.0]), None);
    // 表示の y は下向き。用紙の y は 800 - 表示の y。
    let r = drag_rect(&geom(), [100.0, 100.0], [200.0, 140.0]).unwrap();
    assert_eq!(r, [100.0, 660.0, 200.0, 700.0]);
    assert_eq!(drag_rect(&geom(), [100.0, 100.0], [200.0, 105.0]), None);
    assert!(drag_rect(&geom(), [100.0, 100.0], [112.0, 112.0]).is_some());
}

#[test]
fn sign_ui_split_for_image_keeps_the_rect() {
    let (i, t) = split_for_image([0.0, 10.0, 100.0, 50.0]);
    assert_eq!(i, [0.0, 10.0, 40.0, 50.0]);
    assert_eq!(t, [40.0, 10.0, 100.0, 50.0]);
}

#[test]
fn sign_ui_image_extension() {
    assert!(is_image_path(Path::new("a.PNG")) && is_image_path(Path::new("a.jpeg")));
    assert!(!is_image_path(Path::new("a.gif")) && !is_image_path(Path::new("a")));
}

#[test]
fn sign_ui_time_from_unix_handles_leap_days() {
    let t = sign_time_from_unix(0);
    assert_eq!((t.year, t.month, t.day, t.hour), (1970, 1, 1, 0));
    let t = sign_time_from_unix(951_782_400 + 3661); // 2000-02-29 01:01:01
    assert_eq!((t.year, t.month, t.day), (2000, 2, 29));
    assert_eq!((t.hour, t.minute, t.second), (1, 1, 1));
    let t = sign_time_from_unix(1_700_000_000);
    assert_eq!((t.year, t.month, t.day), (2023, 11, 14));
    assert_eq!((t.hour, t.minute, t.second), (22, 13, 20));
    let t = sign_time_from_unix(1_709_164_800); // 2024-02-29
    assert_eq!((t.year, t.month, t.day), (2024, 2, 29));
    let t = sign_time_from_unix(1_709_251_200); // 2024-03-01
    assert_eq!((t.year, t.month, t.day), (2024, 3, 1));
}

#[test]
fn sign_ui_flow_setup_to_place_needs_cert_and_password() {
    let mut f = SignFlow::new();
    assert!(!f.next());
    assert_eq!(f.notice(), Some(NO_CERT_TEXT));
    f.select_cert(PathBuf::from("me.p12"));
    assert!(!f.next());
    assert_eq!(f.notice(), Some(crate::sign_cert_ui::EMPTY_TEXT));
    if let Some(i) = f.input_mut() {
        i.replace(None, "pw");
    }
    assert!(f.next());
    assert_eq!(f.stage, Stage::Place);
    assert!(f.input_mut().is_none());
}

#[test]
fn sign_ui_flow_saved_password_hides_the_field() {
    let mut f = SignFlow::new();
    f.select_cert(PathBuf::from("me.p12"));
    f.set_saved(Path::new("other.p12"), Zeroizing::new("x".into()));
    assert!(!f.has_saved_password());
    f.set_saved(Path::new("me.p12"), Zeroizing::new("x".into()));
    assert!(f.has_saved_password() && f.input_mut().is_none());
    assert!(f.next());
}

#[test]
fn sign_ui_flow_click_picks_field_and_drag_makes_rect() {
    let mut f = SignFlow::new();
    f.select_cert(PathBuf::from("me.p12"));
    if let Some(i) = f.input_mut() {
        i.replace(None, "pw");
    }
    assert!(f.next());
    let fs = [field()];
    // 署名欄の上のクリック（表示 y = 800 - 590）。
    f.press(0, [100.0, 210.0]);
    assert_eq!(f.release(&geom(), &fs), Some(Target::Field(field())));
    // 何も無い所のクリックは案内を出して何もしない。
    f.press(0, [400.0, 400.0]);
    assert_eq!(f.release(&geom(), &fs), None);
    assert_eq!(f.notice(), Some(PLACE_HINT));
    f.press(0, [10.0, 10.0]);
    f.moved([110.0, 60.0]);
    assert!(matches!(
        f.release(&geom(), &[]),
        Some(Target::Rect { page: 0, .. })
    ));
}

#[test]
fn sign_ui_flow_failure_returns_to_setup_and_forgets_wrong_saved_password() {
    let mut f = SignFlow::new();
    f.select_cert(PathBuf::from("me.p12"));
    f.set_saved(Path::new("me.p12"), Zeroizing::new("bad".into()));
    assert!(f.next());
    let st = f
        .start(Target::Field(field()), PathBuf::from("a.pdf"), false)
        .unwrap();
    assert_eq!(f.stage, Stage::Running);
    assert!(!st.keychain);
    assert!(!f.finish(&Err(JobError::Sign(SignError::Certificate))));
    assert_eq!(f.stage, Stage::Setup);
    assert!(!f.has_saved_password());
    assert_eq!(f.notice(), Some(crate::sign_cert_ui::UNREADABLE_TEXT));
}

// ---- 署名の保存（自作の PDF と自作の .p12。コミットしない） ----

pub(crate) struct Made {
    pub(crate) p12: Vec<u8>,
    pub(crate) password: String,
    pub(crate) cert: Vec<u8>,
}

pub(crate) fn make_p12(valid_secs: u64) -> Made {
    let key = p256::ecdsa::SigningKey::try_generate_from_rng(&mut SysRng).unwrap();
    let spki = SubjectPublicKeyInfoOwned::from_key(key.verifying_key()).unwrap();
    let subject: Name = "CN=Test Signer,O=PPEW Test,C=JP".parse().unwrap();
    let cert = CertificateBuilder::new(
        profile::cabf::Root::new(false, subject).unwrap(),
        SerialNumber::from(7u32),
        Validity::from_now(std::time::Duration::from_secs(valid_secs)).unwrap(),
        spki,
    )
    .unwrap()
    .build::<_, p256::ecdsa::DerSignature>(&key)
    .unwrap();
    let chain = PrivateKeyChain::new(
        "id",
        PrivateKey::from_der(key.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        [P12Cert::from_der(&cert.to_der().unwrap()).unwrap()],
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    let mut b = [0u8; 12];
    SysRng.try_fill_bytes(&mut b).unwrap();
    let password: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let p12 = store
        .writer(&password)
        .encryption_algorithm(EncryptionAlgorithm::PbeWithHmacSha256AndAes256)
        .write()
        .unwrap();
    Made {
        p12,
        password,
        cert: cert.to_der().unwrap(),
    }
}

/// 1 ページだけの最小の PDF。
pub(crate) fn tiny_pdf() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>".to_string(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(b"xref\n0 4\n0000000000 65535 f \n");
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    out
}

pub(crate) fn tmp_dir(tag: &str) -> PathBuf {
    let mut b = [0u8; 8];
    SysRng.try_fill_bytes(&mut b).unwrap();
    let d = std::env::temp_dir().join(format!(
        "ppew-sign-ui-{tag}-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(crate) fn job(dir: &Path, m: &Made, password: &str) -> SignJob {
    std::fs::write(dir.join("me.p12"), &m.p12).unwrap();
    SignJob {
        pdf_password: None,
        path: dir.join("a.pdf"),
        backup: true,
        cert_path: dir.join("me.p12"),
        password: Zeroizing::new(password.to_string()),
        name: String::new(),
        reason: String::new(),
        ink: None,
        image: None,
        target: Target::Rect {
            page: 0,
            rect: [50.0, 500.0, 250.0, 560.0],
        },
        time: sign_time_from_unix(unix_now()),
        today: day_of(sign_time_from_unix(unix_now())),
    }
}

#[test]
fn sign_ui_sign_and_write_makes_a_valid_signature_with_a_backup() {
    let m = make_p12(3600);
    let dir = tmp_dir("ok");
    let original = tiny_pdf();
    std::fs::write(dir.join("a.pdf"), &original).unwrap();
    sign_and_write(job(&dir, &m, &m.password)).unwrap();
    let saved = std::fs::read(dir.join("a.pdf")).unwrap();
    assert!(
        saved.starts_with(&original),
        "追記保存で元のバイト列を変えない"
    );
    let v = verify_signatures_with_roots(&saved, &Limits::default(), &[&m.cert]).unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].status, SignatureStatus::Valid);
    assert_eq!(v[0].signer.as_deref(), Some("Test Signer"));
    let key = ppew_ui::files::file_key(&dir.join("a.pdf"));
    let backups = ppew_ui::files::list(&crate::autosave::backup_dir().unwrap())
        .unwrap()
        .into_iter()
        .filter(|(p, k, _)| *k == key && std::fs::read(p).is_ok_and(|b| b == original))
        .count();
    assert_eq!(backups, 1, "控えが元のまま残る");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sign_ui_japanese_name_is_drawn_with_the_bundled_font() {
    let m = make_p12(3600);
    let dir = tmp_dir("ja");
    std::fs::write(dir.join("a.pdf"), tiny_pdf()).unwrap();
    let mut j = job(&dir, &m, &m.password);
    j.name = "山田太郎".into();
    sign_and_write(j).unwrap();
    let saved = std::fs::read(dir.join("a.pdf")).unwrap();
    assert!(saved.windows(8).any(|w| w == b"PPEWSign"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sign_ui_wrong_password_and_expired_leave_the_file_untouched() {
    let dir = tmp_dir("ng");
    let original = tiny_pdf();
    std::fs::write(dir.join("a.pdf"), &original).unwrap();
    let m = make_p12(3600);
    assert_eq!(
        sign_and_write(job(&dir, &m, "wrong")),
        Err(JobError::Sign(SignError::Certificate))
    );
    // 期限切れ: 「今日」を証明書の期限より後にする。
    let mut j = job(&dir, &m, &m.password);
    j.today = Day {
        year: 2999,
        month: 1,
        day: 1,
    };
    assert!(matches!(sign_and_write(j), Err(JobError::Expired(_))));
    assert_eq!(std::fs::read(dir.join("a.pdf")).unwrap(), original);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sign_ui_precheck_rejects_a_wrong_password_before_choosing_the_place() {
    let dir = tmp_dir("pre");
    let m = make_p12(3600);
    let path = dir.join("me.p12");
    std::fs::write(&path, &m.p12).unwrap();
    let today = day_of(sign_time_from_unix(0));
    let mut f = SignFlow::new();
    f.select_cert(path);
    f.input_mut().unwrap().replace(None, "wrong");
    assert!(!f.precheck(today));
    assert_eq!(f.stage, Stage::Setup);
    assert_eq!(f.cert.notice(), Some(crate::sign_cert_ui::UNREADABLE_TEXT));
    assert!(f.cert.input().text().is_empty());
    f.input_mut().unwrap().replace(None, &m.password);
    assert!(f.precheck(today));
    assert!(f.cert.summary().is_some());
    // 期限切れはここで断る。
    let later = Day {
        year: 2999,
        month: 1,
        day: 1,
    };
    assert!(!f.precheck(later));
    assert!(f.cert.expired_shown());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sign_ui_read_capped_exact_and_over() {
    let p = std::env::temp_dir().join(format!("ppew-capped-{}", std::process::id()));
    std::fs::write(&p, b"1234").unwrap();
    assert_eq!(read_capped(&p, 4).unwrap().unwrap().as_slice(), b"1234");
    assert!(read_capped(&p, 3).unwrap().is_none());
    std::fs::remove_file(&p).unwrap();
}

#[test]
fn sign_ui_forget_saved_password() {
    let cert = Path::new("a.p12");
    let mut f = SignFlow::new();
    f.select_cert(cert.into());
    f.set_saved(cert, zeroize::Zeroizing::new("pw".into()));
    f.forgot_saved(cert, false);
    assert!(f.has_saved_password());
    assert_eq!(f.notice(), Some(KEYCHAIN_DELETE_FAILED));
    f.forgot_saved(cert, true);
    assert!(!f.has_saved_password());
    assert_eq!(f.notice(), None);
}

#[test]
fn sign_ui_lists_only_unsigned_fields() {
    let info = |name: &str, signed| ppew_pdfcore::form::SignatureFieldInfo {
        name: name.into(),
        page: 1,
        rect: [1.0, 2.0, 3.0, 4.0],
        signed,
        value_ref: None,
    };
    let got = unsigned_fields(vec![info("済", true), info("空", false)]);
    assert_eq!(
        got,
        vec![SigField {
            name: "空".into(),
            page: 1,
            rect: [1.0, 2.0, 3.0, 4.0],
        }]
    );
}

#[test]
fn sign_ui_drag_rect_is_normalized() {
    let d = Drag {
        page: 0,
        start: [30.0, 5.0],
        cur: [10.0, 25.0],
    };
    assert_eq!(d.rect(), [10.0, 5.0, 30.0, 25.0]);
}

#[test]
fn sign_ui_reason_and_handwriting_go_into_the_signature() {
    let m = make_p12(3600);
    let dir = tmp_dir("reason");
    std::fs::write(dir.join("a.pdf"), tiny_pdf()).unwrap();
    let mut j = job(&dir, &m, &m.password);
    j.reason = "申請のため".into();
    j.ink = Some(vec![vec![[0.0, 0.0], [60.0, 20.0]]]);
    sign_and_write(j).unwrap();
    let saved = std::fs::read(dir.join("a.pdf")).unwrap();
    assert!(saved.windows(9).any(|w| w == b"q 1 w 1 J"));
    let v = verify_signatures_with_roots(&saved, &Limits::default(), &[&m.cert]).unwrap();
    assert_eq!(v[0].status, SignatureStatus::Valid);
    assert_eq!(v[0].reason.as_deref(), Some("申請のため"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sign_ui_flow_look_needs_its_material_and_reason_has_a_limit() {
    let mut f = SignFlow::new();
    f.select_cert(PathBuf::from("me.p12"));
    f.set_saved(Path::new("me.p12"), Zeroizing::new("pw".into()));
    f.set_look(Look::Hand);
    assert!(!f.next());
    assert_eq!(f.notice(), Some(NO_HAND_TEXT));
    f.set_look(Look::Image);
    assert!(!f.next());
    assert_eq!(f.notice(), Some(NO_IMAGE_TEXT));
    f.set_look(Look::Name);
    f.reason.replace(Some(0..0), &"あ".repeat(257));
    assert!(!f.next());
    assert_eq!(f.notice(), Some(LONG_REASON_TEXT));
    f.reason.replace(Some(0..1), "");
    assert!(f.next());
    assert_eq!(Focus::Name.step(false), Some(Focus::Reason));
    assert_eq!(Focus::Reason.step(false), None);
}

/// 自作の証明書で署名した1ページの文書を、窓で開く。
fn signed_window(tag: &str) -> (crate::testkit::Win<crate::PdfApp>, PathBuf, Vec<u8>) {
    let m = make_p12(3600);
    let dir = tmp_dir(tag);
    let path = dir.join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let mut j = job(&dir, &m, &m.password);
    j.reason = "申請のため".into();
    sign_and_write(j).unwrap();
    let signed = std::fs::read(&path).unwrap();
    let settings_dir = dir.clone();
    let win = crate::testkit::Win::open(1280., 800., move |_, cx| {
        let mut app = crate::PdfApp::new(Some(path.clone()), cx);
        app.use_settings(settings_dir, Some(&path));
        app
    });
    (win, dir, signed)
}

#[test]
fn window_signature_panel_shows_the_certificate_and_rechecks() {
    let (mut win, dir, _) = signed_window("panel");
    win.press("signed-badge");
    assert!(win.shown("sig-row-0"), "「署名あり」を押すと結果が出る");
    win.press("toggle-right");
    win.press("toggle-right");
    assert!(win.shown("sig-row-0"));
    win.press("sig-cert-view");
    assert!(win.shown("sig-cert-close"));
    win.keys("escape");
    assert!(!win.shown("sig-cert-close"));
    win.press("toggle-right");
    win.press("tab-sign");
    win.press("sig-recheck");
    assert!(win.shown("sig-row-0"), "右の欄を開いて出す");
    assert_eq!(win.read(|v| v.annot.status), Some("署名を確かめ直しました"));
    win.press("sign-cert-start");
    win.press("sign-look-hand");
    assert!(win.shown("sig-pad") || win.shown("sign-ink-clear"));
    // 手書きの欄を出しても、下のボタンは 1280×800 の窓に収まる（press は窓の外なら落ちる）。
    win.press("sign-cancel");
    win.press("sign-cert-start");
    win.press("sign-look-hand");
    win.press("sign-next");
    win.press("sign-look-name");
    assert!(!win.shown("sign-ink-clear"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn window_continue_on_a_copy_keeps_the_signed_original() {
    let (mut win, dir, signed) = signed_window("copy");
    win.press("tab-page");
    win.press("page-card-0");
    win.press("sel-right");
    assert!(win.cx.has_pending_prompt());
    win.cx.simulate_prompt_answer("写しを作って続ける");
    win.settle();
    let copy = dir.join("a の写し.pdf");
    assert_eq!(
        std::fs::read(dir.join("a.pdf")).unwrap(),
        signed,
        "元は変えない"
    );
    assert_ne!(std::fs::read(&copy).unwrap(), signed, "写しを回した");
    assert_eq!(win.read(|v| v.path.clone()), Some(copy));
    assert!(win.read(|v| v.error.is_none() && !v.saving));
    std::fs::remove_dir_all(&dir).unwrap();
}
