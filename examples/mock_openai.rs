//! Local stand-in for the Images API. Free, offline, returns a placeholder image.
//!
//! cargo run --example mock_openai -- 8099
//! image-bridge provider set gpt --base-url http://127.0.0.1:8099/v1 --no-auth

#[path = "../tests/support/mock_server.rs"]
#[allow(dead_code)]
mod mock_server;

use base64::Engine;
use mock_server::{Reply, Server};

fn main() {
    let port = std::env::args()
        .nth(1)
        .map_or(0, |p| p.parse().expect("the port must be a number"));
    let image =
        base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/mock.png"));
    let server = Server::start(port, move |request| {
        println!("{} {}", request.method, request.path);
        match request.path.as_str() {
            "/v1/models" => {
                Reply::Json(200, r#"{"data":[{"id":"gpt-image-2.6-sunburst"}]}"#.into())
            }
            "/v1/images/generations" | "/v1/images/edits" => {
                Reply::Json(200, format!(r#"{{"data":[{{"b64_json":"{image}"}}]}}"#))
            }
            _ => Reply::Json(404, r#"{"error":{"message":"unknown path"}}"#.into()),
        }
    });
    println!("listening on {}", server.url);
    loop {
        std::thread::park();
    }
}
