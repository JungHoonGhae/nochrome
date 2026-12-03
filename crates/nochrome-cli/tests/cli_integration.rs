use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_nochrome")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spikes/pagination-spike/fixtures")
        .join(name)
}

#[test]
fn cli_renders_file_to_explicit_and_derived_pdf_paths() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("doc.html");
    std::fs::write(
        &html_path,
        "<!DOCTYPE html><html><body><h1>Hello CLI</h1></body></html>",
    )
    .unwrap();

    // 1. Auto-derived sibling .pdf
    let out1 = Command::new(bin_path()).arg(&html_path).output().unwrap();
    assert_eq!(out1.status.code(), Some(0));
    let derived_pdf = dir.path().join("doc.pdf");
    let bytes1 = std::fs::read(&derived_pdf).unwrap();
    assert!(bytes1.starts_with(b"%PDF-"));

    // 2. Explicit -o <output>
    let explicit_pdf = dir.path().join("explicit.pdf");
    let out2 = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&explicit_pdf)
        .output()
        .unwrap();
    assert_eq!(out2.status.code(), Some(0));
    assert!(std::fs::read(&explicit_pdf).unwrap().starts_with(b"%PDF-"));
}

#[test]
fn cli_stdin_to_stdout_streams_clean_pdf_even_on_malformed_html() {
    let malformed = "<div><span>unclosed <b>tags <unknown-elem><p>한국어 stdin PDF</p>";
    let mut child = Command::new(bin_path())
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(malformed.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output.stdout.starts_with(b"%PDF-"),
        "expected raw PDF on stdout, got {:?}",
        &output.stdout[..output.stdout.len().min(32)]
    );
}

#[test]
fn cli_json_separates_streams_between_file_and_stdout_modes() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("json.html");
    let pdf_path = dir.path().join("json.pdf");
    std::fs::write(
        &html_path,
        r#"<!DOCTYPE html><html><body><img src="https://blocked.example/x.png"><p>Hi</p></body></html>"#,
    )
    .unwrap();

    // File output + --json -> JSON on stdout, empty stderr
    let file_out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(file_out.status.code(), Some(0));
    assert!(file_out.stderr.is_empty());
    let parsed: serde_json::Value = serde_json::from_slice(&file_out.stdout).unwrap();
    assert_eq!(parsed["schema_version"], "1.0");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["exit_code"], 0);
    assert_eq!(parsed["page_count"], 1);
    assert_eq!(parsed["warnings"][0]["code"], "resource_blocked");

    // `-o -` + --json -> PDF on stdout, JSON on stderr
    let pipe_out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg("-")
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(pipe_out.status.code(), Some(0));
    assert!(pipe_out.stdout.starts_with(b"%PDF-"));
    let stderr_json: serde_json::Value = serde_json::from_slice(&pipe_out.stderr).unwrap();
    assert_eq!(stderr_json["schema_version"], "1.0");
    assert_eq!(stderr_json["ok"], true);
    assert_eq!(stderr_json["output"], "-");
}

#[test]
fn cli_page_size_margin_landscape_and_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("opts.html");
    let pdf_path = dir.path().join("opts.pdf");
    std::fs::write(&html_path, "<p>Page options test</p>").unwrap();

    let out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .args([
            "--page-size",
            "letter",
            "--landscape",
            "--margin",
            "15mm",
            "--no-print-background",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let w_pt = json["pages"][0]["width_pt"].as_f64().unwrap();
    let h_pt = json["pages"][0]["height_pt"].as_f64().unwrap();
    assert!(
        (w_pt - 792.0).abs() < 0.5,
        "expected landscape letter width 792pt, got {w_pt}"
    );
    assert!(
        (h_pt - 612.0).abs() < 0.5,
        "expected landscape letter height 612pt, got {h_pt}"
    );

    // Exit code 2: invalid option (--scale 9.0) or missing input file
    let bad_scale = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .args(["--scale", "9.0"])
        .output()
        .unwrap();
    assert_eq!(bad_scale.status.code(), Some(2));

    let missing_file = Command::new(bin_path())
        .arg(dir.path().join("does-not-exist.html"))
        .output()
        .unwrap();
    assert_eq!(missing_file.status.code(), Some(2));

    // Exit code 3: --strict with blocked remote resource
    let blocked_html = dir.path().join("blocked.html");
    std::fs::write(
        &blocked_html,
        r#"<link rel="stylesheet" href="https://blocked.example/style.css"><p>Strict</p>"#,
    )
    .unwrap();
    let strict_blocked = Command::new(bin_path())
        .arg(&blocked_html)
        .arg("-o")
        .arg(dir.path().join("blocked.pdf"))
        .args(["--strict", "--json"])
        .output()
        .unwrap();
    assert_eq!(strict_blocked.status.code(), Some(3));
    let blocked_json: serde_json::Value = serde_json::from_slice(&strict_blocked.stdout).unwrap();
    assert_eq!(blocked_json["exit_code"], 3);
    assert_eq!(blocked_json["error"]["code"], "strict_mode_failed");

    // Exit code 1: --strict with non-policy warning (e.g. missing local stylesheet under base_dir)
    let missing_css_html = dir.path().join("missing_css.html");
    std::fs::write(
        &missing_css_html,
        r#"<link rel="stylesheet" href="missing.css"><p>Missing local asset</p>"#,
    )
    .unwrap();
    let strict_asset_err = Command::new(bin_path())
        .arg(&missing_css_html)
        .arg("-o")
        .arg(dir.path().join("missing_css.pdf"))
        .args(["--base-dir", dir.path().to_str().unwrap(), "--strict"])
        .output()
        .unwrap();
    assert_eq!(strict_asset_err.status.code(), Some(1));
}

#[test]
fn cli_supports_font_dir_no_system_fonts_version_notices_and_report_fixture() {
    let ver = Command::new(bin_path()).arg("--version").output().unwrap();
    assert_eq!(ver.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&ver.stdout).contains("nochrome"));

    let notices = Command::new(bin_path()).arg("--notices").output().unwrap();
    assert_eq!(notices.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&notices.stdout).contains("Third-Party Notices"));

    let font_dir = tempfile::tempdir().unwrap();
    let fonts_out = Command::new(bin_path())
        .args([
            "--no-system-fonts",
            "--font-dir",
            font_dir.path().to_str().unwrap(),
            "--list-fonts",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(fonts_out.status.code(), Some(0));
    let parsed: serde_json::Value = serde_json::from_slice(&fonts_out.stdout).unwrap();
    assert_eq!(parsed["ok"], true);
    assert!(parsed["fonts"].is_array());

    // End-to-end report.html via CLI
    let out_dir = tempfile::tempdir().unwrap();
    let report_pdf = out_dir.path().join("report.pdf");
    let report_out = Command::new(bin_path())
        .arg(fixture_path("report.html"))
        .arg("-o")
        .arg(&report_pdf)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(report_out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&report_out.stdout).unwrap();
    assert_eq!(json["page_count"], 3);
    assert!(std::fs::read(&report_pdf).unwrap().starts_with(b"%PDF-"));
}

fn build_minimal_ascii_ttf_cli(family_name: &str) -> Vec<u8> {
    fn pad4(buf: &mut Vec<u8>) {
        while !buf.len().is_multiple_of(4) {
            buf.push(0);
        }
    }
    fn calc_checksum(data: &[u8]) -> u32 {
        let mut sum: u32 = 0;
        for chunk in data.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        sum
    }

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[40..42].copy_from_slice(&600i16.to_be_bytes());
    head[42..44].copy_from_slice(&700i16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[10..12].copy_from_slice(&600u16.to_be_bytes());
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
    maxp[6..8].copy_from_slice(&4u16.to_be_bytes());
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes());

    let mut hmtx = Vec::new();
    for _ in 0..2 {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&50i16.to_be_bytes());
    }

    let mut glyph = Vec::new();
    glyph.extend_from_slice(&1i16.to_be_bytes());
    glyph.extend_from_slice(&50i16.to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&550i16.to_be_bytes());
    glyph.extend_from_slice(&700i16.to_be_bytes());
    glyph.extend_from_slice(&3u16.to_be_bytes());
    glyph.extend_from_slice(&0u16.to_be_bytes());
    glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    glyph.extend_from_slice(&50i16.to_be_bytes());
    glyph.extend_from_slice(&500i16.to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&(-500i16).to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&700i16.to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    pad4(&mut glyph);

    let off1 = (glyph.len() / 2) as u16;
    let off2 = glyph.len() as u16;
    let mut glyf = Vec::new();
    glyf.extend_from_slice(&glyph);
    glyf.extend_from_slice(&glyph);
    let mut loca = Vec::new();
    loca.extend_from_slice(&0u16.to_be_bytes());
    loca.extend_from_slice(&off1.to_be_bytes());
    loca.extend_from_slice(&off2.to_be_bytes());

    let mut fmt4 = Vec::new();
    fmt4.extend_from_slice(&4u16.to_be_bytes());
    fmt4.extend_from_slice(&32u16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    fmt4.extend_from_slice(&4u16.to_be_bytes());
    fmt4.extend_from_slice(&4u16.to_be_bytes());
    fmt4.extend_from_slice(&1u16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes());
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes());
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
    fmt4.extend_from_slice(&(-64i16).to_be_bytes());
    fmt4.extend_from_slice(&1i16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());

    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes());
    cmap.extend_from_slice(&1u16.to_be_bytes());
    cmap.extend_from_slice(&3u16.to_be_bytes());
    cmap.extend_from_slice(&1u16.to_be_bytes());
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(&fmt4);

    let utf16_be: Vec<u8> = family_name
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let name_ids = [1u16, 4u16, 6u16];
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&(name_ids.len() as u16).to_be_bytes());
    let str_off = (6 + name_ids.len() * 12) as u16;
    name.extend_from_slice(&str_off.to_be_bytes());
    for nid in name_ids {
        name.extend_from_slice(&3u16.to_be_bytes());
        name.extend_from_slice(&1u16.to_be_bytes());
        name.extend_from_slice(&0x0409u16.to_be_bytes());
        name.extend_from_slice(&nid.to_be_bytes());
        name.extend_from_slice(&(utf16_be.len() as u16).to_be_bytes());
        name.extend_from_slice(&0u16.to_be_bytes());
    }
    name.extend_from_slice(&utf16_be);

    let mut os2 = vec![0u8; 78];
    os2[0..2].copy_from_slice(&1u16.to_be_bytes());
    os2[2..4].copy_from_slice(&600i16.to_be_bytes());
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes());
    os2[64..66].copy_from_slice(&0x0041u16.to_be_bytes());
    os2[66..68].copy_from_slice(&0x0041u16.to_be_bytes());
    os2[68..70].copy_from_slice(&800i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes());
    os2[74..76].copy_from_slice(&800u16.to_be_bytes());
    os2[76..78].copy_from_slice(&200u16.to_be_bytes());

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    post[8..10].copy_from_slice(&(-100i16).to_be_bytes());
    post[10..12].copy_from_slice(&50i16.to_be_bytes());

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let num_tables = tables.len() as u16;
    let header_len = 12 + tables.len() * 16;
    let mut out = vec![0u8; header_len];
    out[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    out[4..6].copy_from_slice(&num_tables.to_be_bytes());
    let entry_sel = (num_tables as f32).log2().floor() as u16;
    let search_range = (1u16 << entry_sel) * 16;
    let range_shift = num_tables * 16 - search_range;
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&entry_sel.to_be_bytes());
    out[10..12].copy_from_slice(&range_shift.to_be_bytes());

    for (idx, (tag, data)) in tables.into_iter().enumerate() {
        let offset = out.len() as u32;
        let len = data.len() as u32;
        let csum = calc_checksum(&data);
        out.extend_from_slice(&data);
        pad4(&mut out);

        let rec = 12 + idx * 16;
        out[rec..rec + 4].copy_from_slice(&tag);
        out[rec + 4..rec + 8].copy_from_slice(&csum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&len.to_be_bytes());
    }
    out
}

#[test]
fn cli_blocks_stdin_file_urls_ssrf_and_promotes_missing_glyphs_to_exit_3() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Stdin without --base-dir rejects file:///etc/hosts and --strict exits 3
    let stdin_html = r#"<link rel="stylesheet" href="file:///etc/hosts"><p>Stdin</p>"#;
    let mut child = Command::new(bin_path())
        .args(["-", "-o", "-", "--strict", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin_html.as_bytes())
        .unwrap();
    let stdin_out = child.wait_with_output().unwrap();
    assert_eq!(stdin_out.status.code(), Some(3));
    assert!(stdin_out.stdout.is_empty());
    let stdin_json: serde_json::Value = serde_json::from_slice(&stdin_out.stderr).unwrap();
    assert_eq!(stdin_json["exit_code"], 3);
    assert_eq!(stdin_json["warnings"][0]["code"], "resource_blocked");

    // 2. --allow-remote still blocks SSRF loopback IP with exit code 3 under --strict
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    listener.set_nonblocking(true).unwrap();
    let srv = thread::spawn(move || {
        while !stop_srv.load(Ordering::Acquire) {
            if let Ok((mut s, _)) = listener.accept() {
                hits_srv.fetch_add(1, Ordering::AcqRel);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            } else {
                thread::sleep(Duration::from_millis(5));
            }
        }
    });

    let ssrf_html = dir.path().join("ssrf.html");
    std::fs::write(
        &ssrf_html,
        format!(r#"<link rel="stylesheet" href="http://127.0.0.1:{port}/x.css"><p>SSRF</p>"#),
    )
    .unwrap();
    let ssrf_out = Command::new(bin_path())
        .arg(&ssrf_html)
        .arg("-o")
        .arg(dir.path().join("ssrf.pdf"))
        .args(["--allow-remote", "--strict", "--json"])
        .output()
        .unwrap();
    stop.store(true, Ordering::Release);
    let _ = srv.join();
    assert_eq!(ssrf_out.status.code(), Some(3));
    assert_eq!(hits.load(Ordering::Acquire), 0);

    // 3. --no-system-fonts + Latin-only --font-dir with Korean emits missing_glyphs warning and --strict exits 3
    let font_dir = dir.path().join("fonts");
    std::fs::create_dir_all(&font_dir).unwrap();
    std::fs::write(
        font_dir.join("CliAsciiOnly.ttf"),
        build_minimal_ascii_ttf_cli("CliAsciiOnly"),
    )
    .unwrap();
    let kr_html = dir.path().join("kr.html");
    std::fs::write(
        &kr_html,
        r#"<!DOCTYPE html><html lang="ko"><body style="font-family: 'CliAsciiOnly', sans-serif;"><p>A 한국어</p></body></html>"#,
    )
    .unwrap();

    let warn_out = Command::new(bin_path())
        .arg(&kr_html)
        .arg("-o")
        .arg(dir.path().join("kr.pdf"))
        .args([
            "--no-system-fonts",
            "--font-dir",
            font_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(warn_out.status.code(), Some(0));
    let warn_json: serde_json::Value = serde_json::from_slice(&warn_out.stdout).unwrap();
    assert_eq!(warn_json["warnings"][0]["code"], "missing_glyphs");

    let strict_kr_out = Command::new(bin_path())
        .arg(&kr_html)
        .arg("-o")
        .arg(dir.path().join("kr-strict.pdf"))
        .args([
            "--no-system-fonts",
            "--font-dir",
            font_dir.to_str().unwrap(),
            "--strict",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(strict_kr_out.status.code(), Some(3));
    let strict_json: serde_json::Value = serde_json::from_slice(&strict_kr_out.stdout).unwrap();
    assert_eq!(strict_json["exit_code"], 3);
    assert_eq!(strict_json["error"]["code"], "strict_mode_failed");
    assert_eq!(strict_json["warnings"][0]["code"], "missing_glyphs");
}
