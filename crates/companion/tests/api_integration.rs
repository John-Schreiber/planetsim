use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use companion::dto::*;
use companion::{CompanionConfig, start_headless};
use sim::{Params, World};

struct HttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn http_request(addr: SocketAddr, method: &str, path: &str, body: Option<&str>) -> HttpResponse {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).expect("connect");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();

    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if let Some(b) = body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
        req.push_str("\r\n");
        req.push_str(b);
    } else {
        req.push_str("\r\n");
    }
    stream.write_all(req.as_bytes()).unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();

    let hdr_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header terminator");
    let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]);
    let mut lines = hdr_str.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let rest = &raw[hdr_end + 4..];
    let body = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        decode_chunked(rest)
    } else {
        rest.to_vec()
    };

    HttpResponse { status, headers, body }
}

fn decode_chunked(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(pos) = data.windows(2).position(|w| w == b"\r\n") {
        let size_str = std::str::from_utf8(&data[..pos]).unwrap_or("0").trim();
        let Ok(size) = usize::from_str_radix(size_str, 16) else { break };
        data = &data[pos + 2..];
        if size == 0 || data.len() < size {
            break;
        }
        out.extend_from_slice(&data[..size]);
        data = if data.len() >= size + 2 { &data[size + 2..] } else { &[] };
    }
    out
}

fn read_sse_first_event(addr: SocketAddr) -> (u16, String, String) {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).expect("connect sse");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!("GET /api/events HTTP/1.1\r\nHost: {addr}\r\nAccept: text/event-stream\r\n\r\n");
    stream.write_all(req.as_bytes()).unwrap();

    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    for _ in 0..20 {
        let n = stream.read(&mut tmp).expect("read sse");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        let s = String::from_utf8_lossy(&buf);
        if s.contains("event: state") && s.contains("data: ") {
            let hdr_end = s.find("\r\n\r\n").unwrap();
            let hdr = &s[..hdr_end];
            let status: u16 = hdr.lines().next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
            let ct = hdr
                .lines()
                .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.trim().to_string()))
                .unwrap_or_default();
            return (status, ct, s[hdr_end + 4..].to_string());
        }
    }
    panic!("did not receive SSE state event: {}", String::from_utf8_lossy(&buf));
}

fn test_world() -> World {
    let mut w = World::new(4, 3, Params::default());
    for _ in 0..45 {
        w.step(1e5);
    }
    w
}

#[test]
fn companion_http_api_end_to_end() {
    let world = test_world();
    let server = start_headless(
        CompanionConfig { port: 0, dev_assets_dir: None },
        world,
    )
    .expect("start headless companion server");
    let addr = server.addr();
    assert_eq!(addr.ip().to_string(), "127.0.0.1");

    // 1. Static frontend assets
    let html = http_request(addr, "GET", "/", None);
    assert_eq!(html.status, 200);
    assert!(String::from_utf8_lossy(&html.body).contains("PLANETSIM"));

    let css = http_request(addr, "GET", "/style.css", None);
    assert_eq!(css.status, 200);
    assert!(css.headers.get("content-type").unwrap().contains("text/css"));

    let js = http_request(addr, "GET", "/app.js", None);
    assert_eq!(js.status, 200);
    assert!(js.headers.get("content-type").unwrap().contains("javascript"));

    // 2. GET /api/state
    let state_res = http_request(addr, "GET", "/api/state", None);
    assert_eq!(state_res.status, 200);
    let state: StateDto = serde_json::from_slice(&state_res.body).expect("StateDto JSON");
    assert!(state.time_myr > 4.0);
    assert!(state.species_alive > 0);
    assert!(!state.era.is_empty());

    // 3. GET /api/encyclopedia/index
    let index_res = http_request(addr, "GET", "/api/encyclopedia/index", None);
    assert_eq!(index_res.status, 200);
    let index: IndexDto = serde_json::from_slice(&index_res.body).expect("IndexDto JSON");
    assert!(!index.living.is_empty());
    let first_species = &index.living[0].species[0];

    // 4. GET /api/encyclopedia/search
    let prefix = &first_species.name[..first_species.name.len().min(4)];
    let search_res = http_request(addr, "GET", &format!("/api/encyclopedia/search?q={prefix}"), None);
    assert_eq!(search_res.status, 200);
    let search: SearchResponseDto = serde_json::from_slice(&search_res.body).expect("SearchResponseDto");
    assert!(search.hits.iter().any(|h| h.kind == "lineage" && h.id == first_species.lineage_id.to_string()));

    // 5. GET /api/encyclopedia/topic/...
    let page_res = http_request(
        addr,
        "GET",
        &format!("/api/encyclopedia/topic/lineage/{}", first_species.lineage_id),
        None,
    );
    assert_eq!(page_res.status, 200);
    let page: PageDto = serde_json::from_slice(&page_res.body).expect("PageDto");
    assert_eq!(page.title, first_species.name);
    assert!(page.is_living);
    assert!(page.plate_url.is_some());
    assert!(!page.sections.is_empty());

    let contents_res = http_request(addr, "GET", "/api/encyclopedia/topic/index/contents", None);
    assert_eq!(contents_res.status, 200);

    let ms_key = &index.milestones[0].key;
    let ms_res = http_request(addr, "GET", &format!("/api/encyclopedia/topic/milestone/{ms_key}"), None);
    assert_eq!(ms_res.status, 200);

    let missing_res = http_request(addr, "GET", "/api/encyclopedia/topic/lineage/999999", None);
    assert_eq!(missing_res.status, 404);

    // 6. GET /api/encyclopedia/plate/<id>.png
    let plate_res = http_request(
        addr,
        "GET",
        &format!("/api/encyclopedia/plate/{}.png", first_species.lineage_id),
        None,
    );
    assert_eq!(plate_res.status, 200);
    assert_eq!(plate_res.headers.get("content-type").map(String::as_str), Some("image/png"));
    assert!(plate_res.headers.contains_key("cache-control"));
    assert!(plate_res.body.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoder = png::Decoder::new(std::io::Cursor::new(&plate_res.body));
    let reader = decoder.read_info().expect("valid PNG header");
    assert_eq!(reader.info().width, 256);
    assert_eq!(reader.info().height, 256);

    // 7. GET /api/tree
    let tree_res = http_request(addr, "GET", "/api/tree", None);
    assert_eq!(tree_res.status, 200);
    let tree: TreeDto = serde_json::from_slice(&tree_res.body).expect("TreeDto");
    assert_eq!(tree.living_count, state.species_alive);
    assert!(!tree.nodes.is_empty());
    assert!(!tree.eras.is_empty());

    // 8. GET /api/knobs & POST /api/knobs (valid + unit text + 400 error)
    let knobs_res = http_request(addr, "GET", "/api/knobs", None);
    assert_eq!(knobs_res.status, 200);
    let knobs: KnobsResponseDto = serde_json::from_slice(&knobs_res.body).expect("KnobsResponseDto");
    assert!(knobs.categories.iter().any(|c| c.id == "planet"));

    let ok_val = http_request(addr, "POST", "/api/knobs", Some(r#"{"key":"planet.obliquity","value":33.5}"#));
    assert_eq!(ok_val.status, 200);
    let updated: KnobUpdateRes = serde_json::from_slice(&ok_val.body).unwrap();
    assert!((updated.value - 33.5).abs() < 1e-9);

    let ok_text = http_request(addr, "POST", "/api/knobs", Some(r#"{"key":"planet.co2","text":"400 µbar"}"#));
    assert_eq!(ok_text.status, 200);
    let updated_co2: KnobUpdateRes = serde_json::from_slice(&ok_text.body).unwrap();
    assert!((updated_co2.value - 400.0).abs() < 1e-9);

    let bad_range = http_request(addr, "POST", "/api/knobs", Some(r#"{"key":"planet.obliquity","value":999.0}"#));
    assert_eq!(bad_range.status, 400);
    let err_range: ApiError = serde_json::from_slice(&bad_range.body).unwrap();
    assert_eq!(err_range.code, "out_of_range");

    let bad_units = http_request(addr, "POST", "/api/knobs", Some(r#"{"key":"planet.co2","text":"12 parsecs"}"#));
    assert_eq!(bad_units.status, 400);
    let err_units: ApiError = serde_json::from_slice(&bad_units.body).unwrap();
    assert_eq!(err_units.code, "invalid_units");

    // 9. POST /api/command
    let pause_res = http_request(addr, "POST", "/api/command", Some(r#"{"action":"pause"}"#));
    assert_eq!(pause_res.status, 200);
    let cmd_pause: CommandRes = serde_json::from_slice(&pause_res.body).unwrap();
    assert!(cmd_pause.paused);

    let hl_body = format!(r#"{{"action":"highlight_range","lineage_id":{}}}"#, first_species.lineage_id);
    let hl_res = http_request(addr, "POST", "/api/command", Some(&hl_body));
    assert_eq!(hl_res.status, 200);
    let cmd_hl: CommandRes = serde_json::from_slice(&hl_res.body).unwrap();
    assert_eq!(cmd_hl.highlighted_lineage_id, Some(first_species.lineage_id));

    let focus_body = format!(r#"{{"action":"focus_lineage","lineage_id":{}}}"#, first_species.lineage_id);
    let focus_res = http_request(addr, "POST", "/api/command", Some(&focus_body));
    assert_eq!(focus_res.status, 200);

    let clear_res = http_request(addr, "POST", "/api/command", Some(r#"{"action":"clear_range"}"#));
    assert_eq!(clear_res.status, 200);
    let cmd_clear: CommandRes = serde_json::from_slice(&clear_res.body).unwrap();
    assert_eq!(cmd_clear.highlighted_lineage_id, None);

    // 10. GET /api/events (SSE)
    let (sse_status, sse_ct, sse_body) = read_sse_first_event(addr);
    assert_eq!(sse_status, 200);
    assert!(sse_ct.contains("text/event-stream"));
    assert!(sse_body.contains("event: state"));
    assert!(sse_body.contains("\"time_myr\""));

    server.shutdown();
}
