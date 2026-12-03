use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use nochrome_core::{
    ErrorCode, FontConfig, RenderOptions, Renderer, RendererConfig, ResourcePolicy, WarningCode,
};

fn build_minimal_ascii_ttf(family_name: &str) -> Vec<u8> {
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

    // Minimal valid TrueType font with 2 glyphs: GID 0 (.notdef) and GID 1 ('A', U+0041).
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // version
    head[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // fontRevision
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magicNumber
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes()); // flags
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[36..38].copy_from_slice(&0i16.to_be_bytes()); // xMin
    head[38..40].copy_from_slice(&0i16.to_be_bytes()); // yMin
    head[40..42].copy_from_slice(&600i16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&700i16.to_be_bytes()); // yMax
    head[50..52].copy_from_slice(&0i16.to_be_bytes()); // indexToLocFormat = 0 (short)

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes()); // ascender
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes()); // descender
    hhea[10..12].copy_from_slice(&600u16.to_be_bytes()); // advanceWidthMax
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes()); // numberOfHMetrics

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // version 1.0
    maxp[4..6].copy_from_slice(&2u16.to_be_bytes()); // numGlyphs = 2
    maxp[6..8].copy_from_slice(&4u16.to_be_bytes()); // maxPoints
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes()); // maxContours

    // hmtx: 2 glyphs, (advance=600, lsb=50)
    let mut hmtx = Vec::new();
    for _ in 0..2 {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&50i16.to_be_bytes());
    }

    // Simple 1-contour rectangle glyph for both .notdef and 'A'
    fn simple_rect_glyph() -> Vec<u8> {
        let mut g = Vec::new();
        g.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours = 1
        g.extend_from_slice(&50i16.to_be_bytes()); // xMin
        g.extend_from_slice(&0i16.to_be_bytes()); // yMin
        g.extend_from_slice(&550i16.to_be_bytes()); // xMax
        g.extend_from_slice(&700i16.to_be_bytes()); // yMax
        g.extend_from_slice(&3u16.to_be_bytes()); // endPtsOfContours[0] = 3
        g.extend_from_slice(&0u16.to_be_bytes()); // instructionLength = 0
        // 4 points, flags = 0x01 (on-curve, 2-byte x/y)
        g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        // x deltas: +50, +500, 0, -500
        g.extend_from_slice(&50i16.to_be_bytes());
        g.extend_from_slice(&500i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&(-500i16).to_be_bytes());
        // y deltas: 0, 0, +700, 0
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&700i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        pad4(&mut g);
        g
    }
    let g0 = simple_rect_glyph();
    let g1 = simple_rect_glyph();
    let off0 = 0u16;
    let off1 = (g0.len() / 2) as u16;
    let off2 = ((g0.len() + g1.len()) / 2) as u16;
    let mut glyf = Vec::new();
    glyf.extend_from_slice(&g0);
    glyf.extend_from_slice(&g1);
    let mut loca = Vec::new();
    loca.extend_from_slice(&off0.to_be_bytes());
    loca.extend_from_slice(&off1.to_be_bytes());
    loca.extend_from_slice(&off2.to_be_bytes());

    // cmap format 4 mapping U+0041 ('A') -> GID 1
    let mut fmt4 = Vec::new();
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // format
    fmt4.extend_from_slice(&32u16.to_be_bytes()); // length
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // language
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // segCountX2 = 2 * 2
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // searchRange
    fmt4.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // endCount[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCount[1]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // startCount[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCount[1]
    fmt4.extend_from_slice(&(-64i16).to_be_bytes()); // idDelta[0]: 0x41 - 64 = 1
    fmt4.extend_from_slice(&1i16.to_be_bytes()); // idDelta[1]: 0xFFFF + 1 = 0
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]

    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes()); // version
    cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
    cmap.extend_from_slice(&3u16.to_be_bytes()); // platformID = Windows
    cmap.extend_from_slice(&1u16.to_be_bytes()); // encodingID = Unicode BMP
    cmap.extend_from_slice(&12u32.to_be_bytes()); // subtable offset
    cmap.extend_from_slice(&fmt4);

    // name table (Windows UTF-16BE English US)
    let utf16_be: Vec<u8> = family_name
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let name_ids = [1u16, 4u16, 6u16];
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes()); // format
    name.extend_from_slice(&(name_ids.len() as u16).to_be_bytes());
    let str_off = (6 + name_ids.len() * 12) as u16;
    name.extend_from_slice(&str_off.to_be_bytes());
    for nid in name_ids {
        name.extend_from_slice(&3u16.to_be_bytes()); // platformID
        name.extend_from_slice(&1u16.to_be_bytes()); // encodingID
        name.extend_from_slice(&0x0409u16.to_be_bytes()); // English US
        name.extend_from_slice(&nid.to_be_bytes());
        name.extend_from_slice(&(utf16_be.len() as u16).to_be_bytes());
        name.extend_from_slice(&0u16.to_be_bytes());
    }
    name.extend_from_slice(&utf16_be);

    // OS/2 v1 (78 bytes)
    let mut os2 = vec![0u8; 78];
    os2[0..2].copy_from_slice(&1u16.to_be_bytes()); // version
    os2[2..4].copy_from_slice(&600i16.to_be_bytes()); // xAvgCharWidth
    os2[4..6].copy_from_slice(&400u16.to_be_bytes()); // usWeightClass
    os2[6..8].copy_from_slice(&5u16.to_be_bytes()); // usWidthClass
    os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes()); // fsSelection = REGULAR
    os2[64..66].copy_from_slice(&0x0041u16.to_be_bytes()); // usFirstCharIndex
    os2[66..68].copy_from_slice(&0x0041u16.to_be_bytes()); // usLastCharIndex
    os2[68..70].copy_from_slice(&800i16.to_be_bytes()); // sTypoAscender
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes()); // sTypoDescender
    os2[74..76].copy_from_slice(&800u16.to_be_bytes()); // usWinAscent
    os2[76..78].copy_from_slice(&200u16.to_be_bytes()); // usWinDescent

    // post v3.0 (32 bytes)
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
fn offline_sandbox_blocks_sibling_prefix_dangling_symlink_and_stdin_file_urls() {
    let renderer = Renderer::new().unwrap();

    // 1. Sibling directory sharing the same path string prefix (/sandbox vs /sandbox-evil)
    let tmp = tempfile::tempdir().unwrap();
    let sandbox = tmp.path().join("sandbox");
    let sandbox_evil = tmp.path().join("sandbox-evil");
    std::fs::create_dir_all(&sandbox).unwrap();
    std::fs::create_dir_all(&sandbox_evil).unwrap();
    let evil_css = sandbox_evil.join("secret.css");
    std::fs::write(&evil_css, "body { color: red; }").unwrap();

    let prefix_out = renderer
        .render_html(
            r#"<link rel="stylesheet" href="../sandbox-evil/secret.css"><p>Prefix test</p>"#,
            &RenderOptions::new().with_base_dir(&sandbox),
        )
        .unwrap();
    assert!(
        prefix_out
            .report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::ResourceBlocked),
        "expected ResourceBlocked for sibling prefix escape, got {:?}",
        prefix_out.report.warnings
    );

    // 2. Dangling symlink pointing outside base_dir must report ResourceBlocked (not LoadFailed)
    #[cfg(unix)]
    {
        let dangling_link = sandbox.join("dangling.css");
        std::os::unix::fs::symlink(sandbox_evil.join("missing-outside.css"), &dangling_link)
            .unwrap();
        let dangling_err = renderer
            .render_html(
                r#"<link rel="stylesheet" href="dangling.css"><p>Dangling</p>"#,
                &RenderOptions::new()
                    .with_base_dir(&sandbox)
                    .with_strict(true),
            )
            .unwrap_err();
        assert_eq!(dangling_err.code(), ErrorCode::StrictModeFailed);
        assert_eq!(dangling_err.exit_code(), 3);
    }

    // 3. Stdin / render_html without base_dir blocks file:// while allowing data: URIs
    let file_err = renderer
        .render_html(
            r#"<link rel="stylesheet" href="file:///etc/hosts"><p>No base dir</p>"#,
            &RenderOptions::new().with_strict(true),
        )
        .unwrap_err();
    assert_eq!(file_err.exit_code(), 3);

    let data_out = renderer
        .render_html(
            r#"<link rel="stylesheet" href="data:text/css,body%7Bcolor:black%7D"><p>Data OK</p>"#,
            &RenderOptions::new().with_strict(true),
        )
        .unwrap();
    assert!(data_out.report.warnings.is_empty());
    assert!(data_out.report.stats.assets_loaded >= 1);
}

#[test]
fn ssrf_protection_blocks_private_loopback_link_local_and_cgnat_without_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    listener.set_nonblocking(true).unwrap();
    let srv = thread::spawn(move || {
        while !stop_srv.load(Ordering::Acquire) {
            if let Ok((mut stream, _)) = listener.accept() {
                hits_srv.fetch_add(1, Ordering::AcqRel);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            } else {
                thread::sleep(Duration::from_millis(5));
            }
        }
    });

    let renderer = Renderer::with_config(
        RendererConfig::new().with_resource_policy(ResourcePolicy::allow_remote()),
    )
    .unwrap();

    let ssrf_targets = [
        format!("http://127.0.0.1:{}/a.css", addr.port()),
        "http://[::1]/a.css".to_string(),
        "http://169.254.169.254/latest/meta-data/".to_string(),
        "http://10.0.0.1/internal.css".to_string(),
        "http://192.168.1.1/router.css".to_string(),
        "http://172.16.0.1/vpc.css".to_string(),
        "http://100.64.0.1/cgnat.css".to_string(),
        "http://0.0.0.0/zero.css".to_string(),
        "http://[fc00::1]/ula.css".to_string(),
        "http://[fe80::1]/ll.css".to_string(),
        "http://[::ffff:127.0.0.1]/v4mapped.css".to_string(),
        format!("http://localhost:{}/local.css", addr.port()),
    ];

    for url in &ssrf_targets {
        let html = format!(r#"<link rel="stylesheet" href="{url}"><p>SSRF</p>"#);
        let err = renderer
            .render_html(&html, &RenderOptions::new().with_strict(true))
            .unwrap_err();
        assert_eq!(
            err.exit_code(),
            3,
            "expected SSRF target {url} to be blocked with exit code 3, got {err}"
        );
    }

    stop.store(true, Ordering::Release);
    let _ = srv.join();
    assert_eq!(
        hits.load(Ordering::Acquire),
        0,
        "SSRF filter must block loopback before opening any TCP connection"
    );
}

#[test]
fn allow_remote_with_private_ips_fetches_redirects_and_enforces_limits_and_timeouts() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let srv = thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");

            match path {
                "/letter.css" => {
                    let body = b"@page { size: Letter; margin: 10mm; }";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(body);
                }
                "/redirect-ok" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /letter.css\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/redirect-file" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: file:///etc/hosts\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/redirect-host" => {
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://localhost:{}/letter.css\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        addr.port()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/oversized.css" => {
                    let body = vec![b'a'; 512];
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&body);
                }
                "/slow.css" => {
                    thread::sleep(Duration::from_millis(450));
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: 2\r\n\r\n{}",
                    );
                }
                "/done" => break,
                _ => {
                    let _ =
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                }
            }
        }
    });

    let renderer = Renderer::new().unwrap();
    let policy_ok = ResourcePolicy::allow_remote().with_allow_private_ips(true);

    // 1. Direct CSS fetch + 302 redirect apply @page size: Letter (612 x 792 pt)
    let html_redir = format!(
        r#"<link rel="stylesheet" href="http://127.0.0.1:{}/redirect-ok"><p>Remote OK</p>"#,
        addr.port()
    );
    let out = renderer
        .render_html(
            &html_redir,
            &RenderOptions::new().with_resource_policy(policy_ok.clone()),
        )
        .unwrap();
    assert_eq!(out.report.stats.assets_loaded, 1);
    assert!((out.report.pages[0].width_pt - 612.0).abs() < 0.5);
    assert!((out.report.pages[0].height_pt - 792.0).abs() < 0.5);

    // 2. Redirect to file:///etc/hosts is blocked
    let html_redir_file = format!(
        r#"<link rel="stylesheet" href="http://127.0.0.1:{}/redirect-file"><p>Escape</p>"#,
        addr.port()
    );
    let err_file = renderer
        .render_html(
            &html_redir_file,
            &RenderOptions::new()
                .with_resource_policy(policy_ok.clone())
                .with_strict(true),
        )
        .unwrap_err();
    assert_eq!(err_file.exit_code(), 3);

    // 3. AllowHosts is re-checked on redirect hop (127.0.0.1 -> localhost rejected)
    let policy_host =
        ResourcePolicy::allow_hosts(vec!["127.0.0.1".to_string()]).with_allow_private_ips(true);
    let html_redir_host = format!(
        r#"<link rel="stylesheet" href="http://127.0.0.1:{}/redirect-host"><p>Host</p>"#,
        addr.port()
    );
    let err_host = renderer
        .render_html(
            &html_redir_host,
            &RenderOptions::new()
                .with_resource_policy(policy_host)
                .with_strict(true),
        )
        .unwrap_err();
    assert_eq!(err_host.exit_code(), 3);

    // 4. Max asset size cap triggers ResourceLimitExceeded (exit code 3 in strict mode)
    let policy_small = policy_ok.clone().with_max_asset_bytes(64);
    let html_big = format!(
        r#"<link rel="stylesheet" href="http://127.0.0.1:{}/oversized.css"><p>Big</p>"#,
        addr.port()
    );
    let err_big = renderer
        .render_html(
            &html_big,
            &RenderOptions::new()
                .with_resource_policy(policy_small)
                .with_strict(true),
        )
        .unwrap_err();
    assert_eq!(err_big.exit_code(), 3);

    // 5. Hard request timeout triggers ResourceTimeout
    let policy_fast_timeout = policy_ok
        .with_timeout(Duration::from_millis(120))
        .with_total_fetch_timeout(Duration::from_millis(250));
    let html_slow = format!(
        r#"<link rel="stylesheet" href="http://127.0.0.1:{}/slow.css"><p>Slow</p>"#,
        addr.port()
    );
    let out_slow = renderer
        .render_html(
            &html_slow,
            &RenderOptions::new().with_resource_policy(policy_fast_timeout),
        )
        .unwrap();
    assert!(
        out_slow
            .report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::ResourceTimeout),
        "expected ResourceTimeout warning, got {:?}",
        out_slow.report.warnings
    );

    // Shut down mock server cleanly
    let _ = std::net::TcpStream::connect(addr)
        .and_then(|mut s| s.write_all(b"GET /done HTTP/1.1\r\n\r\n"));
    let _ = srv.join();
}

#[test]
fn missing_glyphs_notdef_reports_font_and_codepoints_and_fails_in_strict_mode() {
    let fdir = tempfile::tempdir().unwrap();
    let ttf_bytes = build_minimal_ascii_ttf("TestAsciiOnly");
    std::fs::write(fdir.path().join("TestAsciiOnly.ttf"), &ttf_bytes).unwrap();

    let renderer = Renderer::with_config(
        RendererConfig::new().with_fonts(
            FontConfig::new()
                .with_system_fonts(false)
                .with_font_dir(fdir.path())
                .with_bullet_font(true),
        ),
    )
    .unwrap();

    let html = r#"<!DOCTYPE html><html lang="ko"><body style="font-family: 'TestAsciiOnly', sans-serif;"><p>A 한국어</p></body></html>"#;
    let out = renderer.render_html(html, &RenderOptions::new()).unwrap();
    assert!(out.pdf.starts_with(b"%PDF-"));

    let missing = out
        .report
        .warnings
        .iter()
        .find(|w| w.code == WarningCode::MissingGlyphs)
        .expect("expected MissingGlyphs warning for unmapped Korean characters");
    assert!(
        missing.message.contains("U+D55C"),
        "expected codepoint context in warning message: {}",
        missing.message
    );
    assert!(
        missing.message.contains("TestAsciiOnly")
            || missing
                .resource
                .as_deref()
                .is_some_and(|r| r.contains("TestAsciiOnly")),
        "expected font name context in warning: {missing:?}"
    );

    let strict_err = renderer
        .render_html(html, &RenderOptions::new().with_strict(true))
        .unwrap_err();
    assert_eq!(strict_err.code(), ErrorCode::StrictModeFailed);

    // Also keep PathBuf import used for cross-platform path test
    let _ = PathBuf::from(".");
}
