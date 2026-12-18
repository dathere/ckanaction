use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use ckanaction::{CKAN, CKANError};
use serde_json::{Value, json};

fn mock_ckan() -> (String, Arc<Mutex<Option<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(None));
    let captured_clone = Arc::clone(&captured);

    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
            if let Some(pos) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..pos]).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while request.len() < pos + 4 + length {
                    let n = stream.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                }
                let body = &request[pos + 4..pos + 4 + length];
                *captured_clone.lock().unwrap() = Some(serde_json::from_slice(body).unwrap());
                break;
            }
        }
        let response = json!({"success": true, "result": {"count": 0, "results": []}}).to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
    });

    (format!("http://127.0.0.1:{port}"), captured)
}

#[tokio::test]
async fn package_search_omits_unset_optional_parameters() -> Result<(), CKANError> {
    let (url, captured) = mock_ckan();
    let ckan = CKAN::builder().url(&url).build();

    let response = ckan
        .package_search()
        .maybe_rows(Some(1))
        .maybe_fq(Some("state:active".to_string()))
        .call()
        .await?;
    assert_eq!(response["success"], json!(true));

    let body = captured.lock().unwrap().clone().expect("request body");
    assert_eq!(body.get("rows"), Some(&json!(1)));
    assert_eq!(body.get("fq"), Some(&json!("state:active")));
    assert!(
        body.as_object().unwrap().values().all(|v| !v.is_null()),
        "unset optional parameters must be omitted, not sent as null: {body}"
    );
    assert!(
        !body.as_object().unwrap().contains_key("fq_list"),
        "unset fq_list must be omitted: {body}"
    );
    Ok(())
}
