//! Offline reference adapter. Writes a fixed placeholder image, or simulates a failure.

use super::{AdapterRequest, AdapterResponse, ErrorCode};

static PLACEHOLDER: &[u8] = include_bytes!("../../assets/mock.png");

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum MockFailure {
    Unavailable,
    Refused,
    InvalidRequest,
    Uncertain,
}

pub fn handle(request: &AdapterRequest, fail: Option<MockFailure>) -> AdapterResponse {
    if let Some(fail) = fail {
        return AdapterResponse::Error {
            code: match fail {
                MockFailure::Unavailable => ErrorCode::Unavailable,
                MockFailure::Refused => ErrorCode::Refused,
                MockFailure::InvalidRequest => ErrorCode::InvalidRequest,
                MockFailure::Uncertain => ErrorCode::Uncertain,
            },
            message: "simulated by the mock adapter".into(),
        };
    }
    let count = request
        .options
        .get("n")
        .and_then(|n| n.as_u64())
        .unwrap_or(1);
    let mut images = Vec::new();
    for i in 1..=count {
        let name = format!("mock-{i}.png");
        if let Err(e) = std::fs::write(request.output_dir.join(&name), PLACEHOLDER) {
            return AdapterResponse::Error {
                code: ErrorCode::Unavailable,
                message: format!("cannot write the placeholder: {e}"),
            };
        }
        images.push(name.into());
    }
    AdapterResponse::Ok {
        images,
        model: Some("mock-placeholder".into()),
        warnings: vec![
            "this is a fixed placeholder from the mock adapter, not a generated image; prompt, \
             size and format were ignored"
                .into(),
        ],
    }
}
